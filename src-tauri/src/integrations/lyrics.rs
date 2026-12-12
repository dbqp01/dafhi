//! Synced lyrics lookup: local `.lrc` sidecar files + LRCLIB online API with auto-save.

use std::path::{Path, PathBuf};
use std::time::Duration;

use lofty::config::ParseOptions;
use lofty::prelude::*;
use lofty::probe::Probe;
use serde::Deserialize;

use crate::db::Database;
use crate::integrations::{json_body, IntegrationsResult, LRCLIB_BASE_URL};
use crate::models::{LyricWord, LyricsLine, LyricsResult, LyricsSource, Track};

/// Required `Lrclib-Client` header value.
pub const LRCLIB_CLIENT_HEADER: &str = concat!(
    "Ciacco/",
    env!("CARGO_PKG_VERSION"),
    " (https://github.com/dbqp01)"
);

/// HTTP timeout for LRCLIB requests.
const LRCLIB_TIMEOUT: Duration = Duration::from_secs(4);

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrclibResponse {
    #[serde(default)]
    track_name: Option<String>,
    #[serde(default)]
    artist_name: Option<String>,
    #[serde(default)]
    synced_lyrics: Option<String>,
    #[serde(default)]
    plain_lyrics: Option<String>,
    #[serde(default)]
    duration: Option<f64>,
}

/// Compute the local sidecar `.lrc` path for an audio track (`<track_without_ext>.lrc`).
pub fn lrc_path_for_track(track_path: &str) -> Option<PathBuf> {
    let trimmed = track_path.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path = Path::new(trimmed);
    path.file_name()?;
    Some(path.with_extension("lrc"))
}

/// Cap local sidecars at the same size as remote lyrics responses: a corrupt or
/// planted multi-hundred-MB `.lrc` must not be read into memory on every track load.
pub(crate) const MAX_LRC_BYTES: u64 = 2 * 1024 * 1024;

/// Read a `.lrc` sidecar as text: honor a UTF-16 LE/BE BOM (Windows Notepad),
/// otherwise decode as UTF-8 lossily so legacy encodings still yield text.
fn read_lrc_file(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_LRC_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() as u64 > MAX_LRC_BYTES {
        return None;
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect();
        return Some(String::from_utf16_lossy(&units));
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_be_bytes(*pair))
            .collect();
        return Some(String::from_utf16_lossy(&units));
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Read lyrics embedded in the track's tags (`ItemKey::Lyrics`), if any.
fn read_embedded_lyrics(track_path: &str) -> Option<String> {
    let parse_opts = ParseOptions::new()
        .read_properties(false)
        .read_cover_art(false);
    let tagged_file = Probe::open(track_path)
        .ok()?
        .options(parse_opts)
        .read()
        .ok()?;
    let tag = tagged_file
        .primary_tag()
        .or_else(|| tagged_file.first_tag())?;
    tag.get_string(&ItemKey::Lyrics)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Parse LRC content containing `[mm:ss.xx]` (or `[mm:ss.xxx]` / `[mm:ss]`) timestamps
/// into a sorted `Vec<LyricsLine>`.
///
/// Supports multiple timestamps per line (e.g. `[00:12.00][01:02.50]Chorus`),
/// optional `[offset:ms]` metadata tags, and A2-style `<mm:ss.xx>` word timings
/// (e.g. `[00:12.00]<00:12.00>Hello <00:12.40>world`) for karaoke.
pub fn parse_lrc(content: &str) -> Vec<LyricsLine> {
    let cleaned = content.strip_prefix('\u{feff}').unwrap_or(content);
    let mut offset_ms: i64 = 0;
    let mut parsed: Vec<LyricsLine> = Vec::new();

    for raw_line in cleaned.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }

        // Check for [offset:...] metadata tag.
        if let Some(rest) = line
            .strip_prefix("[offset:")
            .and_then(|s| s.strip_suffix(']'))
        {
            if let Ok(val) = rest.trim().parse::<i64>() {
                offset_ms = val;
            }
            continue;
        }

        // Extract one or more leading [timestamp] tags.
        let mut cursor = line;
        let mut timestamps: Vec<u64> = Vec::new();

        while cursor.starts_with('[') {
            if let Some(close_idx) = cursor.find(']') {
                let tag = &cursor[1..close_idx];
                if let Some(ts_ms) = parse_lrc_timestamp(tag) {
                    timestamps.push(ts_ms);
                    cursor = &cursor[close_idx + 1..];
                    continue;
                }
            }
            break;
        }

        if timestamps.is_empty() {
            continue;
        }

        let (text, words) = parse_line_words(cursor);
        let first_ts = timestamps[0] as i64;
        for ts in timestamps {
            // A2 word tags are absolute for the first timestamp; a repeated chorus
            // (`[00:05][01:02]<00:05>...`) must move its words by the same delta.
            let shift = ts as i64 - first_ts;
            let adjusted = (ts as i64).saturating_sub(offset_ms).max(0) as u64;
            parsed.push(LyricsLine {
                time_ms: adjusted,
                text: text.clone(),
                words: words
                    .iter()
                    .map(|word| LyricWord {
                        time_ms: (word.time_ms as i64 + shift - offset_ms).max(0) as u64,
                        end_ms: word
                            .end_ms
                            .map(|end| (end as i64 + shift - offset_ms).max(0) as u64),
                        text: word.text.clone(),
                        synthetic: false,
                    })
                    .collect(),
            });
        }
    }

    parsed.sort_by_key(|l| l.time_ms);
    synthesize_word_timings(&mut parsed);
    parsed
}

/// Longest span a line may cover when distributing its words. Instrumental gaps
/// and missing next-line timestamps must not stretch a wipe for minutes.
const MAX_LINE_SPAN_MS: u64 = 10_000;
/// Span assumed for the last line of the song (no following timestamp).
const LAST_LINE_SPAN_MS: u64 = 4_000;

/// Give line-level lyrics per-word timings so karaoke works without A2 tags.
/// Words are distributed across [line start, next line start] weighted by length;
/// real A2 timings (or future AI alignment) always win.
fn synthesize_word_timings(lines: &mut [LyricsLine]) {
    for i in 0..lines.len() {
        if !lines[i].words.is_empty() {
            continue;
        }
        let text = lines[i].text.trim();
        if text.is_empty() || text.chars().all(|c| c == '♪' || c.is_whitespace()) {
            continue;
        }
        let tokens = tokenize_line(text);
        if tokens.len() < 2 {
            continue;
        }
        let start = lines[i].time_ms;
        let end = lines[i + 1..]
            .iter()
            .find(|line| line.time_ms > start)
            .map(|line| line.time_ms)
            .unwrap_or(start.saturating_add(LAST_LINE_SPAN_MS));
        let span = end.saturating_sub(start).min(MAX_LINE_SPAN_MS);
        if span == 0 {
            continue;
        }

        let weights: Vec<u64> = tokens
            .iter()
            .map(|token| token.chars().count().max(1) as u64)
            .collect();
        let total: u64 = weights.iter().sum();
        let mut cumulative = 0u64;
        let mut words: Vec<LyricWord> = tokens
            .into_iter()
            .zip(weights)
            .map(|(token, weight)| {
                let t = start + span.saturating_mul(cumulative) / total;
                cumulative += weight;
                LyricWord {
                    time_ms: t.min(start.saturating_add(span).saturating_sub(1)),
                    end_ms: None,
                    text: token,
                    synthetic: true,
                }
            })
            .collect();
        for index in 0..words.len().saturating_sub(1) {
            let next_start = words[index + 1].time_ms;
            words[index].end_ms = Some(next_start);
        }
        lines[i].words = words;
    }
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x3040..=0x30FF   // Hiragana + Katakana
        | 0x3400..=0x4DBF // CJK Extension A
        | 0x4E00..=0x9FFF // CJK Unified Ideographs
        | 0xF900..=0xFAFF // CJK Compatibility Ideographs
        | 0x20000..=0x2FA1F // CJK Extensions B-F and compatibility supplement
    )
}

/// CJK punctuation has no spaces around it; attach it to the previous token.
fn is_cjk_punctuation(c: char) -> bool {
    matches!(c as u32, 0x3000..=0x303F | 0xFF01..=0xFF65)
}

/// Split a line into per-word tokens: whitespace-separated scripts keep their
/// words; Han/Kana are emitted per character so word wipes stay meaningful.
fn tokenize_line(text: &str) -> Vec<String> {
    let mut tokens: Vec<String> = Vec::new();
    let mut current = String::new();
    for c in text.chars() {
        if c.is_whitespace() {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
        } else if is_cjk(c) {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
            tokens.push(c.to_string());
        } else if is_cjk_punctuation(c) {
            if let Some(last) = tokens.last_mut() {
                last.push(c);
            } else {
                current.push(c);
            }
        } else {
            current.push(c);
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

/// Whether the LRC actually carries valid `<mm:ss.xx>` word tags, as opposed to
/// line-only lyrics whose words are synthesized at parse time.
pub fn lrc_has_word_timings(content: &str) -> bool {
    let cleaned = content.strip_prefix('\u{feff}').unwrap_or(content);
    cleaned.lines().any(|raw| {
        let mut cursor = raw.trim();
        while let Some(rest) = cursor.strip_prefix('[') {
            let Some((tag, tail)) = rest.split_once(']') else {
                break;
            };
            if parse_lrc_timestamp(tag).is_none() {
                break;
            }
            cursor = tail.trim_start();
        }
        leading_word_tag(cursor).is_some()
    })
}

/// Split a line body into plain text and A2-style `<mm:ss.xx>` word timings.
/// Bodies that do not start with a valid word tag are treated as plain text.
fn parse_line_words(body: &str) -> (String, Vec<LyricWord>) {
    let body = body.trim();
    let Some((first_time, mut rest)) = leading_word_tag(body) else {
        return (body.to_string(), Vec::new());
    };

    let mut text = String::new();
    let mut words: Vec<LyricWord> = Vec::new();
    let mut pending = first_time;

    loop {
        let (chunk, next_tag) = split_at_word_tag(rest);
        // Keep the original spacing in the joined line; trim only the word text.
        text.push_str(chunk);
        let piece = chunk.trim();
        if piece.is_empty() {
            // A tag with no text after it marks the end of the previous word
            // (held vowels such as "holaaaaaa" and pauses before the next word).
            if let Some(last) = words.last_mut() {
                if last.end_ms.is_none() && pending > last.time_ms {
                    last.end_ms = Some(pending);
                }
            }
        } else {
            words.push(LyricWord {
                time_ms: pending,
                end_ms: None,
                text: piece.to_string(),
                synthetic: false,
            });
        }
        match next_tag {
            Some((time, remainder)) => {
                pending = time;
                rest = remainder;
            }
            None => break,
        }
    }

    for index in 0..words.len().saturating_sub(1) {
        let next_start = words[index + 1].time_ms;
        if words[index].end_ms.is_none() {
            words[index].end_ms = Some(next_start);
        }
    }

    (text.trim().to_string(), words)
}

fn leading_word_tag(body: &str) -> Option<(u64, &str)> {
    let after = body.strip_prefix('<')?;
    let (tag, rest) = after.split_once('>')?;
    Some((parse_lrc_timestamp(tag)?, rest))
}

/// Find the next valid `<mm:ss.xx>` tag; invalid `<...>` chunks stay as text.
fn split_at_word_tag(text: &str) -> (&str, Option<(u64, &str)>) {
    let mut search_from = 0;
    while let Some(open_rel) = text[search_from..].find('<') {
        let open = search_from + open_rel;
        let Some(close_rel) = text[open..].find('>') else {
            break;
        };
        let close = open + close_rel;
        if let Some(ts) = parse_lrc_timestamp(&text[open + 1..close]) {
            return (&text[..open], Some((ts, &text[close + 1..])));
        }
        search_from = open + 1;
    }
    (text, None)
}

/// Parse a single LRC timestamp body (inside `[...]`), e.g. `01:23.45`, `01:23.456`, `01:23`.
fn parse_lrc_timestamp(tag: &str) -> Option<u64> {
    let (min_str, rest) = tag.trim().split_once(':')?;
    if min_str.is_empty() || !min_str.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let minutes: u64 = min_str.parse().ok()?;

    let (sec_str, frac_str) = if let Some((s, f)) = rest.split_once('.') {
        (s, Some(f))
    } else if let Some((s, f)) = rest.split_once(':') {
        (s, Some(f))
    } else {
        (rest, None)
    };

    if sec_str.is_empty() || !sec_str.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let seconds: u64 = sec_str.parse().ok()?;

    let millis: u64 = match frac_str {
        None | Some("") => 0,
        Some(f) => {
            if !f.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            match f.len() {
                1 => f.parse::<u64>().ok()? * 100,
                2 => f.parse::<u64>().ok()? * 10,
                3 => f.parse::<u64>().ok()?,
                _ => f[..3].parse::<u64>().ok()?,
            }
        }
    };

    let ts = minutes
        .checked_mul(60_000)?
        .checked_add(seconds.checked_mul(1_000)?)?
        .checked_add(millis)?;
    // Keep the later `ts as i64` conversion in range so offsets cannot wrap it.
    if ts > i64::MAX as u64 {
        return None;
    }
    Some(ts)
}

const LRC_EDITOR: &str = "Ciacco";

/// Reads a metadata tag such as `[ti:Title]` (case-insensitive key).
fn lrc_metadata_value<'a>(content: &'a str, key: &str) -> Option<&'a str> {
    content.lines().find_map(|line| {
        let (tag_key, tag_value) = line.trim().strip_prefix('[')?.split_once(':')?;
        let tag_value = tag_value.strip_suffix(']')?.trim();
        tag_key.eq_ignore_ascii_case(key).then_some(tag_value)
    })
}

/// Ciacco sidecars carry the track they were saved for; ignore one that names
/// another song so a bad LRCLIB match cannot be shown again. Untagged files
/// (user-authored or legacy) stay trusted.
fn sidecar_matches_track(content: &str, title: &str, artist: &str) -> bool {
    let Some(editor) = lrc_metadata_value(content, "re") else {
        return true;
    };
    if !editor.eq_ignore_ascii_case(LRC_EDITOR) {
        return true;
    }
    let title_ok = title.is_empty()
        || lrc_metadata_value(content, "ti")
            .map(|value| text_matches(title, value))
            .unwrap_or(true);
    let artist_ok = artist.is_empty()
        || lrc_metadata_value(content, "ar")
            .map(|value| text_matches(artist, value))
            .unwrap_or(true);
    title_ok && artist_ok
}

fn lrc_tag_value(value: &str) -> String {
    value
        .chars()
        .map(|c| {
            if c == '\r' || c == '\n' || c == ']' {
                ' '
            } else {
                c
            }
        })
        .collect()
}

fn sidecar_contents(title: &str, artist: &str, synced: &str) -> String {
    format!(
        "[ti:{}]\n[ar:{}]\n[re:{}]\n{}",
        lrc_tag_value(title),
        lrc_tag_value(artist),
        LRC_EDITOR,
        synced
    )
}

/// Writes the sidecar when it is missing/empty, when a refresh forces a
/// replacement, or when it is a Ciacco sidecar for a different track.
fn write_lrc_sidecar(path: &Path, contents: &str, force: bool, title: &str, artist: &str) -> bool {
    let existing = read_lrc_file(path);
    let can_replace = match existing.as_deref() {
        Some(existing) => {
            existing.trim().is_empty() || force || !sidecar_matches_track(existing, title, artist)
        }
        None => !path.exists(),
    };
    can_replace
        && path.parent().map(|parent| parent.is_dir()).unwrap_or(false)
        && write_lrc_atomic(path, contents)
}

fn is_ciacco_sidecar(content: &str) -> bool {
    lrc_metadata_value(content, "re").is_some_and(|value| value.eq_ignore_ascii_case(LRC_EDITOR))
}

/// A word-timed sidecar with several words stacked on one instant cannot be
/// rendered: the line flashes once and later lines never become active. Treat
/// the app's own degenerate output as plain text so it can be re-aligned.
fn sidecar_timing_collapsed(lines: &[LyricsLine]) -> bool {
    const STACK_TOLERANCE_MS: u64 = 20;
    lines.iter().any(|line| {
        // Synthetic timings are spread by the parser and cannot collapse; only
        // real A2 word tags carry a model's broken output.
        let mut starts: Vec<u64> = line
            .words
            .iter()
            .filter(|word| !word.synthetic)
            .map(|word| word.time_ms)
            .collect();
        if starts.len() < 3 {
            return false;
        }
        starts.sort_unstable();
        starts
            .windows(3)
            .any(|run| run[2] - run[0] <= STACK_TOLERANCE_MS)
    })
}

/// App-private lyrics store, keyed by audio hash: survives a folder rename and
/// works on Android, where `/Music` is not writable.
fn read_app_lyrics(db: Option<&Database>, track: &Track) -> Option<LyricsResult> {
    let db = db?;
    let hash = db.get_audio_hash(track.id).ok().flatten()?;
    let stored = db.get_app_lyrics(&hash).ok().flatten()?;
    let source = if stored.source == "lrclib" {
        LyricsSource::Lrclib
    } else {
        LyricsSource::Lrc
    };
    let lines = parse_lrc(&stored.lrc);
    if lines.is_empty() {
        let text = stored.lrc.trim();
        if text.is_empty() {
            return None;
        }
        return Some(LyricsResult {
            source,
            text: text.to_string(),
            is_synced: false,
            lines: Vec::new(),
            saved_lrc_path: None,
            has_word_timing: false,
            alignment_quality: None,
            created_lyrics: false,
            used_plan: None,
        });
    }
    let text = lines
        .iter()
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    Some(LyricsResult {
        source,
        text,
        is_synced: true,
        lines,
        saved_lrc_path: None,
        has_word_timing: lrc_has_word_timings(&stored.lrc),
        alignment_quality: None,
        created_lyrics: false,
        used_plan: None,
    })
}

/// Stores lyrics in the app-private DB and marks the track as having lyrics.
fn store_app_lyrics(db: Option<&Database>, track: &Track, lrc: &str, source: &str) -> bool {
    let Some(db) = db else {
        return false;
    };
    let Some(hash) = db.get_audio_hash(track.id).ok().flatten() else {
        return false;
    };
    if db.save_app_lyrics(&hash, &track.path, lrc, source).is_err() {
        return false;
    }
    let _ = db.set_has_lyrics(track.id, true);
    true
}

/// A sidecar may be replaced only when it is missing, empty or Ciacco-authored.
fn sidecar_replaceable(path: &Path) -> bool {
    match read_lrc_file(path) {
        Some(existing) => existing.trim().is_empty() || is_ciacco_sidecar(&existing),
        None => !path.exists(),
    }
}

/// True when a hand-edited sidecar would make an alignment result be discarded.
pub(crate) fn sidecar_blocks_generated_lrc(track: &Track) -> bool {
    lrc_path_for_track(&track.path)
        .filter(|path| path.parent().map(|parent| parent.is_dir()).unwrap_or(false))
        .is_some_and(|path| !sidecar_replaceable(&path))
}

/// Persist locally generated word-synced lyrics beside the track. Only a missing,
/// empty or Ciacco-authored sidecar may be replaced: hand-edited lyrics survive.
/// When the sidecar is not writable (Android), the app-private store takes over.
pub(crate) fn save_generated_lrc(
    track: &Track,
    lrc: &str,
    save: bool,
    db: Option<&Database>,
) -> Option<String> {
    if !save {
        return None;
    }
    let title = track.title.trim();
    let artist = track
        .artists
        .first()
        .or_else(|| track.album_artists.first())
        .map(|value| value.trim())
        .unwrap_or("");
    if let Some(path) = lrc_path_for_track(&track.path) {
        if path.parent().map(|parent| parent.is_dir()).unwrap_or(false) {
            let replace = sidecar_replaceable(&path);
            if !replace {
                // A hand-authored sidecar wins; never shadow it from the DB.
                return None;
            }
            let contents = sidecar_contents(title, artist, lrc);
            if write_lrc_atomic(&path, &contents) {
                return Some(path.to_string_lossy().into_owned());
            }
        }
    }
    store_app_lyrics(db, track, lrc, "ciacco");
    None
}

/// Writes agent-supplied LRC after validating its timestamps. Replacing an
/// existing sidecar requires `overwrite` and always leaves a `.bak` copy; when
/// the sidecar is not writable the app-private store takes over.
pub(crate) fn write_agent_lrc(
    track: &Track,
    lrc: &str,
    overwrite: bool,
    db: Option<&Database>,
) -> Result<String, String> {
    if parse_lrc(lrc).is_empty() {
        return Err("invalid_lrc".to_string());
    }
    if let Some(path) = lrc_path_for_track(&track.path) {
        if path.parent().map(|parent| parent.is_dir()).unwrap_or(false) {
            if path.exists() {
                if !overwrite {
                    return Err("sidecar_exists".to_string());
                }
                let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
                    return Err("sidecar_exists".to_string());
                };
                let direct = path.with_file_name(format!("{file_name}.bak"));
                let backup = if direct.exists() {
                    path.with_file_name(format!("{file_name}.{}.bak", unix_millis()))
                } else {
                    direct
                };
                if std::fs::copy(&path, &backup).is_err() {
                    return Err("backup_failed".to_string());
                }
            }
            if write_lrc_atomic(&path, lrc) {
                if let Some(db) = db {
                    let _ = db.set_has_lyrics(track.id, true);
                }
                return Ok("sidecar".to_string());
            }
        }
    }
    if store_app_lyrics(db, track, lrc, "agent") {
        Ok("app-private".to_string())
    } else {
        Err("no_writable_store".to_string())
    }
}

fn unix_millis() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis())
        .unwrap_or(0)
}

/// Write via a sibling temp file + rename so a failed or interrupted write never
/// truncates an existing (possibly hand-edited) sidecar.
fn write_lrc_atomic(path: &Path, contents: &str) -> bool {
    static LRC_TMP_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let seq = LRC_TMP_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = path.with_file_name(format!(".{file_name}.{seq}.tmp"));
    if std::fs::write(&tmp, contents).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return false;
    }
    if std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return false;
    }
    true
}

/// Moves a forced-out Ciacco sidecar aside so it stops winning on the next play.
/// A hand-authored `.lrc` is left untouched: only the app's own files retire.
fn retire_local_sidecar(track_path: &str) -> bool {
    let Some(path) = lrc_path_for_track(track_path) else {
        return false;
    };
    if !path.is_file() {
        return false;
    }
    if !read_lrc_file(&path).is_some_and(|content| is_ciacco_sidecar(&content)) {
        return false;
    }
    let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    for attempt in 0..100 {
        let backup = if attempt == 0 {
            path.with_file_name(format!("{file_name}.bak"))
        } else {
            path.with_file_name(format!("{file_name}.{attempt}.bak"))
        };
        if !backup.exists() {
            return std::fs::rename(&path, backup).is_ok();
        }
    }
    false
}

async fn retire_sidecar(track_path: &str) {
    let track_path = track_path.to_string();
    let _ = tokio::task::spawn_blocking(move || retire_local_sidecar(&track_path)).await;
}

fn read_sidecar(path: &Path, title: &str, artist: &str) -> Option<LyricsResult> {
    if !path.is_file() {
        return None;
    }
    let content = read_lrc_file(path)?;
    if !sidecar_matches_track(&content, title, artist) {
        return None;
    }

    let lines = parse_lrc(&content);
    if !lines.is_empty() {
        let text = lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        // Broken timings from the app's own engine are worse than no timing:
        // return the text plain so the library analysis aligns it again.
        if is_ciacco_sidecar(&content) && sidecar_timing_collapsed(&lines) {
            return Some(LyricsResult {
                source: LyricsSource::Lrc,
                text,
                is_synced: false,
                lines: Vec::new(),
                saved_lrc_path: Some(path.to_string_lossy().into_owned()),
                has_word_timing: false,
                alignment_quality: None,
                created_lyrics: false,
                used_plan: None,
            });
        }
        return Some(LyricsResult {
            source: LyricsSource::Lrc,
            text,
            is_synced: true,
            lines,
            saved_lrc_path: Some(path.to_string_lossy().into_owned()),
            has_word_timing: lrc_has_word_timings(&content),
            alignment_quality: None,
            created_lyrics: false,
            used_plan: None,
        });
    }

    let trimmed = content.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(LyricsResult {
        source: LyricsSource::Lrc,
        text: trimmed.to_string(),
        is_synced: false,
        lines: Vec::new(),
        saved_lrc_path: Some(path.to_string_lossy().into_owned()),
        has_word_timing: false,
        alignment_quality: None,
        created_lyrics: false,
        used_plan: None,
    })
}

fn read_local_lyrics(track_path: &str, title: &str, artist: &str) -> Option<LyricsResult> {
    // 1. Local .lrc sidecar lookup
    if let Some(path) = lrc_path_for_track(track_path) {
        if let Some(local) = read_sidecar(&path, title, artist) {
            return Some(local);
        }
    }

    // 2. Lyrics embedded in the file's tags (no .lrc sidecar required).
    if let Some(embedded) = read_embedded_lyrics(track_path) {
        let lines = parse_lrc(&embedded);
        if !lines.is_empty() {
            let text = lines
                .iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            return Some(LyricsResult {
                source: LyricsSource::Embedded,
                text,
                is_synced: true,
                lines,
                saved_lrc_path: None,
                has_word_timing: lrc_has_word_timings(&embedded),
                alignment_quality: None,
                created_lyrics: false,
                used_plan: None,
            });
        }
        return Some(LyricsResult {
            source: LyricsSource::Embedded,
            text: embedded,
            is_synced: false,
            lines: Vec::new(),
            saved_lrc_path: None,
            has_word_timing: false,
            alignment_quality: None,
            created_lyrics: false,
            used_plan: None,
        });
    }

    None
}

/// Retrieve lyrics for a track:
/// 1. Check the app-private store, local `<track_without_ext>.lrc` and embedded
///    tags (unless `force` skips them).
/// 2. If not found and `allow_online` is true, query LRCLIB (`/api/get`, fallback `/api/search`).
/// 3. Auto-save synced lyrics, tagging the file with the track they belong to.
/// 4. With `force`, replace the local sidecar or move it aside when nothing is found online.
pub async fn get_lyrics(
    http: &reqwest::Client,
    track: &Track,
    db: Option<&Database>,
    allow_online: bool,
    save_lrc: bool,
    force: bool,
) -> IntegrationsResult<LyricsResult> {
    let title = track.title.trim().to_string();
    let artist = track
        .artists
        .first()
        .or_else(|| track.album_artists.first())
        .map(|s| s.trim().to_string())
        .unwrap_or_default();

    if !force {
        if let Some(stored) = read_app_lyrics(db, track) {
            return Ok(stored);
        }
        let track_path = track.path.clone();
        let title_for_local = title.clone();
        let artist_for_local = artist.clone();
        if let Ok(Some(local)) = tokio::task::spawn_blocking(move || {
            read_local_lyrics(&track_path, &title_for_local, &artist_for_local)
        })
        .await
        {
            return Ok(local);
        }
    }
    // A forced refresh may replace the sidecar with a synced LRCLIB hit, but a
    // synced local sidecar (the engine's aligned lyrics) must survive a plain
    // online result: those words were aligned to this exact recording.
    let local_synced = if force {
        let stored =
            read_app_lyrics(db, track).filter(|local| local.is_synced && !local.lines.is_empty());
        if stored.is_some() {
            stored
        } else {
            let track_path = track.path.clone();
            let title_for_local = title.clone();
            let artist_for_local = artist.clone();
            tokio::task::spawn_blocking(move || {
                read_local_lyrics(&track_path, &title_for_local, &artist_for_local)
            })
            .await
            .ok()
            .flatten()
            .filter(|local| local.is_synced && !local.lines.is_empty())
        }
    } else {
        None
    };
    let lrc_path = lrc_path_for_track(&track.path);

    if !allow_online {
        return Ok(local_synced.unwrap_or_default());
    }

    if title.is_empty() && artist.is_empty() {
        return Ok(LyricsResult::default());
    }

    // 3. Query LRCLIB (/api/get then /api/search fallback)
    let lrclib_hit = match fetch_lrclib_get(
        http,
        &title,
        &artist,
        &track.album_title,
        track.duration_ms,
    )
    .await
    {
        Some(hit) => Some(hit),
        None => fetch_lrclib_search(http, &title, &artist, track.duration_ms).await,
    };

    let Some(hit) = lrclib_hit else {
        if force && local_synced.is_none() {
            retire_sidecar(&track.path).await;
        }
        return Ok(local_synced.unwrap_or_default());
    };

    // 4. Prefer synced lyrics; auto-save .lrc unless the user disabled saving.
    if let Some(synced) = hit
        .synced_lyrics
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let lines = parse_lrc(synced);
        if !lines.is_empty() {
            let mut saved_path: Option<String> = None;
            if save_lrc || force {
                let mut kept_existing_sidecar = false;
                if let Some(path) = lrc_path {
                    let sidecar_existed = path.exists();
                    // Tag the sidecar with the LRCLIB hit that produced it, not the local
                    // track, so a wrong hit is rejected the next time it is read.
                    let source_title = hit
                        .track_name
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or(&title);
                    let source_artist = hit
                        .artist_name
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or(&artist);
                    let contents = sidecar_contents(source_title, source_artist, synced);
                    let title_for_save = title.clone();
                    let artist_for_save = artist.clone();
                    saved_path = tokio::task::spawn_blocking(move || {
                        write_lrc_sidecar(
                            &path,
                            &contents,
                            force,
                            &title_for_save,
                            &artist_for_save,
                        )
                        .then(|| path.to_string_lossy().into_owned())
                    })
                    .await
                    .unwrap_or(None);
                    kept_existing_sidecar = saved_path.is_none() && sidecar_existed;
                }
                // Only fall back to the app-private store when no sidecar could be
                // written; one that was kept on purpose (hand-edited) must not be
                // shadowed by the DB, which is read first.
                if saved_path.is_none() && !kept_existing_sidecar {
                    store_app_lyrics(db, track, synced, "lrclib");
                }
            }

            let text = lines
                .iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");

            return Ok(LyricsResult {
                source: LyricsSource::Lrclib,
                text,
                is_synced: true,
                lines,
                saved_lrc_path: saved_path,
                has_word_timing: lrc_has_word_timings(synced),
                alignment_quality: None,
                created_lyrics: false,
                used_plan: None,
            });
        }
    }

    // 4. Plain lyrics fallback (not saved as a sidecar).
    if let Some(plain) = hit
        .plain_lyrics
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if force && local_synced.is_none() {
            retire_sidecar(&track.path).await;
        }
        // A forced search may return plain online lyrics for a track whose
        // local sidecar was written by the engine and may have misheard the
        // vocals. Keep a hand-authored sidecar; let plain text replace the
        // app's own so the caller can align the real lyrics.
        let local_is_app_authored = local_synced.as_ref().is_some_and(|local| {
            local.saved_lrc_path.as_deref().is_some_and(|path| {
                read_lrc_file(Path::new(path)).is_some_and(|content| is_ciacco_sidecar(&content))
            })
        });
        if let Some(local) = local_synced {
            if !local_is_app_authored {
                return Ok(local);
            }
        }
        return Ok(LyricsResult {
            source: LyricsSource::Lrclib,
            text: plain.to_string(),
            is_synced: false,
            lines: Vec::new(),
            saved_lrc_path: None,
            has_word_timing: false,
            alignment_quality: None,
            created_lyrics: false,
            used_plan: None,
        });
    }

    if force && local_synced.is_none() {
        retire_sidecar(&track.path).await;
    }
    Ok(local_synced.unwrap_or_default())
}

async fn fetch_lrclib_get(
    http: &reqwest::Client,
    title: &str,
    artist: &str,
    album: &str,
    duration_ms: u64,
) -> Option<LrclibResponse> {
    if title.is_empty() || artist.is_empty() {
        return None;
    }

    let url = format!("{}/get", LRCLIB_BASE_URL);
    let mut params: Vec<(&str, String)> = vec![
        ("track_name", title.to_string()),
        ("artist_name", artist.to_string()),
    ];
    let album_trimmed = album.trim();
    if !album_trimmed.is_empty() {
        params.push(("album_name", album_trimmed.to_string()));
    }
    if duration_ms >= 1000 {
        params.push(("duration", (duration_ms / 1000).to_string()));
    }

    let resp = http
        .get(&url)
        .header("Lrclib-Client", LRCLIB_CLIENT_HEADER)
        .header("User-Agent", LRCLIB_CLIENT_HEADER)
        .timeout(LRCLIB_TIMEOUT)
        .query(&params)
        .send()
        .await
        .ok()?;

    if !resp.status().is_success() {
        return None;
    }

    let data: LrclibResponse = json_body(resp).await?;
    let has_synced = data
        .synced_lyrics
        .as_deref()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    let has_plain = data
        .plain_lyrics
        .as_deref()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);

    if has_synced || has_plain {
        Some(data)
    } else {
        None
    }
}

/// Folds common Latin accents so tags and LRCLIB metadata still compare equal.
pub(crate) fn fold_ascii(c: char) -> char {
    match c {
        'á' | 'à' | 'â' | 'ã' | 'ä' | 'å' => 'a',
        'ç' => 'c',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ñ' => 'n',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ý' | 'ÿ' => 'y',
        other => other,
    }
}

/// Loose comparison for LRCLIB hits: ignores case, punctuation and parenthetical
/// qualifiers such as "(Directo en el Cuartito de la Lavadora)".
fn normalize_for_match(value: &str) -> String {
    value
        .split(['(', '['])
        .next()
        .unwrap_or(value)
        .chars()
        .flat_map(char::to_lowercase)
        .map(fold_ascii)
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

fn text_matches(target: &str, candidate: &str) -> bool {
    let target = normalize_for_match(target);
    let candidate = normalize_for_match(candidate);
    if target.is_empty() || candidate.is_empty() {
        return false;
    }
    if target == candidate {
        return true;
    }
    let (shorter, longer) = if target.len() <= candidate.len() {
        (target, candidate)
    } else {
        (candidate, target)
    };
    shorter.len() >= 4 && longer.starts_with(shorter.as_str())
}

async fn fetch_lrclib_search(
    http: &reqwest::Client,
    title: &str,
    artist: &str,
    duration_ms: u64,
) -> Option<LrclibResponse> {
    let url = format!("{}/search", LRCLIB_BASE_URL);
    let mut params: Vec<(&str, String)> = Vec::new();
    if !title.is_empty() && !artist.is_empty() {
        params.push(("track_name", title.to_string()));
        params.push(("artist_name", artist.to_string()));
    } else {
        let q = format!("{} {}", artist, title).trim().to_string();
        if q.is_empty() {
            return None;
        }
        params.push(("q", q));
    }

    let resp = http
        .get(&url)
        .header("Lrclib-Client", LRCLIB_CLIENT_HEADER)
        .header("User-Agent", LRCLIB_CLIENT_HEADER)
        .timeout(LRCLIB_TIMEOUT)
        .query(&params)
        .send()
        .await
        .ok()?;

    if !resp.status().is_success() {
        return None;
    }

    let items: Vec<LrclibResponse> = json_body(resp).await?;
    let target_secs = if duration_ms >= 1000 {
        Some(duration_ms as f64 / 1000.0)
    } else {
        None
    };

    // Prefer entries with synced lyrics and closest duration.
    items
        .into_iter()
        .filter(|item| {
            let has_lyrics = item
                .synced_lyrics
                .as_deref()
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false)
                || item
                    .plain_lyrics
                    .as_deref()
                    .map(|s| !s.trim().is_empty())
                    .unwrap_or(false);
            if !has_lyrics {
                return false;
            }
            let title_ok = item
                .track_name
                .as_deref()
                .map(|candidate| text_matches(title, candidate))
                .unwrap_or(false);
            let artist_ok = artist.is_empty()
                || item
                    .artist_name
                    .as_deref()
                    .map(|candidate| text_matches(artist, candidate))
                    .unwrap_or(false);
            title_ok && artist_ok
        })
        .min_by(|a, b| {
            let a_synced = a
                .synced_lyrics
                .as_deref()
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);
            let b_synced = b
                .synced_lyrics
                .as_deref()
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);

            match (a_synced, b_synced) {
                (true, false) => std::cmp::Ordering::Less,
                (false, true) => std::cmp::Ordering::Greater,
                _ => {
                    if let Some(target) = target_secs {
                        let da = a.duration.map(|d| (d - target).abs()).unwrap_or(f64::MAX);
                        let db = b.duration.map(|d| (d - target).abs()).unwrap_or(f64::MAX);
                        da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                    } else {
                        std::cmp::Ordering::Equal
                    }
                }
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_and_multi_timestamp_lrc() {
        let sample = "\u{feff}[ar:Test Artist]
[ti:Test Song]
[00:12.50]First line
[00:25.125]Second line
[00:05.00][01:02.30]Repeated chorus
[00:18]No fraction line
";
        let lines = parse_lrc(sample);
        assert_eq!(lines.len(), 5);
        assert_eq!(lines[0].time_ms, 5_000);
        assert_eq!(lines[0].text, "Repeated chorus");
        assert_eq!(lines[1].time_ms, 12_500);
        assert_eq!(lines[1].text, "First line");
        assert_eq!(lines[2].time_ms, 18_000);
        assert_eq!(lines[2].text, "No fraction line");
        assert_eq!(lines[3].time_ms, 25_125);
        assert_eq!(lines[3].text, "Second line");
        assert_eq!(lines[4].time_ms, 62_300);
        assert_eq!(lines[4].text, "Repeated chorus");
    }

    #[test]
    fn parses_lrc_with_offset() {
        let sample = "[offset:500]\n[00:01.00]Hello\n[00:00.20]Clamped";
        let lines = parse_lrc(sample);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].time_ms, 0);
        assert_eq!(lines[0].text, "Clamped");
        assert_eq!(lines[1].time_ms, 500);
        assert_eq!(lines[1].text, "Hello");
    }

    #[test]
    fn parses_enhanced_lrc_word_timings() {
        let sample = "[00:10.00]<00:10.00>Hola <00:10.50>mundo <00:11.20>cruel";
        let lines = parse_lrc(sample);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].text, "Hola mundo cruel");
        let times: Vec<u64> = lines[0].words.iter().map(|w| w.time_ms).collect();
        assert_eq!(times, vec![10_000, 10_500, 11_200]);
        assert_eq!(lines[0].words[2].text, "cruel");
    }

    #[test]
    fn detects_real_word_timing_tags_only() {
        assert!(lrc_has_word_timings(
            "[00:10.00]<00:10.00>Hola <00:10.50>mundo"
        ));
        assert!(!lrc_has_word_timings("[00:10.00]Hola mundo"));
        assert!(!lrc_has_word_timings("[ti:Song]\n[00:10.00]I <3 you"));
    }

    #[test]
    fn parses_word_end_tags_for_sustained_vowels() {
        let lines = parse_lrc("[00:10.00]<00:10.00>Hola<00:13.50> <00:13.50>mundo<00:14.00>");
        assert_eq!(lines[0].words[0].end_ms, Some(13_500));
        assert_eq!(lines[0].words[1].end_ms, Some(14_000));
        assert!(lines[0].words.iter().all(|word| !word.synthetic));
    }

    #[test]
    fn infers_missing_word_ends_from_the_next_word() {
        let lines = parse_lrc("[00:10.00]<00:10.00>Hola <00:12.00>mundo");
        assert_eq!(lines[0].words[0].end_ms, Some(12_000));
        assert_eq!(lines[0].words[1].end_ms, None);
    }

    #[test]
    fn plain_lrc_synthesizes_word_timings() {
        let lines = parse_lrc("[00:01.00]Plain line");
        assert_eq!(lines[0].text, "Plain line");
        assert_eq!(lines[0].words.len(), 2);
        assert_eq!(lines[0].words[0].time_ms, 1_000);
        assert!(lines[0].words[1].time_ms > lines[0].words[0].time_ms);
        assert!(lines[0].words.iter().all(|word| word.synthetic));
    }

    #[test]
    fn synthesized_words_span_until_the_next_line() {
        let lines = parse_lrc("[00:10.00]one two three\n[00:15.00]next");
        let words = &lines[0].words;
        assert_eq!(words.len(), 3);
        assert_eq!(words[0].time_ms, 10_000);
        assert!(words.iter().all(|w| w.time_ms < 15_000));
        assert!(words
            .windows(2)
            .all(|pair| pair[0].time_ms <= pair[1].time_ms));
        let joined = words
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        assert_eq!(joined, "one two three");
    }

    #[test]
    fn synthesized_words_cap_long_instrumental_gaps() {
        let lines = parse_lrc("[00:00.00]one two\n[01:00.00]next");
        assert!(lines[0].words.iter().all(|w| w.time_ms < 10_000));
    }

    #[test]
    fn last_line_uses_a_four_second_span() {
        let lines = parse_lrc("[00:10.00]one two three four");
        assert_eq!(lines[0].words.len(), 4);
        assert!(lines[0].words.iter().all(|w| w.time_ms < 14_000));
    }

    #[test]
    fn instrumental_lines_are_skipped() {
        let lines = parse_lrc("[00:01.00]♪\n[00:02.00]sing me");
        assert!(lines[0].words.is_empty());
        assert_eq!(lines[1].words.len(), 2);
    }

    #[test]
    fn cjk_lines_split_per_character() {
        let lines = parse_lrc("[00:01.00]こんにちは");
        let words = &lines[0].words;
        assert_eq!(words.len(), 5);
        assert_eq!(
            words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>(),
            vec!["こ", "ん", "に", "ち", "は"]
        );
    }

    #[test]
    fn rtl_words_keep_logical_order() {
        let lines = parse_lrc("[00:01.00]שלום עולם");
        assert_eq!(lines[0].words[0].text, "שלום");
        assert_eq!(lines[0].words[1].text, "עולם");
    }

    #[test]
    fn synthesized_words_respect_offset() {
        let lines = parse_lrc("[offset:500]\n[00:01.00]one two");
        assert_eq!(lines[0].time_ms, 500);
        assert_eq!(lines[0].words[0].time_ms, 500);
    }

    #[test]
    fn enhanced_lrc_applies_offset_to_words() {
        let lines = parse_lrc("[offset:250]\n[00:02.00]<00:02.00>Hi <00:02.40>there");
        assert_eq!(lines[0].time_ms, 1_750);
        assert_eq!(lines[0].words[0].time_ms, 1_750);
        assert_eq!(lines[0].words[1].time_ms, 2_150);
    }

    #[test]
    fn multi_timestamp_a2_words_are_reanchored() {
        let lines = parse_lrc("[00:05.00][00:20.00]<00:05.00>Hola <00:05.50>mundo");
        assert_eq!(lines[0].time_ms, 5_000);
        assert_eq!(lines[0].words[0].time_ms, 5_000);
        assert_eq!(lines[0].words[1].time_ms, 5_500);
        assert_eq!(lines[1].time_ms, 20_000);
        assert_eq!(lines[1].words[0].time_ms, 20_000);
        assert_eq!(lines[1].words[1].time_ms, 20_500);
    }

    #[test]
    fn non_timestamp_angle_brackets_stay_literal() {
        let lines = parse_lrc("[00:01.00]I <3 you");
        assert_eq!(lines[0].text, "I <3 you");
        assert_eq!(lines[0].words.len(), 3);
        assert_eq!(lines[0].words[0].time_ms, 1_000);
    }

    #[tokio::test]
    async fn loads_local_lrc_sidecar_offline() {
        let dir = std::env::temp_dir().join(format!("dafhi_lrc_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let audio_path = dir.join("song.flac");
        let lrc_path = dir.join("song.lrc");
        std::fs::write(&lrc_path, "[00:01.50]Line one\n[00:04.00]Line two\n")
            .expect("failed to write test lrc");

        let track = Track {
            path: audio_path.to_string_lossy().into_owned(),
            title: "Song".to_string(),
            artists: vec!["Artist".to_string()],
            ..Track::default()
        };

        let client = reqwest::Client::new();
        let res = get_lyrics(&client, &track, None, false, false, false)
            .await
            .unwrap();

        let _ = std::fs::remove_file(&lrc_path);
        let _ = std::fs::remove_dir(&dir);

        assert_eq!(res.source, LyricsSource::Lrc);
        assert!(res.is_synced);
        assert_eq!(res.lines.len(), 2);
        assert_eq!(res.lines[0].time_ms, 1500);
        assert_eq!(res.lines[1].text, "Line two");
    }

    #[tokio::test]
    async fn serves_app_private_lyrics_and_stores_generated_ones_when_the_sidecar_is_unwritable() {
        let dir = std::env::temp_dir().join(format!("ciacco_app_lyrics_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create test dir");
        let audio_path = dir.join("song.flac");
        std::fs::write(&audio_path, b"not really audio").expect("write fake audio");
        let hash =
            crate::sync::manifest::compute_partial_sha256(&audio_path).expect("compute hash");

        let db_dir = dir.join("data");
        std::fs::create_dir_all(&db_dir).expect("create db dir");
        {
            let conn = rusqlite::Connection::open(db_dir.join("Ciacco.db")).expect("open raw db");
            crate::db::schema::initialize_database(&conn).expect("init schema");
            conn.execute(
                "INSERT INTO Track
                    (TrackID, Path, SafePath, FileName, TrackTitle, AudioHash, IndexingSuccess)
                 VALUES (1, ?1, ?2, 'song.flac', 'Song', ?3, 1)",
                rusqlite::params![
                    audio_path.to_string_lossy(),
                    crate::db::schema::safe_path(&audio_path.to_string_lossy()),
                    hash
                ],
            )
            .expect("insert track");
        }
        let db = Database::open_at(db_dir).expect("open db");
        db.save_app_lyrics(
            &hash,
            &audio_path.to_string_lossy(),
            "[00:01.50]Hola\n[00:04.00]Mundo\n",
            "lrclib",
        )
        .expect("save app lyrics");
        let track = db.get_track_by_id(1).expect("track").expect("row");

        let client = reqwest::Client::new();
        let res = get_lyrics(&client, &track, Some(&db), false, false, false)
            .await
            .unwrap();
        assert_eq!(res.source, LyricsSource::Lrclib);
        assert!(res.is_synced);
        assert_eq!(res.lines.len(), 2);
        assert_eq!(res.lines[0].time_ms, 1_500);

        // A track whose sidecar cannot be written (Android /Music) stores the
        // generated lyrics app-private instead of losing them.
        let mut unwritable = track.clone();
        unwritable.path = dir
            .join("missing")
            .join("song.flac")
            .to_string_lossy()
            .into_owned();
        let generated = "[00:10.00]<00:10.00>Hola";
        assert!(save_generated_lrc(&unwritable, generated, true, Some(&db)).is_none());
        assert_eq!(
            db.get_app_lyrics(&hash).expect("lyrics").unwrap().lrc,
            generated
        );
        assert!(db.get_track_by_id(1).unwrap().unwrap().has_lyrics);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn forced_refresh_keeps_synced_local_lyrics_without_online() {
        let dir = std::env::temp_dir().join(format!("dafhi_lrc_force_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let audio_path = dir.join("song.flac");
        let lrc_path = dir.join("song.lrc");
        std::fs::write(
            &lrc_path,
            "[ti:Song]\n[ar:Artist]\n[re:Ciacco]\n[00:01.00]<00:01.00>Hola <00:01.40>mundo\n",
        )
        .expect("failed to write test lrc");

        let track = Track {
            path: audio_path.to_string_lossy().into_owned(),
            title: "Song".to_string(),
            artists: vec!["Artist".to_string()],
            ..Track::default()
        };

        let client = reqwest::Client::new();
        let res = get_lyrics(&client, &track, None, false, false, true)
            .await
            .unwrap();

        let kept = lrc_path.exists();
        let _ = std::fs::remove_file(&lrc_path);
        let _ = std::fs::remove_dir(&dir);

        assert_eq!(res.source, LyricsSource::Lrc);
        assert!(res.is_synced);
        assert_eq!(res.lines.len(), 1);
        assert!(kept, "a forced refresh must not retire a synced sidecar");
    }

    #[tokio::test]
    async fn ignores_ciacco_sidecar_for_a_different_track_offline() {
        let dir = std::env::temp_dir().join(format!("dafhi_lrc_wrong_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let audio_path = dir.join("song.flac");
        let lrc_path = dir.join("song.lrc");
        std::fs::write(
            &lrc_path,
            "[ti:Otra Canción]\n[ar:Artist]\n[re:Ciacco]\n[00:01.50]Wrong lyrics\n",
        )
        .expect("failed to write test lrc");

        let track = Track {
            path: audio_path.to_string_lossy().into_owned(),
            title: "Song".to_string(),
            artists: vec!["Artist".to_string()],
            ..Track::default()
        };

        let client = reqwest::Client::new();
        let res = get_lyrics(&client, &track, None, false, false, false)
            .await
            .unwrap();

        let _ = std::fs::remove_file(&lrc_path);
        let _ = std::fs::remove_dir(&dir);

        assert_eq!(res.source, LyricsSource::None);
        assert!(res.lines.is_empty());
    }

    #[test]
    fn replaces_ciacco_sidecars_for_other_tracks_or_when_forced() {
        let dir = std::env::temp_dir().join(format!("dafhi_lrc_replace_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("song.lrc");
        let correct = sidecar_contents("Song", "Artist", "[00:01.00]Correct\n");
        assert_eq!(parse_lrc(&correct).len(), 1);
        std::fs::write(
            &path,
            "[ti:Other]\n[ar:Artist]\n[re:Ciacco]\n[00:01.00]Wrong\n",
        )
        .expect("failed to write test lrc");

        assert!(write_lrc_sidecar(&path, &correct, false, "Song", "Artist"));
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.contains("[ti:Song]"));
        assert!(saved.contains("Correct"));

        std::fs::write(&path, "user lyrics\n").expect("failed to write user lrc");
        assert!(!write_lrc_sidecar(&path, &correct, false, "Song", "Artist"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "user lyrics\n");
        assert!(write_lrc_sidecar(&path, &correct, true, "Song", "Artist"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn generated_lyrics_replace_ciacco_sidecars_but_not_user_files() {
        let dir = std::env::temp_dir().join(format!("dafhi_lrc_generated_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let audio_path = dir.join("song.flac");
        let track = Track {
            path: audio_path.to_string_lossy().into_owned(),
            title: "Song".to_string(),
            artists: vec!["Artist".to_string()],
            ..Track::default()
        };
        let lrc = "[00:01.00]<00:01.00>Hola<00:01.40> <00:02.00>mundo";

        assert!(save_generated_lrc(&track, lrc, true, None).is_some());
        let saved = std::fs::read_to_string(dir.join("song.lrc")).unwrap();
        assert!(saved.contains(&format!("[re:{LRC_EDITOR}]")));
        assert!(saved.contains("<00:01.00>Hola"));

        std::fs::write(dir.join("song.lrc"), "user lyrics\n").unwrap();
        assert!(save_generated_lrc(&track, lrc, true, None).is_none());
        assert_eq!(
            std::fs::read_to_string(dir.join("song.lrc")).unwrap(),
            "user lyrics\n"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn agent_lrc_is_validated_and_backs_up_user_sidecars() {
        let dir = std::env::temp_dir().join(format!("dafhi_lrc_agent_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        let track = Track {
            path: dir.join("song.flac").to_string_lossy().into_owned(),
            title: "Song".to_string(),
            artists: vec!["Artist".to_string()],
            ..Track::default()
        };

        assert_eq!(
            write_agent_lrc(&track, "sin timestamps", false, None).unwrap_err(),
            "invalid_lrc"
        );

        std::fs::write(dir.join("song.lrc"), "user lyrics\n").unwrap();
        assert!(sidecar_blocks_generated_lrc(&track));
        assert_eq!(
            write_agent_lrc(&track, "[00:01.00]Hola", false, None).unwrap_err(),
            "sidecar_exists"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("song.lrc")).unwrap(),
            "user lyrics\n"
        );

        assert_eq!(
            write_agent_lrc(&track, "[00:01.00]Hola", true, None).unwrap(),
            "sidecar"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("song.lrc")).unwrap(),
            "[00:01.00]Hola"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("song.lrc.bak")).unwrap(),
            "user lyrics\n"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn collapsed_word_times_in_ciacco_sidecar_fall_back_to_plain_text() {
        let dir = std::env::temp_dir().join(format!("dafhi_lrc_collapsed_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("song.lrc");
        std::fs::write(
            &path,
            "[ti:Song]\n[ar:Artist]\n[re:Ciacco]\n\
             [00:10.00]<00:10.00>Hola <00:10.00>mundo <00:10.00>cruel\n\
             [00:20.00]<00:20.00>Otra <00:20.00>linea\n",
        )
        .expect("failed to write collapsed lrc");

        let collapsed = read_sidecar(&path, "Song", "Artist").expect("sidecar");
        assert!(!collapsed.is_synced);
        assert!(!collapsed.has_word_timing);
        assert!(collapsed.lines.is_empty());
        assert_eq!(collapsed.text, "Hola mundo cruel\nOtra linea");

        std::fs::write(
            &path,
            "[ti:Song]\n[ar:Artist]\n[re:Ciacco]\n\
             [00:10.00]<00:10.00>Hola <00:10.50>mundo <00:11.00>cruel\n",
        )
        .expect("failed to write healthy lrc");
        let healthy = read_sidecar(&path, "Song", "Artist").expect("sidecar");
        assert!(healthy.is_synced);
        assert!(healthy.has_word_timing);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn retires_ciacco_sidecars_but_keeps_user_files() {
        let dir = std::env::temp_dir().join(format!("dafhi_lrc_retire_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let audio_path = dir.join("song.flac");
        let lrc_path = dir.join("song.lrc");
        std::fs::write(
            &lrc_path,
            "[ti:Song]\n[ar:Artist]\n[re:Ciacco]\n[00:01.00]Wrong\n",
        )
        .expect("failed to write test lrc");

        assert!(retire_local_sidecar(&audio_path.to_string_lossy()));
        assert!(!lrc_path.exists());
        assert!(dir.join("song.lrc.bak").exists());

        std::fs::write(&lrc_path, "user lyrics\n").expect("failed to write user lrc");
        assert!(!retire_local_sidecar(&audio_path.to_string_lossy()));
        assert_eq!(std::fs::read_to_string(&lrc_path).unwrap(), "user lyrics\n");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ignores_overflowing_and_out_of_range_lrc_timestamps() {
        let sample = "[999999999999999:00]Huge\n[00:01.00]Fine";
        let lines = parse_lrc(sample);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].text, "Fine");
    }

    #[test]
    fn reads_utf16_le_lrc_sidecar() {
        let path = std::env::temp_dir().join(format!("dafhi_lrc_utf16_{}.lrc", std::process::id()));
        let mut bytes = vec![0xFF, 0xFE];
        for unit in "[00:01.00]Hola\n".encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        std::fs::write(&path, bytes).expect("failed to write utf16 lrc");

        let content = read_lrc_file(&path).expect("expected utf16 lrc to be read");
        let _ = std::fs::remove_file(&path);

        let lines = parse_lrc(&content);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].text, "Hola");
    }

    #[test]
    fn validates_lrclib_search_hits_by_title_and_artist() {
        assert!(text_matches(
            "Natural",
            "Natural (Directo en el Cuartito de la Lavadora)"
        ));
        assert!(text_matches(
            "Árboles en el Tejado",
            "Arboles en el Tejado - Directo en el Cuartito de la Lavadora"
        ));
        assert!(!text_matches(
            "El Cuartito de la Lavadora",
            "Mi Refugio Chiquitito (Directo en el Cuartito de la Lavadora)"
        ));
        assert!(text_matches("Rupatrupa", "Rupatrupa"));
        assert!(!text_matches("Rupatrupa", "Otra Banda"));
    }
}

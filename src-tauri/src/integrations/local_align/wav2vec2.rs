//! wav2vec2 CTC forced alignment through ONNX Runtime (the Lite engine).
//!
//! The lyric is known, so instead of recognizing audio and matching words
//! afterwards, the model scores every character and a Viterbi pass over the CTC
//! state graph assigns each reference word its exact frames. Line-synced
//! references are aligned in ~30 s windows around their own line times; plain
//! references fall back to fixed overlapping windows stitched into one pass.

use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;

use ort::environment::Environment;
use ort::session::Session;
use ort::value::TensorRef;

use super::{Anchor, RefLine};

const SAMPLE_RATE: f32 = 16_000.0;
const FRAME_SECONDS: f32 = 0.02;
const BLANK: i64 = 0;
/// Lines whose starts fall inside this span share one audio window.
const LINE_WINDOW_SECONDS: f32 = 30.0;
/// A window may not extend this far even if the next line is late.
const MAX_LINE_WINDOW_SECONDS: f32 = 35.0;
const WINDOW_MARGIN_SECONDS: f32 = 0.3;
/// Plain references have no line times: fixed windows with discarded overlap.
const FIXED_WINDOW_SECONDS: f32 = 30.0;
const FIXED_OVERLAP_SECONDS: f32 = 2.0;
/// Upper bound for the Viterbi backpointer matrix (bytes); longer untimed
/// lyrics should use a line-synced LRC or a Whisper level.
const MAX_DP_CELLS: usize = 120_000_000;

struct TargetWord {
    token_index: usize,
    token_start: usize,
    token_end: usize,
}

/// Align every reference token against the audio; returns one entry per token
/// in reading order. Tokens with no usable characters stay `None`.
pub(super) fn align(
    root: &Path,
    samples: &[f32],
    lines: &[RefLine],
) -> Result<Vec<Option<Anchor>>, String> {
    if samples.is_empty() {
        return Err("El audio de la canción está vacío.".to_string());
    }
    let vocab = load_vocab(root)?;
    let delimiter = vocab.get(&'|').copied().unwrap_or(4);
    let token_ids: Vec<Vec<i64>> = lines
        .iter()
        .flat_map(|line| line.tokens.iter())
        .map(|token| {
            token
                .to_lowercase()
                .chars()
                .filter_map(|character| vocab.get(&character).copied())
                .collect()
        })
        .collect();
    if token_ids.iter().all(Vec::is_empty) {
        return Err("La letra de referencia no tiene palabras utilizables.".to_string());
    }

    let dll = root.join("onnxruntime.dll");
    let model = root.join("model_int8.onnx");
    let env = environment(&dll)?;
    let mut session = session(env, &model, "el modelo de alineación")?;

    let mut anchors = vec![None; token_ids.len()];
    let duration_s = samples.len() as f32 / SAMPLE_RATE;
    match line_groups(lines) {
        Some(groups) => {
            let mut line_starts = Vec::with_capacity(lines.len() + 1);
            let mut total = 0usize;
            line_starts.push(0);
            for line in lines {
                total += line.tokens.len();
                line_starts.push(total);
            }
            for (first_line, next_line) in groups {
                if super::is_cancelled() {
                    return Err("Sincronización cancelada.".to_string());
                }
                let token_range = line_starts[first_line]..line_starts[next_line];
                if let Some((start_s, end_s)) =
                    line_window(lines, first_line, next_line, duration_s)
                {
                    align_window(
                        &mut session,
                        samples,
                        start_s,
                        end_s,
                        &token_ids[token_range.clone()],
                        delimiter,
                        start_s,
                        token_range.start,
                        &mut anchors,
                    )?;
                }
            }
        }
        None => align_full(
            &mut session,
            samples,
            &token_ids,
            delimiter,
            duration_s,
            &mut anchors,
        )?,
    }
    Ok(anchors)
}

fn load_vocab(root: &Path) -> Result<HashMap<char, i64>, String> {
    let path = root.join("vocab.json");
    let raw = std::fs::read_to_string(&path)
        .map_err(|error| format!("No se pudo leer {}: {error}", path.display()))?;
    let raw: HashMap<String, i64> = serde_json::from_str(&raw)
        .map_err(|error| format!("El vocabulario del modelo no es válido: {error}"))?;
    let mut vocab = HashMap::with_capacity(raw.len());
    for (key, id) in raw {
        let mut characters = key.chars();
        if let (Some(character), None) = (characters.next(), characters.next()) {
            vocab.insert(character, id);
        }
    }
    Ok(vocab)
}

/// A session on the GPU (DirectML) when the machine has one, and on the CPU
/// when DirectML cannot register or load the model.
pub(super) fn session(env: &Environment, model: &Path, label: &str) -> Result<Session, String> {
    let gpu = Session::builder(env)
        .map_err(|error| format!("No se pudo iniciar ONNX Runtime: {error}"))
        .and_then(|builder| {
            builder
                .with_execution_providers([ort::ep::DirectML::default().build()])
                .map_err(|error| format!("No se pudo habilitar la GPU: {error}"))
        })
        .and_then(|mut builder| {
            builder
                .commit_from_file(model)
                .map_err(|error| format!("No se pudo cargar {label}: {error}"))
        });
    match gpu {
        Ok(session) => Ok(session),
        Err(error) => {
            log::warn!("DirectML no disponible para {label} ({error}); se usa CPU");
            Session::builder(env)
                .map_err(|error| format!("No se pudo iniciar ONNX Runtime: {error}"))?
                .commit_from_file(model)
                .map_err(|error| format!("No se pudo cargar {label}: {error}"))
        }
    }
}

pub(super) fn environment(dll: &Path) -> Result<&'static Environment, String> {
    static ENV: OnceLock<Result<Environment, String>> = OnceLock::new();
    ENV.get_or_init(|| {
        // DirectML is a separate DLL; load it from the model folder before ORT.
        let _ = ort::util::preload_dylib(dll.with_file_name("DirectML.dll"));
        ort::init_from(dll)
            .map_err(|error| format!("No se pudo cargar ONNX Runtime: {error}"))?
            .build()
            .map_err(|error| format!("No se pudo iniciar ONNX Runtime: {error}"))
    })
    .as_ref()
    .map_err(Clone::clone)
}

/// Line ranges that share a window. `None` means the reference has no usable
/// line times and must be aligned as one fixed-window pass.
fn line_groups(lines: &[RefLine]) -> Option<Vec<(usize, usize)>> {
    if lines.len() < 2 {
        return None;
    }
    let mut times = Vec::with_capacity(lines.len());
    for line in lines {
        times.push(line.start_ms?);
    }
    if times.windows(2).any(|pair| pair[1] < pair[0]) {
        return None;
    }
    let mut groups = Vec::new();
    let mut first = 0usize;
    for (index, time) in times.iter().enumerate().skip(1) {
        if time.saturating_sub(times[first]) > (LINE_WINDOW_SECONDS * 1000.0) as u64 {
            groups.push((first, index));
            first = index;
        }
    }
    groups.push((first, lines.len()));
    Some(groups)
}

fn line_window(
    lines: &[RefLine],
    first: usize,
    next: usize,
    duration_s: f32,
) -> Option<(f32, f32)> {
    let start = lines[first].start_ms? as f32 / 1000.0;
    let start = (start - WINDOW_MARGIN_SECONDS).max(0.0);
    let last_start = lines[next - 1].start_ms? as f32 / 1000.0;
    let mut end = if next < lines.len() {
        lines[next].start_ms? as f32 / 1000.0 - WINDOW_MARGIN_SECONDS
    } else {
        last_start + 8.0
    };
    end = end.max(last_start + 1.5);
    end = end.min(start + MAX_LINE_WINDOW_SECONDS).min(duration_s);
    (end > start + 0.5).then_some((start, end))
}

#[allow(clippy::too_many_arguments)]
fn align_window(
    session: &mut Session,
    samples: &[f32],
    start_s: f32,
    end_s: f32,
    token_ids: &[Vec<i64>],
    delimiter: i64,
    offset_s: f32,
    token_offset: usize,
    anchors: &mut [Option<Anchor>],
) -> Result<(), String> {
    let first = ((start_s * SAMPLE_RATE) as usize).min(samples.len());
    let last = ((end_s * SAMPLE_RATE) as usize).min(samples.len());
    if last <= first {
        return Ok(());
    }
    let (logits, frames, classes) = infer(session, &samples[first..last])?;
    let (targets, words) = build_targets(token_ids, delimiter, token_offset);
    if targets.is_empty() {
        return Ok(());
    }
    let path = ctc_align(&logits, frames, classes, &targets)?;
    fill_anchors(&path, &words, frames, offset_s, anchors);
    Ok(())
}

/// Plain references: infer fixed overlapping windows, stitch their logits and
/// run one Viterbi over the whole lyric.
fn align_full(
    session: &mut Session,
    samples: &[f32],
    token_ids: &[Vec<i64>],
    delimiter: i64,
    duration_s: f32,
    anchors: &mut [Option<Anchor>],
) -> Result<(), String> {
    let step = FIXED_WINDOW_SECONDS - FIXED_OVERLAP_SECONDS;
    let skip_frames = (FIXED_OVERLAP_SECONDS / FRAME_SECONDS).round() as usize;
    let mut logits_all = Vec::new();
    let mut total_frames = 0usize;
    let mut classes = 0usize;
    let mut start = 0.0f32;
    loop {
        if super::is_cancelled() {
            return Err("Sincronización cancelada.".to_string());
        }
        let end = (start + FIXED_WINDOW_SECONDS).min(duration_s);
        let first = ((start * SAMPLE_RATE) as usize).min(samples.len());
        let last = ((end * SAMPLE_RATE) as usize).min(samples.len());
        let (logits, frames, width) = infer(session, &samples[first..last])?;
        if classes == 0 {
            classes = width;
        } else if width != classes {
            return Err("El modelo de alineación devolvió tamaños inconsistentes.".to_string());
        }
        let skip = if start > 0.0 {
            skip_frames.min(frames)
        } else {
            0
        };
        logits_all.extend_from_slice(&logits[skip * width..]);
        total_frames += frames - skip;
        if end >= duration_s {
            break;
        }
        start += step;
    }
    let (targets, words) = build_targets(token_ids, delimiter, 0);
    if targets.is_empty() {
        return Ok(());
    }
    let path = ctc_align(&logits_all, total_frames, classes, &targets)?;
    fill_anchors(&path, &words, total_frames, 0.0, anchors);
    Ok(())
}

fn build_targets(
    token_ids: &[Vec<i64>],
    delimiter: i64,
    token_offset: usize,
) -> (Vec<i64>, Vec<TargetWord>) {
    let mut targets = Vec::new();
    let mut words = Vec::new();
    for (index, ids) in token_ids.iter().enumerate() {
        if ids.is_empty() {
            continue;
        }
        if !targets.is_empty() {
            targets.push(delimiter);
        }
        let start = targets.len();
        targets.extend_from_slice(ids);
        words.push(TargetWord {
            token_index: index + token_offset,
            token_start: start,
            token_end: targets.len(),
        });
    }
    (targets, words)
}

fn infer(session: &mut Session, samples: &[f32]) -> Result<(Vec<f32>, usize, usize), String> {
    let normalized = normalize(samples);
    let input = TensorRef::from_array_view(([1usize, normalized.len()], normalized.as_slice()))
        .map_err(|error| format!("No se pudo preparar el audio para el modelo: {error}"))?;
    let outputs = session
        .run(ort::inputs!["input_values" => input])
        .map_err(|error| format!("El modelo de alineación falló: {error}"))?;
    let (shape, logits) = outputs["logits"]
        .try_extract_tensor::<f32>()
        .map_err(|error| format!("No se pudo leer la salida del modelo: {error}"))?;
    let dims = &**shape;
    if dims.len() != 3 || dims[0] != 1 || dims[2] <= 0 {
        return Err(format!("Salida inesperada del modelo: {dims:?}"));
    }
    let frames = dims[1] as usize;
    let classes = dims[2] as usize;
    if logits.len() != frames * classes {
        return Err("La salida del modelo no coincide con su forma.".to_string());
    }
    Ok((logits.to_vec(), frames, classes))
}

fn normalize(samples: &[f32]) -> Vec<f32> {
    if samples.is_empty() {
        return Vec::new();
    }
    let count = samples.len() as f64;
    let mean = samples.iter().map(|&value| value as f64).sum::<f64>() / count;
    let variance = samples
        .iter()
        .map(|&value| {
            let delta = value as f64 - mean;
            delta * delta
        })
        .sum::<f64>()
        / count;
    let denominator = (variance + 1e-7).sqrt() as f32;
    samples
        .iter()
        .map(|&value| (value - mean as f32) / denominator)
        .collect()
}

/// CTC Viterbi forced alignment; returns the state visited at every frame.
fn ctc_align(
    logits: &[f32],
    frames: usize,
    classes: usize,
    targets: &[i64],
) -> Result<Vec<usize>, String> {
    if targets.is_empty() || frames == 0 {
        return Ok(Vec::new());
    }
    let states = targets.len() * 2 + 1;
    if frames.saturating_mul(states) > MAX_DP_CELLS {
        return Err(
            "La letra no tiene tiempos de línea y es demasiado larga para alinearla de una vez. \
             Usa un .lrc con tiempos o un nivel Turbo/Studio."
                .to_string(),
        );
    }
    let mut back = vec![0u8; frames * states];
    let mut emissions = vec![0f32; classes];
    let mut prev = vec![f32::NEG_INFINITY; states];
    let mut current = vec![f32::NEG_INFINITY; states];

    fill_emissions(&logits[..classes], &mut emissions);
    prev[0] = emissions[BLANK as usize];
    if states > 1 {
        prev[1] = emissions[targets[0] as usize];
    }

    for frame in 1..frames {
        fill_emissions(
            &logits[frame * classes..(frame + 1) * classes],
            &mut emissions,
        );
        for state in 0..states {
            let mut best = prev[state];
            let mut movement = 0u8;
            if state > 0 && prev[state - 1] > best {
                best = prev[state - 1];
                movement = 1;
            }
            if state % 2 == 1
                && state > 1
                && targets[state / 2] != targets[state / 2 - 1]
                && prev[state - 2] > best
            {
                best = prev[state - 2];
                movement = 2;
            }
            let token = if state % 2 == 0 {
                BLANK
            } else {
                targets[state / 2]
            };
            current[state] = best + emissions[token as usize];
            back[frame * states + state] = movement;
        }
        std::mem::swap(&mut prev, &mut current);
    }

    let mut state = states - 1;
    if states > 1 && prev[states - 2] > prev[states - 1] {
        state = states - 2;
    }
    let mut path = vec![0usize; frames];
    for frame in (0..frames).rev() {
        path[frame] = state;
        state -= back[frame * states + state] as usize;
    }
    Ok(path)
}

fn fill_emissions(row: &[f32], emissions: &mut [f32]) {
    let max = row.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let sum: f32 = row.iter().map(|value| (value - max).exp()).sum();
    let log_sum = sum.ln();
    for (slot, value) in emissions.iter_mut().zip(row) {
        *slot = value - max - log_sum;
    }
}

fn fill_anchors(
    path: &[usize],
    words: &[TargetWord],
    frames: usize,
    offset_s: f32,
    anchors: &mut [Option<Anchor>],
) {
    if path.is_empty() || words.is_empty() {
        return;
    }
    let mut token_word = vec![usize::MAX; words.last().map_or(0, |word| word.token_end)];
    for (index, word) in words.iter().enumerate() {
        for slot in token_word
            .iter_mut()
            .take(word.token_end)
            .skip(word.token_start)
        {
            *slot = index;
        }
    }
    let mut first = vec![usize::MAX; words.len()];
    let mut last = vec![usize::MAX; words.len()];
    for frame in (0..frames.min(path.len())).rev() {
        let state = path[frame];
        if state % 2 == 1 {
            let word = token_word[state / 2];
            if word != usize::MAX {
                if last[word] == usize::MAX {
                    last[word] = frame;
                }
                first[word] = frame;
            }
        }
    }
    for (index, word) in words.iter().enumerate() {
        if first[index] == usize::MAX {
            continue;
        }
        let start_s = first[index] as f32 * FRAME_SECONDS + offset_s;
        let end_s = (last[index] + 1) as f32 * FRAME_SECONDS + offset_s;
        anchors[word.token_index] = Some(Anchor {
            start_ms: (start_s * 1000.0).round() as u64,
            end_ms: (end_s * 1000.0).round() as u64,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vocab() -> HashMap<char, i64> {
        [('a', 1), ('b', 2), ('|', 3), ('á', 4)]
            .into_iter()
            .collect()
    }

    #[test]
    fn targets_keep_one_word_per_token_and_skip_unknown() {
        let vocab = vocab();
        let token_ids: Vec<Vec<i64>> = ["ab", "á!", "...", "ba"]
            .iter()
            .map(|token| {
                token
                    .to_lowercase()
                    .chars()
                    .filter_map(|character| vocab.get(&character).copied())
                    .collect()
            })
            .collect();
        let (targets, words) = build_targets(&token_ids, 3, 10);
        assert_eq!(targets, vec![1, 2, 3, 4, 3, 2, 1]);
        assert_eq!(
            words
                .iter()
                .map(|word| word.token_index)
                .collect::<Vec<_>>(),
            vec![10, 11, 13]
        );
    }

    #[test]
    fn viterbi_places_words_on_their_frames() {
        // 5 frames, 5 classes; tokens 1 and 2 are strongly emitted on frames
        // 0 and 4 so the only monotonic path is state 1 then state 3.
        let classes = 5;
        let mut logits = vec![-9.0f32; 5 * classes];
        for (frame, token) in [(0usize, 1usize), (4, 2)] {
            logits[frame * classes + token] = 12.0;
        }
        let path = ctc_align(&logits, 5, classes, &[1, 2]).expect("align");
        let mut anchors: [Option<Anchor>; 2] = [None, None];
        let words = [
            TargetWord {
                token_index: 0,
                token_start: 0,
                token_end: 1,
            },
            TargetWord {
                token_index: 1,
                token_start: 1,
                token_end: 2,
            },
        ];
        fill_anchors(&path, &words, 5, 1.0, &mut anchors);
        let first = anchors[0].as_ref().expect("first word");
        let second = anchors[1].as_ref().expect("second word");
        assert_eq!(first.start_ms, 1000);
        assert!(second.start_ms > first.start_ms);
        assert!(second.end_ms > second.start_ms);
    }
}

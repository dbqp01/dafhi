//! Persistent mobile-side pairing. The mirror URL and bearer token live in the
//! app's private data directory, never in localStorage or a WebView-readable file.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::db::Database;
use crate::sync::client::parse_pairing_input;

const PAIRING_FILE: &str = "sync-pairing.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncPairing {
    pub url: String,
    pub token: String,
    /// Public endpoint learned from the PC's WAN gateway; used when the LAN one
    /// stops answering (outside home).
    #[serde(default)]
    pub remote_url: Option<String>,
    /// A client sync started but did not finish cleanly; resume it on next launch.
    #[serde(default)]
    pub pending_sync: bool,
}

fn pairing_path(db: &Database) -> PathBuf {
    db.app_data_dir().join(PAIRING_FILE)
}

pub fn save_pairing(
    db: &Database,
    pairing_url: &str,
    token: Option<&str>,
) -> Result<SyncPairing, String> {
    let (url, token, remote_url) = resolve_pairing(db, pairing_url, token)?;
    let pairing = SyncPairing {
        url,
        token,
        remote_url,
        pending_sync: false,
    };
    write_pairing(&pairing_path(db), &pairing)?;
    Ok(pairing)
}

/// Persists the pairing as soon as a sync starts so an interrupted run (app
/// killed, network lost) can resume on the next launch. A different PC (or a
/// mistyped token) does not touch the saved pairing until that sync succeeds,
/// so a failed attempt never erases a working one.
pub fn begin_sync(db: &Database, pairing_url: &str, token: Option<&str>) -> Result<(), String> {
    let (url, token, remote_url) = resolve_pairing(db, pairing_url, token)?;
    if let Ok(Some(prev)) = load_pairing(db) {
        if prev.token != token {
            return Ok(());
        }
    }
    write_pairing(
        &pairing_path(db),
        &SyncPairing {
            url,
            token,
            remote_url,
            pending_sync: true,
        },
    )
}

/// Resolves the input URL against the saved pairing. The 64-hex token
/// identifies the same PC (it persists in its settings), so a re-pair through
/// a new public endpoint keeps the LAN URL as the primary one.
fn resolve_pairing(
    db: &Database,
    pairing_url: &str,
    token: Option<&str>,
) -> Result<(String, String, Option<String>), String> {
    let (url, token) = parse_pairing_input(pairing_url, token)?;
    match load_pairing(db).ok().flatten() {
        Some(prev) if prev.token == token => {
            if prev.url == url {
                Ok((url, token, prev.remote_url))
            } else if is_lan_url(&url) && !is_lan_url(&prev.url) {
                Ok((url, token, Some(prev.url)))
            } else {
                Ok((prev.url, token, Some(url)))
            }
        }
        _ => Ok((url, token, None)),
    }
}

fn is_lan_url(url: &str) -> bool {
    let host = url
        .split_once("://")
        .map_or(url, |(_, rest)| rest)
        .split([':', '/'])
        .next()
        .unwrap_or_default();
    // shortcut: IPv6 LAN pairing URLs aren't recognized; add if the server
    // ever advertises them.
    host.ends_with(".local")
        || host
            .parse::<std::net::Ipv4Addr>()
            .is_ok_and(|ip| ip.is_private() || ip.is_loopback() || ip.is_link_local())
}

/// Marks the pending sync done (success or user cancel). Best-effort.
pub fn finish_sync(db: &Database) -> Result<(), String> {
    let Some(pairing) = load_pairing(db)? else {
        return Ok(());
    };
    if !pairing.pending_sync {
        return Ok(());
    }
    write_pairing(
        &pairing_path(db),
        &SyncPairing {
            pending_sync: false,
            ..pairing
        },
    )
}

/// Remembers the public endpoint the PC advertised; no-op when unchanged.
pub fn learn_remote_url(db: &Database, wan_url: &str) -> Result<(), String> {
    let Some(pairing) = load_pairing(db)? else {
        return Ok(());
    };
    let Ok((url, _)) = parse_pairing_input(wan_url, Some(&pairing.token)) else {
        return Ok(());
    };
    if pairing.remote_url.as_deref() == Some(url.as_str()) {
        return Ok(());
    }
    write_pairing(
        &pairing_path(db),
        &SyncPairing {
            remote_url: Some(url),
            ..pairing
        },
    )
}

pub fn load_pairing(db: &Database) -> Result<Option<SyncPairing>, String> {
    load_pairing_at(&pairing_path(db))
}

pub fn forget_pairing(db: &Database) -> Result<(), String> {
    match fs::remove_file(pairing_path(db)) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!("Failed removing saved pairing: {err}")),
    }
}

fn write_pairing(path: &Path, pairing: &SyncPairing) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(pairing)
        .map_err(|e| format!("Failed serializing saved pairing: {e}"))?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating pairing directory: {e}"))?;
    }
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, json).map_err(|e| format!("Failed writing saved pairing: {e}"))?;
    // Windows rename refuses to replace an existing file.
    let _ = fs::remove_file(path);
    fs::rename(&tmp, path).map_err(|e| format!("Failed committing saved pairing: {e}"))
}

fn load_pairing_at(path: &Path) -> Result<Option<SyncPairing>, String> {
    let raw = match fs::read(path) {
        Ok(raw) => raw,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(format!("Failed reading saved pairing: {err}")),
    };
    match serde_json::from_slice::<SyncPairing>(&raw) {
        Ok(pairing) if !pairing.url.is_empty() && !pairing.token.is_empty() => Ok(Some(pairing)),
        Ok(_) => Ok(None),
        Err(err) => {
            log::warn!("[Sync] Ignoring corrupt saved pairing: {err}");
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(name: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("ciacco_pairing_{name}_{stamp}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn round_trips_and_forgets_pairing() {
        let dir = temp_dir("roundtrip");
        let path = dir.join(PAIRING_FILE);
        let pairing = SyncPairing {
            url: "http://192.168.1.10:47823".into(),
            token: "abc".into(),
            remote_url: Some("http://203.0.113.7:47823".into()),
            pending_sync: true,
        };
        write_pairing(&path, &pairing).unwrap();
        assert_eq!(load_pairing_at(&path).unwrap(), Some(pairing));
        fs::remove_file(&path).unwrap();
        assert_eq!(load_pairing_at(&path).unwrap(), None);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn legacy_pairing_without_new_fields_loads() {
        let dir = temp_dir("legacy");
        let path = dir.join(PAIRING_FILE);
        fs::write(
            &path,
            br#"{"url":"http://192.168.1.10:47823","token":"abc"}"#,
        )
        .unwrap();
        let pairing = load_pairing_at(&path).unwrap().unwrap();
        assert_eq!(pairing.remote_url, None);
        assert!(!pairing.pending_sync);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn corrupt_pairing_is_ignored() {
        let dir = temp_dir("corrupt");
        let path = dir.join(PAIRING_FILE);
        fs::write(&path, b"not json").unwrap();
        assert_eq!(load_pairing_at(&path).unwrap(), None);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn pairing_with_public_endpoint_keeps_lan_url_primary() {
        let dir = temp_dir("wan-swap");
        let db =
            Database::open_at_with_playlists(dir.join("appdata"), dir.join("playlists")).unwrap();
        save_pairing(&db, "http://192.168.1.10:47823", Some("tok")).unwrap();
        learn_remote_url(&db, "ciacco-sync://1.1.1.1:47823?v=4&token=tok").unwrap();
        // Scanning/typing the public endpoint of the same PC must not replace
        // the LAN URL that makes home syncs local.
        let pairing = save_pairing(&db, "ciacco-sync://1.1.1.1:47823?v=4&token=tok", None).unwrap();
        assert_eq!(pairing.url, "http://192.168.1.10:47823");
        assert_eq!(pairing.remote_url.as_deref(), Some("http://1.1.1.1:47823"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn wan_endpoint_change_still_keeps_the_lan_url_primary() {
        let dir = temp_dir("wan-change");
        let db =
            Database::open_at_with_playlists(dir.join("appdata"), dir.join("playlists")).unwrap();
        save_pairing(&db, "http://192.168.1.10:47823", Some("tok")).unwrap();
        learn_remote_url(&db, "ciacco-sync://1.1.1.1:47823?v=4&token=tok").unwrap();
        // Router remapped the public port: the learned WAN URL is now stale.
        let pairing = save_pairing(&db, "ciacco-sync://8.8.4.4:51234?v=4&token=tok", None).unwrap();
        assert_eq!(pairing.url, "http://192.168.1.10:47823");
        assert_eq!(pairing.remote_url.as_deref(), Some("http://8.8.4.4:51234"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn begin_sync_keeps_a_working_pairing_when_another_pc_fails() {
        let dir = temp_dir("begin-keep");
        let db =
            Database::open_at_with_playlists(dir.join("appdata"), dir.join("playlists")).unwrap();
        save_pairing(&db, "http://192.168.1.10:47823", Some("tok-a")).unwrap();
        begin_sync(&db, "http://192.168.1.20:47823", Some("tok-b")).unwrap();
        let pairing = load_pairing(&db).unwrap().unwrap();
        assert_eq!(pairing.url, "http://192.168.1.10:47823");
        assert_eq!(pairing.token, "tok-a");
        assert!(!pairing.pending_sync);

        // The same PC (token) does get the pending flag for crash recovery.
        begin_sync(&db, "http://192.168.1.20:47823", Some("tok-a")).unwrap();
        let pairing = load_pairing(&db).unwrap().unwrap();
        assert_eq!(pairing.url, "http://192.168.1.10:47823");
        assert!(pairing.pending_sync);
        let _ = fs::remove_dir_all(dir);
    }
}

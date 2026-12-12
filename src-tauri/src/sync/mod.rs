//! LAN Sync module (PC server -> Mobile/Mirror client + optional Opus transcoding).

#[cfg(target_os = "android")]
pub mod background_android;
pub mod client;
pub mod discovery;
pub mod gateway;
pub mod manifest;
pub mod pairing_store;
pub mod server;
pub mod transcode;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use tauri::{AppHandle, Emitter};
use tokio::sync::Mutex;

use crate::models::{SyncProfile, SyncProgress, SyncServerInfo};
use crate::sync::server::RunningSyncServer;

pub const SYNC_PROGRESS_EVENT: &str = "sync-progress";

/// LAN sync wire protocol. Both sides must be v4 or newer: older builds are
/// rejected instead of half-working, and there is no legacy fallback.
pub const SYNC_PROTOCOL_VERSION: u32 = 4;

/// Holds active LAN sync server state and client cancellation/concurrency flags.
pub struct SyncManager {
    server: Mutex<Option<RunningSyncServer>>,
    client_running: AtomicBool,
    client_cancel: Arc<AtomicBool>,
}

impl Default for SyncManager {
    fn default() -> Self {
        Self::new()
    }
}

impl SyncManager {
    pub fn new() -> Self {
        Self {
            server: Mutex::new(None),
            client_running: AtomicBool::new(false),
            client_cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    pub async fn start_server(
        &self,
        db: &crate::db::Database,
        profile: SyncProfile,
        now_playing: server::NowPlayingFn,
        control: server::ControlFn,
        token: String,
        preferred_port: u16,
    ) -> Result<SyncServerInfo, String> {
        let mut guard = self.server.lock().await;
        if let Some(prev) = guard.take() {
            prev.stop().await;
        }
        let running =
            server::start_sync_server(db, profile, now_playing, control, token, preferred_port)
                .await?;
        let info = running.info();
        *guard = Some(running);
        Ok(info)
    }

    pub async fn stop_server(&self) {
        let prev = {
            let mut guard = self.server.lock().await;
            guard.take()
        };
        if let Some(running) = prev {
            running.stop().await;
        }
    }

    pub async fn server_status(&self) -> SyncServerInfo {
        let guard = self.server.lock().await;
        match guard.as_ref() {
            Some(running) => running.info(),
            None => SyncServerInfo::default(),
        }
    }

    pub fn acquire_client_run(&self) -> Result<ClientRunGuard<'_>, String> {
        if self
            .client_running
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err("A LAN sync is already in progress".to_string());
        }
        self.client_cancel.store(false, Ordering::SeqCst);
        Ok(ClientRunGuard {
            running: &self.client_running,
            cancel_flag: Arc::clone(&self.client_cancel),
        })
    }

    pub fn cancel_client(&self) {
        self.client_cancel.store(true, Ordering::SeqCst);
    }
}

pub struct ClientRunGuard<'a> {
    running: &'a AtomicBool,
    cancel_flag: Arc<AtomicBool>,
}

impl ClientRunGuard<'_> {
    pub fn cancel_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.cancel_flag)
    }
}

impl Drop for ClientRunGuard<'_> {
    fn drop(&mut self) {
        self.running.store(false, Ordering::SeqCst);
    }
}

pub(crate) fn emit_sync_progress(app: Option<&AppHandle>, progress: &SyncProgress) {
    #[cfg(target_os = "android")]
    background_android::on_progress(progress);
    if let Some(handle) = app {
        let _ = handle.emit(SYNC_PROGRESS_EVENT, progress);
    }
}

/// Validates a normalized relative path using `/` separators with strict confinement:
/// no empty segments, `.` or `..`, leading/trailing slashes, backslashes, drive letters, or NUL.
pub fn is_safe_rel_path(rel: &str) -> bool {
    if rel.is_empty()
        || rel.contains('\0')
        || rel.contains('\\')
        || rel.contains(':')
        || rel.starts_with('/')
        || rel.ends_with('/')
    {
        return false;
    }
    rel.split('/')
        .all(|seg| !seg.is_empty() && seg != "." && seg != "..")
}

/// Decodes `%XX` percent-encoded UTF-8 sequences from a URL query value without altering `+`.
pub(crate) fn decode_url_component(input: &str) -> Result<String, String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err("Truncated percent-encoding in URL".to_string());
            }
            let hi = hex_val(bytes[i + 1])
                .ok_or_else(|| "Invalid percent-encoding in URL".to_string())?;
            let lo = hex_val(bytes[i + 2])
                .ok_or_else(|| "Invalid percent-encoding in URL".to_string())?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| "Invalid UTF-8 in URL component".to_string())
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests;

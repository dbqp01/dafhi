//! Async HTTP/1.1 LAN Sync server with Bearer/query token auth, strict path
//! confinement, HTTP Range support, QR SVG pairing, and clean shutdown.

use std::collections::HashMap;
#[cfg(test)]
use std::net::SocketAddr;
use std::net::UdpSocket;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use qrcode::render::svg;
use qrcode::QrCode;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{watch, Mutex};

use crate::db::schema::is_path_under_folder;
use crate::db::Database;
use crate::http_util::{
    constant_time_eq, drain_body, read_limited_line, read_post_body, HEADER_READ_TIMEOUT,
    MAX_HEADER_COUNT,
};
use crate::models::{SyncControlRequest, SyncNowPlaying, SyncProfile, SyncServerInfo};
use crate::sync::discovery::{self, MdnsRegistration};
use crate::sync::gateway::{self, RunningGateway};
use crate::sync::manifest::{build_sync_manifest, ManifestServeItem, ManifestServeKind};
use crate::sync::transcode::{ensure_ffmpeg_available, transcode_cache_dir, transcode_to_opus};
use crate::sync::{decode_url_component, is_safe_rel_path, SYNC_PROTOCOL_VERSION};

static TOKEN_COUNTER: AtomicU64 = AtomicU64::new(0);

const MAX_POST_BODY_BYTES: usize = 16 * 1024;
const STREAM_CHUNK_BYTES: usize = 64 * 1024;
/// Rebuild the manifest on demand so lyrics aligned or tracks added after the
/// server started still reach the next sync. Short TTL coalesces double taps.
const MANIFEST_TTL: Duration = Duration::from_secs(3);

struct CachedManifest {
    built_at: Instant,
    track_count: usize,
    manifest_json: Arc<Vec<u8>>,
    serve_map: Arc<HashMap<String, ManifestServeItem>>,
    allowed_folders: Arc<Vec<String>>,
}

pub type NowPlayingFn = Arc<dyn Fn() -> SyncNowPlaying + Send + Sync>;

/// A validated remote transport request. `source_path` is resolved from the
/// serving manifest, never from client input.
#[derive(Debug, Clone)]
pub struct SyncControlCommand {
    pub action: String,
    pub position_ms: Option<u64>,
    pub volume: Option<f32>,
    pub source_path: Option<String>,
}

/// Runs a remote transport request on the machine serving the library.
pub type ControlFn = Arc<dyn Fn(SyncControlCommand) -> Result<(), String> + Send + Sync>;

#[derive(Clone)]
struct ServerContext {
    token: String,
    profile: SyncProfile,
    db: Database,
    cache_dir: PathBuf,
    manifest: Arc<Mutex<CachedManifest>>,
    now_playing: NowPlayingFn,
    control: ControlFn,
    device: String,
    wan_url: Arc<std::sync::Mutex<Option<String>>>,
}

pub struct RunningSyncServer {
    info: SyncServerInfo,
    #[cfg(test)]
    local_addr: SocketAddr,
    mdns: Option<MdnsRegistration>,
    gateway: Option<RunningGateway>,
    shutdown_tx: watch::Sender<bool>,
    join_handle: tokio::task::JoinHandle<()>,
}

impl RunningSyncServer {
    pub fn info(&self) -> SyncServerInfo {
        let mut info = self.info.clone();
        if let Some(gateway) = &self.gateway {
            info.gateway = gateway.info();
            info.wan_url = info.gateway.url.clone();
            info.wan_qr_svg = info
                .wan_url
                .as_deref()
                .and_then(|url| generate_qr_svg(url).ok());
        }
        info
    }

    #[cfg(test)]
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub async fn stop(self) {
        if let Some(gateway) = self.gateway {
            gateway.stop().await;
        }
        if let Some(mdns) = self.mdns {
            mdns.stop();
        }
        let _ = self.shutdown_tx.send(true);
        let _ = tokio::time::timeout(Duration::from_secs(3), self.join_handle).await;
    }
}

/// Starts the LAN Sync HTTP/1.1 server, reusing `token` and trying `preferred_port`
/// (falling back to the next free port, then to an ephemeral one).
pub async fn start_sync_server(
    db: &Database,
    profile: SyncProfile,
    now_playing: NowPlayingFn,
    control: ControlFn,
    token: String,
    preferred_port: u16,
) -> Result<RunningSyncServer, String> {
    let listener = bind_sync_listener(preferred_port).await?;
    start_sync_server_with_listener(db, profile, now_playing, control, listener, token, true).await
}

/// Test/embedded helper: binds an explicit address and generates a one-off token.
#[cfg(test)]
pub(crate) async fn start_sync_server_on(
    db: &Database,
    profile: SyncProfile,
    bind_addr: &str,
) -> Result<RunningSyncServer, String> {
    let listener = TcpListener::bind(bind_addr)
        .await
        .map_err(|e| format!("Failed binding LAN sync server on {bind_addr}: {e}"))?;
    let now_playing: NowPlayingFn = Arc::new(SyncNowPlaying::default);
    let control: ControlFn = Arc::new(|_| Ok(()));
    start_sync_server_with_listener(
        db,
        profile,
        now_playing,
        control,
        listener,
        generate_sync_token(),
        false,
    )
    .await
}

async fn build_cached_manifest(
    db: &Database,
    profile: SyncProfile,
    cache_dir: &PathBuf,
) -> Result<CachedManifest, String> {
    let db_clone = db.clone();
    let cache_dir_clone = cache_dir.clone();
    tokio::task::spawn_blocking(move || {
        let allowed_folders = db_clone
            .get_folders()
            .map_err(|e| e.to_string())?
            .into_iter()
            .filter(|f| f.show_in_collection)
            .map(|f| f.path)
            .collect::<Vec<_>>();
        let (manifest, serve_map) =
            build_sync_manifest(&db_clone, profile, Some(&cache_dir_clone))?;
        let manifest_json = serde_json::to_vec(&manifest)
            .map_err(|e| format!("Failed serializing sync manifest: {e}"))?;
        Ok::<_, String>(CachedManifest {
            built_at: Instant::now(),
            track_count: manifest.tracks.len(),
            manifest_json: Arc::new(manifest_json),
            serve_map: Arc::new(serve_map),
            allowed_folders: Arc::new(allowed_folders),
        })
    })
    .await
    .map_err(|e| format!("Failed building sync manifest: {e}"))?
}

async fn bind_sync_listener(preferred_port: u16) -> Result<TcpListener, String> {
    if preferred_port != 0 {
        for offset in 0..10u16 {
            let Some(port) = preferred_port.checked_add(offset) else {
                break;
            };
            if let Ok(listener) = TcpListener::bind(("0.0.0.0", port)).await {
                return Ok(listener);
            }
        }
    }
    TcpListener::bind(("0.0.0.0", 0))
        .await
        .map_err(|e| format!("Failed binding LAN sync server: {e}"))
}

async fn start_sync_server_with_listener(
    db: &Database,
    profile: SyncProfile,
    now_playing: NowPlayingFn,
    control: ControlFn,
    listener: TcpListener,
    token: String,
    enable_gateway: bool,
) -> Result<RunningSyncServer, String> {
    if profile != SyncProfile::Original {
        ensure_ffmpeg_available().await?;
    }

    let cache_dir = transcode_cache_dir(db.app_data_dir());
    let cached = build_cached_manifest(db, profile, &cache_dir).await?;
    let track_count = cached.track_count;

    let local_addr = listener
        .local_addr()
        .map_err(|e| format!("Failed reading bound address: {e}"))?;
    let port = local_addr.port();

    let host = if local_addr.ip().is_loopback() {
        "127.0.0.1".to_string()
    } else {
        detect_lan_ipv4()
    };
    let pairing_url =
        format!("ciacco-sync://{host}:{port}?v={SYNC_PROTOCOL_VERSION}&token={token}");
    let qr_svg = generate_qr_svg(&pairing_url)?;

    let info = SyncServerInfo {
        running: true,
        url: Some(pairing_url),
        token: Some(token.clone()),
        qr_svg: Some(qr_svg),
        profile,
        track_count,
        port,
        wan_url: None,
        wan_qr_svg: None,
        gateway: Default::default(),
    };

    // mDNS is best-effort: the QR keeps working when the network blocks multicast.
    let mdns = if host == "127.0.0.1" {
        None
    } else {
        match discovery::advertise(port, &token, &discovery::device_name()) {
            Ok(registration) => Some(registration),
            Err(err) => {
                log::warn!("[SyncServer] mDNS advertise failed: {err}");
                None
            }
        }
    };

    // WAN mapping is best-effort too: without a cooperative router the server
    // simply stays LAN-only.
    let wan_url: Arc<std::sync::Mutex<Option<String>>> = Arc::new(std::sync::Mutex::new(None));
    let gateway = if enable_gateway && port != 0 && !local_addr.ip().is_loopback() {
        gateway::start_gateway(port, token.clone(), Arc::clone(&wan_url))
    } else {
        None
    };

    let ctx = ServerContext {
        token,
        profile,
        db: db.clone(),
        cache_dir,
        manifest: Arc::new(Mutex::new(cached)),
        now_playing,
        control,
        device: discovery::device_name(),
        wan_url,
    };

    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
    let join_handle = tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                }
                accepted = listener.accept() => {
                    match accepted {
                        Ok((stream, _peer)) => {
                            let conn_ctx = ctx.clone();
                            let mut conn_shutdown = shutdown_rx.clone();
                            tokio::spawn(async move {
                                tokio::select! {
                                    _ = conn_shutdown.changed() => {}
                                    res = handle_connection(stream, conn_ctx) => {
                                        if let Err(err) = res {
                                            log::debug!("[SyncServer] Connection closed: {err}");
                                        }
                                    }
                                }
                            });
                        }
                        Err(err) => {
                            log::warn!("[SyncServer] Accept error: {err}");
                            tokio::time::sleep(Duration::from_millis(50)).await;
                        }
                    }
                }
            }
        }
    });

    Ok(RunningSyncServer {
        info,
        #[cfg(test)]
        local_addr,
        mdns,
        gateway,
        shutdown_tx,
        join_handle,
    })
}

/// Detects the LAN IPv4 the pairing QR should carry. The default route wins when
/// it belongs to a physical adapter; otherwise virtual ones (WSL, Hyper-V,
/// VirtualBox, VPN tunnels) are skipped so a phone can actually reach the PC.
pub fn detect_lan_ipv4() -> String {
    let route_ip = default_route_ipv4();
    let mut physical: Vec<std::net::Ipv4Addr> = Vec::new();
    let mut any_private: Vec<std::net::Ipv4Addr> = Vec::new();
    if let Ok(interfaces) = if_addrs::get_if_addrs() {
        for interface in interfaces {
            let if_addrs::IfAddr::V4(v4) = interface.addr else {
                continue;
            };
            let ip = v4.ip;
            if ip.is_loopback() || ip.is_link_local() || ip.is_unspecified() || !ip.is_private() {
                continue;
            }
            any_private.push(ip);
            if !is_virtual_adapter(&interface.name) {
                physical.push(ip);
            }
        }
    }
    physical.sort_unstable();
    any_private.sort_unstable();

    if let Some(ip) = route_ip.filter(|ip| physical.contains(ip)) {
        return ip.to_string();
    }
    if let Some(ip) = physical.first() {
        return ip.to_string();
    }
    if let Some(ip) = route_ip {
        return ip.to_string();
    }
    if let Some(ip) = any_private.first() {
        return ip.to_string();
    }
    "127.0.0.1".to_string()
}

fn default_route_ipv4() -> Option<std::net::Ipv4Addr> {
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("8.8.8.8:80").ok()?;
    match sock.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(ip) if !ip.is_unspecified() && !ip.is_loopback() => Some(ip),
        _ => None,
    }
}

fn is_virtual_adapter(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    [
        "vethernet",
        "virtual",
        "vmware",
        "virtualbox",
        "hyper-v",
        "loopback",
        "tailscale",
        "zerotier",
        "wireguard",
        "nordlynx",
        "tap-",
        "tun",
    ]
    .iter()
    .any(|needle| name.contains(needle))
}

pub fn generate_sync_token() -> String {
    let mut bytes = [0u8; 32];
    if getrandom::fill(&mut bytes).is_err() {
        // OS entropy is effectively always available; keep the server usable if it is not.
        return generate_time_based_token();
    }
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn generate_time_based_token() -> String {
    let mut hasher = Sha256::new();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = TOKEN_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let instant_bits = Instant::now();
    let stack_addr = &now as *const u128 as usize;

    hasher.update(now.to_le_bytes());
    hasher.update(seq.to_le_bytes());
    hasher.update(pid.to_le_bytes());
    hasher.update(stack_addr.to_le_bytes());
    hasher.update(format!("{instant_bits:?}").as_bytes());

    let digest = hasher.finalize();
    let mut out = String::with_capacity(32);
    for b in &digest[..16] {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

pub fn generate_qr_svg(data: &str) -> Result<String, String> {
    let code =
        QrCode::new(data.as_bytes()).map_err(|e| format!("Failed generating QR code: {e}"))?;
    let svg = code
        .render::<svg::Color>()
        .min_dimensions(200, 200)
        .dark_color(svg::Color("#111111"))
        .light_color(svg::Color("#ffffff"))
        .build();
    // The renderer prepends an XML declaration; the frontend sanitizer only accepts
    // markup that starts with <svg>.
    Ok(svg
        .trim_start()
        .strip_prefix(r#"<?xml version="1.0" standalone="yes"?>"#)
        .unwrap_or(svg.trim_start())
        .trim_start()
        .to_string())
}

async fn handle_connection(stream: TcpStream, ctx: ServerContext) -> Result<(), String> {
    let (reader_half, mut writer) = stream.into_split();
    let mut reader = BufReader::new(reader_half);

    let req_line = tokio::time::timeout(HEADER_READ_TIMEOUT, read_limited_line(&mut reader))
        .await
        .map_err(|_| "Request header timeout".to_string())??;
    if req_line.is_empty() {
        return Ok(());
    }

    let mut parts = req_line.split_whitespace();
    let Some(method) = parts.next() else {
        write_simple_response(&mut writer, 400, "Bad Request", "Malformed request line").await?;
        return Ok(());
    };
    let Some(target) = parts.next() else {
        write_simple_response(&mut writer, 400, "Bad Request", "Missing request target").await?;
        return Ok(());
    };

    let mut headers: HashMap<String, String> = HashMap::new();
    for _ in 0..MAX_HEADER_COUNT {
        let line = tokio::time::timeout(HEADER_READ_TIMEOUT, read_limited_line(&mut reader))
            .await
            .map_err(|_| "Request header timeout".to_string())??;
        if line.is_empty() {
            break;
        }
        if let Some((name, val)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), val.trim().to_string());
        }
    }

    if method != "GET" && method != "HEAD" && method != "POST" {
        drain_body(&mut reader).await;
        write_simple_response(
            &mut writer,
            405,
            "Method Not Allowed",
            "Only GET, HEAD and POST are supported",
        )
        .await?;
        return Ok(());
    }

    // Drain the body before auth: replying 401/426 with the body still in the
    // socket makes Windows close with RST and the client loses the status line.
    let post_body = if method == "POST" {
        match read_post_body(&mut reader, &headers, MAX_POST_BODY_BYTES).await {
            Ok(body) => Some(body),
            Err((status, message)) => {
                drain_body(&mut reader).await;
                write_simple_response(&mut writer, status, "Bad Request", &message).await?;
                return Ok(());
            }
        }
    } else {
        None
    };

    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p, q),
        None => (target, ""),
    };

    if !is_authorized(&headers, query, &ctx.token) {
        write_simple_response(&mut writer, 401, "Unauthorized", "Invalid or missing token").await?;
        return Ok(());
    }

    if !client_protocol_ok(&headers, query) {
        write_simple_response(
            &mut writer,
            426,
            "Upgrade Required",
            &format!("Ciacco LAN sync requires v{SYNC_PROTOCOL_VERSION} or newer on both devices"),
        )
        .await?;
        return Ok(());
    }

    if let Some(body) = post_body {
        return match path {
            "/control" => serve_control(&mut writer, &body, &ctx).await,
            "/sync-request" => serve_sync_request(&mut writer, &ctx).await,
            _ => write_simple_response(&mut writer, 404, "Not Found", "Unknown endpoint").await,
        };
    }

    let head_only = method == "HEAD";
    match path {
        "/manifest" => serve_manifest(&mut writer, &ctx, head_only).await,
        "/now-playing" => serve_now_playing(&mut writer, &ctx, head_only).await,
        "/server-info" => serve_server_info(&mut writer, &ctx, head_only).await,
        "/file" => serve_file(&mut writer, query, &headers, &ctx, head_only).await,
        _ => write_simple_response(&mut writer, 404, "Not Found", "Unknown endpoint").await,
    }
}

fn is_authorized(headers: &HashMap<String, String>, query: &str, expected_token: &str) -> bool {
    if let Some(auth) = headers.get("authorization") {
        let trimmed = auth.trim();
        if trimmed
            .get(..7)
            .is_some_and(|p| p.eq_ignore_ascii_case("bearer "))
        {
            let provided = trimmed[7..].trim();
            if constant_time_eq(provided.as_bytes(), expected_token.as_bytes()) {
                return true;
            }
        }
    }
    if let Some(query_token) = query_param(query, "token") {
        if constant_time_eq(query_token.as_bytes(), expected_token.as_bytes()) {
            return true;
        }
    }
    false
}

fn query_param(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        if k == key {
            return decode_url_component(v).ok();
        }
    }
    None
}

/// Client protocol version from the `X-Ciacco-Sync-Version` header, falling back
/// to `?v=` (the pairing QR carries it).
fn client_version(headers: &HashMap<String, String>, query: &str) -> Option<u32> {
    headers
        .get("x-ciacco-sync-version")
        .and_then(|v| v.trim().parse().ok())
        .or_else(|| query_param(query, "v").and_then(|v| v.trim().parse().ok()))
}

fn client_protocol_ok(headers: &HashMap<String, String>, query: &str) -> bool {
    client_version(headers, query).is_some_and(|v| v >= SYNC_PROTOCOL_VERSION)
}

async fn serve_manifest<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    ctx: &ServerContext,
    head_only: bool,
) -> Result<(), String> {
    let mut cache = ctx.manifest.lock().await;
    if cache.built_at.elapsed() > MANIFEST_TTL {
        *cache = build_cached_manifest(&ctx.db, ctx.profile, &ctx.cache_dir).await?;
    }
    let manifest_json = Arc::clone(&cache.manifest_json);
    drop(cache);
    write_json_body(writer, &manifest_json, head_only).await
}

async fn serve_now_playing<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    ctx: &ServerContext,
    head_only: bool,
) -> Result<(), String> {
    let mut info = (ctx.now_playing)();
    info.device = ctx.device.clone();
    info.updated_at = unix_millis();
    let json = serde_json::to_vec(&info)
        .map_err(|e| format!("Failed serializing now-playing state: {e}"))?;
    write_json_body(writer, &json, head_only).await
}

fn unix_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Public, non-secret facts a paired client uses to learn the WAN endpoint and
/// which optional features this PC supports.
async fn serve_server_info<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    ctx: &ServerContext,
    head_only: bool,
) -> Result<(), String> {
    let track_count = ctx.manifest.lock().await.track_count;
    let wan_url = ctx.wan_url.lock().ok().and_then(|url| url.clone());
    let body = serde_json::to_vec(&serde_json::json!({
        "version": SYNC_PROTOCOL_VERSION,
        "device": ctx.device,
        "profile": ctx.profile,
        "trackCount": track_count,
        "wanUrl": wan_url,
        "control": true,
    }))
    .map_err(|e| format!("Failed serializing server info: {e}"))?;
    write_json_body(writer, &body, head_only).await
}

/// `POST /control`: authenticated transport commands from a paired phone.
async fn serve_control<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    body: &[u8],
    ctx: &ServerContext,
) -> Result<(), String> {
    let request: SyncControlRequest = match serde_json::from_slice(body) {
        Ok(request) => request,
        Err(err) => {
            return write_simple_response(
                writer,
                400,
                "Bad Request",
                &format!("Invalid control payload: {err}"),
            )
            .await;
        }
    };

    let source_path = if request.action == "play-track" {
        let rel = request.serve_rel_path.as_deref().unwrap_or_default();
        if !is_safe_rel_path(rel) {
            return write_simple_response(writer, 403, "Forbidden", "Invalid relative path").await;
        }
        let cache = ctx.manifest.lock().await;
        let Some(item) = cache.serve_map.get(rel) else {
            return write_simple_response(writer, 404, "Not Found", "Track not in sync manifest")
                .await;
        };
        if item.kind != ManifestServeKind::Audio {
            return write_simple_response(writer, 400, "Bad Request", "Track is not audio").await;
        }
        Some(item.source_path.to_string_lossy().into_owned())
    } else {
        None
    };

    let command = match request.action.as_str() {
        "toggle" | "play" | "pause" | "next" | "previous" => SyncControlCommand {
            action: request.action,
            position_ms: None,
            volume: None,
            source_path,
        },
        "seek" => match request.position_ms {
            Some(position_ms) => SyncControlCommand {
                action: request.action,
                position_ms: Some(position_ms),
                volume: None,
                source_path: None,
            },
            None => {
                return write_simple_response(
                    writer,
                    400,
                    "Bad Request",
                    "seek requires positionMs",
                )
                .await;
            }
        },
        "volume" => match request.volume.filter(|volume| volume.is_finite()) {
            Some(volume) => SyncControlCommand {
                action: request.action,
                position_ms: None,
                volume: Some(crate::audio::sanitize_volume(volume)),
                source_path: None,
            },
            None => {
                return write_simple_response(writer, 400, "Bad Request", "volume is invalid")
                    .await;
            }
        },
        "play-track" => SyncControlCommand {
            action: request.action,
            position_ms: None,
            volume: None,
            source_path,
        },
        other => {
            return write_simple_response(
                writer,
                400,
                "Bad Request",
                &format!("Unknown control action: {other}"),
            )
            .await;
        }
    };

    match (ctx.control)(command) {
        Ok(()) => write_json_body(writer, br#"{"ok":true}"#, false).await,
        Err(message) => write_simple_response(writer, 500, "Internal Server Error", &message).await,
    }
}

/// `POST /sync-request`: the phone asks the PC to prepare a fresh snapshot
/// before downloading. The cached manifest is refreshed like `GET /manifest`
/// (TTL-coalesced) so two devices do not rebuild it back to back.
async fn serve_sync_request<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    ctx: &ServerContext,
) -> Result<(), String> {
    let mut cache = ctx.manifest.lock().await;
    if cache.built_at.elapsed() > MANIFEST_TTL {
        *cache = build_cached_manifest(&ctx.db, ctx.profile, &ctx.cache_dir).await?;
    }
    let track_count = cache.track_count;
    drop(cache);

    let wan_url = ctx.wan_url.lock().ok().and_then(|url| url.clone());
    let body = serde_json::to_vec(&serde_json::json!({
        "ready": true,
        "trackCount": track_count,
        "profile": ctx.profile,
        "wanUrl": wan_url,
    }))
    .map_err(|e| format!("Failed serializing sync request ack: {e}"))?;
    write_json_body(writer, &body, false).await
}

async fn write_json_body<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    body: &[u8],
    head_only: bool,
) -> Result<(), String> {
    let header = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    writer
        .write_all(header.as_bytes())
        .await
        .map_err(|e| format!("Socket write failed: {e}"))?;
    if !head_only {
        writer
            .write_all(body)
            .await
            .map_err(|e| format!("Socket write failed: {e}"))?;
    }
    writer
        .flush()
        .await
        .map_err(|e| format!("Socket flush failed: {e}"))
}

async fn serve_file<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    query: &str,
    headers: &HashMap<String, String>,
    ctx: &ServerContext,
    head_only: bool,
) -> Result<(), String> {
    let Some(rel) = query_param(query, "rel") else {
        return write_simple_response(writer, 400, "Bad Request", "Missing 'rel' parameter").await;
    };

    if !is_safe_rel_path(&rel) {
        return write_simple_response(writer, 403, "Forbidden", "Invalid relative path").await;
    }

    let (item, allowed_folders) = {
        let cache = ctx.manifest.lock().await;
        (
            cache.serve_map.get(&rel).cloned(),
            Arc::clone(&cache.allowed_folders),
        )
    };
    let Some(item) = item else {
        return write_simple_response(writer, 404, "Not Found", "File not in sync manifest").await;
    };

    let src_str = item.source_path.to_string_lossy();
    let in_library = allowed_folders
        .iter()
        .any(|folder| is_path_under_folder(&src_str, folder));
    if !in_library {
        return write_simple_response(
            writer,
            403,
            "Forbidden",
            "Track is outside configured library folders",
        )
        .await;
    }

    let file_to_serve =
        if ctx.profile == SyncProfile::Original || item.kind == ManifestServeKind::Lyrics {
            item.source_path.clone()
        } else {
            match transcode_to_opus(
                &item.source_path,
                &item.sha256_partial,
                ctx.profile,
                &ctx.cache_dir,
            )
            .await
            {
                Ok(p) => p,
                Err(err) => {
                    return write_simple_response(writer, 500, "Internal Server Error", &err).await;
                }
            }
        };

    let mut file = match tokio::fs::File::open(&file_to_serve).await {
        Ok(f) => f,
        Err(_) => {
            return write_simple_response(writer, 404, "Not Found", "Source file missing").await;
        }
    };
    let total_len = file
        .metadata()
        .await
        .map_err(|e| format!("Failed stating served file: {e}"))?
        .len();

    if let Some(range_header) = headers.get("range") {
        let Some((start, end)) = parse_http_range(range_header, total_len) else {
            let resp = format!(
                "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total_len}\r\nAccept-Ranges: bytes\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            writer
                .write_all(resp.as_bytes())
                .await
                .map_err(|e| format!("Socket write failed: {e}"))?;
            return writer
                .flush()
                .await
                .map_err(|e| format!("Socket flush failed: {e}"));
        };

        let slice_len = end - start + 1;
        file.seek(std::io::SeekFrom::Start(start))
            .await
            .map_err(|e| format!("File seek failed: {e}"))?;

        let resp_head = format!(
            "HTTP/1.1 206 Partial Content\r\nContent-Type: {}\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start}-{end}/{total_len}\r\nContent-Length: {slice_len}\r\nConnection: close\r\n\r\n",
            item.mime_type
        );
        writer
            .write_all(resp_head.as_bytes())
            .await
            .map_err(|e| format!("Socket write failed: {e}"))?;

        if !head_only {
            stream_file_bytes(writer, &mut file, slice_len).await?;
        }
        return writer
            .flush()
            .await
            .map_err(|e| format!("Socket flush failed: {e}"));
    }

    let resp_head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {}\r\nAccept-Ranges: bytes\r\nContent-Length: {total_len}\r\nConnection: close\r\n\r\n",
        item.mime_type
    );
    writer
        .write_all(resp_head.as_bytes())
        .await
        .map_err(|e| format!("Socket write failed: {e}"))?;

    if !head_only {
        stream_file_bytes(writer, &mut file, total_len).await?;
    }
    writer
        .flush()
        .await
        .map_err(|e| format!("Socket flush failed: {e}"))
}

async fn stream_file_bytes<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    file: &mut tokio::fs::File,
    mut remaining: u64,
) -> Result<(), String> {
    let mut buf = vec![0u8; STREAM_CHUNK_BYTES];
    while remaining > 0 {
        let to_read = (remaining as usize).min(buf.len());
        let n = file
            .read(&mut buf[..to_read])
            .await
            .map_err(|e| format!("File read failed: {e}"))?;
        if n == 0 {
            return Err("Unexpected EOF while streaming file".to_string());
        }
        writer
            .write_all(&buf[..n])
            .await
            .map_err(|e| format!("Socket write failed: {e}"))?;
        remaining -= n as u64;
    }
    Ok(())
}

/// Parses a single `Range: bytes=...` header into inclusive `[start, end]` bounds.
pub(crate) fn parse_http_range(header: &str, total_len: u64) -> Option<(u64, u64)> {
    if total_len == 0 {
        return None;
    }
    let trimmed = header.trim();
    if !trimmed
        .get(..6)
        .is_some_and(|p| p.eq_ignore_ascii_case("bytes="))
    {
        return None;
    }
    let spec = trimmed[6..].trim();
    if spec.contains(',') {
        return None;
    }
    let (start_str, end_str) = spec.split_once('-')?;
    let start_str = start_str.trim();
    let end_str = end_str.trim();

    if start_str.is_empty() {
        let suffix: u64 = end_str.parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = total_len.saturating_sub(suffix);
        return Some((start, total_len - 1));
    }

    let start: u64 = start_str.parse().ok()?;
    if start >= total_len {
        return None;
    }
    let end = if end_str.is_empty() {
        total_len - 1
    } else {
        let parsed_end: u64 = end_str.parse().ok()?;
        if parsed_end < start {
            return None;
        }
        parsed_end.min(total_len - 1)
    };
    Some((start, end))
}

async fn write_simple_response<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    status: u16,
    reason: &str,
    body: &str,
) -> Result<(), String> {
    let payload = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    writer
        .write_all(payload.as_bytes())
        .await
        .map_err(|e| format!("Socket write failed: {e}"))?;
    writer
        .flush()
        .await
        .map_err(|e| format!("Socket flush failed: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multibyte_headers_are_rejected_without_panicking() {
        let mut headers = HashMap::new();
        headers.insert("authorization".to_string(), "aaaaaaé".to_string());
        assert!(!is_authorized(&headers, "", "token"));
        assert_eq!(parse_http_range("bytesé", 100), None);
    }

    #[test]
    fn sync_tokens_are_64_random_hex_chars() {
        let a = generate_sync_token();
        let b = generate_sync_token();
        assert_eq!(a.len(), 64);
        assert!(a
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)));
        assert_ne!(a, b);
    }

    #[test]
    fn only_v4_or_newer_clients_are_served() {
        let mut headers = HashMap::new();
        assert!(!client_protocol_ok(&headers, ""));
        headers.insert("x-ciacco-sync-version".to_string(), "3".to_string());
        assert!(!client_protocol_ok(&headers, ""));
        headers.insert("x-ciacco-sync-version".to_string(), "4".to_string());
        assert!(client_protocol_ok(&headers, ""));
        let none = HashMap::new();
        assert!(client_protocol_ok(&none, "v=4&token=t"));
        assert!(client_protocol_ok(&none, "v=5&token=t"));
        assert!(!client_protocol_ok(&none, "v=3&token=t"));
    }

    #[tokio::test]
    async fn listener_falls_back_when_preferred_port_is_taken() {
        let occupied = TcpListener::bind(("0.0.0.0", 0))
            .await
            .expect("bind occupied port");
        let port = occupied.local_addr().expect("occupied addr").port();

        let listener = bind_sync_listener(port).await.expect("fallback bind");
        assert_ne!(listener.local_addr().expect("fallback addr").port(), port);
    }

    #[tokio::test]
    async fn listener_without_preference_uses_ephemeral_port() {
        let listener = bind_sync_listener(0).await.expect("bind ephemeral");
        assert_ne!(listener.local_addr().expect("addr").port(), 0);
    }
}

use crate::config::{CoreConfig, DEFAULT_LISTEN_PORT};
use crate::db::messages::{classify_kind, extract_urls, AttachmentRecord, MessageRecord};
use crate::db::peers::PeerRecord;
use crate::db::transfers::TransferRecord;
use crate::db::Database;
use crate::error::{InboxError, Result};
use crate::net::blob_access::BlobAccessController;
use crate::net::endpoint::bind_local_only_endpoint;
use crate::net::hotspot::{detect_default_gateways, detect_default_gateways_cached, is_local_ip};
use crate::net::lan_beacon::{
    bind_beacon_socket, broadcast_targets, build_signed_beacon, now_unix_secs, verify_beacon,
    MAX_BEACON_BYTES,
};
use crate::net::pairing::{derive_sas_code, PairingTicket, MAX_PAIRING_DIRECT_ADDRS};
use crate::net::sync_proto::{read_frame, write_frame, AttachmentMeta, SyncFrame, SYNC_ALPN};
use crate::security::keys::{load_or_create_file_key, load_or_create_secret_key};
use crate::security::sanitize::{
    is_pasted_tmp_path, is_shared_incoming_path, sanitize_file_name, strip_windows_verbatim,
    unique_destination_path,
};
use crate::transfer::progress::{InboxEvent, ProgressSampler};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use chrono::Utc;
use futures_util::StreamExt;
use iroh::address_lookup::memory::MemoryLookup;
use iroh::endpoint::Connection;
use iroh::protocol::{AcceptError, ProtocolHandler, Router};
use iroh::{Endpoint, EndpointAddr, EndpointId, SecretKey, TransportAddr};
use iroh_blobs::api::blobs::{AddPathOptions, ExportMode, ExportOptions, ImportMode};
use iroh_blobs::api::downloader::DownloadProgressItem;
use iroh_blobs::api::TempTag;
use iroh_blobs::store::fs::options::Options as FsStoreOptions;
use iroh_blobs::store::fs::FsStore;
use iroh_blobs::store::{GcConfig, ProtectOutcome};
use iroh_blobs::{BlobFormat, Hash};
use iroh_mdns_address_lookup::{DiscoveryEvent, MdnsAddressLookup};
use std::collections::HashMap;
use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{broadcast, Notify};
use ulid::Ulid;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PeerDiagnostics {
    pub peer_id: String,
    pub local_addrs: Vec<String>,
    pub gateways: Vec<String>,
    pub cached_addrs: Vec<String>,
    pub last_beacon_addr: Option<String>,
    pub beacon_listening: bool,
    pub mdns_active: bool,
    pub direct_connect_ok: bool,
    pub connected_addr: Option<String>,
    pub queued_count: usize,
    pub summary: String,
}

pub const MAX_UPDATE_APK_BYTES: u64 = 250 * 1024 * 1024;
pub const MAX_THUMB_SOURCE_BYTES: u64 = 25 * 1024 * 1024;
pub const MAX_THUMB_OUTPUT_BYTES: usize = 32 * 1024;
pub const MAX_INCOMING_THUMB_BYTES: usize = 40 * 1024;
pub const PREVIEW_MAX_AGE_SECS: u64 = 24 * 60 * 60;
pub const PAIRING_APPROVAL_TIMEOUT_SECS: u64 = 30;
const DISK_SPACE_SAFETY_MARGIN_MAX: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize, Default)]
pub struct SyncResult {
    pub sent: usize,
    pub received: usize,
}

/// Decodes an untrusted incoming base64 thumbnail while strictly enforcing `MAX_INCOMING_THUMB_BYTES`.
pub fn decode_thumb_base64(encoded: &str) -> Option<Vec<u8>> {
    // Reject obviously oversized payloads before allocating a decode buffer.
    let max_b64_len = (MAX_INCOMING_THUMB_BYTES * 4) / 3 + 4;
    if encoded.is_empty() || encoded.len() > max_b64_len {
        return None;
    }
    let decoded = BASE64.decode(encoded).ok()?;
    if decoded.len() <= MAX_INCOMING_THUMB_BYTES {
        Some(decoded)
    } else {
        None
    }
}

/// Returns free space in bytes available to the current user at `path` (or its closest existing ancestor).
pub fn available_disk_bytes(path: &Path) -> Option<u64> {
    let mut probe = path;
    while !probe.exists() {
        probe = probe.parent()?;
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        extern "system" {
            fn GetDiskFreeSpaceExW(
                lpDirectoryName: *const u16,
                lpFreeBytesAvailableToCaller: *mut u64,
                lpTotalNumberOfBytes: *mut u64,
                lpTotalNumberOfFreeBytes: *mut u64,
            ) -> i32;
        }
        let wide: Vec<u16> = probe
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut avail: u64 = 0;
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &mut avail,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if ok != 0 {
            Some(avail)
        } else {
            None
        }
    }
    #[cfg(unix)]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        let c_path = CString::new(probe.as_os_str().as_bytes()).ok()?;
        let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
        let rc = unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) };
        if rc == 0 {
            Some((stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64))
        } else {
            None
        }
    }
    #[cfg(not(any(target_os = "windows", unix)))]
    {
        let _ = probe;
        None
    }
}

/// Ensures `path` has enough free disk space for `needed_bytes` plus a small safety margin.
pub fn check_free_space(path: &Path, needed_bytes: u64) -> Result<()> {
    if needed_bytes == 0 {
        return Ok(());
    }
    let Some(available) = available_disk_bytes(path) else {
        return Ok(());
    };
    let margin = (needed_bytes / 10).min(DISK_SPACE_SAFETY_MARGIN_MAX);
    let required = needed_bytes.saturating_add(margin);
    if available < required {
        return Err(InboxError::InsufficientSpace {
            needed: required,
            available,
        });
    }
    Ok(())
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct StorageStats {
    pub blobs_bytes: u64,
    pub preview_cache_bytes: u64,
}

fn dir_size_recursive(dir: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in entries.flatten() {
        let p = entry.path();
        if let Ok(meta) = entry.metadata() {
            if meta.is_file() {
                total = total.saturating_add(meta.len());
            } else if meta.is_dir() {
                total = total.saturating_add(dir_size_recursive(&p));
            }
        }
    }
    total
}

fn prune_dir_older_than(dir: &Path, max_age: Duration) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let now = std::time::SystemTime::now();
    for entry in entries.flatten() {
        let p = entry.path();
        if let Ok(meta) = entry.metadata() {
            if meta.is_file() {
                let stale = meta
                    .modified()
                    .ok()
                    .and_then(|m| now.duration_since(m).ok())
                    .map(|age| age > max_age)
                    .unwrap_or(false);
                if stale {
                    let _ = fs::remove_file(&p);
                }
            }
        }
    }
}

fn parse_auto_accept_policy(policy: &str) -> (bool, Option<u64>) {
    match policy {
        "10mb" => (true, Some(10 * 1024 * 1024)),
        "50mb" => (true, Some(50 * 1024 * 1024)),
        "always" => (true, None),
        _ => (false, None),
    }
}

/// Best-effort video poster thumbnail via system `ffmpeg` when available on desktop.
/// Returns `None` gracefully when `ffmpeg` is not installed (zero bundled bloat).
fn generate_video_thumbnail(video_path: &Path, tmp_dir: &Path) -> Option<Vec<u8>> {
    if cfg!(target_os = "android") {
        return None;
    }
    let _ = fs::create_dir_all(tmp_dir);
    let out_jpg = tmp_dir.join(format!("vthumb-{}.jpg", Ulid::new()));
    let mut cmd = std::process::Command::new("ffmpeg");
    cmd.args(["-y", "-ss", "00:00:01", "-i"])
        .arg(video_path)
        .args([
            "-frames:v",
            "1",
            "-vf",
            "scale=320:-2",
            "-q:v",
            "6",
        ])
        .arg(&out_jpg)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let ok = cmd.status().ok()?.success();
    let res = if ok {
        let bytes = fs::read(&out_jpg).ok()?;
        if bytes.len() <= MAX_THUMB_OUTPUT_BYTES && bytes.starts_with(&[0xFF, 0xD8]) {
            Some(bytes)
        } else {
            generate_image_thumbnail(&out_jpg, "image/jpeg")
        }
    } else {
        None
    };
    let _ = fs::remove_file(&out_jpg);
    res
}

fn generate_image_thumbnail(path: &Path, mime_type: &str) -> Option<Vec<u8>> {
    if !mime_type.starts_with("image/") {
        return None;
    }
    let meta = fs::metadata(path).ok()?;
    if meta.len() == 0 || meta.len() > MAX_THUMB_SOURCE_BYTES {
        return None;
    }
    use image::ImageDecoder;
    let reader = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let mut decoder = reader.into_decoder().ok()?;
    let orientation = decoder.orientation().ok();
    let mut img = image::DynamicImage::from_decoder(decoder).ok()?;
    if let Some(orient) = orientation {
        img.apply_orientation(orient);
    }
    let thumb = img.thumbnail(320, 320);
    let mut buf = std::io::Cursor::new(Vec::new());
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 70);
    thumb.write_with_encoder(encoder).ok()?;
    let bytes = buf.into_inner();
    if bytes.len() <= MAX_THUMB_OUTPUT_BYTES {
        return Some(bytes);
    }
    // Retry smaller if a detailed photo exceeded 32 KB.
    let smaller = img.thumbnail(192, 192);
    let mut buf2 = std::io::Cursor::new(Vec::new());
    let enc2 = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf2, 55);
    smaller.write_with_encoder(enc2).ok()?;
    let bytes2 = buf2.into_inner();
    if bytes2.len() <= MAX_THUMB_OUTPUT_BYTES {
        Some(bytes2)
    } else {
        None
    }
}

/// Optional platform hook invoked on Android after exporting a received blob to a temp file
/// so it can be copied into a user-selected SAF directory (`ACTION_OPEN_DOCUMENT_TREE`).
/// Args: `(temp_path, file_name, mime_type, tree_uri)` -> `Ok(content_uri)` or `Err(msg)`.
pub type SafExportHook = Arc<
    dyn Fn(
            PathBuf,
            String,
            String,
            String,
        ) -> std::pin::Pin<
            Box<dyn std::future::Future<Output = std::result::Result<String, String>> + Send>,
        > + Send
        + Sync,
>;

fn verify_dir_writable(dir: &Path) -> Result<PathBuf> {
    if !dir.is_absolute() {
        return Err(InboxError::InvalidPath(format!(
            "download folder must be an absolute path: {}",
            dir.display()
        )));
    }
    let clean = strip_windows_verbatim(dir);
    fs::create_dir_all(&clean)?;
    let probe = clean.join(format!(".supersend-write-test-{}", Ulid::new()));
    fs::write(&probe, b"ok")?;
    let _ = fs::remove_file(&probe);
    Ok(clean)
}

pub fn is_supported_update_abi(abi: &str) -> bool {
    matches!(abi, "arm64-v8a" | "universal")
}

fn config_enable_beacon(cfg: &CoreConfig) -> Option<u16> {
    cfg.beacon_port
}

fn sanitize_kind(raw: &str) -> String {
    match raw {
        "text" | "url" | "code" | "file" | "image" | "video" | "archive" => raw.to_string(),
        _ => "text".to_string(),
    }
}

/// Shared handle powering the headless CLI, Windows/Fedora desktop app, and Android app.
#[derive(Clone)]
pub struct InboxService {
    inner: Arc<Inner>,
}

struct Inner {
    config: CoreConfig,
    display_name: Arc<std::sync::RwLock<String>>,
    download_dir: Arc<std::sync::RwLock<PathBuf>>,
    auto_accept_policy: Arc<std::sync::RwLock<String>>,
    saf_export_hook: Arc<std::sync::RwLock<Option<SafExportHook>>>,
    db: Database,
    endpoint: Endpoint,
    _router: Router,
    store: FsStore,
    blob_access: BlobAccessController,
    memory_lookup: MemoryLookup,
    _mdns: Option<MdnsAddressLookup>,
    events: broadcast::Sender<InboxEvent>,
    /// Authoritative non-lossy count of currently active send/receive transfers.
    active_transfer_count: Arc<AtomicUsize>,
    gc_dirty: Arc<AtomicBool>,
    gc_closing: Arc<AtomicBool>,
    gc_shutdown: Arc<AtomicBool>,
    gc_tick: Arc<AtomicU64>,
    gc_parked_tags: Arc<Mutex<Vec<(TempTag, u64)>>>,
    /// Active attachment download cancellation channels keyed by `attachment_id`.
    active_download_cancels: Arc<Mutex<HashMap<String, tokio::sync::watch::Sender<bool>>>>,
    /// Wakes the LAN broadcast beacon loop immediately on send/resume/diagnose.
    beacon_poke: Arc<Notify>,
    beacon_fast_until_ms: Arc<AtomicU64>,
    beacon_listening: Arc<AtomicBool>,
    mdns_active: bool,
    last_beacon_addrs: Arc<Mutex<HashMap<String, (SocketAddr, Instant)>>>,
    /// Single-use active pairing nonces -> unix expiry seconds.
    /// Prevents unsolicited LAN devices from auto-trusting themselves.
    active_pairing_nonces: Arc<Mutex<HashMap<String, i64>>>,
    /// Pending pre-trust pairing approvals keyed by `request_id`.
    pending_pair_approvals: Arc<Mutex<HashMap<String, tokio::sync::oneshot::Sender<bool>>>>,
    /// Per-peer outbound push locks so message #2 never overtakes message #1.
    peer_push_locks: Arc<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>>,
    /// Background discovery & queued-message retry tasks aborted on shutdown.
    bg_tasks: Mutex<Vec<tokio::task::JoinHandle<()>>>,
}

impl InboxService {
    /// Starts the local-only inbox engine (uses OS keyring on desktop).
    pub async fn start(config: CoreConfig) -> Result<Self> {
        let (key, _from_keyring) = load_or_create_secret_key(&config.key_fallback_path())?;
        Self::start_with_key(config, key).await
    }

    /// Starts with an explicit file key (ideal for multi-node tests & `bench-cli`).
    pub async fn start_with_file_key(config: CoreConfig, key_path: &Path) -> Result<Self> {
        let key = load_or_create_file_key(key_path)?;
        Self::start_with_key(config, key).await
    }

    pub async fn start_with_key(config: CoreConfig, secret_key: SecretKey) -> Result<Self> {
        fs::create_dir_all(&config.data_dir)?;
        fs::create_dir_all(&config.download_dir)?;

        let db = Database::open(&config.db_path()).await?;
        let persisted_name = db
            .get_setting("display_name")
            .await
            .ok()
            .flatten()
            .filter(|s| !s.trim().is_empty());
        let initial_name = persisted_name.unwrap_or_else(|| config.display_name.clone());

        let persisted_dl = db
            .get_setting("download_dir")
            .await
            .ok()
            .flatten()
            .filter(|s| !s.trim().is_empty());
        let initial_download_dir = match persisted_dl {
            Some(ref raw) => match verify_dir_writable(Path::new(raw)) {
                Ok(clean) => clean,
                Err(err) => {
                    tracing::warn!(%err, path = %raw, "saved download_dir unavailable; falling back to default");
                    strip_windows_verbatim(&config.download_dir)
                }
            },
            None => strip_windows_verbatim(&config.download_dir),
        };
        let _ = fs::create_dir_all(&initial_download_dir);
        let preview_dir = config.preview_cache_dir();
        let _ = fs::create_dir_all(&preview_dir);
        prune_dir_older_than(&preview_dir, Duration::from_secs(PREVIEW_MAX_AGE_SECS));
        let pasted_tmp_dir = config.data_dir.join("pasted_tmp");
        if pasted_tmp_dir.exists() {
            prune_dir_older_than(&pasted_tmp_dir, Duration::from_secs(PREVIEW_MAX_AGE_SECS));
        }

        let persisted_auto = db
            .get_setting("auto_accept_policy")
            .await
            .ok()
            .flatten()
            .filter(|s| matches!(s.as_str(), "off" | "10mb" | "50mb" | "always"));
        let initial_policy = persisted_auto.unwrap_or_else(|| {
            if config.auto_accept_paired {
                match config.auto_accept_max_bytes {
                    Some(m) if m <= 10 * 1024 * 1024 => "10mb".to_string(),
                    Some(m) if m <= 50 * 1024 * 1024 => "50mb".to_string(),
                    _ => "always".to_string(),
                }
            } else {
                "off".to_string()
            }
        });
        let active_transfer_count = Arc::new(AtomicUsize::new(0));
        // Start dirty so legacy orphaned blobs from older builds are reclaimed on the first GC tick.
        let gc_dirty = Arc::new(AtomicBool::new(true));
        let gc_closing = Arc::new(AtomicBool::new(false));
        let gc_shutdown = Arc::new(AtomicBool::new(false));
        let gc_tick = Arc::new(AtomicU64::new(0));
        let gc_parked_tags: Arc<Mutex<Vec<(TempTag, u64)>>> = Arc::new(Mutex::new(Vec::new()));
        let gc_last_run = Arc::new(Mutex::new(Instant::now()));
        let main_rt = tokio::runtime::Handle::current();
        let blob_dir = config.blob_store_dir();
        let mut store_opts = FsStoreOptions::new(&blob_dir);
        {
            let gc_db = db.clone();
            let gc_active = active_transfer_count.clone();
            let gc_dirty_cb = gc_dirty.clone();
            let gc_closing_cb = gc_closing.clone();
            let gc_shutdown_cb = gc_shutdown.clone();
            let gc_tick_cb = gc_tick.clone();
            let gc_parked_cb = gc_parked_tags.clone();
            let gc_last_cb = gc_last_run.clone();
            let gc_rt = main_rt.clone();
            store_opts.gc = Some(GcConfig {
                interval: Duration::from_secs(config.gc_interval_secs.max(1)),
                add_protected: Some(Arc::new(move |protected| {
                    let gc_db = gc_db.clone();
                    let gc_active = gc_active.clone();
                    let gc_dirty_cb = gc_dirty_cb.clone();
                    let gc_closing_cb = gc_closing_cb.clone();
                    let gc_shutdown_cb = gc_shutdown_cb.clone();
                    let gc_tick_cb = gc_tick_cb.clone();
                    let gc_parked_cb = gc_parked_cb.clone();
                    let gc_last_cb = gc_last_cb.clone();
                    let gc_rt = gc_rt.clone();
                    Box::pin(async move {
                        if gc_shutdown_cb.load(Ordering::SeqCst) {
                            // `store.shutdown()` already ran; returning Continue lets `run_gc`
                            // hit the closed store, break out of its loop, and drop the runtime.
                            return ProtectOutcome::Continue;
                        }
                        if gc_closing_cb.load(Ordering::SeqCst) {
                            return ProtectOutcome::Abort;
                        }
                        if gc_active.load(Ordering::SeqCst) > 0 {
                            return ProtectOutcome::Abort;
                        }
                        let should_run = gc_dirty_cb.swap(false, Ordering::SeqCst)
                            || gc_last_cb
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .elapsed()
                                >= Duration::from_secs(300);
                        if !should_run {
                            return ProtectOutcome::Abort;
                        }
                        let this_tick = gc_tick_cb.fetch_add(1, Ordering::SeqCst) + 1;
                        // `iroh-blobs` runs GC on an internal Tokio runtime without IO enabled;
                        // dispatch SQLite queries onto the main app runtime.
                        let db_res = gc_rt
                            .spawn(async move { gc_db.list_referenced_blob_hashes().await })
                            .await;
                        match db_res {
                            Ok(Ok(hashes)) => {
                                for h in hashes {
                                    if let Ok(parsed) = Hash::from_str(&h) {
                                        protected.insert(parsed);
                                    }
                                }
                                // Keep TempTags parked after the SQLite snapshot window so no
                                // concurrent commit + drop(add_tag) can race `gc_mark_task`.
                                let mut parked = gc_parked_cb
                                    .lock()
                                    .unwrap_or_else(|e| e.into_inner());
                                parked.retain(|(_, committed_tick)| {
                                    *committed_tick + 2 > this_tick
                                });
                                for (tag, _) in parked.iter() {
                                    protected.insert(tag.hash());
                                }
                                *gc_last_cb.lock().unwrap_or_else(|e| e.into_inner()) =
                                    Instant::now();
                                ProtectOutcome::Continue
                            }
                            _ => {
                                if !gc_closing_cb.load(Ordering::SeqCst) {
                                    gc_dirty_cb.store(true, Ordering::SeqCst);
                                }
                                ProtectOutcome::Abort
                            }
                        }
                    })
                })),
            });
        }
        let store = FsStore::load_with_opts(blob_dir.join("blobs.db"), store_opts)
            .await
            .map_err(|e| InboxError::Transfer(format!("failed to load FsStore: {e}")))?;
        // Remove any legacy persistent auto-tags written by older builds so SQLite
        // (`attachments` + `update_grant:*`) is the sole retention source of truth.
        if let Err(err) = store.tags().delete_all().await {
            tracing::warn!(%err, "failed to clear legacy blob tags on startup");
        }
        let blob_access = BlobAccessController::default();

        let beacon_secret_key = secret_key.clone();
        let (endpoint, memory_lookup, mdns) = bind_local_only_endpoint(
            secret_key,
            config.congestion_mode,
            config.enable_mdns,
            config.listen_port,
        )
        .await?;

        // Seed MemoryLookup with all previously paired peers' cached local/hotspot addresses.
        if let Ok(peers) = db.list_trusted_peers().await {
            for peer in peers {
                if let Ok(id) = EndpointId::from_str(&peer.node_id) {
                    if !peer.last_addrs.is_empty() {
                        memory_lookup.add_endpoint_info(EndpointAddr::from_parts(
                            id,
                            peer.last_addrs.iter().copied().map(TransportAddr::Ip),
                        ));
                    }
                }
            }
        }

        let (events, _) = broadcast::channel(256);
        let active_download_cancels: Arc<Mutex<HashMap<String, tokio::sync::watch::Sender<bool>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let beacon_poke = Arc::new(Notify::new());
        let now_ms = Utc::now().timestamp_millis().max(0) as u64;
        let beacon_fast_until_ms = Arc::new(AtomicU64::new(now_ms + 30_000));
        let beacon_listening = Arc::new(AtomicBool::new(false));
        let mdns_active = mdns.is_some();
        let last_beacon_addrs: Arc<Mutex<HashMap<String, (SocketAddr, Instant)>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let active_pairing_nonces = Arc::new(Mutex::new(HashMap::new()));
        let pending_pair_approvals: Arc<Mutex<HashMap<String, tokio::sync::oneshot::Sender<bool>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let peer_push_locks: Arc<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> =
            Arc::new(Mutex::new(HashMap::new()));

        let display_name = Arc::new(std::sync::RwLock::new(initial_name));
        let download_dir = Arc::new(std::sync::RwLock::new(initial_download_dir));
        let auto_accept_policy = Arc::new(std::sync::RwLock::new(initial_policy));
        let saf_export_hook: Arc<std::sync::RwLock<Option<SafExportHook>>> =
            Arc::new(std::sync::RwLock::new(None));

        let sync_handler = SyncProtocolHandler {
            config: config.clone(),
            display_name: display_name.clone(),
            download_dir: download_dir.clone(),
            auto_accept_policy: auto_accept_policy.clone(),
            saf_export_hook: saf_export_hook.clone(),
            db: db.clone(),
            endpoint: endpoint.clone(),
            store: store.clone(),
            blob_access: blob_access.clone(),
            memory_lookup: memory_lookup.clone(),
            events: events.clone(),
            active_transfer_count: active_transfer_count.clone(),
            active_download_cancels: active_download_cancels.clone(),
            active_pairing_nonces: active_pairing_nonces.clone(),
            pending_pair_approvals: pending_pair_approvals.clone(),
        };

        let blobs_proto = AuthorizedBlobsHandler {
            store: store.clone(),
            db: db.clone(),
            blob_access: blob_access.clone(),
            events: events.clone(),
            active_transfer_count: active_transfer_count.clone(),
        };

        let router = Router::builder(endpoint.clone())
            .accept(SYNC_ALPN, sync_handler)
            .accept(iroh_blobs::ALPN, blobs_proto)
            .spawn();

        let svc = Self {
            inner: Arc::new(Inner {
                config,
                display_name,
                download_dir,
                auto_accept_policy,
                saf_export_hook,
                db,
                endpoint,
                _router: router,
                store,
                blob_access,
                memory_lookup,
                _mdns: mdns.clone(),
                events,
                active_transfer_count,
                gc_dirty,
                gc_closing,
                gc_shutdown,
                gc_tick,
                gc_parked_tags,
                active_download_cancels,
                beacon_poke: beacon_poke.clone(),
                beacon_fast_until_ms: beacon_fast_until_ms.clone(),
                beacon_listening: beacon_listening.clone(),
                mdns_active,
                last_beacon_addrs: last_beacon_addrs.clone(),
                active_pairing_nonces,
                pending_pair_approvals,
                peer_push_locks,
                bg_tasks: Mutex::new(Vec::new()),
            }),
        };

        // 1. Watch mDNS discoveries to auto-refresh paired peers' LAN IPs and flush queued messages.
        if let Some(mdns_lookup) = mdns {
            let svc_bg = svc.clone();
            let handle = tokio::spawn(async move {
                let mut stream = mdns_lookup.subscribe().await;
                while let Some(ev) = stream.next().await {
                    if let DiscoveryEvent::Discovered { endpoint_info, .. } = ev {
                        let pid = endpoint_info.endpoint_id.to_string();
                        if !svc_bg.inner.db.is_peer_trusted(&pid).await.unwrap_or(false) {
                            continue;
                        }
                        let ips: Vec<SocketAddr> = endpoint_info
                            .data
                            .ip_addrs()
                            .copied()
                            .filter(|sa| is_local_ip(&sa.ip()))
                            .collect();
                        if !ips.is_empty() {
                            svc_bg.inner.memory_lookup.add_endpoint_info(EndpointAddr::from_parts(
                                endpoint_info.endpoint_id,
                                ips.iter().copied().map(TransportAddr::Ip),
                            ));
                            let _ = svc_bg.inner.db.update_peer_seen(&pid, &ips).await;
                            tracing::info!(peer = %pid, addrs = ?ips, "mDNS refreshed paired peer address");
                        }
                        let _ = svc_bg.flush_queued_messages(&pid).await;
                        let _ = svc_bg.sync_with_peer(&pid).await;
                    }
                }
            });
            svc.inner.bg_tasks.lock().unwrap_or_else(|e| e.into_inner()).push(handle);
        }

        // 2. Adaptively retry queued outgoing messages & poke LAN beacon so hotspot<->Wi-Fi transitions recover automatically.
        {
            let svc_retry = svc.clone();
            let handle = tokio::spawn(async move {
                let mut idle_secs = 6u64;
                loop {
                    tokio::time::sleep(Duration::from_secs(idle_secs)).await;
                    let Ok(peers) = svc_retry.inner.db.list_trusted_peers().await else {
                        continue;
                    };
                    let mut had_queued = false;
                    let mut any_delivered = false;
                    for peer in peers {
                        if let Ok(queued) = svc_retry.inner.db.list_queued_messages(&peer.node_id, 20).await {
                            if !queued.is_empty() {
                                had_queued = true;
                                if let Ok(sent) = svc_retry.flush_queued_messages(&peer.node_id).await {
                                    if sent > 0 {
                                        any_delivered = true;
                                    }
                                }
                            }
                        }
                    }
                    if had_queued {
                        svc_retry.poke_discovery();
                        idle_secs = if any_delivered {
                            6
                        } else {
                            (idle_secs * 2).min(30)
                        };
                    } else {
                        idle_secs = 10;
                    }
                }
            });
            svc.inner.bg_tasks.lock().unwrap_or_else(|e| e.into_inner()).push(handle);
        }

        // 3. Ed25519-signed local-only UDP LAN broadcast beacon (survives Wi-Fi extenders blocking mDNS).
        // Uses adaptive backoff (4s -> 8s -> 16s -> 30s) when idle and resets to 4s on poke/send.
        if let Some(beacon_port) = config_enable_beacon(&svc.inner.config) {
            let svc_beacon = svc.clone();
            let local_id = svc.node_id();
            let explicit_targets = svc.inner.config.beacon_targets.clone();
            let bound_listen_port = svc
                .inner
                .endpoint
                .bound_sockets()
                .iter()
                .find(|sa| sa.is_ipv4())
                .map(|sa| sa.port())
                .unwrap_or(DEFAULT_LISTEN_PORT);

            let handle = tokio::spawn(async move {
                let Ok((sock, listening)) = bind_beacon_socket(beacon_port).await else {
                    tracing::warn!("failed to bind UDP LAN discovery beacon socket");
                    return;
                };
                svc_beacon
                    .inner
                    .beacon_listening
                    .store(listening, Ordering::SeqCst);
                let mut current_interval = Duration::from_secs(4);
                let mut recv_buf = [0u8; MAX_BEACON_BYTES + 16];

                loop {
                    let send_now = async {
                        let raw = build_signed_beacon(
                            &beacon_secret_key,
                            bound_listen_port,
                            now_unix_secs(),
                        );
                        let targets = if let Some(custom) = &explicit_targets {
                            custom.clone()
                        } else {
                            let local_addrs = svc_beacon.local_addrs();
                            let local_addrs_for_gw = local_addrs.clone();
                            let gateways = tokio::task::spawn_blocking(move || {
                                detect_default_gateways_cached(&local_addrs_for_gw)
                            })
                            .await
                            .unwrap_or_default();
                            broadcast_targets(&local_addrs, &gateways, beacon_port)
                        };
                        for target in targets {
                            let _ = sock.send_to(&raw, target).await;
                        }
                    };

                    let now_ms = Utc::now().timestamp_millis().max(0) as u64;
                    let fast_until = svc_beacon.inner.beacon_fast_until_ms.load(Ordering::SeqCst);
                    if now_ms < fast_until {
                        current_interval = Duration::from_secs(4);
                    }

                    if listening {
                        tokio::select! {
                            _ = tokio::time::sleep(current_interval) => {
                                send_now.await;
                                let now_after = Utc::now().timestamp_millis().max(0) as u64;
                                if now_after >= svc_beacon.inner.beacon_fast_until_ms.load(Ordering::SeqCst) {
                                    current_interval = (current_interval * 2).min(Duration::from_secs(30));
                                }
                            }
                            _ = svc_beacon.inner.beacon_poke.notified() => {
                                current_interval = Duration::from_secs(4);
                                send_now.await;
                            }
                            res = sock.recv_from(&mut recv_buf) => {
                                if let Ok((n, src)) = res {
                                    if let Some((remote_id, remote_sa)) = verify_beacon(
                                        &recv_buf[..n],
                                        src.ip(),
                                        now_unix_secs(),
                                        &local_id,
                                    ) {
                                        svc_beacon.handle_discovered_peer(remote_id, remote_sa, "beacon").await;
                                    }
                                }
                            }
                        }
                    } else {
                        tokio::select! {
                            _ = tokio::time::sleep(current_interval) => {
                                send_now.await;
                                let now_after = Utc::now().timestamp_millis().max(0) as u64;
                                if now_after >= svc_beacon.inner.beacon_fast_until_ms.load(Ordering::SeqCst) {
                                    current_interval = (current_interval * 2).min(Duration::from_secs(30));
                                }
                            }
                            _ = svc_beacon.inner.beacon_poke.notified() => {
                                current_interval = Duration::from_secs(4);
                                send_now.await;
                            }
                        }
                    }
                }
            });
            svc.inner.bg_tasks.lock().unwrap_or_else(|e| e.into_inner()).push(handle);
        }

        Ok(svc)
    }

    async fn handle_discovered_peer(&self, remote_id: EndpointId, remote_sa: SocketAddr, via: &str) {
        let pid = remote_id.to_string();
        let Ok(Some(peer)) = self.inner.db.get_peer(&pid).await else {
            return;
        };
        if !peer.trusted {
            return;
        }
        let changed = peer.last_addrs.first().copied() != Some(remote_sa);
        if via == "beacon" {
            self.inner
                .last_beacon_addrs
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(pid.clone(), (remote_sa, Instant::now()));
        }
        self.inner.memory_lookup.add_endpoint_info(EndpointAddr::from_parts(
            remote_id,
            [TransportAddr::Ip(remote_sa)],
        ));
        if changed {
            let mut merged = vec![remote_sa];
            for existing in &peer.last_addrs {
                if *existing != remote_sa && merged.len() < 4 {
                    merged.push(*existing);
                }
            }
            let _ = self.inner.db.update_peer_seen(&pid, &merged).await;
            tracing::info!(peer = %pid, addr = %remote_sa, via, "auto-refreshed paired peer address");
            let _ = self.inner.events.send(InboxEvent::PeerOnline {
                node_id: pid.clone(),
                display_name: peer.display_name.clone(),
            });
        }
        let svc_follow = self.clone();
        let pid_follow = pid.clone();
        tokio::spawn(async move {
            if changed {
                let _ = svc_follow.sync_with_peer(&pid_follow).await;
            }
            if let Ok(queued) = svc_follow.inner.db.list_queued_messages(&pid_follow, 20).await {
                if !queued.is_empty() {
                    let _ = svc_follow.flush_queued_messages(&pid_follow).await;
                }
            }
        });
    }

    /// Triggers an immediate signed LAN beacon burst (e.g. on app resume or Wi-Fi switch).
    pub fn poke_discovery(&self) {
        let now_ms = Utc::now().timestamp_millis().max(0) as u64;
        self.inner
            .beacon_fast_until_ms
            .store(now_ms + 30_000, Ordering::SeqCst);
        self.inner.beacon_poke.notify_one();
    }

    fn peer_push_lock(&self, peer_id: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut map = self
            .inner
            .peer_push_locks
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        map.entry(peer_id.to_string())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    }

    /// Unpairs a peer in SQLite AND immediately revokes its in-memory `blob_access` grants.
    pub async fn unpair_peer(&self, peer_id: &str) -> Result<()> {
        self.inner.db.unpair_peer(peer_id).await?;
        if let Ok(remote_id) = EndpointId::from_str(peer_id) {
            self.inner.blob_access.revoke_peer(&remote_id);
        }
        self.inner
            .peer_push_locks
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(peer_id);
        Ok(())
    }

    /// Responds to a pending pre-trust `PairingApprovalRequired` prompt.
    pub fn respond_pairing_approval(&self, request_id: &str, approved: bool) -> bool {
        let tx = self
            .inner
            .pending_pair_approvals
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(request_id);
        if let Some(sender) = tx {
            sender.send(approved).is_ok()
        } else {
            false
        }
    }

    pub fn node_id(&self) -> EndpointId {
        self.inner.endpoint.id()
    }

    pub fn db(&self) -> &Database {
        &self.inner.db
    }

    pub fn subscribe(&self) -> broadcast::Receiver<InboxEvent> {
        self.inner.events.subscribe()
    }

    pub fn active_transfer_count(&self) -> usize {
        self.inner.active_transfer_count.load(Ordering::SeqCst)
    }

    pub fn config(&self) -> &CoreConfig {
        &self.inner.config
    }

    pub fn display_name(&self) -> String {
        self.inner
            .display_name
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn download_dir(&self) -> PathBuf {
        self.inner
            .download_dir
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn default_download_dir(&self) -> PathBuf {
        strip_windows_verbatim(&self.inner.config.download_dir)
    }

    pub fn set_saf_export_hook(&self, hook: SafExportHook) {
        *self
            .inner
            .saf_export_hook
            .write()
            .unwrap_or_else(|e| e.into_inner()) = Some(hook);
    }

    pub async fn set_download_dir(&self, path: &Path) -> Result<PathBuf> {
        let clean = verify_dir_writable(path)?;
        let clean_str = clean.to_string_lossy().to_string();
        self.inner.db.set_setting("download_dir", &clean_str).await?;
        *self
            .inner
            .download_dir
            .write()
            .unwrap_or_else(|e| e.into_inner()) = clean.clone();
        Ok(clean)
    }

    pub async fn reset_download_dir(&self) -> Result<PathBuf> {
        let default_dir = self.default_download_dir();
        fs::create_dir_all(&default_dir)?;
        self.inner.db.delete_setting("download_dir").await?;
        *self
            .inner
            .download_dir
            .write()
            .unwrap_or_else(|e| e.into_inner()) = default_dir.clone();
        Ok(default_dir)
    }

    pub fn auto_accept_policy(&self) -> String {
        self.inner
            .auto_accept_policy
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub async fn set_auto_accept_policy(&self, policy: &str) -> Result<String> {
        let normalized = match policy {
            "off" | "10mb" | "50mb" | "always" => policy.to_string(),
            _ => {
                return Err(InboxError::InvalidPath(format!(
                    "invalid auto-download policy: {policy}"
                )));
            }
        };
        self.inner
            .db
            .set_setting("auto_accept_policy", &normalized)
            .await?;
        *self
            .inner
            .auto_accept_policy
            .write()
            .unwrap_or_else(|e| e.into_inner()) = normalized.clone();
        Ok(normalized)
    }

    /// Reads the per-device auto-download override (`"inherit"` | `"off"` | `"10mb"` | `"50mb"` | `"always"`).
    pub async fn get_peer_auto_accept_policy(&self, peer_id: &str) -> Result<String> {
        let key = format!("peer_auto_accept:{peer_id}");
        let raw = self.inner.db.get_setting(&key).await?;
        Ok(match raw.as_deref() {
            Some("off") | Some("10mb") | Some("50mb") | Some("always") => raw.unwrap(),
            _ => "inherit".to_string(),
        })
    }

    /// Sets or clears a per-device auto-download policy override (`"inherit"` clears the override).
    pub async fn set_peer_auto_accept_policy(
        &self,
        peer_id: &str,
        policy: &str,
    ) -> Result<String> {
        let key = format!("peer_auto_accept:{peer_id}");
        match policy {
            "inherit" => {
                self.inner.db.delete_setting(&key).await?;
                Ok("inherit".to_string())
            }
            "off" | "10mb" | "50mb" | "always" => {
                self.inner.db.set_setting(&key, policy).await?;
                Ok(policy.to_string())
            }
            _ => Err(InboxError::InvalidPath(format!(
                "invalid per-peer auto-download policy: {policy}"
            ))),
        }
    }

    /// Triggers cleanup of expired temp previews and schedules an `iroh-blobs` GC sweep,
    /// returning `(before_stats, after_stats)`.
    pub async fn reclaim_space(&self) -> Result<(StorageStats, StorageStats)> {
        let before = self.storage_stats();
        prune_dir_older_than(
            &self.inner.config.preview_cache_dir(),
            Duration::from_secs(PREVIEW_MAX_AGE_SECS),
        );
        prune_dir_older_than(
            &self.inner.config.data_dir.join("pasted_tmp"),
            Duration::from_secs(PREVIEW_MAX_AGE_SECS),
        );
        self.inner.gc_dirty.store(true, Ordering::SeqCst);
        let wait_secs = self.inner.config.gc_interval_secs.clamp(1, 2);
        let start_tick = self.inner.gc_tick.load(Ordering::SeqCst);
        let deadline = Instant::now() + Duration::from_secs(wait_secs);
        while Instant::now() < deadline {
            if self.inner.gc_tick.load(Ordering::SeqCst) > start_tick {
                tokio::time::sleep(Duration::from_millis(150)).await;
                break;
            }
            tokio::time::sleep(Duration::from_millis(120)).await;
        }
        let after = self.storage_stats();
        Ok((before, after))
    }

    pub fn storage_stats(&self) -> StorageStats {
        StorageStats {
            blobs_bytes: dir_size_recursive(&self.inner.config.blob_store_dir()),
            preview_cache_bytes: dir_size_recursive(&self.inner.config.preview_cache_dir()),
        }
    }

    pub fn clear_preview_cache(&self) -> u64 {
        let dir = self.inner.config.preview_cache_dir();
        let before = dir_size_recursive(&dir);
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::create_dir_all(&dir);
        before
    }

    /// Parks a committed `TempTag` until at least one full GC cycle starts and finishes after
    /// SQLite commit, eliminating the TOCTOU window between `add_protected` and `gc_mark_task`.
    fn park_committed_temp_tag(&self, tag: TempTag) {
        let tick = self.inner.gc_tick.load(Ordering::SeqCst);
        let mut parked = self
            .inner
            .gc_parked_tags
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        parked.retain(|(_, t)| *t + 2 > tick);
        parked.push((tag, tick));
    }

    /// Drops parked `TempTag`s for hashes that are no longer referenced in SQLite so immediate
    /// delete-after-send is reclaimed on the very next GC tick.
    async fn release_unreferenced_parked_tags(&self, candidates: &[String]) {
        if candidates.is_empty() {
            return;
        }
        let Ok(referenced) = self.inner.db.list_referenced_blob_hashes().await else {
            return;
        };
        let ref_set: std::collections::HashSet<String> = referenced.into_iter().collect();
        let drop_set: std::collections::HashSet<Hash> = candidates
            .iter()
            .filter(|h| !ref_set.contains(*h))
            .filter_map(|h| Hash::from_str(h).ok())
            .collect();
        if drop_set.is_empty() {
            return;
        }
        for hash in &drop_set {
            self.inner.blob_access.revoke_hash(hash);
        }
        self.inner
            .gc_parked_tags
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|(tag, _)| !drop_set.contains(&tag.hash()));
    }

    /// Deletes a message from SQLite and schedules `iroh-blobs` GC to reclaim any attachment
    /// blob no longer referenced by SQLite or pinned by an active temp tag.
    pub async fn delete_message(&self, message_id: &str) -> Result<bool> {
        let hashes = self
            .inner
            .db
            .list_message_attachment_hashes(message_id)
            .await?;
        let has_attachments = !hashes.is_empty();
        self.inner.db.delete_message(message_id).await?;
        if has_attachments {
            self.release_unreferenced_parked_tags(&hashes).await;
            self.inner.gc_dirty.store(true, Ordering::SeqCst);
        }
        Ok(has_attachments)
    }

    pub fn cancel_transfer(&self, attachment_id: &str) -> bool {
        let tx = self
            .inner
            .active_download_cancels
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(attachment_id);
        if let Some(sender) = tx {
            let _ = sender.send(true);
            true
        } else {
            false
        }
    }

    pub async fn set_display_name(&self, name: &str) -> Result<String> {
        let cleaned = name.trim();
        if cleaned.is_empty() {
            return Err(InboxError::Pairing("device name cannot be empty".into()));
        }
        let limited: String = cleaned.chars().take(64).collect();
        self.inner.db.set_setting("display_name", &limited).await?;
        *self
            .inner
            .display_name
            .write()
            .unwrap_or_else(|e| e.into_inner()) = limited.clone();
        // Best-effort Hello push so online paired peers immediately refresh our display name.
        if let Ok(peers) = self.inner.db.list_trusted_peers().await {
            for peer in peers {
                let svc = self.clone();
                tokio::spawn(async move {
                    if let Ok(Ok(conn)) = tokio::time::timeout(
                        Duration::from_millis(2000),
                        svc.connect_peer_multi(&peer),
                    )
                    .await
                    {
                        let _ = svc.send_hello_on_conn(&conn).await;
                    }
                });
            }
        }
        Ok(limited)
    }

    async fn send_hello_on_conn(&self, conn: &Connection) -> Result<()> {
        let (mut send, mut recv) = conn
            .open_bi()
            .await
            .map_err(|e| InboxError::Network(e.to_string()))?;
        let local_id = self.node_id().to_string();
        let last_seen_seq = self
            .inner
            .db
            .get_setting(&format!("last_sent_seq:{local_id}"))
            .await
            .ok()
            .flatten()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(0);
        write_frame(
            &mut send,
            &SyncFrame::Hello {
                device_name: self.display_name(),
                device_kind: self.inner.config.device_kind.as_str().to_string(),
                last_seen_seq,
            },
        )
        .await?;
        send.finish().map_err(|e| InboxError::Network(e.to_string()))?;
        let _ = tokio::time::timeout(Duration::from_millis(1500), read_frame(&mut recv)).await;
        Ok(())
    }

    /// Lightweight reachability check: succeeds when peer answers a quick sync handshake.
    /// Budget leaves room for sequential fallback across stale beacon/cached/hotspot candidates.
    pub async fn is_peer_online(&self, peer_id: &str) -> bool {
        if peer_id == "self" {
            return true;
        }
        tokio::time::timeout(
            Duration::from_millis(5500),
            self.sync_with_peer(peer_id),
        )
        .await
        .map(|r| r.is_ok())
        .unwrap_or(false)
    }

    /// Runs a live connection diagnostic trying cached IP, signed beacon IP, and hotspot gateway.
    pub async fn diagnose_peer(&self, peer_id: &str) -> Result<PeerDiagnostics> {
        self.poke_discovery();
        let peer = self
            .inner
            .db
            .get_peer(peer_id)
            .await?
            .ok_or_else(|| InboxError::NotFound(format!("peer {peer_id}")))?;
        let local_addrs: Vec<String> = self.local_addrs().into_iter().map(|s| s.to_string()).collect();
        let gateways_raw = tokio::task::spawn_blocking(detect_default_gateways)
            .await
            .unwrap_or_default();
        let gateways: Vec<String> = gateways_raw.iter().map(|ip| ip.to_string()).collect();
        let cached_addrs: Vec<String> = peer.last_addrs.iter().map(|s| s.to_string()).collect();
        let last_beacon_addr = self
            .inner
            .last_beacon_addrs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(peer_id)
            .filter(|(_, ts)| ts.elapsed() < Duration::from_secs(45))
            .map(|(s, _)| s.to_string());
        let queued_count = self
            .inner
            .db
            .list_queued_messages(peer_id, 200)
            .await
            .map(|v| v.len())
            .unwrap_or(0);

        let (direct_connect_ok, connected_addr, summary) = match tokio::time::timeout(
            Duration::from_millis(7000),
            self.connect_peer_multi(&peer),
        )
        .await
        {
            Ok(Ok(conn)) => {
                let addr = conn
                    .paths()
                    .iter()
                    .find_map(|p| match p.remote_addr() {
                        TransportAddr::Ip(sa) => Some(*sa),
                        _ => None,
                    });
                let _ = self.flush_queued_messages(peer_id).await;
                let addr_str = addr.map(|s| s.to_string());
                let msg = match &addr_str {
                    Some(a) => format!("Connected directly at {a}."),
                    None => "Connected directly.".to_string(),
                };
                (true, addr_str, msg)
            }
            Ok(Err(e)) => (
                false,
                None,
                format!(
                    "No reply from {}. Make sure Super Send is open on both devices and the Wi-Fi router does not have AP/Client Isolation turned on. ({e})",
                    peer.display_name
                ),
            ),
            Err(_) => (
                false,
                None,
                format!(
                    "Timed out reaching {}. Check both devices are on the same Wi-Fi/hotspot and AP Isolation is off (or update IP:port manually).",
                    peer.display_name
                ),
            ),
        };

        Ok(PeerDiagnostics {
            peer_id: peer_id.to_string(),
            local_addrs,
            gateways,
            cached_addrs,
            last_beacon_addr,
            beacon_listening: self.inner.beacon_listening.load(Ordering::SeqCst),
            mdns_active: self.inner.mdns_active,
            direct_connect_ok,
            connected_addr,
            queued_count,
            summary,
        })
    }

    /// Returns current direct local/hotspot socket addresses for QR pairing.
    pub fn local_addrs(&self) -> Vec<SocketAddr> {
        let addrs: Vec<SocketAddr> = self
            .inner
            .endpoint
            .addr()
            .addrs
            .into_iter()
            .filter_map(|a| match a {
                TransportAddr::Ip(sa) if is_local_ip(&sa.ip()) => Some(sa),
                _ => None,
            })
            .collect();
        if !addrs.is_empty() {
            return addrs;
        }
        self.inner
            .endpoint
            .bound_sockets()
            .into_iter()
            .map(|sa| {
                if sa.ip().is_unspecified() {
                    SocketAddr::new(
                        std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
                        sa.port(),
                    )
                } else {
                    sa
                }
            })
            .collect()
    }

    /// Creates a QR-encodable one-time pairing ticket and opens a single-use
    /// pairing window for its nonce (expires automatically after `PAIRING_TTL_SECONDS`).
    pub fn create_pairing_ticket(&self) -> Result<(PairingTicket, String)> {
        let ticket = PairingTicket::create(
            self.node_id(),
            self.display_name(),
            self.inner.config.device_kind.as_str(),
            self.local_addrs(),
        );
        {
            let now = Utc::now().timestamp();
            let mut map = self
                .inner
                .active_pairing_nonces
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            map.retain(|_, exp| *exp > now);
            map.insert(ticket.nonce_hex.clone(), ticket.expires_at);
        }
        let encoded = ticket.encode()?;
        Ok((ticket, encoded))
    }

    /// Pairs permanently (one-time) with another device using its pairing ticket.
    /// Returns `(PeerRecord, 6-digit SAS code)`.
    pub async fn pair_with_ticket(&self, encoded_ticket: &str) -> Result<(PeerRecord, String)> {
        let ticket = PairingTicket::decode(encoded_ticket)?;
        let remote_id = ticket.endpoint_id()?;
        let remote_addr = ticket.endpoint_addr()?;
        self.inner.memory_lookup.add_endpoint_info(remote_addr.clone());
        let nonce = ticket.nonce()?;
        let local_sas = derive_sas_code(self.node_id(), remote_id, &nonce);

        let conn = self
            .inner
            .endpoint
            .connect(remote_addr, SYNC_ALPN)
            .await
            .map_err(|e| InboxError::Network(format!("pair connect failed: {e}")))?;

        let (mut send, mut recv) = conn
            .open_bi()
            .await
            .map_err(|e| InboxError::Network(e.to_string()))?;

        write_frame(
            &mut send,
            &SyncFrame::PairRequest {
                device_name: self.display_name(),
                device_kind: self.inner.config.device_kind.as_str().to_string(),
                nonce_hex: ticket.nonce_hex.clone(),
                direct_addrs: self.local_addrs(),
            },
        )
        .await?;
        send.finish().map_err(|e| InboxError::Network(e.to_string()))?;

        let resp = read_frame(&mut recv)
            .await?
            .ok_or_else(|| InboxError::Pairing("peer closed stream without response".into()))?;

        match resp {
            SyncFrame::PairResponse {
                device_name,
                device_kind,
                sas_code,
                accepted,
            } => {
                if !accepted {
                    return Err(InboxError::Pairing("peer rejected pairing".into()));
                }
                if sas_code != local_sas {
                    return Err(InboxError::Pairing("SAS mismatch — aborting pairing".into()));
                }
                let peer = self
                    .inner
                    .db
                    .upsert_paired_peer(
                        &remote_id.to_string(),
                        &device_name,
                        &device_kind,
                        &ticket.direct_addrs,
                    )
                    .await?;
                let _ = self.inner.events.send(InboxEvent::PeerPaired {
                    node_id: peer.node_id.clone(),
                    display_name: peer.display_name.clone(),
                    sas: Some(local_sas.clone()),
                });
                Ok((peer, local_sas))
            }
            SyncFrame::Error { reason } => Err(InboxError::Pairing(reason)),
            other => Err(InboxError::Pairing(format!("unexpected pair frame: {other:?}"))),
        }
    }

    /// Saves a text/link/code message locally first (instant WhatsApp-style UX),
    /// then pushes it to the paired peer if reachable.
    pub async fn send_text_message(
        &self,
        peer_id: &str,
        body: impl Into<String>,
        reply_to_id: Option<String>,
    ) -> Result<MessageRecord> {
        let body = body.into();
        let sender_id = self.node_id().to_string();
        let urls = extract_urls(&body);
        let kind = classify_kind(&body, &[]);
        let now = Utc::now().timestamp_millis();

        let mut msg = MessageRecord {
            id: Ulid::new().to_string(),
            peer_id: peer_id.to_string(),
            sender_id,
            seq: 0, // Assigned atomically inside SQLite transaction
            kind,
            body,
            reply_to_id,
            extracted_urls: urls,
            created_at: now,
            delivery_state: if peer_id == "self" {
                "delivered".into()
            } else {
                "queued".into()
            },
            attachments: vec![],
        };

        self.inner.db.insert_outgoing_message(&mut msg).await?;

        if peer_id != "self" {
            self.poke_discovery();
            let svc = self.clone();
            let pid = peer_id.to_string();
            let msg_id = msg.id.clone();
            tokio::spawn(async move {
                if let Err(err) = svc.flush_queued_messages(&pid).await {
                    tracing::warn!(%err, %msg_id, "peer offline; message stays queued for sync");
                }
            });
        }

        Ok(msg)
    }

    /// Imports a local file in place (`ImportMode::TryReference` — zero duplicate copy!),
    /// records the message in SQLite, authorizes the paired peer to pull its BLAKE3 hash,
    /// and notifies the peer over `local-inbox/sync/1`.
    pub async fn send_file_message(
        &self,
        peer_id: &str,
        file_path: &Path,
        caption: impl Into<String>,
    ) -> Result<MessageRecord> {
        self.send_file_message_with_reply(peer_id, file_path, caption, None)
            .await
    }

    /// Bundles a local folder into a zero-compression ZIP32 `STORE` archive and sends it as a
    /// normal file message (cleaning up the temporary ZIP once imported into `FsStore`).
    pub async fn send_folder_message_with_reply(
        &self,
        peer_id: &str,
        folder_path: &Path,
        caption: impl Into<String>,
        reply_to_id: Option<String>,
    ) -> Result<MessageRecord> {
        let folder = folder_path.to_path_buf();
        let tmp_dir = self.inner.config.data_dir.join("pasted_tmp");
        let (zip_path, _zip_name) = tokio::task::spawn_blocking(move || {
            crate::security::folder_zip::zip_folder_to_temp(&folder, &tmp_dir)
        })
        .await
        .map_err(|e| InboxError::Transfer(format!("folder zip task failed: {e}")))??;
        let res = self
            .send_file_message_inner_with_reply(peer_id, &zip_path, caption, true, reply_to_id)
            .await;
        if res.is_err() {
            let _ = fs::remove_file(&zip_path);
        }
        res
    }

    /// Sends a local file message optionally quoting `reply_to_id`.
    pub async fn send_file_message_with_reply(
        &self,
        peer_id: &str,
        file_path: &Path,
        caption: impl Into<String>,
        reply_to_id: Option<String>,
    ) -> Result<MessageRecord> {
        let abs_path = fs::canonicalize(file_path)?;
        let is_staged =
            (cfg!(target_os = "android") && is_shared_incoming_path(&abs_path))
                || is_pasted_tmp_path(&abs_path);
        self.send_file_message_inner_with_reply(peer_id, &abs_path, caption, is_staged, reply_to_id)
            .await
    }

    /// Internal file-send helper. When `staged_copy` is true (Android `shared_incoming/`),
    /// imports with `ImportMode::Copy`, clears `attachments.local_path`, and deletes the
    /// temporary staging copy once committed to SQLite so no dangling path remains.
    pub async fn send_file_message_inner(
        &self,
        peer_id: &str,
        abs_path: &Path,
        caption: impl Into<String>,
        staged_copy: bool,
    ) -> Result<MessageRecord> {
        self.send_file_message_inner_with_reply(peer_id, abs_path, caption, staged_copy, None)
            .await
    }

    pub async fn send_file_message_inner_with_reply(
        &self,
        peer_id: &str,
        abs_path: &Path,
        caption: impl Into<String>,
        staged_copy: bool,
        reply_to_id: Option<String>,
    ) -> Result<MessageRecord> {
        let meta = fs::metadata(abs_path)?;
        if !meta.is_file() {
            return Err(InboxError::InvalidPath(format!(
                "not a regular file: {}",
                abs_path.display()
            )));
        }
        let file_name = abs_path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| InboxError::InvalidPath("invalid UTF-8 filename".into()))?
            .to_string();
        let mime_type = mime_guess::from_path(abs_path)
            .first_or_octet_stream()
            .to_string();
        let size_bytes = meta.len();

        let remote_id_opt = if peer_id != "self" {
            let remote_id = EndpointId::from_str(peer_id)
                .map_err(|e| InboxError::InvalidPath(format!("invalid peer id: {e}")))?;
            if !self.inner.db.is_peer_trusted(peer_id).await? {
                return Err(InboxError::UntrustedPeer(peer_id.to_string()));
            }
            Some(remote_id)
        } else {
            None
        };

        if staged_copy {
            check_free_space(&self.inner.config.blob_store_dir(), size_bytes)?;
        }

        let import_mode = if staged_copy {
            ImportMode::Copy
        } else {
            ImportMode::TryReference
        };
        let add_tag = self
            .inner
            .store
            .blobs()
            .add_path_with_opts(AddPathOptions {
                path: abs_path.to_path_buf(),
                format: BlobFormat::Raw,
                mode: import_mode,
            })
            .temp_tag()
            .await
            .map_err(|e| InboxError::Transfer(format!("add_path failed: {e}")))?;

        let hash = add_tag.hash();
        let hash_hex = hash.to_string();

        if let Some(remote_id) = remote_id_opt {
            self.inner.blob_access.authorize_peer(remote_id, hash);
        }

        let clean_local_path = if staged_copy {
            None
        } else {
            Some(strip_windows_verbatim(abs_path).to_string_lossy().to_string())
        };

        let thumb_bytes = if mime_type.starts_with("image/") && size_bytes <= MAX_THUMB_SOURCE_BYTES {
            let p_clone = abs_path.to_path_buf();
            let m_clone = mime_type.clone();
            tokio::task::spawn_blocking(move || generate_image_thumbnail(&p_clone, &m_clone))
                .await
                .ok()
                .flatten()
        } else if mime_type.starts_with("video/") && !cfg!(target_os = "android") {
            let p_clone = abs_path.to_path_buf();
            let tmp_dir = self.inner.config.data_dir.join("pasted_tmp");
            tokio::task::spawn_blocking(move || generate_video_thumbnail(&p_clone, &tmp_dir))
                .await
                .ok()
                .flatten()
        } else {
            None
        };

        let msg_id = Ulid::new().to_string();
        let att_id = Ulid::new().to_string();
        let now = Utc::now().timestamp_millis();
        let att = AttachmentRecord {
            id: att_id.clone(),
            message_id: msg_id.clone(),
            blake3_hash: hash_hex.clone(),
            file_name,
            mime_type,
            size_bytes,
            local_path: clean_local_path,
            thumb_bytes,
            created_at: now,
        };

        let body = caption.into();
        let sender_id = self.node_id().to_string();
        let urls = extract_urls(&body);
        let kind = classify_kind(&body, std::slice::from_ref(&att));

        let mut msg = MessageRecord {
            id: msg_id,
            peer_id: peer_id.to_string(),
            sender_id,
            seq: 0, // Assigned atomically inside SQLite transaction
            kind,
            body,
            reply_to_id,
            extracted_urls: urls,
            created_at: now,
            delivery_state: if peer_id == "self" {
                "delivered".into()
            } else {
                "queued".into()
            },
            attachments: vec![att],
        };

        self.inner.db.insert_outgoing_message(&mut msg).await?;
        self.park_committed_temp_tag(add_tag);

        if staged_copy {
            let _ = fs::remove_file(abs_path);
        }

        self.inner
            .db
            .upsert_transfer(&TransferRecord {
                id: Ulid::new().to_string(),
                attachment_id: att_id,
                direction: "send".into(),
                peer_id: peer_id.to_string(),
                blake3_hash: hash_hex,
                state: if peer_id == "self" {
                    "saved".into()
                } else {
                    "preparing".into()
                },
                bytes_done: 0,
                total_bytes: size_bytes,
                last_error: None,
                updated_at: now,
            })
            .await?;

        if peer_id != "self" {
            self.poke_discovery();
            let svc = self.clone();
            let pid = peer_id.to_string();
            let msg_id = msg.id.clone();
            tokio::spawn(async move {
                if let Err(err) = svc.flush_queued_messages(&pid).await {
                    tracing::warn!(%err, %msg_id, "peer offline; file message stays queued for sync");
                }
            });
        }

        Ok(msg)
    }

    /// Updates a paired peer's direct `IP:port` (manual fallback when Wi-Fi extenders drop mDNS),
    /// flushes queued outgoing messages, and pulls missed messages.
    pub async fn update_peer_addr(&self, peer_id: &str, addr: SocketAddr) -> Result<()> {
        if !self.inner.db.is_peer_trusted(peer_id).await? {
            return Err(InboxError::UntrustedPeer(peer_id.to_string()));
        }
        let remote_id = EndpointId::from_str(peer_id)
            .map_err(|e| InboxError::InvalidPath(format!("invalid peer id: {e}")))?;
        self.inner.memory_lookup.add_endpoint_info(EndpointAddr::from_parts(
            remote_id,
            [TransportAddr::Ip(addr)],
        ));
        self.inner.db.update_peer_seen(peer_id, &[addr]).await?;
        let _ = self.flush_queued_messages(peer_id).await;
        let _ = self.sync_with_peer(peer_id).await;
        Ok(())
    }

    async fn flush_queued_messages(&self, peer_id: &str) -> Result<usize> {
        let lock = self.peer_push_lock(peer_id);
        let _guard = lock.lock().await;
        let queued = self.inner.db.list_queued_messages(peer_id, 50).await?;
        if queued.is_empty() {
            return Ok(0);
        }
        let peer = self
            .inner
            .db
            .get_peer(peer_id)
            .await?
            .ok_or_else(|| InboxError::NotFound(format!("peer {peer_id}")))?;
        if !peer.trusted {
            return Err(InboxError::UntrustedPeer(peer_id.to_string()));
        }
        let conn = self
            .connect_peer_multi(&peer)
            .await
            .map_err(|e| InboxError::Network(format!("flush connect failed: {e}")))?;
        self.flush_queued_on_conn(&conn, &peer).await
    }

    async fn flush_queued_on_conn(&self, conn: &Connection, peer: &PeerRecord) -> Result<usize> {
        let queued = self.inner.db.list_queued_messages(&peer.node_id, 50).await?;
        let mut sent = 0usize;
        for msg in queued {
            if self.push_message_on_conn(conn, peer, &msg).await.is_ok() {
                sent += 1;
            } else {
                break;
            }
        }
        Ok(sent)
    }

    /// Flushes queued outgoing messages AND requests any missed messages from a paired peer
    /// since our last `last_sync_seq`, returning `{ sent, received }`.
    pub async fn sync_with_peer(&self, peer_id: &str) -> Result<SyncResult> {
        let peer = self
            .inner
            .db
            .get_peer(peer_id)
            .await?
            .ok_or_else(|| InboxError::NotFound(format!("peer {peer_id}")))?;
        if !peer.trusted {
            return Err(InboxError::UntrustedPeer(peer_id.to_string()));
        }

        let conn = self
            .connect_peer_multi(&peer)
            .await
            .map_err(|e| InboxError::Network(format!("sync connect failed: {e}")))?;

        // Sync display name (best-effort) so renames propagate cleanly on reconnect.
        let _ = self.send_hello_on_conn(&conn).await;

        let sent = {
            let lock = self.peer_push_lock(peer_id);
            let _guard = lock.lock().await;
            self.flush_queued_on_conn(&conn, &peer).await.unwrap_or(0)
        };

        // Best-effort auto-re-offer any persisted pending OTA APK for this peer.
        let _ = self.retry_pending_ota_offer_on_conn(&conn, &peer).await;

        let (mut send, mut recv) = conn
            .open_bi()
            .await
            .map_err(|e| InboxError::Network(e.to_string()))?;

        write_frame(
            &mut send,
            &SyncFrame::CursorSyncRequest {
                since_seq: peer.last_sync_seq,
            },
        )
        .await?;
        send.finish().map_err(|e| InboxError::Network(e.to_string()))?;

        let mut received = 0usize;
        let mut max_seen_seq = 0u64;
        while let Some(frame) = read_frame(&mut recv).await? {
            match frame {
                SyncFrame::Message { .. } => {
                    if let Some((seq, inserted)) = self.handle_incoming_message(peer_id, frame).await? {
                        max_seen_seq = max_seen_seq.max(seq);
                        if inserted {
                            received += 1;
                        }
                    }
                }
                SyncFrame::Error { reason } if reason.to_lowercase().contains("untrusted") => {
                    let _ = self.inner.events.send(InboxEvent::PeerNeedsRepair {
                        peer_id: peer.node_id.clone(),
                        peer_name: peer.display_name.clone(),
                        reason: reason.clone(),
                    });
                    return Err(InboxError::PeerNeedsRepair(reason));
                }
                SyncFrame::Error { reason } => {
                    return Err(InboxError::Network(format!(
                        "sync error from peer: {reason}"
                    )));
                }
                _ => {}
            }
        }
        // Only after a complete, clean EOF from CursorSyncRequest can we advance past
        // any sequence gaps caused by messages the sender deleted prior to sync.
        if max_seen_seq > 0 {
            self.inner
                .db
                .advance_peer_sync_seq(peer_id, max_seen_seq)
                .await?;
        }
        Ok(SyncResult { sent, received })
    }

    #[allow(dead_code)]
    async fn push_message_to_peer(&self, msg: &MessageRecord) -> Result<()> {
        let lock = self.peer_push_lock(&msg.peer_id);
        let _guard = lock.lock().await;
        let peer = self
            .inner
            .db
            .get_peer(&msg.peer_id)
            .await?
            .ok_or_else(|| InboxError::NotFound(format!("peer {}", msg.peer_id)))?;
        if !peer.trusted {
            return Err(InboxError::UntrustedPeer(msg.peer_id.clone()));
        }
        let conn = self
            .connect_peer_multi(&peer)
            .await
            .map_err(|e| InboxError::Network(format!("message connect failed: {e}")))?;
        self.push_message_on_conn(&conn, &peer, msg).await
    }

    async fn push_message_on_conn(
        &self,
        conn: &Connection,
        peer: &PeerRecord,
        msg: &MessageRecord,
    ) -> Result<()> {
        let (mut send, mut recv) = conn
            .open_bi()
            .await
            .map_err(|e| InboxError::Network(e.to_string()))?;

        let attachments = msg
            .attachments
            .iter()
            .map(|a| AttachmentMeta {
                id: a.id.clone(),
                blake3_hash: a.blake3_hash.clone(),
                file_name: a.file_name.clone(),
                mime_type: a.mime_type.clone(),
                size_bytes: a.size_bytes,
                thumb_base64: a.thumb_bytes.as_ref().map(|b| BASE64.encode(b)),
            })
            .collect();

        write_frame(
            &mut send,
            &SyncFrame::Message {
                id: msg.id.clone(),
                seq: msg.seq,
                kind: msg.kind.clone(),
                body: msg.body.clone(),
                reply_to_id: msg.reply_to_id.clone(),
                created_at: msg.created_at,
                attachments,
            },
        )
        .await?;
        send.finish().map_err(|e| InboxError::Network(e.to_string()))?;

        match read_frame(&mut recv).await? {
            Some(SyncFrame::DeliveryAck { message_id, .. }) => {
                self.inner
                    .db
                    .update_delivery_state(&message_id, "delivered")
                    .await?;
                let _ = self.inner.events.send(InboxEvent::MessageDelivered {
                    message_id,
                    peer_id: msg.peer_id.clone(),
                });
            }
            Some(SyncFrame::Error { reason }) => {
                if reason.to_lowercase().contains("untrusted") {
                    let _ = self.inner.events.send(InboxEvent::PeerNeedsRepair {
                        peer_id: msg.peer_id.clone(),
                        peer_name: peer.display_name.clone(),
                        reason: reason.clone(),
                    });
                    return Err(InboxError::PeerNeedsRepair(reason));
                }
                return Err(InboxError::Network(format!("peer rejected message: {reason}")));
            }
            None => {
                return Err(InboxError::Network(
                    "peer closed stream without DeliveryAck".into(),
                ));
            }
            Some(other) => {
                return Err(InboxError::Network(format!(
                    "unexpected response frame while awaiting DeliveryAck: {other:?}"
                )));
            }
        }
        Ok(())
    }

    async fn handle_incoming_message(&self, peer_id: &str, frame: SyncFrame) -> Result<Option<(u64, bool)>> {
        let SyncFrame::Message {
            id,
            seq,
            kind,
            body,
            reply_to_id,
            created_at,
            attachments,
        } = frame
        else {
            return Ok(None);
        };

        let safe_kind = sanitize_kind(&kind);
        let atts: Vec<AttachmentRecord> = attachments
            .into_iter()
            .filter_map(|a| {
                let safe_name = sanitize_file_name(&a.file_name).ok()?;
                Some(AttachmentRecord {
                    id: a.id,
                    message_id: id.clone(),
                    blake3_hash: a.blake3_hash,
                    file_name: safe_name,
                    mime_type: a.mime_type,
                    size_bytes: a.size_bytes,
                    local_path: None,
                    thumb_bytes: a.thumb_base64.and_then(|s| decode_thumb_base64(&s)),
                    created_at,
                })
            })
            .collect();

        let urls = extract_urls(&body);
        let msg = MessageRecord {
            id: id.clone(),
            peer_id: peer_id.to_string(),
            sender_id: peer_id.to_string(),
            seq,
            kind: safe_kind.clone(),
            body,
            reply_to_id,
            extracted_urls: urls,
            created_at,
            delivery_state: "delivered".into(),
            attachments: atts.clone(),
        };

        let inserted = self.inner.db.insert_message(&msg).await?;
        let _ = self.inner.db.update_peer_seen(peer_id, &[]).await;
        self.inner
            .db
            .advance_peer_sync_seq_contiguous(peer_id)
            .await?;

        if inserted {
            let _ = self.inner.events.send(InboxEvent::MessageReceived {
                message_id: id,
                peer_id: peer_id.to_string(),
                kind: safe_kind,
            });
        }

        let policy = self.auto_accept_policy();
        let (enabled, max_bytes) = parse_auto_accept_policy(&policy);
        if enabled {
            for att in atts {
                if let Some(max) = max_bytes {
                    if att.size_bytes > max {
                        continue;
                    }
                }
                let svc = self.clone();
                let pid = peer_id.to_string();
                tokio::spawn(async move {
                    if let Err(err) = svc.download_attachment(&pid, &att).await {
                        tracing::error!(%err, file = %att.file_name, "attachment download failed");
                    }
                });
            }
        }

        Ok(Some((seq, inserted)))
    }

    /// Downloads (or resumes from partial `FsStore` chunks) a BLAKE3-verified attachment
    /// and exports it permanently to `download_dir` (or Android SAF folder).
    pub async fn download_attachment(
        &self,
        peer_id: &str,
        att: &AttachmentRecord,
    ) -> Result<PathBuf> {
        let dl_dir = self.download_dir();
        check_free_space(&self.inner.config.blob_store_dir(), att.size_bytes)?;
        let saf_hook = self
            .inner
            .saf_export_hook
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        download_attachment_inner(
            &dl_dir,
            Some(&self.inner.config.preview_cache_dir()),
            saf_hook.as_ref(),
            &self.inner.db,
            &self.inner.store,
            &self.inner.endpoint,
            &self.inner.events,
            &self.inner.active_transfer_count,
            &self.inner.active_download_cancels,
            peer_id,
            att,
            None,
        )
        .await
    }

    /// Downloads an attachment into the auto-cleaned 24h `preview_cache/` folder so the user
    /// can open/view it immediately **without** saving a permanent copy to Downloads.
    pub async fn preview_attachment(
        &self,
        peer_id: &str,
        att: &AttachmentRecord,
    ) -> Result<PathBuf> {
        let cache_dir = self.inner.config.preview_cache_dir();
        fs::create_dir_all(&cache_dir)?;
        let safe_name = sanitize_file_name(&att.file_name)?;
        let prefix: String = att.blake3_hash.chars().take(12).collect();
        let cached = strip_windows_verbatim(&cache_dir.join(format!("{prefix}_{safe_name}")));
        if cached.is_file() {
            // Refresh mtime so recently opened previews stay warm.
            if let Ok(f) = fs::OpenOptions::new().write(true).open(&cached) {
                let _ = f.set_modified(std::time::SystemTime::now());
            }
            return Ok(cached);
        }
        download_attachment_inner(
            &cache_dir,
            None,
            None,
            &self.inner.db,
            &self.inner.store,
            &self.inner.endpoint,
            &self.inner.events,
            &self.inner.active_transfer_count,
            &self.inner.active_download_cancels,
            peer_id,
            att,
            Some(cached),
        )
        .await
    }

    /// Offers a signed Android APK update directly to an already-paired peer over `SYNC_ALPN`.
    /// Imports with `ImportMode::Copy` so rebuilding the APK at the same path cannot corrupt
    /// an in-flight offer, and persists the blob read grant in SQLite so restarts/delays work.
    pub async fn offer_android_update(
        &self,
        peer_id: &str,
        apk_path: &Path,
        version_name: &str,
        version_code: i32,
        abi: &str,
    ) -> Result<String> {
        if version_code <= 0 {
            return Err(InboxError::Transfer("version_code must be > 0".into()));
        }
        if !is_supported_update_abi(abi) {
            return Err(InboxError::Transfer(format!("unsupported update abi: {abi}")));
        }
        let meta = fs::metadata(apk_path)?;
        if !meta.is_file() {
            return Err(InboxError::InvalidPath(format!(
                "not a regular file: {}",
                apk_path.display()
            )));
        }
        let size_bytes = meta.len();
        if size_bytes == 0 || size_bytes > MAX_UPDATE_APK_BYTES {
            return Err(InboxError::Transfer(format!(
                "invalid update APK size: {size_bytes}"
            )));
        }
        let raw_name = apk_path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| InboxError::InvalidPath("invalid UTF-8 APK filename".into()))?;
        let file_name = sanitize_file_name(raw_name)?;

        let remote_id = EndpointId::from_str(peer_id)
            .map_err(|e| InboxError::InvalidPath(format!("invalid peer id: {e}")))?;
        let peer = self
            .inner
            .db
            .get_peer(peer_id)
            .await?
            .ok_or_else(|| InboxError::NotFound(format!("peer {peer_id}")))?;
        if !peer.trusted {
            return Err(InboxError::UntrustedPeer(peer_id.to_string()));
        }

        let abs_path = fs::canonicalize(apk_path)?;
        let add_tag = self
            .inner
            .store
            .blobs()
            .add_path_with_opts(AddPathOptions {
                path: abs_path,
                format: BlobFormat::Raw,
                mode: ImportMode::Copy,
            })
            .temp_tag()
            .await
            .map_err(|e| InboxError::Transfer(format!("add update APK failed: {e}")))?;
        let hash = add_tag.hash();
        let hash_hex = hash.to_string();

        self.inner.db.grant_update_blob(peer_id, &hash_hex).await?;
        self.park_committed_temp_tag(add_tag);
        let prev_refs: Vec<String> = self
            .inner
            .gc_parked_tags
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|(t, _)| t.hash().to_string())
            .filter(|h| h != &hash_hex)
            .collect();
        self.release_unreferenced_parked_tags(&prev_refs).await;
        self.inner.gc_dirty.store(true, Ordering::SeqCst);
        self.inner.blob_access.authorize_peer(remote_id, hash);

        let offer = SyncFrame::UpdateOffer {
            version_name: version_name.to_string(),
            version_code,
            size_bytes,
            blake3_hash: hash_hex.clone(),
            abi: abi.to_string(),
            file_name,
        };
        if let Ok(offer_json) = serde_json::to_string(&offer) {
            let _ = self
                .inner
                .db
                .set_setting(&format!("pending_ota_offer:{peer_id}"), &offer_json)
                .await;
        }
        let conn = self
            .connect_peer_multi(&peer)
            .await
            .map_err(|e| InboxError::Network(format!("update offer connect failed: {e}")))?;
        let (mut send, mut recv) = conn
            .open_bi()
            .await
            .map_err(|e| InboxError::Network(e.to_string()))?;

        write_frame(&mut send, &offer).await?;
        send.finish().map_err(|e| InboxError::Network(e.to_string()))?;

        match read_frame(&mut recv).await? {
            Some(SyncFrame::UpdateAck { accepted: true, .. }) => {
                let _ = self
                    .inner
                    .db
                    .delete_setting(&format!("pending_ota_offer:{peer_id}"))
                    .await;
                Ok(hash_hex)
            }
            Some(SyncFrame::UpdateAck {
                accepted: false,
                reason,
            }) => {
                // Explicit rejection from the peer should stop auto-re-offering on reconnect.
                let _ = self
                    .inner
                    .db
                    .delete_setting(&format!("pending_ota_offer:{peer_id}"))
                    .await;
                let msg = reason.unwrap_or_else(|| "peer rejected update offer".into());
                if msg.to_lowercase().contains("untrusted") {
                    let _ = self.inner.events.send(InboxEvent::PeerNeedsRepair {
                        peer_id: peer.node_id.clone(),
                        peer_name: peer.display_name.clone(),
                        reason: msg.clone(),
                    });
                    Err(InboxError::PeerNeedsRepair(msg))
                } else {
                    Err(InboxError::Transfer(msg))
                }
            }
            Some(SyncFrame::Error { reason }) if reason.to_lowercase().contains("untrusted") => {
                let _ = self.inner.events.send(InboxEvent::PeerNeedsRepair {
                    peer_id: peer.node_id.clone(),
                    peer_name: peer.display_name.clone(),
                    reason: reason.clone(),
                });
                Err(InboxError::PeerNeedsRepair(reason))
            }
            Some(SyncFrame::Error { reason }) => Err(InboxError::Transfer(reason)),
            other => Err(InboxError::Transfer(format!(
                "unexpected update ack: {other:?}"
            ))),
        }
    }

    /// Re-offers a persisted pending OTA update when the target peer reconnects,
    /// clearing the pending entry once the peer replies `UpdateAck { accepted: true }`.
    async fn retry_pending_ota_offer_on_conn(&self, conn: &Connection, peer: &PeerRecord) -> Result<()> {
        let key = format!("pending_ota_offer:{}", peer.node_id);
        let Some(raw) = self.inner.db.get_setting(&key).await? else {
            return Ok(());
        };
        let Ok(frame @ SyncFrame::UpdateOffer { .. }) = serde_json::from_str::<SyncFrame>(&raw) else {
            let _ = self.inner.db.delete_setting(&key).await;
            return Ok(());
        };
        let (mut send, mut recv) = conn
            .open_bi()
            .await
            .map_err(|e| InboxError::Network(e.to_string()))?;
        write_frame(&mut send, &frame).await?;
        send.finish().map_err(|e| InboxError::Network(e.to_string()))?;
        if let Ok(Some(SyncFrame::UpdateAck { .. })) =
            tokio::time::timeout(Duration::from_secs(3), read_frame(&mut recv))
                .await
                .unwrap_or(Ok(None))
        {
            let _ = self.inner.db.delete_setting(&key).await;
        }
        Ok(())
    }

    /// Downloads a BLAKE3-verified update APK straight into `updates_dir/supersend-update.apk`.
    /// Kept independent of the `transfers` table FK constraint (`attachments(id)`).
    pub async fn download_update_apk(
        &self,
        peer_id: &str,
        blake3_hash: &str,
        updates_dir: &Path,
    ) -> Result<PathBuf> {
        self.download_update_apk_with_size(peer_id, blake3_hash, updates_dir, None)
            .await
    }

    /// Downloads a BLAKE3-verified update APK with an optional free-space preflight check.
    pub async fn download_update_apk_with_size(
        &self,
        peer_id: &str,
        blake3_hash: &str,
        updates_dir: &Path,
        expected_size_bytes: Option<u64>,
    ) -> Result<PathBuf> {
        let peer = self
            .inner
            .db
            .get_peer(peer_id)
            .await?
            .ok_or_else(|| InboxError::NotFound(format!("peer {peer_id}")))?;
        if !peer.trusted {
            return Err(InboxError::UntrustedPeer(peer_id.to_string()));
        }
        let remote_id =
            EndpointId::from_str(&peer.node_id).map_err(|e| InboxError::Network(e.to_string()))?;
        let hash = Hash::from_str(blake3_hash)
            .map_err(|e| InboxError::Transfer(format!("invalid BLAKE3 hash: {e}")))?;

        fs::create_dir_all(updates_dir)?;
        if let Some(expected) = expected_size_bytes {
            check_free_space(updates_dir, expected)?;
        }
        let dest = updates_dir.join("supersend-update.apk");
        if dest.exists() {
            let _ = fs::remove_file(&dest);
        }
        let abs_dest = if dest.is_absolute() {
            dest
        } else {
            std::env::current_dir()?.join(dest)
        };

        let transfer_id = Ulid::new().to_string();
        let started = Instant::now();
        let mut sampler = ProgressSampler::new();
        let active_guard = ActiveTransferGuard::new(
            self.inner.events.clone(),
            self.inner.active_transfer_count.clone(),
            transfer_id.clone(),
            format!("update:{blake3_hash}"),
            "receive",
            "downloading_update",
            0,
        );

        let stream_res = async {
            let mut dl = self
                .inner
                .store
                .downloader(&self.inner.endpoint)
                .download(hash, [remote_id])
                .stream()
                .await
                .map_err(|e| InboxError::Transfer(format!("update download start failed: {e}")))?;
            while let Some(item) = dl.next().await {
                match item {
                    DownloadProgressItem::Progress(bytes_done) => {
                        if let Some(speed_bps) = sampler.sample(bytes_done, false) {
                            let _ = self.inner.events.send(InboxEvent::TransferProgress {
                                transfer_id: transfer_id.clone(),
                                attachment_id: format!("update:{blake3_hash}"),
                                direction: "receive".into(),
                                phase: "downloading_update".into(),
                                bytes_done,
                                total_bytes: 0,
                                speed_bps,
                            });
                        }
                    }
                    DownloadProgressItem::Error(err) => {
                        return Err(InboxError::Transfer(format!(
                            "update download stream error: {err:#}"
                        )));
                    }
                    DownloadProgressItem::DownloadError => {
                        return Err(InboxError::Transfer(
                            "update download failed (DownloadError)".into(),
                        ));
                    }
                    _ => {}
                }
            }
            Ok(())
        }
        .await;

        if let Err(err) = stream_res {
            let _ = fs::remove_file(&abs_dest);
            active_guard.fail(err.to_string());
            return Err(err);
        }

        if let Err(e) = self
            .inner
            .store
            .blobs()
            .export_with_opts(ExportOptions {
                hash,
                target: abs_dest.clone(),
                mode: ExportMode::Copy,
            })
            .finish()
            .await
        {
            let _ = fs::remove_file(&abs_dest);
            let msg = format!("update APK export failed: {e:?}");
            active_guard.fail(msg.clone());
            return Err(InboxError::Transfer(msg));
        }

        let size = fs::metadata(&abs_dest).map(|m| m.len()).unwrap_or(0);
        if size == 0 || size > MAX_UPDATE_APK_BYTES {
            let _ = fs::remove_file(&abs_dest);
            let msg = format!("downloaded update APK has invalid size: {size}");
            active_guard.fail(msg.clone());
            return Err(InboxError::Transfer(msg));
        }

        let elapsed_ms = started.elapsed().as_millis() as u64;
        let avg_mbps = sampler.avg_mbps(size);
        active_guard.complete();
        let _ = self.inner.events.send(InboxEvent::TransferCompleted {
            transfer_id,
            attachment_id: format!("update:{blake3_hash}"),
            local_path: abs_dest.to_string_lossy().to_string(),
            bytes_total: size,
            elapsed_ms,
            avg_mbps,
        });
        Ok(abs_dest)
    }

    async fn connect_peer_multi(&self, peer: &PeerRecord) -> Result<Connection> {
        let id = EndpointId::from_str(&peer.node_id)
            .map_err(|e| InboxError::Network(e.to_string()))?;
        let mut candidates: Vec<SocketAddr> = Vec::new();
        let mut push_unique = |sa: SocketAddr| {
            if is_local_ip(&sa.ip()) && !candidates.contains(&sa) {
                candidates.push(sa);
            }
        };

        // 1. Freshly heard signed LAN beacon address (expires after 45 s so stale Wi-Fi IPs never stick).
        if let Some((bsa, ts)) = self
            .inner
            .last_beacon_addrs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&peer.node_id)
            .copied()
        {
            if ts.elapsed() < Duration::from_secs(45) {
                push_unique(bsa);
            }
        }

        // 2. Cached DB addresses (never speculatively dial our own IP on :42424, which poisons iroh).
        let my_ips: Vec<std::net::IpAddr> = self.local_addrs().into_iter().map(|s| s.ip()).collect();
        for sa in &peer.last_addrs {
            push_unique(*sa);
            if sa.port() != DEFAULT_LISTEN_PORT
                && !sa.ip().is_loopback()
                && !my_ips.contains(&sa.ip())
                && self.inner.config.enable_gateway_fallback
            {
                push_unique(SocketAddr::new(sa.ip(), DEFAULT_LISTEN_PORT));
            }
        }

        // 3. Phone hotspot default gateway fallback (desktop connected to phone's SoftAP).
        if self.inner.config.enable_gateway_fallback {
            if let Ok(gateways) = tokio::task::spawn_blocking(detect_default_gateways).await {
                for gw in gateways {
                    if !my_ips.contains(&gw) {
                        push_unique(SocketAddr::new(gw, DEFAULT_LISTEN_PORT));
                    }
                }
            }
        }

        candidates.truncate(5);

        if candidates.is_empty() {
            return Err(InboxError::Network(
                "no local/hotspot address known yet for this device".into(),
            ));
        }

        let conn = race_connect_addrs(&self.inner.endpoint, id, &peer.node_id, candidates).await?;

        if let Some(sa) = conn.paths().iter().find_map(|p| match p.remote_addr() {
            TransportAddr::Ip(sa) => Some(*sa),
            _ => None,
        }) {
            // Only persist actually verified remote SocketAddrs (never speculative :42424),
            // keeping up to 3 other known interface IPs behind `sa` for multi-NIC laptops.
            let mut merged = vec![sa];
            for existing in &peer.last_addrs {
                if *existing != sa && is_local_ip(&existing.ip()) && merged.len() < 4 {
                    merged.push(*existing);
                }
            }
            self.inner.memory_lookup.add_endpoint_info(EndpointAddr::from_parts(
                id,
                [TransportAddr::Ip(sa)],
            ));
            let _ = self.inner.db.update_peer_seen(&peer.node_id, &merged).await;
            let _ = self.inner.events.send(InboxEvent::PeerOnline {
                node_id: peer.node_id.clone(),
                display_name: peer.display_name.clone(),
            });
        }
        Ok(conn)
    }

    #[allow(dead_code)]
    fn build_endpoint_addr(&self, peer: &PeerRecord) -> Result<EndpointAddr> {
        let id = EndpointId::from_str(&peer.node_id)
            .map_err(|e| InboxError::Network(e.to_string()))?;
        let addrs = peer
            .last_addrs
            .iter()
            .copied()
            .map(TransportAddr::Ip)
            .collect::<Vec<_>>();
        Ok(EndpointAddr::from_parts(id, addrs))
    }

    pub async fn shutdown(self) -> Result<()> {
        self.inner.gc_closing.store(true, Ordering::SeqCst);
        {
            let mut tasks = self.inner.bg_tasks.lock().unwrap_or_else(|e| e.into_inner());
            for handle in tasks.drain(..) {
                handle.abort();
            }
        }
        self.inner._router.shutdown().await.ok();
        self.inner.endpoint.close().await;
        self.inner.store.shutdown().await.ok();
        self.inner.gc_shutdown.store(true, Ordering::SeqCst);
        self.inner.db.close().await;
        Ok(())
    }
}

#[derive(Clone)]
struct SyncProtocolHandler {
    config: CoreConfig,
    display_name: Arc<std::sync::RwLock<String>>,
    download_dir: Arc<std::sync::RwLock<PathBuf>>,
    auto_accept_policy: Arc<std::sync::RwLock<String>>,
    saf_export_hook: Arc<std::sync::RwLock<Option<SafExportHook>>>,
    db: Database,
    endpoint: Endpoint,
    store: FsStore,
    blob_access: BlobAccessController,
    memory_lookup: MemoryLookup,
    events: broadcast::Sender<InboxEvent>,
    active_transfer_count: Arc<AtomicUsize>,
    active_download_cancels: Arc<Mutex<HashMap<String, tokio::sync::watch::Sender<bool>>>>,
    active_pairing_nonces: Arc<Mutex<HashMap<String, i64>>>,
    pending_pair_approvals: Arc<Mutex<HashMap<String, tokio::sync::oneshot::Sender<bool>>>>,
}

impl std::fmt::Debug for SyncProtocolHandler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncProtocolHandler").finish()
    }
}

impl ProtocolHandler for SyncProtocolHandler {
    async fn accept(&self, conn: Connection) -> std::result::Result<(), AcceptError> {
        let remote_id = conn.remote_id();
        let peer_str = remote_id.to_string();
        let remote_ip: Option<SocketAddr> = conn.paths().iter().find_map(|p| match p.remote_addr() {
            TransportAddr::Ip(sa) if is_local_ip(&sa.ip()) => Some(*sa),
            _ => None,
        });
        loop {
            let (mut send, mut recv) = match conn.accept_bi().await {
                Ok(pair) => pair,
                Err(_) => return Ok(()),
            };

            let Some(frame) = read_frame(&mut recv).await.map_err(AcceptError::from_err)? else {
                continue;
            };

            match frame {
            SyncFrame::PairRequest {
                device_name,
                device_kind,
                nonce_hex,
                direct_addrs,
            } => {
                let now = Utc::now().timestamp();
                let nonce_valid = {
                    let mut map = self
                        .active_pairing_nonces
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    map.retain(|_, exp| *exp > now);
                    map.remove(&nonce_hex).is_some()
                };
                if !nonce_valid {
                    tracing::warn!(%peer_str, "rejected PairRequest with unknown/expired/reused nonce");
                    let _ = write_frame(
                        &mut send,
                        &SyncFrame::Error {
                            reason: "invalid or expired pairing ticket".into(),
                        },
                    )
                    .await;
                    let _ = send.finish();
                    let _ = send.stopped().await;
                    return Ok(());
                }

                let raw = hex::decode(&nonce_hex).map_err(AcceptError::from_err)?;
                let nonce: [u8; 16] = raw
                    .try_into()
                    .map_err(|_| AcceptError::from_err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "invalid nonce",
                    )))?;
                let mut safe_direct_addrs = direct_addrs;
                safe_direct_addrs.retain(|sa| sa.port() > 0 && is_local_ip(&sa.ip()));
                safe_direct_addrs.truncate(MAX_PAIRING_DIRECT_ADDRS);

                let sas = derive_sas_code(self.endpoint.id(), remote_id, &nonce);

                if self.config.require_pairing_approval {
                    let request_id = Ulid::new().to_string();
                    let (tx, rx) = tokio::sync::oneshot::channel::<bool>();
                    {
                        let mut pending = self
                            .pending_pair_approvals
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        pending.insert(request_id.clone(), tx);
                    }
                    let _ = self.events.send(InboxEvent::PairingApprovalRequired {
                        request_id: request_id.clone(),
                        node_id: peer_str.clone(),
                        display_name: device_name.clone(),
                        device_kind: device_kind.clone(),
                        sas: sas.clone(),
                        expires_in_secs: PAIRING_APPROVAL_TIMEOUT_SECS,
                    });

                    let approved = tokio::time::timeout(
                        Duration::from_secs(PAIRING_APPROVAL_TIMEOUT_SECS),
                        rx,
                    )
                    .await
                    .ok()
                    .and_then(|r| r.ok())
                    .unwrap_or(false);

                    {
                        let mut pending = self
                            .pending_pair_approvals
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        pending.remove(&request_id);
                    }

                    if !approved {
                        tracing::info!(%peer_str, "incoming PairRequest rejected or timed out");
                        let my_display_name = self
                            .display_name
                            .read()
                            .unwrap_or_else(|e| e.into_inner())
                            .clone();
                        let _ = write_frame(
                            &mut send,
                            &SyncFrame::PairResponse {
                                device_name: my_display_name,
                                device_kind: self.config.device_kind.as_str().to_string(),
                                sas_code: sas,
                                accepted: false,
                            },
                        )
                        .await;
                        let _ = send.finish();
                        let _ = send.stopped().await;
                        return Ok(());
                    }
                }

                let _ = self
                    .db
                    .upsert_paired_peer(&peer_str, &device_name, &device_kind, &safe_direct_addrs)
                    .await
                    .map_err(AcceptError::from_err)?;
                self.memory_lookup.add_endpoint_info(EndpointAddr::from_parts(
                    remote_id,
                    safe_direct_addrs.iter().copied().map(TransportAddr::Ip),
                ));

                let _ = self.events.send(InboxEvent::PeerPaired {
                    node_id: peer_str.clone(),
                    display_name: device_name,
                    sas: Some(sas.clone()),
                });

                let my_display_name = self
                    .display_name
                    .read()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone();
                write_frame(
                    &mut send,
                    &SyncFrame::PairResponse {
                        device_name: my_display_name,
                        device_kind: self.config.device_kind.as_str().to_string(),
                        sas_code: sas,
                        accepted: true,
                    },
                )
                .await
                .map_err(AcceptError::from_err)?;
                send.finish().map_err(AcceptError::from_err)?;
                let _ = send.stopped().await;
            }
            SyncFrame::Message {
                id,
                seq,
                kind,
                body,
                reply_to_id,
                created_at,
                attachments,
            } => {
                if !self
                    .db
                    .is_peer_trusted(&peer_str)
                    .await
                    .map_err(AcceptError::from_err)?
                {
                    let _ = write_frame(
                        &mut send,
                        &SyncFrame::Error {
                            reason: "untrusted peer".into(),
                        },
                    )
                    .await;
                    let _ = send.finish();
                    let _ = send.stopped().await;
                    return Ok(());
                }

                let safe_kind = sanitize_kind(&kind);
                let atts: Vec<AttachmentRecord> = attachments
                    .into_iter()
                    .filter_map(|a| {
                        let safe_name = sanitize_file_name(&a.file_name).ok()?;
                        Some(AttachmentRecord {
                            id: a.id,
                            message_id: id.clone(),
                            blake3_hash: a.blake3_hash,
                            file_name: safe_name,
                            mime_type: a.mime_type,
                            size_bytes: a.size_bytes,
                            local_path: None,
                            thumb_bytes: a.thumb_base64.and_then(|s| decode_thumb_base64(&s)),
                            created_at,
                        })
                    })
                    .collect();

                let urls = extract_urls(&body);
                let msg = MessageRecord {
                    id: id.clone(),
                    peer_id: peer_str.clone(),
                    sender_id: peer_str.clone(),
                    seq,
                    kind: safe_kind.clone(),
                    body,
                    reply_to_id,
                    extracted_urls: urls,
                    created_at,
                    delivery_state: "delivered".into(),
                    attachments: atts.clone(),
                };
                let inserted = self
                    .db
                    .insert_message(&msg)
                    .await
                    .map_err(AcceptError::from_err)?;
                if let Some(sa) = remote_ip {
                    // Persist only the observed remote address; connect_peer_multi probes :42424
                    // explicitly without poisoning MemoryLookup with an unverified port.
                    let merged = vec![sa];
                    self.memory_lookup.add_endpoint_info(EndpointAddr::from_parts(
                        remote_id,
                        [TransportAddr::Ip(sa)],
                    ));
                    let _ = self.db.update_peer_seen(&peer_str, &merged).await;
                } else {
                    let _ = self.db.update_peer_seen(&peer_str, &[]).await;
                }
                if let Ok(Some(p)) = self.db.get_peer(&peer_str).await {
                    let _ = self.events.send(InboxEvent::PeerOnline {
                        node_id: peer_str.clone(),
                        display_name: p.display_name,
                    });
                }
                self.db
                    .advance_peer_sync_seq_contiguous(&peer_str)
                    .await
                    .map_err(AcceptError::from_err)?;
                if inserted {
                    let _ = self.events.send(InboxEvent::MessageReceived {
                        message_id: id.clone(),
                        peer_id: peer_str.clone(),
                        kind: safe_kind,
                    });
                }

                // Trigger live auto-download only when policy allows (per-peer override wins over global; default is "off").
                let peer_policy_key = format!("peer_auto_accept:{peer_str}");
                let peer_override = self
                    .db
                    .get_setting(&peer_policy_key)
                    .await
                    .ok()
                    .flatten();
                let policy = match peer_override.as_deref() {
                    Some("off") | Some("10mb") | Some("50mb") | Some("always") => {
                        peer_override.unwrap()
                    }
                    _ => self
                        .auto_accept_policy
                        .read()
                        .unwrap_or_else(|e| e.into_inner())
                        .clone(),
                };
                let (auto_enabled, max_bytes) = parse_auto_accept_policy(&policy);
                if inserted && auto_enabled {
                    for att in atts {
                        if let Some(max) = max_bytes {
                            if att.size_bytes > max {
                                continue;
                            }
                        }
                        let db = self.db.clone();
                        let store = self.store.clone();
                        let endpoint = self.endpoint.clone();
                        let dl_dir = self
                            .download_dir
                            .read()
                            .unwrap_or_else(|e| e.into_inner())
                            .clone();
                        let preview_cache_dir = self.config.preview_cache_dir();
                        let saf_hook = self
                            .saf_export_hook
                            .read()
                            .unwrap_or_else(|e| e.into_inner())
                            .clone();
                        let events = self.events.clone();
                        let active_count = self.active_transfer_count.clone();
                        let cancels = self.active_download_cancels.clone();
                        let pid = peer_str.clone();
                        tokio::spawn(async move {
                            if let Err(err) = download_attachment_inner(
                                &dl_dir,
                                Some(&preview_cache_dir),
                                saf_hook.as_ref(),
                                &db,
                                &store,
                                &endpoint,
                                &events,
                                &active_count,
                                &cancels,
                                &pid,
                                &att,
                                None,
                            )
                            .await
                            {
                                tracing::error!(%err, file = %att.file_name, "live attachment auto-download failed");
                            }
                        });
                    }
                }

                write_frame(
                    &mut send,
                    &SyncFrame::DeliveryAck {
                        seq,
                        message_id: id,
                    },
                )
                .await
                .map_err(AcceptError::from_err)?;
                send.finish().map_err(AcceptError::from_err)?;
                let _ = send.stopped().await;
            }
            SyncFrame::CursorSyncRequest { since_seq } => {
                if !self
                    .db
                    .is_peer_trusted(&peer_str)
                    .await
                    .map_err(AcceptError::from_err)?
                {
                    let _ = write_frame(
                        &mut send,
                        &SyncFrame::Error {
                            reason: "untrusted peer".into(),
                        },
                    )
                    .await;
                    let _ = send.finish();
                    let _ = send.stopped().await;
                    return Ok(());
                }
                if let Some(sa) = remote_ip {
                    let merged = vec![sa];
                    self.memory_lookup.add_endpoint_info(EndpointAddr::from_parts(
                        remote_id,
                        [TransportAddr::Ip(sa)],
                    ));
                    let _ = self.db.update_peer_seen(&peer_str, &merged).await;
                } else {
                    let _ = self.db.update_peer_seen(&peer_str, &[]).await;
                }
                if let Ok(Some(p)) = self.db.get_peer(&peer_str).await {
                    let _ = self.events.send(InboxEvent::PeerOnline {
                        node_id: peer_str.clone(),
                        display_name: p.display_name,
                    });
                }
                let local_id = self.endpoint.id().to_string();
                let missed = self
                    .db
                    .messages_since_seq(&local_id, &peer_str, since_seq)
                    .await
                    .map_err(AcceptError::from_err)?;
                for m in missed {
                    // Re-authorize any missed attachments so peer can pull them.
                    for att in &m.attachments {
                        if let Ok(h) = Hash::from_str(&att.blake3_hash) {
                            self.blob_access.authorize_peer(remote_id, h);
                        }
                    }
                    let atts = m
                        .attachments
                        .into_iter()
                        .map(|a| AttachmentMeta {
                            id: a.id,
                            blake3_hash: a.blake3_hash,
                            file_name: a.file_name,
                            mime_type: a.mime_type,
                            size_bytes: a.size_bytes,
                            thumb_base64: a.thumb_bytes.map(|b| BASE64.encode(b)),
                        })
                        .collect();
                    write_frame(
                        &mut send,
                        &SyncFrame::Message {
                            id: m.id,
                            seq: m.seq,
                            kind: m.kind,
                            body: m.body,
                            reply_to_id: m.reply_to_id,
                            created_at: m.created_at,
                            attachments: atts,
                        },
                    )
                    .await
                    .map_err(AcceptError::from_err)?;
                }
                send.finish().map_err(AcceptError::from_err)?;
                let _ = send.stopped().await;
            }
            SyncFrame::UpdateOffer {
                version_name,
                version_code,
                size_bytes,
                blake3_hash,
                abi,
                file_name,
            } => {
                if !self
                    .db
                    .is_peer_trusted(&peer_str)
                    .await
                    .map_err(AcceptError::from_err)?
                {
                    let _ = write_frame(
                        &mut send,
                        &SyncFrame::UpdateAck {
                            accepted: false,
                            reason: Some("untrusted peer".into()),
                        },
                    )
                    .await;
                    let _ = send.finish();
                    let _ = send.stopped().await;
                    return Ok(());
                }

                let safe_name = match sanitize_file_name(&file_name) {
                    Ok(n) => n,
                    Err(e) => {
                        let _ = write_frame(
                            &mut send,
                            &SyncFrame::UpdateAck {
                                accepted: false,
                                reason: Some(format!("invalid APK name: {e}")),
                            },
                        )
                        .await;
                        let _ = send.finish();
                        let _ = send.stopped().await;
                        return Ok(());
                    }
                };
                if version_code <= 0
                    || size_bytes == 0
                    || size_bytes > MAX_UPDATE_APK_BYTES
                    || !is_supported_update_abi(&abi)
                    || Hash::from_str(&blake3_hash).is_err()
                {
                    let _ = write_frame(
                        &mut send,
                        &SyncFrame::UpdateAck {
                            accepted: false,
                            reason: Some("invalid update offer metadata".into()),
                        },
                    )
                    .await;
                    let _ = send.finish();
                    let _ = send.stopped().await;
                    return Ok(());
                }

                let _ = self.events.send(InboxEvent::UpdateAvailable {
                    peer_id: peer_str.clone(),
                    version_name,
                    version_code,
                    size_bytes,
                    blake3_hash,
                    abi,
                    file_name: safe_name,
                });

                write_frame(
                    &mut send,
                    &SyncFrame::UpdateAck {
                        accepted: true,
                        reason: None,
                    },
                )
                .await
                .map_err(AcceptError::from_err)?;
                send.finish().map_err(AcceptError::from_err)?;
                let _ = send.stopped().await;
            }
            SyncFrame::Hello {
                device_name,
                device_kind: _,
                last_seen_seq: _,
            } => {
                if !self
                    .db
                    .is_peer_trusted(&peer_str)
                    .await
                    .map_err(AcceptError::from_err)?
                {
                    let _ = send.finish();
                    return Ok(());
                }
                let cleaned: String = device_name
                    .trim()
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(64)
                    .collect();
                if !cleaned.is_empty() {
                    if let Ok(Some(existing)) = self.db.get_peer(&peer_str).await {
                        if existing.display_name != cleaned {
                            let _ = self.db.rename_peer(&peer_str, &cleaned).await;
                            let _ = self.events.send(InboxEvent::PeerRenamed {
                                node_id: peer_str.clone(),
                                display_name: cleaned,
                            });
                        }
                    }
                }
                let _ = self.db.update_peer_seen(&peer_str, &[]).await;
                let _ = send.finish();
                let _ = send.stopped().await;
            }
            SyncFrame::TransferSaved {
                attachment_id,
                blake3_hash,
            } => {
                if !self
                    .db
                    .is_peer_trusted(&peer_str)
                    .await
                    .map_err(AcceptError::from_err)?
                {
                    let _ = send.finish();
                    return Ok(());
                }
                if let Ok(Some(_size)) = self
                    .db
                    .mark_transfer_saved_for_peer(&peer_str, &attachment_id, &blake3_hash)
                    .await
                {
                    let _ = self.events.send(InboxEvent::TransferSavedOnPeer {
                        peer_id: peer_str.clone(),
                        attachment_id,
                        blake3_hash,
                    });
                }
                let _ = send.finish();
                let _ = send.stopped().await;
            }
            _ => {
                let _ = self.store.blobs();
                let _ = send.finish();
            }
        }
        }
    }
}

/// Authorized-only wrapper around `iroh_blobs` provider.
/// Checks in-memory grant cache first, then falls back to SQLite so paired
/// downloads survive sender restarts and >24h offline windows.
#[derive(Clone)]
struct AuthorizedBlobsHandler {
    store: FsStore,
    db: Database,
    blob_access: BlobAccessController,
    events: broadcast::Sender<InboxEvent>,
    active_transfer_count: Arc<AtomicUsize>,
}

/// Guarantees authoritative active-count decrement AND a terminal `TransferFailed` event
/// if a serve/download future is cancelled or dropped.
struct ActiveTransferGuard {
    events: broadcast::Sender<InboxEvent>,
    active_count: Arc<AtomicUsize>,
    transfer_id: String,
    attachment_id: String,
    finished: bool,
    decremented: bool,
}

impl ActiveTransferGuard {
    fn new(
        events: broadcast::Sender<InboxEvent>,
        active_count: Arc<AtomicUsize>,
        transfer_id: String,
        attachment_id: String,
        direction: &str,
        phase: &str,
        total_bytes: u64,
    ) -> Self {
        active_count.fetch_add(1, Ordering::SeqCst);
        let _ = events.send(InboxEvent::TransferProgress {
            transfer_id: transfer_id.clone(),
            attachment_id: attachment_id.clone(),
            direction: direction.to_string(),
            phase: phase.to_string(),
            bytes_done: 0,
            total_bytes,
            speed_bps: 0,
        });
        Self {
            events,
            active_count,
            transfer_id,
            attachment_id,
            finished: false,
            decremented: false,
        }
    }

    /// Marks the transfer done and decrements the authoritative counter BEFORE
    /// the caller emits `TransferCompleted` so listeners immediately observe `0`.
    fn complete(mut self) {
        self.finished = true;
    }

    fn fail(mut self, error: String) {
        if !self.finished {
            self.finished = true;
            self.active_count.fetch_sub(1, Ordering::SeqCst);
            let _ = self.events.send(InboxEvent::TransferFailed {
                transfer_id: self.transfer_id.clone(),
                attachment_id: self.attachment_id.clone(),
                error,
            });
            self.decremented = true;
        }
    }
}

impl Drop for ActiveTransferGuard {
    fn drop(&mut self) {
        if !self.decremented {
            self.active_count.fetch_sub(1, Ordering::SeqCst);
        }
        if !self.finished {
            let _ = self.events.send(InboxEvent::TransferFailed {
                transfer_id: self.transfer_id.clone(),
                attachment_id: self.attachment_id.clone(),
                error: "transfer cancelled".into(),
            });
        }
    }
}

impl std::fmt::Debug for AuthorizedBlobsHandler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthorizedBlobsHandler").finish()
    }
}

impl ProtocolHandler for AuthorizedBlobsHandler {
    async fn accept(&self, conn: Connection) -> std::result::Result<(), AcceptError> {
        let remote_id = conn.remote_id();
        let conn_id = conn.stable_id() as u64;
        loop {
            let (send, recv) = match conn.accept_bi().await {
                Ok(pair) => pair,
                Err(e) => {
                    tracing::debug!(%remote_id, %e, "blob conn accept_bi ended");
                    return Ok(());
                }
            };
            let (provider_events, mut provider_rx) = iroh_blobs::provider::events::EventSender::channel(
                64,
                iroh_blobs::provider::events::EventMask {
                    get: iroh_blobs::provider::events::RequestMode::NotifyLog,
                    ..iroh_blobs::provider::events::EventMask::DEFAULT
                },
            );
            let mut pair = iroh_blobs::provider::StreamPair::new(
                conn_id,
                recv,
                send,
                provider_events,
            );
            let req = match pair.read_request().await {
                Ok(r) => r,
                Err(e) => {
                    tracing::error!(%remote_id, err = %format!("{e:#}"), "blob read_request failed");
                    return Err(AcceptError::from_err(e));
                }
            };

            match req {
                iroh_blobs::protocol::Request::Get(get_req) => {
                    let hash_str = get_req.hash.to_string();
                    let peer_str = remote_id.to_string();
                    let peer_trusted = self.db.is_peer_trusted(&peer_str).await.unwrap_or(false);
                    let mut authorized = if peer_trusted {
                        self.blob_access.is_authorized(&remote_id, &get_req.hash)
                    } else {
                        self.blob_access.revoke_peer(&remote_id);
                        false
                    };
                    let att_meta = if peer_trusted {
                        self.db
                            .find_attachment_for_peer_hash(&peer_str, &hash_str)
                            .await
                            .ok()
                            .flatten()
                    } else {
                        None
                    };
                    if peer_trusted && !authorized {
                        if att_meta.is_some()
                            || self
                                .db
                                .is_update_blob_authorized_for_peer(&peer_str, &hash_str)
                                .await
                                .unwrap_or(false)
                        {
                            self.blob_access.authorize_peer(remote_id, get_req.hash);
                            authorized = true;
                        }
                    }
                    if !authorized {
                        tracing::warn!(%remote_id, hash = %get_req.hash, "unauthorized blob get rejected");
                        return Err(AcceptError::from_err(std::io::Error::new(
                            std::io::ErrorKind::PermissionDenied,
                            "blob hash not authorized for peer",
                        )));
                    }
                    let is_outgoing_att = att_meta.as_ref().map(|(_, _, out)| *out).unwrap_or(false);
                    let (att_id, mut known_size) = att_meta
                        .map(|(id, sz, _)| (id, sz))
                        .unwrap_or_else(|| (hash_str.clone(), 0));
                    tracing::info!(%remote_id, hash = %get_req.hash, att_id = %att_id, "serving authorized blob get");
                    let transfer_id = Ulid::new().to_string();
                    let started = Instant::now();
                    if is_outgoing_att {
                        let _ = self
                            .db
                            .upsert_outgoing_transfer_progress(
                                &att_id,
                                &peer_str,
                                &hash_str,
                                "active",
                                0,
                                known_size,
                                None,
                            )
                            .await;
                    }
                    let guard = ActiveTransferGuard::new(
                        self.events.clone(),
                        self.active_transfer_count.clone(),
                        transfer_id.clone(),
                        att_id.clone(),
                        "send",
                        "sending",
                        known_size,
                    );

                    // Drain iroh-blobs provider events off the hot send path and emit throttled UI progress ticks.
                    let ev_tx = self.events.clone();
                    let prog_att_id = att_id.clone();
                    let prog_tid = transfer_id.clone();
                    let progress_task = tokio::spawn(async move {
                        let mut sampler = ProgressSampler::new();
                        let mut total = known_size;
                        let mut last_bytes = 0u64;
                        let mut aborted = false;
                        while let Some(msg) = provider_rx.recv().await {
                            if let iroh_blobs::provider::events::ProviderMessage::GetRequestReceivedNotify(req_msg) = msg {
                                let mut rx = req_msg.rx;
                                while let Ok(Some(update)) = rx.recv().await {
                                    match update {
                                        iroh_blobs::provider::events::RequestUpdate::Started(st) => {
                                            if st.size > 0 {
                                                total = st.size;
                                            }
                                        }
                                        iroh_blobs::provider::events::RequestUpdate::Progress(p) => {
                                            last_bytes = p.end_offset;
                                            if let Some(speed_bps) = sampler.sample(last_bytes, false) {
                                                let _ = ev_tx.send(InboxEvent::TransferProgress {
                                                    transfer_id: prog_tid.clone(),
                                                    attachment_id: prog_att_id.clone(),
                                                    direction: "send".into(),
                                                    phase: "sending".into(),
                                                    bytes_done: last_bytes,
                                                    total_bytes: total,
                                                    speed_bps,
                                                });
                                            }
                                        }
                                        iroh_blobs::provider::events::RequestUpdate::Completed(_) => {
                                            if last_bytes > total {
                                                total = last_bytes;
                                            }
                                        }
                                        iroh_blobs::provider::events::RequestUpdate::Aborted(_) => {
                                            aborted = true;
                                        }
                                    }
                                }
                            }
                        }
                        (last_bytes, total, aborted)
                    });

                    if let Err(e) =
                        iroh_blobs::provider::handle_get(pair, (*self.store).clone(), get_req).await
                    {
                        let msg = format!("{e:#}");
                        tracing::error!(%remote_id, err = %msg, "handle_get failed");
                        progress_task.abort();
                        if is_outgoing_att {
                            let _ = self
                                .db
                                .upsert_outgoing_transfer_progress(
                                    &att_id,
                                    &peer_str,
                                    &hash_str,
                                    "failed",
                                    0,
                                    known_size,
                                    Some(&msg),
                                )
                                .await;
                        }
                        guard.fail(msg);
                        return Err(AcceptError::from_err(e));
                    }
                    let (sent_bytes, observed_total, aborted) =
                        progress_task.await.unwrap_or((known_size, known_size, false));
                    if aborted {
                        if is_outgoing_att {
                            let _ = self
                                .db
                                .upsert_outgoing_transfer_progress(
                                    &att_id,
                                    &peer_str,
                                    &hash_str,
                                    "failed",
                                    sent_bytes,
                                    observed_total.max(known_size),
                                    Some("peer aborted download"),
                                )
                                .await;
                        }
                        guard.fail("peer aborted download".into());
                        return Ok(());
                    }
                    if observed_total > known_size {
                        known_size = observed_total;
                    }
                    let final_bytes = sent_bytes.max(known_size);
                    if is_outgoing_att {
                        let _ = self
                            .db
                            .upsert_outgoing_transfer_progress(
                                &att_id,
                                &peer_str,
                                &hash_str,
                                "completed",
                                final_bytes,
                                final_bytes,
                                None,
                            )
                            .await;
                    }
                    let elapsed_ms = started.elapsed().as_millis() as u64;
                    let avg_mbps = (final_bytes as f64 * 8.0)
                        / ((elapsed_ms as f64 / 1000.0).max(0.000_001) * 1_000_000.0);
                    guard.complete();
                    let _ = self.events.send(InboxEvent::TransferCompleted {
                        transfer_id,
                        attachment_id: att_id,
                        local_path: String::new(), // empty so UI clears upload progress bar without "saved" toast
                        bytes_total: final_bytes,
                        elapsed_ms,
                        avg_mbps,
                    });
                    let _ = self.events.send(InboxEvent::PeerDownloadedFile {
                        peer_id: peer_str,
                        blake3_hash: hash_str,
                    });
                    tracing::info!(%remote_id, "handle_get finished cleanly");
                }
                other => {
                    tracing::warn!(%remote_id, ?other, "rejected non-Get blob request");
                    return Err(AcceptError::from_err(std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        "push/unlisted blob requests are disabled",
                    )));
                }
            }
        }
    }
}

async fn race_connect_addrs(
    endpoint: &Endpoint,
    id: EndpointId,
    peer_id_log: &str,
    candidates: Vec<SocketAddr>,
) -> Result<Connection> {
    if candidates.is_empty() {
        return Err(InboxError::Network(
            "no local/hotspot address known yet for this device".into(),
        ));
    }
    // Race candidates in parallel with a 150 ms Happy Eyeballs stagger so a dead cached IP
    // never stalls reconnect for >1 s, while aborting losers immediately and keeping strict
    // local-only + trust guards.
    let mut set = tokio::task::JoinSet::new();
    for (idx, candidate) in candidates.into_iter().enumerate() {
        let endpoint = endpoint.clone();
        let peer_id_log = peer_id_log.to_string();
        set.spawn(async move {
            if idx > 0 {
                tokio::time::sleep(Duration::from_millis((idx as u64) * 150)).await;
            }
            let endpoint_addr = EndpointAddr::from_parts(id, [TransportAddr::Ip(candidate)]);
            match tokio::time::timeout(
                Duration::from_millis(1500),
                endpoint.connect(endpoint_addr, SYNC_ALPN),
            )
            .await
            {
                Ok(Ok(conn)) => Ok(conn),
                Ok(Err(e)) => {
                    tracing::debug!(peer = %peer_id_log, %candidate, %e, "connect candidate failed");
                    Err(e.to_string())
                }
                Err(_) => {
                    tracing::debug!(peer = %peer_id_log, %candidate, "connect candidate timed out");
                    Err(format!("timed out connecting to {candidate}"))
                }
            }
        });
    }

    let mut last_err: Option<String> = None;
    let mut connected: Option<Connection> = None;
    while let Some(res) = set.join_next().await {
        match res {
            Ok(Ok(conn)) => {
                connected = Some(conn);
                set.abort_all();
                break;
            }
            Ok(Err(e)) => {
                last_err = Some(e);
            }
            Err(join_err) => {
                last_err = Some(join_err.to_string());
            }
        }
    }

    connected.ok_or_else(|| {
        InboxError::Network(last_err.unwrap_or_else(|| "all local candidates failed".into()))
    })
}

async fn download_attachment_inner(
    download_dir: &Path,
    preview_cache_dir: Option<&Path>,
    saf_export_hook: Option<&SafExportHook>,
    db: &Database,
    store: &FsStore,
    endpoint: &Endpoint,
    events: &broadcast::Sender<InboxEvent>,
    active_count: &Arc<AtomicUsize>,
    cancels: &Arc<Mutex<HashMap<String, tokio::sync::watch::Sender<bool>>>>,
    peer_id: &str,
    att: &AttachmentRecord,
    preview_target: Option<PathBuf>,
) -> Result<PathBuf> {
    let is_preview = preview_target.is_some();
    let peer = db
        .get_peer(peer_id)
        .await?
        .ok_or_else(|| InboxError::NotFound(format!("peer {peer_id}")))?;
    check_free_space(download_dir, att.size_bytes)?;
    let remote_id =
        EndpointId::from_str(&peer.node_id).map_err(|e| InboxError::Network(e.to_string()))?;
    let hash = Hash::from_str(&att.blake3_hash)
        .map_err(|e| InboxError::Transfer(format!("invalid BLAKE3 hash: {e}")))?;

    let transfer_id = Ulid::new().to_string();
    let now = Utc::now().timestamp_millis();
    db.upsert_transfer(&TransferRecord {
        id: transfer_id.clone(),
        attachment_id: att.id.clone(),
        direction: "receive".into(),
        peer_id: peer_id.to_string(),
        blake3_hash: att.blake3_hash.clone(),
        state: "active".into(),
        bytes_done: 0,
        total_bytes: att.size_bytes,
        last_error: None,
        updated_at: now,
    })
    .await?;

    let started = Instant::now();
    let mut sampler = ProgressSampler::new();
    let active_guard = ActiveTransferGuard::new(
        events.clone(),
        active_count.clone(),
        transfer_id.clone(),
        att.id.clone(),
        "receive",
        "connecting",
        att.size_bytes,
    );
    let downloader = store.downloader(endpoint);
    let mut last_bytes = 0u64;
    let (cancel_tx, mut cancel_rx) = tokio::sync::watch::channel(false);
    cancels
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(att.id.clone(), cancel_tx);

    let mut cancelled = false;
    let stream_res = async {
        let mut dl = downloader
            .download(hash, [remote_id])
            .stream()
            .await
            .map_err(|e| InboxError::Transfer(format!("download start failed: {e}")))?;

        loop {
            let next_item = tokio::select! {
                _ = cancel_rx.changed() => {
                    if *cancel_rx.borrow() {
                        cancelled = true;
                        return Err(InboxError::Transfer("Transfer cancelled".into()));
                    }
                    continue;
                }
                item = dl.next() => item,
            };
            let Some(item) = next_item else {
                break;
            };
            match item {
                DownloadProgressItem::Progress(bytes_done) => {
                    last_bytes = bytes_done;
                    if let Some(speed_bps) = sampler.sample(bytes_done, false) {
                        let _ = events.send(InboxEvent::TransferProgress {
                            transfer_id: transfer_id.clone(),
                            attachment_id: att.id.clone(),
                            direction: "receive".into(),
                            phase: if is_preview {
                                "previewing".into()
                            } else {
                                "downloading".into()
                            },
                            bytes_done,
                            total_bytes: att.size_bytes,
                            speed_bps,
                        });
                        let _ = db
                            .update_transfer_progress(&transfer_id, "active", bytes_done, None)
                            .await;
                    }
                }
                DownloadProgressItem::Error(err) => {
                    return Err(InboxError::Transfer(format!(
                        "download stream error: {err:#}"
                    )));
                }
                DownloadProgressItem::DownloadError => {
                    return Err(InboxError::Transfer(
                        "download failed (DownloadError)".into(),
                    ));
                }
                _ => {}
            }
        }
        Ok(())
    }
    .await;

    cancels
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&att.id);

    if let Err(err) = stream_res {
        let err_msg = err.to_string();
        if cancelled {
            let _ = db
                .update_transfer_progress(&transfer_id, "cancelled", last_bytes, None)
                .await;
            active_guard.complete();
            let _ = events.send(InboxEvent::TransferCancelled {
                transfer_id,
                attachment_id: att.id.clone(),
            });
            return Err(err);
        }
        let _ = db
            .update_transfer_progress(&transfer_id, "failed", last_bytes, Some(&err_msg))
            .await;
        active_guard.fail(err_msg);
        return Err(err);
    }

    // Preview mode: export a copy into the 24h preview_cache WITHOUT setting attachments.local_path.
    if let Some(target_path) = preview_target {
        if let Some(parent) = target_path.parent() {
            fs::create_dir_all(parent)?;
        }
        if let Err(e) = store
            .blobs()
            .export_with_opts(ExportOptions {
                hash,
                target: target_path.clone(),
                mode: ExportMode::Copy,
            })
            .finish()
            .await
        {
            let err_msg = format!("preview export failed: {e:?}");
            let _ = db
                .update_transfer_progress(&transfer_id, "failed", last_bytes, Some(&err_msg))
                .await;
            active_guard.fail(err_msg.clone());
            return Err(InboxError::Transfer(err_msg));
        }
        let elapsed_ms = started.elapsed().as_millis() as u64;
        let avg_mbps = sampler.avg_mbps(att.size_bytes);
        let _ = db
            .update_transfer_progress(&transfer_id, "completed", att.size_bytes, None)
            .await;
        active_guard.complete();
        let _ = events.send(InboxEvent::TransferCompleted {
            transfer_id,
            attachment_id: att.id.clone(),
            local_path: String::new(), // empty so UI doesn't treat temp preview as permanent save
            bytes_total: att.size_bytes,
            elapsed_ms,
            avg_mbps,
        });
        return Ok(target_path);
    }

    // If an Android user-picked SAF tree URI is configured and a hook is installed,
    // export via ExportMode::Copy to a temp file so FsStore stays intact when the temp file is removed.
    let saved_tree_uri = if saf_export_hook.is_some() {
        db.get_setting("android_save_tree_uri")
            .await
            .ok()
            .flatten()
            .filter(|s| !s.trim().is_empty())
    } else {
        None
    };

    let path_str: String;
    let return_path: PathBuf;

    if let (Some(hook), Some(tree_uri)) = (saf_export_hook, saved_tree_uri) {
        let safe_name = sanitize_file_name(&att.file_name)?;
        let tmp_dir = download_dir.join(".saf_tmp");
        fs::create_dir_all(&tmp_dir)?;
        let tmp_file = tmp_dir.join(format!("{}_{}", Ulid::new(), safe_name));
        if let Err(e) = store
            .blobs()
            .export_with_opts(ExportOptions {
                hash,
                target: tmp_file.clone(),
                mode: ExportMode::Copy,
            })
            .finish()
            .await
        {
            let _ = fs::remove_file(&tmp_file);
            let err_msg = format!("export failed: {e:?}");
            let _ = db
                .update_transfer_progress(&transfer_id, "failed", last_bytes, Some(&err_msg))
                .await;
            active_guard.fail(err_msg.clone());
            return Err(InboxError::Transfer(err_msg));
        }

        let hook_res = hook(
            tmp_file.clone(),
            safe_name.clone(),
            att.mime_type.clone(),
            tree_uri,
        )
        .await;
        let _ = fs::remove_file(&tmp_file);

        match hook_res {
            Ok(content_uri) => {
                let _ = db.insert_persisted_uri(&att.id, &content_uri).await;
                return_path = PathBuf::from(&content_uri);
                path_str = content_uri;
            }
            Err(err) => {
                tracing::warn!(%err, file = %att.file_name, "SAF export failed; falling back to app Downloads");
                fs::create_dir_all(download_dir)?;
                let dest = unique_destination_path(download_dir, &att.file_name)?;
                let abs_dest = strip_windows_verbatim(&if dest.is_absolute() {
                    dest
                } else {
                    std::env::current_dir()?.join(dest)
                });
                if let Err(e2) = store
                    .blobs()
                    .export_with_opts(ExportOptions {
                        hash,
                        target: abs_dest.clone(),
                        mode: ExportMode::Copy,
                    })
                    .finish()
                    .await
                {
                    let err_msg = format!("export failed: {e2:?}");
                    let _ = db
                        .update_transfer_progress(&transfer_id, "failed", last_bytes, Some(&err_msg))
                        .await;
                    active_guard.fail(err_msg.clone());
                    return Err(InboxError::Transfer(err_msg));
                }
                path_str = abs_dest.to_string_lossy().to_string();
                return_path = abs_dest;
            }
        }
    } else {
        fs::create_dir_all(download_dir)?;
        let dest = unique_destination_path(download_dir, &att.file_name)?;
        let abs_dest = strip_windows_verbatim(&if dest.is_absolute() {
            dest
        } else {
            std::env::current_dir()?.join(dest)
        });

        let export_res = store
            .blobs()
            .export_with_opts(ExportOptions {
                hash,
                target: abs_dest.clone(),
                mode: ExportMode::TryReference,
            })
            .finish()
            .await;
        if let Err(e) = export_res {
            tracing::warn!(error = %format!("{e:?}"), "TryReference export failed; falling back to Copy");
            if let Err(e2) = store
                .blobs()
                .export_with_opts(ExportOptions {
                    hash,
                    target: abs_dest.clone(),
                    mode: ExportMode::Copy,
                })
                .finish()
                .await
            {
                let err_msg = format!("export failed: {e2:?}");
                let _ = db
                    .update_transfer_progress(&transfer_id, "failed", last_bytes, Some(&err_msg))
                    .await;
                active_guard.fail(err_msg.clone());
                return Err(InboxError::Transfer(err_msg));
            }
        }
        path_str = abs_dest.to_string_lossy().to_string();
        return_path = abs_dest;
    }

    let elapsed_ms = started.elapsed().as_millis() as u64;
    let avg_mbps = sampler.avg_mbps(att.size_bytes);

    db.update_attachment_local_path(&att.id, &path_str).await?;
    db.update_transfer_progress(&transfer_id, "completed", att.size_bytes, None)
        .await?;

    // Remove any duplicate preview copy now that the permanent file is safely stored.
    if let Some(cache_dir) = preview_cache_dir {
        if let Ok(safe_name) = sanitize_file_name(&att.file_name) {
            let prefix: String = att.blake3_hash.chars().take(12).collect();
            let cached = cache_dir.join(format!("{prefix}_{safe_name}"));
            if cached.is_file() {
                let _ = fs::remove_file(&cached);
            }
        }
    }

    // Send true "Saved" receipt strictly after permanent save (never for temporary preview or OTA APK).
    if !is_preview {
        let ep = endpoint.clone();
        let receipt_att_id = att.id.clone();
        let receipt_hash = att.blake3_hash.clone();
        let receipt_peer = peer.clone();
        tokio::spawn(async move {
            let Ok(target_id) = EndpointId::from_str(&receipt_peer.node_id) else {
                return;
            };
            let addrs: Vec<SocketAddr> = receipt_peer
                .last_addrs
                .iter()
                .copied()
                .filter(|sa| is_local_ip(&sa.ip()))
                .take(5)
                .collect();
            if let Ok(conn) =
                race_connect_addrs(&ep, target_id, &receipt_peer.node_id, addrs).await
            {
                if let Ok((mut send, _recv)) = conn.open_bi().await {
                    let _ = write_frame(
                        &mut send,
                        &SyncFrame::TransferSaved {
                            attachment_id: receipt_att_id,
                            blake3_hash: receipt_hash,
                        },
                    )
                    .await;
                    let _ = send.finish();
                    let _ = send.stopped().await;
                }
            }
        });
    }

    active_guard.complete();
    let _ = events.send(InboxEvent::TransferCompleted {
        transfer_id,
        attachment_id: att.id.clone(),
        local_path: path_str,
        bytes_total: att.size_bytes,
        elapsed_ms,
        avg_mbps,
    });

    Ok(return_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::CongestionMode;

    fn test_cfg(dir: &Path, name: &str, auto_accept: bool) -> CoreConfig {
        let mut c = CoreConfig::default_for(name);
        c.data_dir = dir.join(format!("{name}-data"));
        c.download_dir = dir.join(format!("{name}-dl"));
        c.congestion_mode = CongestionMode::Bbr3;
        c.enable_mdns = false;
        c.beacon_port = None;
        c.enable_gateway_fallback = false;
        c.auto_accept_paired = auto_accept;
        c
    }

    #[tokio::test]
    async fn rejects_unsolicited_pairing_and_delivers_live_file() {
        let tmp = tempfile::tempdir().unwrap();
        let sender = InboxService::start_with_file_key(
            test_cfg(tmp.path(), "sender", true),
            &tmp.path().join("sender.key"),
        )
        .await
        .unwrap();
        let receiver = InboxService::start_with_file_key(
            test_cfg(tmp.path(), "receiver", true),
            &tmp.path().join("receiver.key"),
        )
        .await
        .unwrap();

        // 1. Forged pairing ticket with a nonce receiver never issued MUST be rejected.
        let forged = PairingTicket::create(
            receiver.node_id(),
            "Receiver",
            "windows",
            receiver.local_addrs(),
        )
        .encode()
        .unwrap();
        assert!(sender.pair_with_ticket(&forged).await.is_err());
        assert!(!receiver
            .db()
            .is_peer_trusted(&sender.node_id().to_string())
            .await
            .unwrap());

        // 2. Real pairing ticket succeeds ONCE, and replaying the same ticket MUST fail.
        let (_, real_ticket) = receiver.create_pairing_ticket().unwrap();
        let (peer, _sas) = sender.pair_with_ticket(&real_ticket).await.unwrap();
        assert!(receiver
            .db()
            .is_peer_trusted(&sender.node_id().to_string())
            .await
            .unwrap());
        assert!(sender.pair_with_ticket(&real_ticket).await.is_err());

        // 3. Concurrent outgoing sends get distinct monotonic seqs with zero drops.
        let mut handles = Vec::new();
        for i in 0..8 {
            let s = sender.clone();
            let pid = peer.node_id.clone();
            handles.push(tokio::spawn(async move {
                s.send_text_message(&pid, format!("msg-{i}"), None).await
            }));
        }
        for h in handles {
            h.await.unwrap().unwrap();
        }
        let sent = sender
            .db()
            .list_messages(&peer.node_id, None, 20)
            .await
            .unwrap();
        assert_eq!(sent.len(), 8);

        // 4. Live incoming file triggers automatic download via SyncProtocolHandler.
        let mut rx = receiver.subscribe();
        let payload = vec![0x5Au8; 256 * 1024];
        let src_path = tmp.path().join("live-test.bin");
        fs::write(&src_path, &payload).unwrap();
        let expected_hash = blake3::hash(&payload).to_hex().to_string();

        sender
            .send_file_message(&peer.node_id, &src_path, "live send")
            .await
            .unwrap();

        let saved_path = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            loop {
                match rx.recv().await.unwrap() {
                    InboxEvent::TransferCompleted { local_path, .. } => return local_path,
                    _ => continue,
                }
            }
        })
        .await
        .expect("live auto-download did not complete in time");

        let got = fs::read(&saved_path).unwrap();
        assert_eq!(got.len(), payload.len());
        assert_eq!(blake3::hash(&got).to_hex().to_string(), expected_hash);

        // Give drop guards on async tasks a tick to finish decrementing.
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert_eq!(sender.active_transfer_count(), 0);
        assert_eq!(receiver.active_transfer_count(), 0);

        // 5. DB-backed persistent auth remains valid even if in-memory cache is cleared.
        receiver.inner.blob_access.revoke_peer(&sender.node_id());
        assert!(sender
            .db()
            .is_attachment_authorized_for_peer(
                &peer.node_id,
                &expected_hash
            )
            .await
            .unwrap());

        // 6. OTA update offer persists grant and downloads cleanly into cache updates dir.
        let fake_apk_bytes = vec![0xA5u8; 128 * 1024];
        let fake_apk = tmp.path().join("supersend-1002.apk");
        fs::write(&fake_apk, &fake_apk_bytes).unwrap();
        let expected_apk_hash = blake3::hash(&fake_apk_bytes).to_hex().to_string();

        let offered_hash = sender
            .offer_android_update(&peer.node_id, &fake_apk, "0.1.1", 1002, "arm64-v8a")
            .await
            .unwrap();
        assert_eq!(offered_hash, expected_apk_hash);

        let offered_ev = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                match rx.recv().await.unwrap() {
                    InboxEvent::UpdateAvailable {
                        version_code,
                        blake3_hash,
                        ..
                    } => return (version_code, blake3_hash),
                    _ => continue,
                }
            }
        })
        .await
        .expect("receiver did not emit UpdateAvailable");
        assert_eq!(offered_ev, (1002, expected_apk_hash.clone()));

        // Simulate sender clearing in-memory grant cache — SQLite update grant must still authorize!
        sender.inner.blob_access.revoke_peer(&receiver.node_id());
        let updates_dir = tmp.path().join("updates");
        let downloaded_apk = receiver
            .download_update_apk(&sender.node_id().to_string(), &expected_apk_hash, &updates_dir)
            .await
            .unwrap();
        assert_eq!(fs::read(&downloaded_apk).unwrap(), fake_apk_bytes);

        sender.shutdown().await.unwrap();
        receiver.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn discovery_events_fallback_and_untrusted_sync_guard() {
        let tmp = tempfile::tempdir().unwrap();
        let a = InboxService::start_with_file_key(
            test_cfg(tmp.path(), "disc-a", true),
            &tmp.path().join("disc-a.key"),
        )
        .await
        .unwrap();
        let b = InboxService::start_with_file_key(
            test_cfg(tmp.path(), "disc-b", true),
            &tmp.path().join("disc-b.key"),
        )
        .await
        .unwrap();

        // Untrusted peer present in DB MUST be rejected with UntrustedPeer by sync_with_peer.
        let b_id = b.node_id().to_string();
        sqlx::query(
            "INSERT INTO peers (node_id, display_name, device_kind, trusted, last_addrs_json, last_sync_seq, last_seen_at)
             VALUES (?, 'Untrusted', 'android', 0, '[]', 0, 0)",
        )
        .bind(&b_id)
        .execute(a.db().pool())
        .await
        .unwrap();
        assert!(matches!(
            a.sync_with_peer(&b_id).await,
            Err(InboxError::UntrustedPeer(_))
        ));

        // Pair A <-> B legitimately.
        let (_, ticket) = b.create_pairing_ticket().unwrap();
        let (peer_b, _) = a.pair_with_ticket(&ticket).await.unwrap();
        let live_addrs = b.local_addrs();
        assert!(!live_addrs.is_empty());

        // Prepend a guaranteed-dead loopback port ahead of the real address; fallback must succeed.
        let dead: SocketAddr = "127.0.0.1:1".parse().unwrap();
        let mut stale_list = vec![dead];
        stale_list.extend(live_addrs.iter().copied());
        a.db().update_peer_seen(&peer_b.node_id, &stale_list).await.unwrap();

        let diag = a.diagnose_peer(&peer_b.node_id).await.unwrap();
        assert!(diag.direct_connect_ok, "expected fallback connect to succeed: {}", diag.summary);

        // Sending text must emit MessageDelivered on A and PeerOnline on B.
        let mut rx_a = a.subscribe();
        let mut rx_b = b.subscribe();
        let msg = a.send_text_message(&peer_b.node_id, "hi", None).await.unwrap();

        let delivered = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                match rx_a.recv().await.unwrap() {
                    InboxEvent::MessageDelivered { message_id, peer_id }
                        if message_id == msg.id && peer_id == peer_b.node_id =>
                    {
                        return true;
                    }
                    _ => continue,
                }
            }
        })
        .await
        .expect("sender did not emit MessageDelivered");
        assert!(delivered);

        let peer_online = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                match rx_b.recv().await.unwrap() {
                    InboxEvent::PeerOnline { node_id, .. }
                        if node_id == a.node_id().to_string() =>
                    {
                        return true;
                    }
                    _ => continue,
                }
            }
        })
        .await
        .expect("receiver did not emit PeerOnline on incoming message");
        assert!(peer_online);

        a.shutdown().await.unwrap();
        b.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn download_dir_runtime_change_reset_and_saf_hook() {
        let tmp = tempfile::tempdir().unwrap();
        let sender = InboxService::start_with_file_key(
            test_cfg(tmp.path(), "dl-sender", true),
            &tmp.path().join("dl-sender.key"),
        )
        .await
        .unwrap();
        let receiver = InboxService::start_with_file_key(
            test_cfg(tmp.path(), "dl-recv", true),
            &tmp.path().join("dl-recv.key"),
        )
        .await
        .unwrap();

        // Reject relative paths without clobbering active download_dir.
        let initial = receiver.download_dir();
        assert!(receiver.set_download_dir(Path::new("relative/folder")).await.is_err());
        assert_eq!(receiver.download_dir(), initial);

        // Switch to a custom folder mid-session.
        let custom_dir = tmp.path().join("custom_downloads");
        let saved = receiver.set_download_dir(&custom_dir).await.unwrap();
        assert_eq!(saved, strip_windows_verbatim(&custom_dir));
        assert_eq!(receiver.download_dir(), saved);

        // Pair sender -> receiver.
        let (_, ticket) = receiver.create_pairing_ticket().unwrap();
        let (peer_r, _) = sender.pair_with_ticket(&ticket).await.unwrap();

        // Test staged copy cleanup on sender (Android shared_incoming behavior).
        let staging_dir = tmp.path().join("shared_incoming");
        fs::create_dir_all(&staging_dir).unwrap();
        let staged_file = staging_dir.join("hello.txt");
        let payload = b"super send custom folder test bytes";
        fs::write(&staged_file, payload).unwrap();
        let sent_msg = sender
            .send_file_message_inner(&peer_r.node_id, &staged_file, "caption", true)
            .await
            .unwrap();
        assert!(sent_msg.attachments[0].local_path.is_none(), "staged copy must clear local_path");
        assert!(!staged_file.exists(), "staged copy must be deleted after SQLite commit");

        // Wait for receiver auto-download to land inside custom_dir.
        let att_id = sent_msg.attachments[0].id.clone();
        let mut rx_r = receiver.subscribe();
        let landed_path = tokio::time::timeout(std::time::Duration::from_secs(8), async {
            loop {
                match rx_r.recv().await.unwrap() {
                    InboxEvent::TransferCompleted {
                        attachment_id,
                        local_path,
                        ..
                    } if attachment_id == att_id => {
                        return PathBuf::from(local_path);
                    }
                    _ => continue,
                }
            }
        })
        .await
        .expect("auto-download did not finish in custom_dir");
        assert!(landed_path.starts_with(&saved), "expected {landed_path:?} inside {saved:?}");
        assert_eq!(fs::read(&landed_path).unwrap(), payload);

        // Verify list_attachment_dirs, has_attachment_path, and export strips thumb_bytes.
        let dirs = receiver.db().list_attachment_dirs().await.unwrap();
        assert!(dirs.iter().any(|d| Path::new(d) == saved));
        assert!(receiver.db().has_attachment_path(&landed_path.to_string_lossy()).await.unwrap());
        let exported = receiver.db().list_all_messages_for_export().await.unwrap();
        assert!(!exported.is_empty());
        assert!(exported.iter().all(|m| m.attachments.iter().all(|a| a.thumb_bytes.is_none())));

        // Verify SAF export hook persists content:// URI and leaves FsStore intact.
        receiver.db().set_setting("android_save_tree_uri", "content://test-tree/root").await.unwrap();
        receiver.set_saf_export_hook(Arc::new(|temp_path, file_name, _mime, _tree| {
            Box::pin(async move {
                assert!(temp_path.exists(), "temp file must exist when hook runs");
                Ok(format!("content://test-tree/doc/{file_name}"))
            })
        }));
        let saf_src = tmp.path().join("saf_sample.bin");
        fs::write(&saf_src, b"saf payload").unwrap();
        let saf_msg = sender.send_file_message(&peer_r.node_id, &saf_src, "").await.unwrap();
        let saf_att_id = saf_msg.attachments[0].id.clone();
        let saf_uri = tokio::time::timeout(std::time::Duration::from_secs(8), async {
            loop {
                match rx_r.recv().await.unwrap() {
                    InboxEvent::TransferCompleted {
                        attachment_id,
                        local_path,
                        ..
                    } if attachment_id == saf_att_id => {
                        return local_path;
                    }
                    _ => continue,
                }
            }
        })
        .await
        .expect("SAF export download did not complete");
        assert!(saf_uri.starts_with("content://test-tree/doc/saf_sample.bin"));
        assert!(receiver.db().has_attachment_path(&saf_uri).await.unwrap());

        // Reset restores default download_dir.
        let reset = receiver.reset_download_dir().await.unwrap();
        assert_eq!(reset, receiver.default_download_dir());

        sender.shutdown().await.unwrap();
        receiver.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn push_message_on_conn_rejects_eof_without_ack() {
        let tmp = tempfile::tempdir().unwrap();
        let sender = InboxService::start_with_file_key(
            test_cfg(tmp.path(), "eof-sender", true),
            &tmp.path().join("eof-sender.key"),
        )
        .await
        .unwrap();

        let (eof_ep, _, _) = bind_local_only_endpoint(
            SecretKey::generate(),
            crate::config::CongestionMode::Bbr3,
            false,
            0,
        )
        .await
        .unwrap();

        #[derive(Clone, Debug)]
        struct EofHandler;
        impl ProtocolHandler for EofHandler {
            async fn accept(&self, conn: Connection) -> std::result::Result<(), AcceptError> {
                if let Ok((mut send, mut recv)) = conn.accept_bi().await {
                    let _ = read_frame(&mut recv).await;
                    let _ = send.finish();
                    let _ = send.stopped().await;
                }
                Ok(())
            }
        }
        let eof_router = Router::builder(eof_ep.clone())
            .accept(SYNC_ALPN, EofHandler)
            .spawn();
        let eof_id = eof_ep.id();
        let eof_addrs: Vec<SocketAddr> = eof_ep
            .bound_sockets()
            .into_iter()
            .map(|sa| {
                if sa.ip().is_unspecified() {
                    SocketAddr::new("127.0.0.1".parse().unwrap(), sa.port())
                } else {
                    sa
                }
            })
            .collect();

        let peer_id_str = eof_id.to_string();
        sender
            .db()
            .upsert_paired_peer(&peer_id_str, "EOF Peer", "linux", &eof_addrs)
            .await
            .unwrap();
        let peer = sender.db().get_peer(&peer_id_str).await.unwrap().unwrap();
        let mut msg = MessageRecord {
            id: Ulid::new().to_string(),
            peer_id: peer_id_str.clone(),
            sender_id: sender.node_id().to_string(),
            seq: 1,
            kind: "text".into(),
            body: "should stay queued".into(),
            reply_to_id: None,
            extracted_urls: vec![],
            created_at: Utc::now().timestamp_millis(),
            delivery_state: "queued".into(),
            attachments: vec![],
        };
        sender.db().insert_outgoing_message(&mut msg).await.unwrap();

        let conn = sender
            .inner
            .endpoint
            .connect(
                EndpointAddr::from_parts(eof_id, eof_addrs.into_iter().map(TransportAddr::Ip)),
                SYNC_ALPN,
            )
            .await
            .unwrap();
        let res = sender.push_message_on_conn(&conn, &peer, &msg).await;
        assert!(res.is_err(), "expected EOF without DeliveryAck to fail");
        let queued = sender.db().list_queued_messages(&peer_id_str, 10).await.unwrap();
        assert_eq!(queued.len(), 1, "message must remain queued after EOF");

        let _ = eof_router.shutdown().await;
        eof_ep.close().await;
        sender.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn offline_file_send_queues_preview_skips_local_path_and_thumb_works() {
        let tmp = tempfile::tempdir().unwrap();
        // Default CoreConfig::default_for must have auto_accept_paired == false (manual download).
        let default_cfg = CoreConfig::default_for("default-check");
        assert!(!default_cfg.auto_accept_paired, "auto_accept_paired must default to false");

        let sender = InboxService::start_with_file_key(
            test_cfg(tmp.path(), "off-sender", false),
            &tmp.path().join("off-sender.key"),
        )
        .await
        .unwrap();
        let recv_cfg = test_cfg(tmp.path(), "off-recv", false);
        let recv_key = tmp.path().join("off-recv.key");
        let receiver1 = InboxService::start_with_file_key(recv_cfg.clone(), &recv_key)
            .await
            .unwrap();
        let (_, ticket) = receiver1.create_pairing_ticket().unwrap();
        let (peer_r, _) = sender.pair_with_ticket(&ticket).await.unwrap();
        receiver1.shutdown().await.unwrap();

        // Create a valid small PNG so thumbnail generation is exercised end-to-end.
        let img_path = tmp.path().join("sample.png");
        let img = image::RgbImage::from_fn(400, 300, |x, y| {
            image::Rgb([(x % 256) as u8, (y % 256) as u8, 128])
        });
        img.save(&img_path).unwrap();

        // Offline send must return Ok with delivery_state == "queued" (no red error toast!).
        let sent = sender
            .send_file_message(&peer_r.node_id, &img_path, "offline pic")
            .await
            .unwrap();
        assert_eq!(sent.delivery_state, "queued");
        let thumb = sent.attachments[0].thumb_bytes.as_ref().expect("expected JPEG thumbnail");
        assert!(thumb.len() <= MAX_THUMB_OUTPUT_BYTES && thumb.starts_with(&[0xFF, 0xD8]));

        // Bring receiver online with auto-download OFF and sync manually.
        let receiver2 = InboxService::start_with_file_key(recv_cfg, &recv_key)
            .await
            .unwrap();
        let (_, ticket2) = receiver2.create_pairing_ticket().unwrap();
        let _ = sender.pair_with_ticket(&ticket2).await.unwrap();
        let _ = receiver2.sync_with_peer(&sender.node_id().to_string()).await;
        tokio::time::sleep(Duration::from_millis(600)).await;

        let recv_msgs = receiver2
            .db()
            .list_messages(&sender.node_id().to_string(), None, 20)
            .await
            .unwrap();
        let received_msg = recv_msgs.iter().find(|m| m.id == sent.id).expect("message should sync");
        let att = &received_msg.attachments[0];
        assert!(att.local_path.is_none(), "manual download mode must not auto-save to Downloads");
        assert!(att.thumb_bytes.is_some(), "thumbnail must transfer with message metadata");

        // Preview downloads into preview_cache WITHOUT setting attachments.local_path.
        let preview_path = receiver2
            .preview_attachment(&sender.node_id().to_string(), att)
            .await
            .unwrap();
        assert!(preview_path.exists());
        let after_preview = receiver2
            .db()
            .list_messages(&sender.node_id().to_string(), None, 20)
            .await
            .unwrap();
        assert!(
            after_preview
                .iter()
                .find(|m| m.id == sent.id)
                .unwrap()
                .attachments[0]
                .local_path
                .is_none(),
            "preview must NOT mark attachment as permanently downloaded"
        );
        assert!(receiver2.storage_stats().preview_cache_bytes > 0);
        assert!(receiver2.clear_preview_cache() > 0);
        assert_eq!(receiver2.storage_stats().preview_cache_bytes, 0);

        // Policy persistence & peer summaries check.
        assert_eq!(receiver2.set_auto_accept_policy("10mb").await.unwrap(), "10mb");
        assert_eq!(receiver2.auto_accept_policy(), "10mb");
        let summaries = receiver2.db().get_peer_summaries().await.unwrap();
        assert!(summaries.iter().any(|s| s.peer_id == sender.node_id().to_string() && s.last_body == "offline pic"));

        sender.shutdown().await.unwrap();
        receiver2.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn blob_gc_reclaims_deleted_message_and_keeps_live_blob() {
        let tmp = tempfile::tempdir().unwrap();
        let mut cfg = test_cfg(tmp.path(), "gc-node", false);
        cfg.gc_interval_secs = 1;
        let svc = InboxService::start_with_file_key(cfg, &tmp.path().join("gc-node.key"))
            .await
            .unwrap();

        // Import >128 KB staged files (above inline threshold so they write .data files).
        let stage_dir = tmp.path().join("shared_incoming");
        fs::create_dir_all(&stage_dir).unwrap();
        let orphan_file = stage_dir.join("orphan.bin");
        let keep_file = stage_dir.join("keep.bin");
        fs::write(&orphan_file, vec![0xABu8; 256 * 1024]).unwrap();
        fs::write(&keep_file, vec![0xCDu8; 256 * 1024]).unwrap();

        let orphan_msg = svc
            .send_file_message_inner("self", &orphan_file, "to delete", true)
            .await
            .unwrap();
        let keep_msg = svc
            .send_file_message_inner("self", &keep_file, "to keep", true)
            .await
            .unwrap();

        let orphan_hash = Hash::from_str(&orphan_msg.attachments[0].blake3_hash).unwrap();
        let keep_hash = Hash::from_str(&keep_msg.attachments[0].blake3_hash).unwrap();
        let orphan_data = svc
            .inner
            .config
            .blob_store_dir()
            .join("data")
            .join(format!("{orphan_hash}.data"));
        let keep_data = svc
            .inner
            .config
            .blob_store_dir()
            .join("data")
            .join(format!("{keep_hash}.data"));
        assert!(orphan_data.exists(), "orphan .data file should exist before GC");
        assert!(keep_data.exists(), "keep .data file should exist before GC");
        let before = svc.storage_stats().blobs_bytes;
        assert!(before >= 500 * 1024, "expected both blobs on disk, got {before}");

        // Delete orphan message; scheduled iroh-blobs GC must reclaim it.
        assert!(svc.delete_message(&orphan_msg.id).await.unwrap());
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if !svc.inner.store.blobs().has(orphan_hash).await.unwrap_or(true)
                && !orphan_data.exists()
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        assert!(
            !svc.inner.store.blobs().has(orphan_hash).await.unwrap(),
            "orphan blob must be removed after scheduled GC"
        );
        assert!(
            !orphan_data.exists(),
            "orphan .data file must be deleted from disk after scheduled GC"
        );
        assert!(
            svc.inner.store.blobs().has(keep_hash).await.unwrap(),
            "referenced blob must stay protected after GC"
        );
        assert!(keep_data.exists(), "referenced .data file must stay on disk");
        let after_gc = svc.storage_stats().blobs_bytes;
        assert!(
            after_gc < before,
            "expected blobs_bytes to shrink after GC (before={before}, after={after_gc})"
        );

        // Duplicate-referenced blob must survive deleting only one message.
        // (`staged_copy = true` removes the staging file after import, so re-create it.)
        fs::write(&keep_file, vec![0xCDu8; 256 * 1024]).unwrap();
        let keep_msg_dup = svc
            .send_file_message_inner("self", &keep_file, "dup ref", true)
            .await
            .unwrap();
        assert_eq!(keep_msg_dup.attachments[0].blake3_hash, keep_msg.attachments[0].blake3_hash);
        assert!(svc.delete_message(&keep_msg_dup.id).await.unwrap());
        tokio::time::sleep(Duration::from_millis(1600)).await;
        assert!(svc.inner.store.blobs().has(keep_hash).await.unwrap());
        assert!(keep_data.exists());

        // Deleting the last reference must reclaim its .data file on the next GC tick.
        assert!(svc.delete_message(&keep_msg.id).await.unwrap());
        let deadline2 = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline2 {
            if !svc.inner.store.blobs().has(keep_hash).await.unwrap_or(true)
                && !keep_data.exists()
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        assert!(!svc.inner.store.blobs().has(keep_hash).await.unwrap());
        assert!(!keep_data.exists(), "last-ref .data file must be deleted by GC");
        let after_all = svc.storage_stats().blobs_bytes;
        assert!(
            after_all < after_gc,
            "expected blobs_bytes to shrink after deleting last ref (after_gc={after_gc}, after_all={after_all})"
        );

        svc.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn legacy_tags_and_update_grant_gc_behavior() {
        let tmp = tempfile::tempdir().unwrap();
        let mut cfg = test_cfg(tmp.path(), "legacy-gc", false);
        cfg.gc_interval_secs = 1;
        let key_path = tmp.path().join("legacy-gc.key");

        // 1. Seed a legacy persistent auto-tag orphan AND two blobs (before InboxService starts).
        let stage_dir = tmp.path().join("stage");
        fs::create_dir_all(&stage_dir).unwrap();
        let orphan_path = stage_dir.join("legacy_orphan.bin");
        let grant1_path = stage_dir.join("update_v1.apk");
        let grant2_path = stage_dir.join("update_v2.apk");
        fs::write(&orphan_path, vec![0x11u8; 256 * 1024]).unwrap();
        fs::write(&grant1_path, vec![0x22u8; 256 * 1024]).unwrap();
        fs::write(&grant2_path, vec![0x33u8; 256 * 1024]).unwrap();

        let (orphan_hash, grant1_hash, grant2_hash) = {
            let legacy_store = FsStore::load(cfg.blob_store_dir()).await.unwrap();
            let o = legacy_store
                .blobs()
                .add_path_with_opts(AddPathOptions {
                    path: fs::canonicalize(&orphan_path).unwrap(),
                    format: BlobFormat::Raw,
                    mode: ImportMode::Copy,
                })
                .await
                .unwrap();
            let g1 = legacy_store
                .blobs()
                .add_path_with_opts(AddPathOptions {
                    path: fs::canonicalize(&grant1_path).unwrap(),
                    format: BlobFormat::Raw,
                    mode: ImportMode::Copy,
                })
                .await
                .unwrap();
            let g2 = legacy_store
                .blobs()
                .add_path_with_opts(AddPathOptions {
                    path: fs::canonicalize(&grant2_path).unwrap(),
                    format: BlobFormat::Raw,
                    mode: ImportMode::Copy,
                })
                .await
                .unwrap();
            legacy_store.shutdown().await.unwrap();
            (o.hash, g1.hash, g2.hash)
        };

        // Pre-seed DB with peer-a granted ONLY `grant1_hash` (no `attachments` row).
        {
            let db = Database::open(&cfg.db_path()).await.unwrap();
            db.upsert_paired_peer("peer-a", "Phone A", "android", &[])
                .await
                .unwrap();
            db.grant_update_blob("peer-a", &grant1_hash.to_string())
                .await
                .unwrap();
            db.close().await;
        }

        let orphan_data = cfg.blob_store_dir().join("data").join(format!("{orphan_hash}.data"));
        let grant1_data = cfg.blob_store_dir().join("data").join(format!("{grant1_hash}.data"));
        let grant2_data = cfg.blob_store_dir().join("data").join(format!("{grant2_hash}.data"));
        assert!(orphan_data.exists() && grant1_data.exists() && grant2_data.exists());

        // 2. Starting InboxService must clear legacy tags and reclaim orphan + ungranted grant2
        //    while protecting grant1 (referenced only by update_grant:peer-a:<grant1>).
        let svc = InboxService::start_with_file_key(cfg.clone(), &key_path)
            .await
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if !orphan_data.exists() && !grant2_data.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        assert!(!orphan_data.exists(), "legacy tagged orphan must be reclaimed on startup GC");
        assert!(!grant2_data.exists(), "unreferenced grant2 blob must be reclaimed on startup GC");
        assert!(grant1_data.exists(), "update_grant blob must survive startup GC");

        // 3. Re-add grant2 and supersede peer-a's grant: grant1 must now be reclaimed while grant2 survives.
        let g2_tag = svc
            .inner
            .store
            .blobs()
            .add_path_with_opts(AddPathOptions {
                path: fs::canonicalize(&grant2_path).unwrap(),
                format: BlobFormat::Raw,
                mode: ImportMode::Copy,
            })
            .temp_tag()
            .await
            .unwrap();
        svc.inner
            .db
            .grant_update_blob("peer-a", &grant2_hash.to_string())
            .await
            .unwrap();
        svc.park_committed_temp_tag(g2_tag);
        svc.inner.gc_dirty.store(true, Ordering::SeqCst);

        let deadline2 = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline2 {
            if !grant1_data.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        assert!(!grant1_data.exists(), "superseded grant1 blob must be reclaimed by GC");
        assert!(grant2_data.exists(), "new grant2 blob must survive GC");

        svc.shutdown().await.unwrap();
    }

    #[test]
    fn decode_thumb_base64_enforces_40kib_cap() {
        let ok_bytes = vec![0xABu8; MAX_INCOMING_THUMB_BYTES];
        let ok_b64 = BASE64.encode(&ok_bytes);
        assert_eq!(decode_thumb_base64(&ok_b64).unwrap().len(), MAX_INCOMING_THUMB_BYTES);

        let big_bytes = vec![0xCDu8; MAX_INCOMING_THUMB_BYTES + 1];
        let big_b64 = BASE64.encode(&big_bytes);
        assert!(decode_thumb_base64(&big_b64).is_none());
        assert!(decode_thumb_base64("").is_none());
    }

    #[test]
    fn disk_space_preflight_returns_insufficient_space() {
        let tmp = tempfile::tempdir().unwrap();
        let avail = available_disk_bytes(tmp.path()).expect("disk free space should be readable");
        assert!(avail > 0);
        let err = check_free_space(tmp.path(), u64::MAX / 2).unwrap_err();
        assert!(matches!(err, InboxError::InsufficientSpace { .. }));
        assert!(check_free_space(tmp.path(), 0).is_ok());
    }

    #[tokio::test]
    async fn pairing_approval_reject_denies_and_approve_emits_sas() {
        let tmp = tempfile::tempdir().unwrap();
        let mut recv_cfg = test_cfg(tmp.path(), "host", false);
        recv_cfg.require_pairing_approval = true;
        let host = InboxService::start_with_file_key(recv_cfg, &tmp.path().join("host.key"))
            .await
            .unwrap();
        let joiner = InboxService::start_with_file_key(
            test_cfg(tmp.path(), "joiner", false),
            &tmp.path().join("joiner.key"),
        )
        .await
        .unwrap();

        let mut rx_host = host.subscribe();

        // 1. Reject case: peer MUST NOT be trusted.
        let (_, t1) = host.create_pairing_ticket().unwrap();
        let joiner_c = joiner.clone();
        let pair_task = tokio::spawn(async move { joiner_c.pair_with_ticket(&t1).await });

        let req_id_reject = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Ok(InboxEvent::PairingApprovalRequired { request_id, sas, .. }) = rx_host.recv().await {
                    assert_eq!(sas.len(), 6);
                    return request_id;
                }
            }
        })
        .await
        .unwrap();
        assert!(host.respond_pairing_approval(&req_id_reject, false));
        assert!(pair_task.await.unwrap().is_err());
        assert!(!host
            .db()
            .is_peer_trusted(&joiner.node_id().to_string())
            .await
            .unwrap());

        // 2. Approve case: both screens receive identical 6-digit SAS and peer is trusted.
        let (_, t2) = host.create_pairing_ticket().unwrap();
        let joiner_c2 = joiner.clone();
        let pair_task2 = tokio::spawn(async move { joiner_c2.pair_with_ticket(&t2).await });

        let (req_id_ok, host_sas) = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Ok(InboxEvent::PairingApprovalRequired { request_id, sas, .. }) = rx_host.recv().await {
                    return (request_id, sas);
                }
            }
        })
        .await
        .unwrap();
        assert!(host.respond_pairing_approval(&req_id_ok, true));
        let (_peer, joiner_sas) = pair_task2.await.unwrap().unwrap();
        assert_eq!(host_sas, joiner_sas);

        let paired_sas = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Ok(InboxEvent::PeerPaired { sas, .. }) = rx_host.recv().await {
                    return sas;
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(paired_sas.as_deref(), Some(host_sas.as_str()));
        assert!(host
            .db()
            .is_peer_trusted(&joiner.node_id().to_string())
            .await
            .unwrap());

        host.shutdown().await.unwrap();
        joiner.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn unpair_and_delete_revoke_blob_access_cache() {
        let tmp = tempfile::tempdir().unwrap();
        let a = InboxService::start_with_file_key(
            test_cfg(tmp.path(), "rev-a", false),
            &tmp.path().join("rev-a.key"),
        )
        .await
        .unwrap();
        let b = InboxService::start_with_file_key(
            test_cfg(tmp.path(), "rev-b", false),
            &tmp.path().join("rev-b.key"),
        )
        .await
        .unwrap();

        let (_, ticket) = b.create_pairing_ticket().unwrap();
        let (peer_b, _) = a.pair_with_ticket(&ticket).await.unwrap();
        let b_id = b.node_id();

        let file_path = tmp.path().join("secret.bin");
        fs::write(&file_path, b"super-secret-data").unwrap();

        let msg1 = a.send_file_message(&peer_b.node_id, &file_path, "first").await.unwrap();
        let msg2 = a.send_file_message(&peer_b.node_id, &file_path, "second").await.unwrap();
        let hash = Hash::from_str(&msg1.attachments[0].blake3_hash).unwrap();
        assert!(a.inner.blob_access.is_authorized(&b_id, &hash));

        // Deleting msg1 while msg2 still references the same hash MUST keep grant alive.
        a.delete_message(&msg1.id).await.unwrap();
        assert!(a.inner.blob_access.is_authorized(&b_id, &hash));

        // Deleting msg2 removes the last reference -> grant MUST be revoked immediately.
        a.delete_message(&msg2.id).await.unwrap();
        assert!(!a.inner.blob_access.is_authorized(&b_id, &hash));

        // Unpair MUST revoke even freshly re-authorized in-memory grants.
        a.inner.blob_access.authorize_peer(b_id, hash);
        assert!(a.inner.blob_access.is_authorized(&b_id, &hash));
        a.unpair_peer(&peer_b.node_id).await.unwrap();
        assert!(!a.inner.blob_access.is_authorized(&b_id, &hash));
        assert!(!a.db().is_peer_trusted(&peer_b.node_id).await.unwrap());

        a.shutdown().await.unwrap();
        b.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn pasted_tmp_file_is_copied_cleared_and_deleted_after_commit() {
        let tmp = tempfile::tempdir().unwrap();
        let svc = InboxService::start_with_file_key(
            test_cfg(tmp.path(), "paste", false),
            &tmp.path().join("paste.key"),
        )
        .await
        .unwrap();

        let pasted_dir = svc.config().data_dir.join("pasted_tmp");
        fs::create_dir_all(&pasted_dir).unwrap();
        let pasted_file = pasted_dir.join("paste-test.png");
        fs::write(&pasted_file, b"fake-png-bytes").unwrap();

        let msg = svc.send_file_message("self", &pasted_file, "").await.unwrap();
        assert!(msg.attachments[0].local_path.is_none(), "staged paste must clear local_path");
        assert!(!pasted_file.exists(), "staged paste temp file must be deleted after commit");

        svc.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn pasted_tmp_prunes_stale_files_on_startup() {
        let tmp = tempfile::tempdir().unwrap();
        let cfg = test_cfg(tmp.path(), "paste-prune", false);
        let pasted_dir = cfg.data_dir.join("pasted_tmp");
        fs::create_dir_all(&pasted_dir).unwrap();
        let stale = pasted_dir.join("stale.png");
        let fresh = pasted_dir.join("fresh.png");
        fs::write(&stale, b"old").unwrap();
        fs::write(&fresh, b"new").unwrap();
        // Backdate stale file by 25 hours so startup pruning deletes it.
        let old_time = std::time::SystemTime::now() - Duration::from_secs(25 * 60 * 60);
        let stale_file = fs::File::options().write(true).open(&stale).unwrap();
        stale_file.set_modified(old_time).unwrap();
        drop(stale_file);

        let svc = InboxService::start_with_file_key(cfg, &tmp.path().join("paste-prune.key"))
            .await
            .unwrap();
        assert!(!stale.exists(), "stale pasted_tmp file >24h must be pruned on startup");
        assert!(fresh.exists(), "fresh pasted_tmp file must be kept");

        svc.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn transfer_saved_receipt_only_on_permanent_save_and_upload_progress_fires() {
        let tmp = tempfile::tempdir().unwrap();
        let sender = InboxService::start_with_file_key(
            test_cfg(tmp.path(), "ts-sender", false),
            &tmp.path().join("ts-sender.key"),
        )
        .await
        .unwrap();
        let receiver = InboxService::start_with_file_key(
            test_cfg(tmp.path(), "ts-recv", false),
            &tmp.path().join("ts-recv.key"),
        )
        .await
        .unwrap();

        let (_, ticket) = receiver.create_pairing_ticket().unwrap();
        let (peer_r, _) = sender.pair_with_ticket(&ticket).await.unwrap();
        let sender_id = sender.node_id().to_string();

        let payload = vec![0x77u8; 512 * 1024];
        let file_path = tmp.path().join("receipt-test.bin");
        fs::write(&file_path, &payload).unwrap();

        let mut rx_sender = sender.subscribe();
        let msg = sender
            .send_file_message_with_reply(&peer_r.node_id, &file_path, "with receipt", Some("orig-1".into()))
            .await
            .unwrap();
        assert_eq!(msg.reply_to_id.as_deref(), Some("orig-1"));
        let att = msg.attachments[0].clone();

        // Wait for receiver to receive metadata.
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let msgs = receiver.db().list_messages(&sender_id, None, 10).await.unwrap();
            if msgs.iter().any(|m| m.id == msg.id) {
                break;
            }
            assert!(Instant::now() < deadline, "receiver did not get message metadata");
            tokio::time::sleep(Duration::from_millis(40)).await;
        }

        // 1. Preview MUST NOT emit TransferSavedOnPeer or mark transfer "saved".
        let preview_path = receiver.preview_attachment(&sender_id, &att).await.unwrap();
        assert!(preview_path.exists());
        tokio::time::sleep(Duration::from_millis(250)).await;
        assert!(
            receiver
                .db()
                .list_saved_attachment_ids(&peer_r.node_id)
                .await
                .unwrap()
                .is_empty()
        );
        assert!(
            sender
                .db()
                .list_saved_attachment_ids(&peer_r.node_id)
                .await
                .unwrap()
                .is_empty(),
            "preview MUST NOT mark sender transfer as saved"
        );

        // Drain events and assert preview emitted real upload TransferProgress (att.id + size_bytes)
        // and NEVER emitted TransferSavedOnPeer.
        let mut saw_upload_progress = false;
        while let Ok(ev) = rx_sender.try_recv() {
            match ev {
                InboxEvent::TransferProgress {
                    attachment_id,
                    direction,
                    total_bytes,
                    ..
                } if attachment_id == att.id && direction == "send" => {
                    assert_eq!(total_bytes, payload.len() as u64);
                    saw_upload_progress = true;
                }
                InboxEvent::TransferSavedOnPeer { .. } => {
                    panic!("preview MUST NOT trigger TransferSavedOnPeer");
                }
                _ => {}
            }
        }
        assert!(
            saw_upload_progress,
            "sender must emit TransferProgress with real attachment_id and size when bytes transfer"
        );

        // 2. Spoofed TransferSaved for wrong attachment_id/hash MUST NOT mark saved.
        assert!(
            sender
                .db()
                .mark_transfer_saved_for_peer(&peer_r.node_id, "wrong-id", &att.blake3_hash)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            sender
                .db()
                .mark_transfer_saved_for_peer(&sender_id, &att.id, &att.blake3_hash)
                .await
                .unwrap()
                .is_none()
        );

        // 3. Permanent download MUST emit TransferSavedOnPeer and remove the duplicate preview copy.
        let saved_path = receiver.download_attachment(&sender_id, &att).await.unwrap();
        assert!(saved_path.exists());
        assert!(!preview_path.exists(), "preview copy should be removed after permanent save");

        let mut saw_saved_receipt = false;
        let receipt_deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < receipt_deadline && !saw_saved_receipt {
            if let Ok(Ok(ev)) = tokio::time::timeout(Duration::from_millis(200), rx_sender.recv()).await {
                if let InboxEvent::TransferSavedOnPeer {
                    peer_id,
                    attachment_id,
                    blake3_hash,
                } = ev
                {
                    if peer_id == peer_r.node_id
                        && attachment_id == att.id
                        && blake3_hash == att.blake3_hash
                    {
                        saw_saved_receipt = true;
                    }
                }
            }
        }
        assert!(saw_saved_receipt, "sender must emit TransferSavedOnPeer after permanent save");
        assert!(
            sender
                .db()
                .list_saved_attachment_ids(&peer_r.node_id)
                .await
                .unwrap()
                .contains(&att.id),
            "outgoing transfer must be persisted as 'saved'"
        );

        // 4. OTA APK download MUST NOT trigger TransferSavedOnPeer and MUST enforce free-space preflight.
        let apk_path = tmp.path().join("ota.apk");
        fs::write(&apk_path, vec![0x33u8; 32 * 1024]).unwrap();
        let apk_hash = sender
            .offer_android_update(&peer_r.node_id, &apk_path, "1.0.2", 1020, "arm64-v8a")
            .await
            .unwrap();
        let updates_dir = tmp.path().join("ota_updates");
        let space_err = receiver
            .download_update_apk_with_size(&sender_id, &apk_hash, &updates_dir, Some(u64::MAX / 2))
            .await
            .unwrap_err();
        assert!(matches!(space_err, InboxError::InsufficientSpace { .. }));
        let dl_apk = receiver
            .download_update_apk_with_size(&sender_id, &apk_hash, &updates_dir, Some(32 * 1024))
            .await
            .unwrap();
        assert!(dl_apk.exists());
        tokio::time::sleep(Duration::from_millis(200)).await;
        while let Ok(ev) = rx_sender.try_recv() {
            assert!(
                !matches!(ev, InboxEvent::TransferSavedOnPeer { .. }),
                "OTA APK download MUST NOT trigger TransferSavedOnPeer"
            );
        }

        sender.shutdown().await.unwrap();
        receiver.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn hello_rename_sync_and_pending_ota_reoffer_on_reconnect() {
        let tmp = tempfile::tempdir().unwrap();
        let a = InboxService::start_with_file_key(
            test_cfg(tmp.path(), "hl-a", false),
            &tmp.path().join("hl-a.key"),
        )
        .await
        .unwrap();
        let b_cfg = test_cfg(tmp.path(), "hl-b", false);
        let b_key = tmp.path().join("hl-b.key");
        let b1 = InboxService::start_with_file_key(b_cfg.clone(), &b_key)
            .await
            .unwrap();

        let (_, ticket) = b1.create_pairing_ticket().unwrap();
        let (peer_b, _) = a.pair_with_ticket(&ticket).await.unwrap();
        let a_id = a.node_id().to_string();

        // 1. Rename A while B is online -> B must update A's display_name via SyncFrame::Hello.
        let mut rx_b = b1.subscribe();
        a.set_display_name("Workstation Pro").await.unwrap();
        let renamed_ev = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Ok(InboxEvent::PeerRenamed { node_id, display_name }) = rx_b.recv().await {
                    if node_id == a_id {
                        return display_name;
                    }
                }
            }
        })
        .await
        .expect("B did not receive PeerRenamed from Hello");
        assert_eq!(renamed_ev, "Workstation Pro");
        assert_eq!(
            b1.db().get_peer(&a_id).await.unwrap().unwrap().display_name,
            "Workstation Pro"
        );

        // 2. Offer OTA APK while B is offline -> offer must persist and auto-re-offer on reconnect.
        b1.shutdown().await.unwrap();
        let apk_path = tmp.path().join("pending.apk");
        fs::write(&apk_path, vec![0x55u8; 24 * 1024]).unwrap();
        assert!(a
            .offer_android_update(&peer_b.node_id, &apk_path, "1.0.9", 1099, "arm64-v8a")
            .await
            .is_err());
        assert!(a
            .db()
            .get_setting(&format!("pending_ota_offer:{}", peer_b.node_id))
            .await
            .unwrap()
            .is_some());

        let b2 = InboxService::start_with_file_key(b_cfg, &b_key)
            .await
            .unwrap();
        let mut rx_b2 = b2.subscribe();
        a.db().update_peer_seen(&peer_b.node_id, &b2.local_addrs()).await.unwrap();
        let _ = a.sync_with_peer(&peer_b.node_id).await.unwrap();
        let got_ota = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Ok(InboxEvent::UpdateAvailable { version_code, .. }) = rx_b2.recv().await {
                    return version_code;
                }
            }
        })
        .await
        .expect("B2 did not receive persisted pending OTA offer on reconnect");
        assert_eq!(got_ota, 1099);
        assert!(a
            .db()
            .get_setting(&format!("pending_ota_offer:{}", peer_b.node_id))
            .await
            .unwrap()
            .is_none());

        a.shutdown().await.unwrap();
        b2.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn happy_eyeballs_connects_past_dead_candidate_fast() {
        let tmp = tempfile::tempdir().unwrap();
        let a = InboxService::start_with_file_key(
            test_cfg(tmp.path(), "he-a", false),
            &tmp.path().join("he-a.key"),
        )
        .await
        .unwrap();
        let b = InboxService::start_with_file_key(
            test_cfg(tmp.path(), "he-b", false),
            &tmp.path().join("he-b.key"),
        )
        .await
        .unwrap();
        let (_, ticket) = b.create_pairing_ticket().unwrap();
        let (peer_b, _) = a.pair_with_ticket(&ticket).await.unwrap();

        // Prepend two unroutable/dead loopback ports ahead of B's real address.
        let mut addrs = vec![
            "127.0.0.1:1".parse().unwrap(),
            "127.0.0.1:2".parse().unwrap(),
        ];
        addrs.extend(b.local_addrs());
        a.db().update_peer_seen(&peer_b.node_id, &addrs).await.unwrap();
        let peer_rec = a.db().get_peer(&peer_b.node_id).await.unwrap().unwrap();

        let t0 = Instant::now();
        let conn = a.connect_peer_multi(&peer_rec).await.unwrap();
        let elapsed = t0.elapsed();
        assert!(
            elapsed < Duration::from_millis(950),
            "Happy Eyeballs should race past 2 dead candidates in <950ms, took {elapsed:?}"
        );
        conn.close(0u32.into(), b"done");

        a.shutdown().await.unwrap();
        b.shutdown().await.unwrap();
    }

    #[test]
    fn generate_image_thumbnail_applies_exif_orientation() {
        let tmp = tempfile::tempdir().unwrap();
        let img = image::RgbImage::from_pixel(400, 200, image::Rgb([220, 40, 60]));
        let mut raw_jpeg = Vec::new();
        {
            let mut cur = std::io::Cursor::new(&mut raw_jpeg);
            image::DynamicImage::ImageRgb8(img)
                .write_to(&mut cur, image::ImageFormat::Jpeg)
                .unwrap();
        }
        assert_eq!(&raw_jpeg[0..2], &[0xFF, 0xD8], "valid JPEG SOI");

        // Minimal little-endian TIFF/EXIF APP1 segment with Orientation (0x0112) = 6 (Rotate 90 CW).
        let mut app1 = Vec::new();
        app1.extend_from_slice(&[0xFF, 0xE1]); // APP1 marker
        let tiff: [u8; 26] = [
            b'I', b'I', 0x2A, 0x00, // little-endian TIFF header
            0x08, 0x00, 0x00, 0x00, // IFD0 offset = 8
            0x01, 0x00, // 1 entry
            0x12, 0x01, // Tag: Orientation (0x0112)
            0x03, 0x00, // Type: SHORT (3)
            0x01, 0x00, 0x00, 0x00, // Count: 1
            0x06, 0x00, 0x00, 0x00, // Value: 6 (90° CW)
            0x00, 0x00, 0x00, 0x00, // Next IFD offset = 0
        ];
        let payload_len = (2 + 6 + tiff.len()) as u16;
        app1.extend_from_slice(&payload_len.to_be_bytes());
        app1.extend_from_slice(b"Exif\0\0");
        app1.extend_from_slice(&tiff);

        let mut rotated_jpeg = Vec::with_capacity(raw_jpeg.len() + app1.len());
        rotated_jpeg.extend_from_slice(&raw_jpeg[0..2]);
        rotated_jpeg.extend_from_slice(&app1);
        rotated_jpeg.extend_from_slice(&raw_jpeg[2..]);

        let jpeg_path = tmp.path().join("rotated.jpg");
        fs::write(&jpeg_path, &rotated_jpeg).unwrap();

        let thumb_bytes =
            generate_image_thumbnail(&jpeg_path, "image/jpeg").expect("thumbnail generated");
        let thumb_img = image::load_from_memory(&thumb_bytes).expect("decode thumb jpeg");
        assert_eq!(
            (thumb_img.width(), thumb_img.height()),
            (160, 320),
            "EXIF Orientation=6 must rotate 400x200 image into 160x320 portrait thumbnail"
        );
    }

    #[tokio::test]
    async fn saved_transfer_state_survives_subsequent_progress_updates_and_rejected_ota_clears() {
        let tmp = tempfile::tempdir().unwrap();
        let a = InboxService::start_with_file_key(
            test_cfg(tmp.path(), "sv-a", false),
            &tmp.path().join("sv-a.key"),
        )
        .await
        .unwrap();
        let b = InboxService::start_with_file_key(
            test_cfg(tmp.path(), "sv-b", false),
            &tmp.path().join("sv-b.key"),
        )
        .await
        .unwrap();
        let (_, ticket) = b.create_pairing_ticket().unwrap();
        let (peer_b, _) = a.pair_with_ticket(&ticket).await.unwrap();

        let file_path = tmp.path().join("keep-saved.bin");
        fs::write(&file_path, vec![0x42u8; 8 * 1024]).unwrap();
        let msg = a
            .send_file_message(&peer_b.node_id, &file_path, "test")
            .await
            .unwrap();
        let att = &msg.attachments[0];

        assert!(a
            .db()
            .mark_transfer_saved_for_peer(&peer_b.node_id, &att.id, &att.blake3_hash)
            .await
            .unwrap()
            .is_some());

        // Subsequent re-open/re-download progress ticks MUST NOT downgrade 'saved'.
        for st in ["active", "completed", "failed"] {
            a.db()
                .upsert_outgoing_transfer_progress(
                    &att.id,
                    &peer_b.node_id,
                    &att.blake3_hash,
                    st,
                    1024,
                    att.size_bytes,
                    Some("transient"),
                )
                .await
                .unwrap();
            assert!(
                a.db()
                    .list_saved_attachment_ids(&peer_b.node_id)
                    .await
                    .unwrap()
                    .contains(&att.id),
                "state={st} must not wipe 'saved' receipt"
            );
        }

        // Also verify find_attachment_for_peer_hash returns (att.id, size, is_outgoing=true)
        // for trusted peer and None for untrusted/unknown peer.
        let found = a
            .db()
            .find_attachment_for_peer_hash(&peer_b.node_id, &att.blake3_hash)
            .await
            .unwrap();
        assert_eq!(found, Some((att.id.clone(), att.size_bytes, true)));
        assert_eq!(
            a.db()
                .find_attachment_for_peer_hash("unknown-peer", &att.blake3_hash)
                .await
                .unwrap(),
            None
        );

        a.shutdown().await.unwrap();
        b.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn per_peer_auto_accept_and_folder_send_work() {
        let tmp = tempfile::tempdir().unwrap();
        let a = InboxService::start_with_file_key(
            test_cfg(tmp.path(), "g3-a", false),
            &tmp.path().join("g3-a.key"),
        )
        .await
        .unwrap();
        let b = InboxService::start_with_file_key(
            test_cfg(tmp.path(), "g3-b", false),
            &tmp.path().join("g3-b.key"),
        )
        .await
        .unwrap();
        let b_id = b.node_id().to_string();
        let a_id = a.node_id().to_string();

        // Default is inherit -> falls back to global "off".
        assert_eq!(b.get_peer_auto_accept_policy(&a_id).await.unwrap(), "inherit");
        assert_eq!(b.set_peer_auto_accept_policy(&a_id, "10mb").await.unwrap(), "10mb");
        assert_eq!(b.get_peer_auto_accept_policy(&a_id).await.unwrap(), "10mb");
        assert!(b.set_peer_auto_accept_policy(&a_id, "invalid").await.is_err());

        // Pair A and B.
        let (_, ticket) = b.create_pairing_ticket().unwrap();
        let _ = a.pair_with_ticket(&ticket).await.unwrap();

        // Folder send creates a valid zip, imports with Copy, cleans up temp zip, and delivers.
        let folder = tmp.path().join("trip_notes");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("plan.txt"), b"pack charger").unwrap();
        let msg = a
            .send_folder_message_with_reply(&b_id, &folder, "folder test", None)
            .await
            .unwrap();
        assert!(msg.attachments[0].file_name.ends_with("trip_notes.zip"));
        assert!(msg.attachments[0].local_path.is_none(), "temp zip path must be cleared");

        // Reclaim space API runs cleanly without error.
        let (_before, _after) = a.reclaim_space().await.unwrap();

        // Clear per-peer override back to inherit.
        assert_eq!(b.set_peer_auto_accept_policy(&a_id, "inherit").await.unwrap(), "inherit");
        assert_eq!(b.get_peer_auto_accept_policy(&a_id).await.unwrap(), "inherit");

        a.shutdown().await.unwrap();
        b.shutdown().await.unwrap();
    }
}

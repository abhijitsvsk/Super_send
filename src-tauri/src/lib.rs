#[cfg(target_os = "android")]
mod android_bridge;

use local_inbox_core::config::CoreConfig;
use local_inbox_core::db::messages::MessageRecord;
use local_inbox_core::db::peers::PeerRecord;
use local_inbox_core::net::hotspot::detect_default_gateways;
use local_inbox_core::security::sanitize::strip_windows_verbatim;
use local_inbox_core::transfer::progress::InboxEvent;
use local_inbox_core::transfer::service::InboxService;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::{Emitter, Manager, State};
use tauri_plugin_opener::OpenerExt;
use tokio::sync::RwLock;

#[cfg(not(target_os = "android"))]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedItem {
    pub kind: String,
    pub text: Option<String>,
    pub path: Option<String>,
    pub file_name: Option<String>,
    pub mime_type: Option<String>,
}

#[cfg(not(target_os = "android"))]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppVersionInfo {
    pub version_name: String,
    pub version_code: i64,
    pub abi: String,
    pub cert_sha256: Option<String>,
    pub updates_dir: Option<String>,
}

#[cfg(not(target_os = "android"))]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatteryStatus {
    pub power_save_mode: bool,
    pub ignoring_optimizations: bool,
    pub is_charging: bool,
}

#[cfg(target_os = "android")]
pub use android_bridge::{AppVersionInfo, BatteryStatus, SharedItem};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingUpdateOffer {
    pub peer_id: String,
    pub version_name: String,
    pub version_code: i32,
    pub size_bytes: u64,
    pub blake3_hash: String,
    pub abi: String,
    pub file_name: String,
}

#[derive(Clone)]
struct AppState {
    service: Arc<RwLock<Option<InboxService>>>,
    pending_update: Arc<RwLock<Option<PendingUpdateOffer>>>,
    minimize_to_tray: Arc<AtomicBool>,
    desktop_notifications: Arc<AtomicBool>,
    hide_notification_text: Arc<AtomicBool>,
    is_quitting: Arc<AtomicBool>,
    no_tray: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StorageSettings {
    download_dir: String,
    default_download_dir: String,
    is_custom: bool,
    is_cross_drive: bool,
    android_tree_uri: Option<String>,
    android_tree_label: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DesktopPrefs {
    minimize_to_tray: bool,
    desktop_notifications: bool,
    #[serde(default)]
    hide_notification_text: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct MessageSnippet {
    kind: String,
    body: String,
    file_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ImportChatResult {
    imported_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct OtaSidecarMetadata {
    version_name: String,
    version_code: i32,
    abi: String,
    file_name: Option<String>,
    size_bytes: Option<u64>,
}

fn suggest_default_device_name() -> String {
    if cfg!(target_os = "android") {
        return "Phone · Android".to_string();
    }
    let env_host = std::env::var("COMPUTERNAME")
        .ok()
        .or_else(|| std::env::var("HOSTNAME").ok())
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .map(|s| s.trim().chars().filter(|c| !c.is_control()).take(48).collect::<String>())
        .filter(|s| !s.is_empty());
    if let Some(host) = env_host {
        return host;
    }
    if cfg!(target_os = "windows") {
        "Laptop · Windows".to_string()
    } else if cfg!(target_os = "macos") {
        "Mac · macOS".to_string()
    } else {
        "Laptop · Linux".to_string()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ExportChatResult {
    saved: bool,
    cancelled: bool,
    count: usize,
    path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ChatExportEnvelope {
    app: String,
    version: String,
    exported_at: i64,
    device_node_id: String,
    device_name: String,
    peers: Vec<PeerRecord>,
    messages: Vec<MessageRecord>,
}

fn is_cross_drive(a: &Path, b: &Path) -> bool {
    #[cfg(windows)]
    {
        let prefix = |p: &Path| -> Option<String> {
            let s = strip_windows_verbatim(p).to_string_lossy().to_ascii_uppercase();
            if s.len() >= 2 && s.as_bytes()[1] == b':' {
                Some(s[..2].to_string())
            } else {
                None
            }
        };
        if let (Some(pa), Some(pb)) = (prefix(a), prefix(b)) {
            return pa != pb;
        }
    }
    let _ = (a, b);
    false
}

async fn build_storage_settings(
    app: &tauri::AppHandle,
    svc: &InboxService,
) -> Result<StorageSettings, String> {
    let dl = svc.download_dir();
    let default_dl = svc.default_download_dir();
    let data_dir = app
        .path()
        .app_local_data_dir()
        .unwrap_or_else(|_| svc.config().data_dir.clone());
    let android_tree_uri = svc
        .db()
        .get_setting("android_save_tree_uri")
        .await
        .ok()
        .flatten()
        .filter(|s| !s.trim().is_empty());
    let android_tree_label = svc
        .db()
        .get_setting("android_save_tree_label")
        .await
        .ok()
        .flatten()
        .filter(|s| !s.trim().is_empty());
    let is_custom = if cfg!(target_os = "android") {
        android_tree_uri.is_some()
    } else {
        dl != default_dl
    };
    Ok(StorageSettings {
        download_dir: dl.to_string_lossy().to_string(),
        default_download_dir: default_dl.to_string_lossy().to_string(),
        is_custom,
        is_cross_drive: is_cross_drive(&dl, &data_dir),
        android_tree_uri,
        android_tree_label,
    })
}

async fn verify_allowed_local_path(svc: &InboxService, raw_path: &str) -> Result<PathBuf, String> {
    if svc.db().has_attachment_path(raw_path).await.unwrap_or(false) {
        return Ok(PathBuf::from(raw_path));
    }
    let target = std::fs::canonicalize(raw_path).map_err(|e| format!("file not found: {e}"))?;
    let mut allowed_roots = vec![
        svc.download_dir(),
        svc.default_download_dir(),
        svc.config().preview_cache_dir(),
    ];
    if let Ok(dirs) = svc.db().list_attachment_dirs().await {
        allowed_roots.extend(dirs.into_iter().map(PathBuf::from));
    }
    for root in allowed_roots {
        if let Ok(canon_root) = std::fs::canonicalize(&root) {
            if target.starts_with(&canon_root) {
                return Ok(strip_windows_verbatim(&target));
            }
        }
    }
    Err("Refusing to open path outside Super Send folders".to_string())
}

fn has_cli_flag(flag: &str) -> bool {
    std::env::args().any(|a| a == flag)
}

async fn require_service(state: &AppState) -> Result<InboxService, String> {
    state
        .service
        .read()
        .await
        .clone()
        .ok_or_else(|| "Super Send engine is starting...".to_string())
}

#[derive(Serialize)]
struct DeviceInfo {
    node_id: String,
    display_name: String,
    platform: String,
    version: String,
    gateways: Vec<String>,
    local_addrs: Vec<String>,
}

#[derive(Serialize)]
struct PairResult {
    peer: PeerRecord,
    sas: String,
}

#[tauri::command]
async fn engine_ready(state: State<'_, AppState>) -> Result<bool, String> {
    Ok(state.service.read().await.is_some())
}

#[tauri::command]
async fn device_info(state: State<'_, AppState>) -> Result<DeviceInfo, String> {
    let svc = require_service(&state).await?;
    let gateways = tokio::task::spawn_blocking(detect_default_gateways)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|ip| ip.to_string())
        .collect();
    let local_addrs = svc
        .local_addrs()
        .into_iter()
        .map(|sa| sa.to_string())
        .collect();
    let platform = if cfg!(target_os = "android") {
        "android"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "other"
    };
    Ok(DeviceInfo {
        node_id: svc.node_id().to_string(),
        display_name: svc.display_name(),
        platform: platform.to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        gateways,
        local_addrs,
    })
}

#[tauri::command]
async fn rename_device(state: State<'_, AppState>, name: String) -> Result<String, String> {
    let svc = require_service(&state).await?;
    svc.set_display_name(&name).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn rename_peer(
    state: State<'_, AppState>,
    peer_id: String,
    name: String,
) -> Result<(), String> {
    let svc = require_service(&state).await?;
    svc.db()
        .rename_peer(&peer_id, &name)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn unpair_peer(state: State<'_, AppState>, peer_id: String) -> Result<(), String> {
    let svc = require_service(&state).await?;
    svc.unpair_peer(&peer_id).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn respond_pairing_approval(
    state: State<'_, AppState>,
    request_id: String,
    approved: bool,
) -> Result<bool, String> {
    let svc = require_service(&state).await?;
    Ok(svc.respond_pairing_approval(&request_id, approved))
}

#[tauri::command]
async fn is_peer_online(state: State<'_, AppState>, peer_id: String) -> Result<bool, String> {
    let svc = require_service(&state).await?;
    Ok(svc.is_peer_online(&peer_id).await)
}

#[tauri::command]
async fn poke_discovery(state: State<'_, AppState>) -> Result<(), String> {
    let svc = require_service(&state).await?;
    svc.poke_discovery();
    Ok(())
}

#[tauri::command]
async fn diagnose_peer(
    state: State<'_, AppState>,
    peer_id: String,
) -> Result<local_inbox_core::transfer::service::PeerDiagnostics, String> {
    let svc = require_service(&state).await?;
    svc.diagnose_peer(&peer_id).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_pairing_ticket(state: State<'_, AppState>) -> Result<String, String> {
    let svc = require_service(&state).await?;
    let (_, encoded) = svc.create_pairing_ticket().map_err(|e| e.to_string())?;
    Ok(encoded)
}

#[tauri::command]
async fn pair_with_ticket(state: State<'_, AppState>, ticket: String) -> Result<PairResult, String> {
    let svc = require_service(&state).await?;
    let (peer, sas) = svc.pair_with_ticket(&ticket).await.map_err(|e| e.to_string())?;
    Ok(PairResult { peer, sas })
}

#[tauri::command]
async fn list_peers(state: State<'_, AppState>) -> Result<Vec<PeerRecord>, String> {
    let svc = require_service(&state).await?;
    svc.db().list_trusted_peers().await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn list_messages(
    state: State<'_, AppState>,
    peer_id: String,
    limit: Option<i64>,
) -> Result<Vec<MessageRecord>, String> {
    let svc = require_service(&state).await?;
    svc.db()
        .list_messages(&peer_id, None, limit.unwrap_or(150))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn list_messages_tab(
    state: State<'_, AppState>,
    peer_id: String,
    tab: String,
    limit: Option<i64>,
    before_created_at: Option<i64>,
    before_id: Option<String>,
) -> Result<Vec<MessageRecord>, String> {
    let svc = require_service(&state).await?;
    svc.db()
        .list_messages_tab_before(
            &peer_id,
            &tab,
            limit.unwrap_or(150),
            before_created_at,
            before_id.as_deref(),
        )
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_message_snippet(
    state: State<'_, AppState>,
    message_id: String,
) -> Result<Option<MessageSnippet>, String> {
    let svc = require_service(&state).await?;
    svc.db()
        .get_message_snippet(&message_id)
        .await
        .map(|opt| opt.map(|(kind, body, file_name)| MessageSnippet { kind, body, file_name }))
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn list_saved_attachments(
    state: State<'_, AppState>,
    peer_id: String,
) -> Result<Vec<String>, String> {
    let svc = require_service(&state).await?;
    svc.db()
        .list_saved_attachment_ids(&peer_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn check_missing_attachments(
    state: State<'_, AppState>,
    peer_id: String,
) -> Result<Vec<String>, String> {
    let svc = require_service(&state).await?;
    if cfg!(target_os = "android") {
        return Ok(vec![]);
    }
    let rows = svc
        .db()
        .list_local_attachment_paths(&peer_id)
        .await
        .map_err(|e| e.to_string())?;
    let missing = tokio::task::spawn_blocking(move || {
        rows.into_iter()
            .filter_map(|(id, path)| {
                if !Path::new(&path).exists() {
                    Some(id)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(missing)
}

#[tauri::command]
async fn search_messages(
    state: State<'_, AppState>,
    query: String,
) -> Result<Vec<MessageRecord>, String> {
    let svc = require_service(&state).await?;
    svc.db()
        .search_messages(&query, 100)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn search_messages_tab(
    state: State<'_, AppState>,
    peer_id: String,
    query: String,
    tab: String,
    limit: Option<i64>,
) -> Result<Vec<MessageRecord>, String> {
    let svc = require_service(&state).await?;
    svc.db()
        .search_messages_tab(&peer_id, &query, &tab, limit.unwrap_or(150))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn delete_message(state: State<'_, AppState>, message_id: String) -> Result<(), String> {
    let svc = require_service(&state).await?;
    svc.delete_message(&message_id)
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn send_text(
    state: State<'_, AppState>,
    peer_id: String,
    body: String,
    reply_to_id: Option<String>,
) -> Result<MessageRecord, String> {
    let svc = require_service(&state).await?;
    svc.send_text_message(&peer_id, body, reply_to_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn send_file(
    state: State<'_, AppState>,
    peer_id: String,
    file_path: String,
    caption: String,
    reply_to_id: Option<String>,
) -> Result<MessageRecord, String> {
    let svc = require_service(&state).await?;
    svc.send_file_message_with_reply(&peer_id, &PathBuf::from(file_path), caption, reply_to_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn sync_peer(
    state: State<'_, AppState>,
    peer_id: String,
) -> Result<local_inbox_core::transfer::service::SyncResult, String> {
    let svc = require_service(&state).await?;
    svc.sync_with_peer(&peer_id).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn set_peer_addr(
    state: State<'_, AppState>,
    peer_id: String,
    addr: String,
) -> Result<(), String> {
    let svc = require_service(&state).await?;
    let parsed: std::net::SocketAddr = addr
        .trim()
        .parse()
        .map_err(|e| format!("invalid IP:port '{addr}': {e}"))?;
    svc.update_peer_addr(&peer_id, parsed)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn download_attachment(
    state: State<'_, AppState>,
    peer_id: String,
    attachment: local_inbox_core::db::messages::AttachmentRecord,
) -> Result<String, String> {
    let svc = require_service(&state).await?;
    let path = svc
        .download_attachment(&peer_id, &attachment)
        .await
        .map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().to_string())
}

#[tauri::command]
async fn preview_attachment(
    state: State<'_, AppState>,
    peer_id: String,
    attachment: local_inbox_core::db::messages::AttachmentRecord,
) -> Result<String, String> {
    let svc = require_service(&state).await?;
    let path = svc
        .preview_attachment(&peer_id, &attachment)
        .await
        .map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().to_string())
}

#[tauri::command]
async fn cancel_transfer(
    state: State<'_, AppState>,
    attachment_id: String,
) -> Result<bool, String> {
    let svc = require_service(&state).await?;
    Ok(svc.cancel_transfer(&attachment_id))
}

#[tauri::command]
async fn get_auto_accept_policy(state: State<'_, AppState>) -> Result<String, String> {
    let svc = require_service(&state).await?;
    Ok(svc.auto_accept_policy())
}

#[tauri::command]
async fn set_auto_accept_policy(
    state: State<'_, AppState>,
    policy: String,
) -> Result<String, String> {
    let svc = require_service(&state).await?;
    svc.set_auto_accept_policy(&policy)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_storage_stats(
    state: State<'_, AppState>,
) -> Result<local_inbox_core::transfer::service::StorageStats, String> {
    let svc = require_service(&state).await?;
    Ok(svc.storage_stats())
}

#[tauri::command]
async fn clear_preview_cache(state: State<'_, AppState>) -> Result<u64, String> {
    let svc = require_service(&state).await?;
    Ok(svc.clear_preview_cache())
}

#[tauri::command]
async fn get_peer_summaries(
    state: State<'_, AppState>,
) -> Result<Vec<local_inbox_core::db::messages::PeerChatSummary>, String> {
    let svc = require_service(&state).await?;
    svc.db()
        .get_peer_summaries()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn stage_pasted_image(
    state: State<'_, AppState>,
    bytes: Vec<u8>,
    mime_type: String,
) -> Result<String, String> {
    let svc = require_service(&state).await?;
    if bytes.is_empty() || bytes.len() > 25 * 1024 * 1024 {
        return Err("Pasted image size is invalid".to_string());
    }
    let ext = match mime_type.as_str() {
        "image/jpeg" => "jpg",
        "image/webp" => "webp",
        "image/gif" => "gif",
        _ => "png",
    };
    let dir = svc.config().data_dir.join("pasted_tmp");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("paste-{}.{ext}", ulid::Ulid::new()));
    std::fs::write(&path, &bytes).map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().to_string())
}

#[tauri::command]
async fn send_folder(
    state: State<'_, AppState>,
    peer_id: String,
    folder_path: String,
    caption: String,
    reply_to_id: Option<String>,
) -> Result<MessageRecord, String> {
    let svc = require_service(&state).await?;
    svc.send_folder_message_with_reply(&peer_id, &PathBuf::from(folder_path), caption, reply_to_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_peer_auto_accept_policy(
    state: State<'_, AppState>,
    peer_id: String,
) -> Result<String, String> {
    let svc = require_service(&state).await?;
    svc.get_peer_auto_accept_policy(&peer_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn set_peer_auto_accept_policy(
    state: State<'_, AppState>,
    peer_id: String,
    policy: String,
) -> Result<String, String> {
    let svc = require_service(&state).await?;
    svc.set_peer_auto_accept_policy(&peer_id, &policy)
        .await
        .map_err(|e| e.to_string())
}

#[derive(Debug, Clone, Serialize)]
struct ReclaimSpaceResult {
    before: local_inbox_core::transfer::service::StorageStats,
    after: local_inbox_core::transfer::service::StorageStats,
    reclaimed_bytes: u64,
}

#[tauri::command]
async fn reclaim_space(state: State<'_, AppState>) -> Result<ReclaimSpaceResult, String> {
    let svc = require_service(&state).await?;
    let (before, after) = svc.reclaim_space().await.map_err(|e| e.to_string())?;
    let before_total = before.blobs_bytes.saturating_add(before.preview_cache_bytes);
    let after_total = after.blobs_bytes.saturating_add(after.preview_cache_bytes);
    Ok(ReclaimSpaceResult {
        before,
        after,
        reclaimed_bytes: before_total.saturating_sub(after_total),
    })
}

#[cfg(target_os = "linux")]
fn parse_file_uri_list(raw: &str) -> Vec<String> {
    fn percent_decode(s: &str) -> String {
        let bytes = s.as_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%' && i + 2 < bytes.len() {
                if let (Some(h), Some(l)) = (
                    (bytes[i + 1] as char).to_digit(16),
                    (bytes[i + 2] as char).to_digit(16),
                ) {
                    out.push((h * 16 + l) as u8);
                    i += 3;
                    continue;
                }
            }
            out.push(bytes[i]);
            i += 1;
        }
        String::from_utf8_lossy(&out).to_string()
    }
    raw.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| l.strip_prefix("file://"))
        .map(|p| {
            let p = p.strip_prefix("localhost").unwrap_or(p);
            percent_decode(p)
        })
        .filter(|p| Path::new(p).is_file())
        .collect()
}

#[tauri::command]
async fn read_clipboard_files() -> Result<Vec<String>, String> {
    #[cfg(target_os = "windows")]
    {
        let paths = tokio::task::spawn_blocking(|| {
            clipboard_win::get_clipboard::<Vec<String>, _>(clipboard_win::formats::FileList)
                .unwrap_or_default()
                .into_iter()
                .filter(|p| Path::new(p).is_file())
                .collect::<Vec<_>>()
        })
        .await
        .map_err(|e| e.to_string())?;
        return Ok(paths);
    }
    #[cfg(target_os = "linux")]
    {
        let paths = tokio::task::spawn_blocking(|| {
            // Try Wayland (`wl-paste`) first, then X11 (`xclip`).
            let wayland = std::process::Command::new("wl-paste")
                .args(["--no-newline", "--type", "text/uri-list"])
                .output();
            if let Ok(out) = wayland {
                if out.status.success() {
                    let s = String::from_utf8_lossy(&out.stdout);
                    let parsed = parse_file_uri_list(&s);
                    if !parsed.is_empty() {
                        return parsed;
                    }
                }
            }
            let x11 = std::process::Command::new("xclip")
                .args(["-selection", "clipboard", "-o", "-t", "text/uri-list"])
                .output();
            if let Ok(out) = x11 {
                if out.status.success() {
                    let s = String::from_utf8_lossy(&out.stdout);
                    return parse_file_uri_list(&s);
                }
            }
            vec![]
        })
        .await
        .map_err(|e| e.to_string())?;
        return Ok(paths);
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        Ok(vec![])
    }
}

#[tauri::command]
async fn get_battery_status(app: tauri::AppHandle) -> Result<BatteryStatus, String> {
    #[cfg(target_os = "android")]
    {
        let bridge = app
            .state::<android_bridge::AndroidBridge<tauri::Wry>>()
            .inner()
            .clone();
        return bridge.get_battery_status().await;
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(BatteryStatus {
            power_save_mode: false,
            ignoring_optimizations: true,
            is_charging: false,
        })
    }
}

#[tauri::command]
async fn get_charging_sync(state: State<'_, AppState>) -> Result<bool, String> {
    let svc = require_service(&state).await?;
    let val = svc
        .db()
        .get_setting("android_charging_sync")
        .await
        .map_err(|e| e.to_string())?;
    Ok(val.as_deref() == Some("1"))
}

#[tauri::command]
async fn set_charging_sync(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<bool, String> {
    let svc = require_service(&state).await?;
    svc.db()
        .set_setting("android_charging_sync", if enabled { "1" } else { "0" })
        .await
        .map_err(|e| e.to_string())?;
    #[cfg(target_os = "android")]
    {
        let bridge = app
            .state::<android_bridge::AndroidBridge<tauri::Wry>>()
            .inner()
            .clone();
        bridge.schedule_charging_sync(enabled).await?;
    }
    #[cfg(not(target_os = "android"))]
    let _ = app;
    Ok(enabled)
}

#[tauri::command]
async fn take_pending_open_peer(app: tauri::AppHandle) -> Result<Option<String>, String> {
    #[cfg(target_os = "android")]
    {
        let bridge = app
            .state::<android_bridge::AndroidBridge<tauri::Wry>>()
            .inner()
            .clone();
        return bridge.take_pending_open_peer().await;
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(None)
    }
}

#[tauri::command]
async fn take_pending_shares(app: tauri::AppHandle) -> Result<Vec<SharedItem>, String> {
    #[cfg(target_os = "android")]
    {
        let bridge = app
            .state::<android_bridge::AndroidBridge<tauri::Wry>>()
            .inner()
            .clone();
        return bridge.take_pending_shares().await;
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(vec![])
    }
}

#[tauri::command]
async fn stage_content_uri(app: tauri::AppHandle, uri: String) -> Result<SharedItem, String> {
    #[cfg(target_os = "android")]
    {
        let bridge = app
            .state::<android_bridge::AndroidBridge<tauri::Wry>>()
            .inner()
            .clone();
        return bridge.stage_content_uri(&uri).await;
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(SharedItem {
            kind: "file".to_string(),
            text: None,
            path: Some(uri.clone()),
            file_name: PathBuf::from(&uri)
                .file_name()
                .map(|n| n.to_string_lossy().to_string()),
            mime_type: None,
        })
    }
}

#[tauri::command]
async fn list_pending_update(
    state: State<'_, AppState>,
) -> Result<Option<PendingUpdateOffer>, String> {
    Ok(state.pending_update.read().await.clone())
}

#[tauri::command]
async fn clear_pending_update(state: State<'_, AppState>) -> Result<(), String> {
    *state.pending_update.write().await = None;
    if let Ok(svc) = require_service(&state).await {
        let _ = svc.db().delete_setting("pending_incoming_update").await;
    }
    Ok(())
}

#[tauri::command]
async fn read_ota_metadata(apk_path: String) -> Result<Option<OtaSidecarMetadata>, String> {
    let p = PathBuf::from(apk_path.trim());
    if p.extension().and_then(|e| e.to_str()).map(|s| s.eq_ignore_ascii_case("apk")) != Some(true) {
        return Ok(None);
    }
    let sidecar = p.with_extension("json");
    if !sidecar.is_file() {
        return Ok(None);
    }
    let raw = std::fs::read_to_string(&sidecar).map_err(|e| e.to_string())?;
    let meta: OtaSidecarMetadata = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    Ok(Some(meta))
}

#[tauri::command]
async fn get_app_version(app: tauri::AppHandle) -> Result<AppVersionInfo, String> {
    #[cfg(target_os = "android")]
    {
        let bridge = app
            .state::<android_bridge::AndroidBridge<tauri::Wry>>()
            .inner()
            .clone();
        return bridge.get_app_version().await;
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(AppVersionInfo {
            version_name: env!("CARGO_PKG_VERSION").to_string(),
            version_code: 0,
            abi: std::env::consts::ARCH.to_string(),
            cert_sha256: None,
            updates_dir: None,
        })
    }
}

#[tauri::command]
async fn can_install_updates(app: tauri::AppHandle) -> Result<bool, String> {
    #[cfg(target_os = "android")]
    {
        let bridge = app
            .state::<android_bridge::AndroidBridge<tauri::Wry>>()
            .inner()
            .clone();
        return bridge.can_install_updates().await;
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(false)
    }
}

#[tauri::command]
async fn open_install_permission_settings(app: tauri::AppHandle) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        let bridge = app
            .state::<android_bridge::AndroidBridge<tauri::Wry>>()
            .inner()
            .clone();
        return bridge.open_install_permission_settings().await;
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(())
    }
}

#[tauri::command]
async fn offer_android_update(
    state: State<'_, AppState>,
    peer_id: String,
    apk_path: String,
    version_name: String,
    version_code: i32,
    abi: String,
) -> Result<String, String> {
    let svc = require_service(&state).await?;
    svc.offer_android_update(
        &peer_id,
        &PathBuf::from(apk_path),
        &version_name,
        version_code,
        &abi,
    )
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_storage_settings(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<StorageSettings, String> {
    let svc = require_service(&state).await?;
    build_storage_settings(&app, &svc).await
}

#[tauri::command]
async fn set_download_dir(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> Result<StorageSettings, String> {
    let svc = require_service(&state).await?;
    let saved = svc
        .set_download_dir(Path::new(&path))
        .await
        .map_err(|e| e.to_string())?;
    let _ = app.asset_protocol_scope().allow_directory(&saved, true);
    build_storage_settings(&app, &svc).await
}

#[tauri::command]
async fn reset_download_dir(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<StorageSettings, String> {
    let svc = require_service(&state).await?;
    #[cfg(target_os = "android")]
    {
        let prev = svc
            .db()
            .get_setting("android_save_tree_uri")
            .await
            .ok()
            .flatten();
        if let Some(ref uri) = prev {
            let bridge = app
                .state::<android_bridge::AndroidBridge<tauri::Wry>>()
                .inner()
                .clone();
            let _ = bridge.release_save_directory(Some(uri)).await;
        }
        let _ = svc.db().delete_setting("android_save_tree_uri").await;
        let _ = svc.db().delete_setting("android_save_tree_label").await;
    }
    let default_dir = svc.reset_download_dir().await.map_err(|e| e.to_string())?;
    let _ = app.asset_protocol_scope().allow_directory(&default_dir, true);
    build_storage_settings(&app, &svc).await
}

#[tauri::command]
async fn open_download_dir(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let svc = require_service(&state).await?;
    let dir = svc.download_dir();
    let _ = std::fs::create_dir_all(&dir);
    app.opener()
        .open_path(dir.to_string_lossy().to_string(), None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn pick_android_save_dir(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<StorageSettings, String> {
    let svc = require_service(&state).await?;
    #[cfg(target_os = "android")]
    {
        let prev = svc
            .db()
            .get_setting("android_save_tree_uri")
            .await
            .ok()
            .flatten();
        let bridge = app
            .state::<android_bridge::AndroidBridge<tauri::Wry>>()
            .inner()
            .clone();
        let picked = bridge.pick_save_directory(prev.as_deref()).await?;
        if !picked.cancelled {
            if let Some(uri) = picked.tree_uri {
                let label = picked
                    .label
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "Custom Folder".to_string());
                svc.db()
                    .set_setting("android_save_tree_uri", &uri)
                    .await
                    .map_err(|e| e.to_string())?;
                svc.db()
                    .set_setting("android_save_tree_label", &label)
                    .await
                    .map_err(|e| e.to_string())?;
            }
        }
        return build_storage_settings(&app, &svc).await;
    }
    #[cfg(not(target_os = "android"))]
    {
        build_storage_settings(&app, &svc).await
    }
}

#[tauri::command]
async fn open_received_file(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    path: String,
    mime_type: Option<String>,
) -> Result<(), String> {
    let svc = require_service(&state).await?;
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("Empty file path".to_string());
    }
    #[cfg(target_os = "android")]
    {
        if trimmed.starts_with("content://") {
            let allowed = svc
                .db()
                .has_attachment_path(trimmed)
                .await
                .unwrap_or(false);
            if !allowed {
                return Err("Refusing to open unregistered content URI".to_string());
            }
        } else {
            verify_allowed_local_path(&svc, trimmed).await?;
        }
        let bridge = app
            .state::<android_bridge::AndroidBridge<tauri::Wry>>()
            .inner()
            .clone();
        return bridge.open_saved_uri(trimmed, mime_type.as_deref()).await;
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = mime_type;
        let allowed = verify_allowed_local_path(&svc, trimmed).await?;
        app.opener()
            .open_path(allowed.to_string_lossy().to_string(), None::<&str>)
            .map_err(|e| e.to_string())
    }
}

#[tauri::command]
async fn share_received_file(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    path: String,
    mime_type: Option<String>,
) -> Result<(), String> {
    let svc = require_service(&state).await?;
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("Empty file path".to_string());
    }
    #[cfg(target_os = "android")]
    {
        if trimmed.starts_with("content://") {
            let allowed = svc
                .db()
                .has_attachment_path(trimmed)
                .await
                .unwrap_or(false);
            if !allowed {
                return Err("Refusing to share unregistered content URI".to_string());
            }
        } else {
            verify_allowed_local_path(&svc, trimmed).await?;
        }
        let bridge = app
            .state::<android_bridge::AndroidBridge<tauri::Wry>>()
            .inner()
            .clone();
        return bridge.share_saved_uri(trimmed, mime_type.as_deref()).await;
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, svc, mime_type);
        Err("Native share sheet is only supported on Android".to_string())
    }
}

#[tauri::command]
async fn reveal_received_file(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> Result<(), String> {
    let svc = require_service(&state).await?;
    #[cfg(not(target_os = "android"))]
    {
        let allowed = verify_allowed_local_path(&svc, path.trim()).await?;
        return app
            .opener()
            .reveal_item_in_dir(allowed)
            .map_err(|e| e.to_string());
    }
    #[cfg(target_os = "android")]
    {
        let _ = (app, svc, path);
        Ok(())
    }
}

#[tauri::command]
async fn get_temp_cache_size(app: tauri::AppHandle) -> Result<u64, String> {
    #[cfg(target_os = "android")]
    {
        let bridge = app
            .state::<android_bridge::AndroidBridge<tauri::Wry>>()
            .inner()
            .clone();
        return bridge.get_temp_cache_size().await;
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(0)
    }
}

#[tauri::command]
async fn clear_temp_cache(app: tauri::AppHandle) -> Result<u64, String> {
    #[cfg(target_os = "android")]
    {
        let bridge = app
            .state::<android_bridge::AndroidBridge<tauri::Wry>>()
            .inner()
            .clone();
        return bridge.clear_temp_cache().await;
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(0)
    }
}

#[tauri::command]
async fn open_battery_settings(app: tauri::AppHandle) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        let bridge = app
            .state::<android_bridge::AndroidBridge<tauri::Wry>>()
            .inner()
            .clone();
        return bridge.open_battery_settings().await;
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(())
    }
}

#[tauri::command]
async fn get_android_background_listen(state: State<'_, AppState>) -> Result<bool, String> {
    let svc = require_service(&state).await?;
    let val = svc
        .db()
        .get_setting("android_background_listen")
        .await
        .map_err(|e| e.to_string())?;
    Ok(val.as_deref() == Some("1"))
}

#[tauri::command]
async fn set_android_background_listen(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<bool, String> {
    let svc = require_service(&state).await?;
    svc.db()
        .set_setting("android_background_listen", if enabled { "1" } else { "0" })
        .await
        .map_err(|e| e.to_string())?;
    #[cfg(target_os = "android")]
    {
        let bridge = app
            .state::<android_bridge::AndroidBridge<tauri::Wry>>()
            .inner()
            .clone();
        bridge.set_background_listen(enabled).await?;
    }
    #[cfg(not(target_os = "android"))]
    let _ = app;
    Ok(enabled)
}

#[tauri::command]
async fn get_desktop_prefs(state: State<'_, AppState>) -> Result<DesktopPrefs, String> {
    Ok(DesktopPrefs {
        minimize_to_tray: state.minimize_to_tray.load(Ordering::SeqCst),
        desktop_notifications: state.desktop_notifications.load(Ordering::SeqCst),
        hide_notification_text: state.hide_notification_text.load(Ordering::SeqCst),
    })
}

#[tauri::command]
async fn set_desktop_prefs(
    state: State<'_, AppState>,
    minimize_to_tray: bool,
    desktop_notifications: bool,
    hide_notification_text: Option<bool>,
) -> Result<DesktopPrefs, String> {
    let svc = require_service(&state).await?;
    let hide = hide_notification_text
        .unwrap_or_else(|| state.hide_notification_text.load(Ordering::SeqCst));
    svc.db()
        .set_setting("minimize_to_tray", if minimize_to_tray { "1" } else { "0" })
        .await
        .map_err(|e| e.to_string())?;
    svc.db()
        .set_setting(
            "desktop_notifications",
            if desktop_notifications { "1" } else { "0" },
        )
        .await
        .map_err(|e| e.to_string())?;
    svc.db()
        .set_setting("hide_notification_text", if hide { "1" } else { "0" })
        .await
        .map_err(|e| e.to_string())?;
    state.minimize_to_tray.store(minimize_to_tray, Ordering::SeqCst);
    state
        .desktop_notifications
        .store(desktop_notifications, Ordering::SeqCst);
    state.hide_notification_text.store(hide, Ordering::SeqCst);
    Ok(DesktopPrefs {
        minimize_to_tray,
        desktop_notifications,
        hide_notification_text: hide,
    })
}

#[tauri::command]
async fn get_onboarding_done(state: State<'_, AppState>) -> Result<bool, String> {
    let svc = require_service(&state).await?;
    let val = svc
        .db()
        .get_setting("onboarding_done")
        .await
        .map_err(|e| e.to_string())?;
    Ok(val.as_deref() == Some("1"))
}

#[tauri::command]
async fn complete_onboarding(state: State<'_, AppState>) -> Result<(), String> {
    let svc = require_service(&state).await?;
    svc.db()
        .set_setting("onboarding_done", "1")
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn should_skip_onboarding_flag() -> Result<bool, String> {
    Ok(has_cli_flag("--skip-onboarding"))
}

#[tauri::command]
async fn export_chat_history(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    dest_path: Option<String>,
) -> Result<ExportChatResult, String> {
    let svc = require_service(&state).await?;
    let peers = svc
        .db()
        .list_trusted_peers()
        .await
        .map_err(|e| e.to_string())?;
    let messages = svc
        .db()
        .list_all_messages_for_export()
        .await
        .map_err(|e| e.to_string())?;
    let count = messages.len();
    let envelope = ChatExportEnvelope {
        app: "Super Send".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        exported_at: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0),
        device_node_id: svc.node_id().to_string(),
        device_name: svc.display_name(),
        peers,
        messages,
    };
    let json = serde_json::to_string_pretty(&envelope).map_err(|e| e.to_string())?;

    #[cfg(target_os = "android")]
    {
        let _ = dest_path;
        let bridge = app
            .state::<android_bridge::AndroidBridge<tauri::Wry>>()
            .inner()
            .clone();
        let res = bridge
            .export_json_document("super-send-chats.json", &json)
            .await?;
        return Ok(ExportChatResult {
            saved: res.saved,
            cancelled: res.cancelled,
            count,
            path: res.uri,
        });
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        let Some(target) = dest_path.filter(|s| !s.trim().is_empty()) else {
            return Ok(ExportChatResult {
                saved: false,
                cancelled: true,
                count,
                path: None,
            });
        };
        std::fs::write(&target, json.as_bytes()).map_err(|e| e.to_string())?;
        Ok(ExportChatResult {
            saved: true,
            cancelled: false,
            count,
            path: Some(target),
        })
    }
}

#[tauri::command]
async fn import_chat_history(
    state: State<'_, AppState>,
    src_path: String,
) -> Result<ImportChatResult, String> {
    let svc = require_service(&state).await?;
    let trimmed = src_path.trim();
    if trimmed.is_empty() {
        return Err("No backup file selected".to_string());
    }
    let raw = tokio::task::spawn_blocking({
        let p = trimmed.to_string();
        move || std::fs::read_to_string(&p)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| format!("Could not read backup file: {e}"))?;
    let envelope: ChatExportEnvelope =
        serde_json::from_str(&raw).map_err(|e| format!("Invalid backup JSON: {e}"))?;
    let imported_count = svc
        .db()
        .import_backup_data(&envelope.peers, &envelope.messages)
        .await
        .map_err(|e| e.to_string())?;
    Ok(ImportChatResult { imported_count })
}

#[tauri::command]
async fn install_pending_update(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    peer_id: String,
    blake3_hash: String,
    version_code: i64,
    expected_cert_sha256: Option<String>,
) -> Result<String, String> {
    #[cfg(target_os = "android")]
    {
        let svc = require_service(&state).await?;
        let bridge = app
            .state::<android_bridge::AndroidBridge<tauri::Wry>>()
            .inner()
            .clone();
        if !bridge.can_install_updates().await? {
            return Err("PERMISSION_REQUIRED".to_string());
        }
        let info = bridge.get_app_version().await?;
        let updates_dir = info
            .updates_dir
            .map(PathBuf::from)
            .ok_or_else(|| "Android updates cache dir unavailable".to_string())?;
        let expected_size = state
            .pending_update
            .read()
            .await
            .as_ref()
            .filter(|o| o.blake3_hash == blake3_hash)
            .map(|o| o.size_bytes);
        let apk_path = svc
            .download_update_apk_with_size(&peer_id, &blake3_hash, &updates_dir, expected_size)
            .await
            .map_err(|e| e.to_string())?;
        let path_str = apk_path.to_string_lossy().to_string();
        bridge
            .install_apk(&path_str, version_code, expected_cert_sha256.as_deref())
            .await?;
        let _ = svc.db().delete_setting("pending_incoming_update").await;
        return Ok(path_str);
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, state, peer_id, blake3_hash, version_code, expected_cert_sha256);
        Err("APK installation is only supported on Android".to_string())
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter("info,iroh_blobs::store::gc=warn")
        .try_init()
        .ok();

    let no_tray = has_cli_flag("--no-tray");
    let start_hidden = has_cli_flag("--hidden");

    let builder = tauri::Builder::default();
    #[cfg(not(target_os = "android"))]
    let builder = builder
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.unminimize();
                let _ = win.show();
                let _ = win.set_focus();
            }
            let file_args: Vec<String> = args
                .into_iter()
                .skip(1)
                .filter(|a| !a.starts_with('-') && Path::new(a).exists())
                .collect();
            if !file_args.is_empty() {
                let _ = app.emit("cli-open-files", file_args);
            }
        }))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--hidden"]),
        ))
        .plugin(tauri_plugin_notification::init());
    let builder = builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_clipboard_manager::init());
    #[cfg(target_os = "android")]
    let builder = builder
        .plugin(tauri_plugin_barcode_scanner::init())
        .plugin(android_bridge::init());

    let app_state = AppState {
        service: Arc::new(RwLock::new(None)),
        pending_update: Arc::new(RwLock::new(None)),
        minimize_to_tray: Arc::new(AtomicBool::new(true)),
        desktop_notifications: Arc::new(AtomicBool::new(true)),
        hide_notification_text: Arc::new(AtomicBool::new(false)),
        is_quitting: Arc::new(AtomicBool::new(false)),
        no_tray,
    };

    let close_state = app_state.clone();
    builder
        .manage(app_state.clone())
        .on_window_event(move |window, event| {
            #[cfg(not(target_os = "android"))]
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if !close_state.no_tray
                    && !close_state.is_quitting.load(Ordering::SeqCst)
                    && close_state.minimize_to_tray.load(Ordering::SeqCst)
                    && window.label() == "main"
                {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
            #[cfg(target_os = "android")]
            let _ = (window, event, &close_state);
        })
        .setup(move |app| {
            let handle = app.handle().clone();

            #[cfg(not(target_os = "android"))]
            {
                if start_hidden && !no_tray {
                    if let Some(win) = app.get_webview_window("main") {
                        let _ = win.hide();
                    }
                }
                if !no_tray {
                    use tauri::menu::{Menu, MenuItem};
                    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
                    let open_item = MenuItem::with_id(app, "open", "Open Super Send", true, None::<&str>)?;
                    let quit_item = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
                    let menu = Menu::with_items(app, &[&open_item, &quit_item])?;
                    let quit_flag = app_state.is_quitting.clone();
                    let quit_state = app_state.clone();
                    let mut tray_builder = TrayIconBuilder::new()
                        .tooltip("Super Send")
                        .menu(&menu)
                        .on_menu_event(move |app_h, ev| match ev.id.as_ref() {
                            "open" => {
                                if let Some(win) = app_h.get_webview_window("main") {
                                    let _ = win.unminimize();
                                    let _ = win.show();
                                    let _ = win.set_focus();
                                }
                            }
                            "quit" => {
                                quit_flag.store(true, Ordering::SeqCst);
                                let app_exit = app_h.clone();
                                let state_exit = quit_state.clone();
                                tauri::async_runtime::spawn(async move {
                                    let maybe_svc = state_exit.service.write().await.take();
                                    if let Some(svc) = maybe_svc {
                                        let _ = tokio::time::timeout(
                                            std::time::Duration::from_secs(3),
                                            svc.shutdown(),
                                        )
                                        .await;
                                    }
                                    app_exit.exit(0);
                                });
                            }
                            _ => {}
                        })
                        .on_tray_icon_event(|tray, ev| {
                            if let TrayIconEvent::Click {
                                button: MouseButton::Left,
                                button_state: MouseButtonState::Up,
                                ..
                            } = ev
                            {
                                let app_h = tray.app_handle();
                                if let Some(win) = app_h.get_webview_window("main") {
                                    let _ = win.unminimize();
                                    let _ = win.show();
                                    let _ = win.set_focus();
                                }
                            }
                        });
                    if let Some(icon) = app.default_window_icon() {
                        tray_builder = tray_builder.icon(icon.clone());
                    }
                    let _ = tray_builder.build(app)?;
                }
            }
            #[cfg(target_os = "android")]
            let _ = (start_hidden, no_tray);
            let device_name = suggest_default_device_name();
            let mut cfg = CoreConfig::default_for(device_name);
            cfg.listen_port = local_inbox_core::config::DEFAULT_LISTEN_PORT;
            cfg.require_pairing_approval = true;
            if let Ok(app_dir) = app.path().app_local_data_dir() {
                cfg.data_dir = app_dir;
            }
            if let Ok(dl_dir) = app.path().download_dir() {
                cfg.download_dir = dl_dir.join("SuperSend");
            }
            #[cfg(target_os = "android")]
            if let Ok(cache_dir) = app.path().app_cache_dir() {
                cfg.preview_cache_dir = Some(cache_dir.join("preview_cache"));
            }

            let state_bg = app_state.clone();
            tauri::async_runtime::spawn(async move {
                let start_res: Result<InboxService, String> = {
                    #[cfg(target_os = "android")]
                    {
                        let bridge = handle
                            .state::<android_bridge::AndroidBridge<tauri::Wry>>()
                            .inner()
                            .clone();
                        let legacy_path = cfg.key_fallback_path();
                        let legacy_hex =
                            local_inbox_core::security::keys::read_legacy_key_hex(&legacy_path);
                        match bridge.get_or_create_identity_key(legacy_hex.as_deref()) {
                            Ok(seed_hex) => {
                                if legacy_hex.is_some() {
                                    let _ = std::fs::remove_file(&legacy_path);
                                }
                                match local_inbox_core::security::keys::secret_key_from_hex(
                                    &seed_hex,
                                ) {
                                    Ok(secret_key) => InboxService::start_with_key(cfg, secret_key)
                                        .await
                                        .map_err(|e| e.to_string()),
                                    Err(e) => Err(format!("invalid Ed25519 seed: {e}")),
                                }
                            }
                            Err(e) => Err(format!("Android Keystore error: {e}")),
                        }
                    }
                    #[cfg(not(target_os = "android"))]
                    {
                        InboxService::start(cfg).await.map_err(|e| e.to_string())
                    }
                };

                let service = match start_res {
                    Ok(svc) => svc,
                    Err(err) => {
                        tracing::error!(%err, "failed to start Super Send core service");
                        let _ = handle.emit("engine-error", err);
                        return;
                    }
                };

                // Allow Tauri asset protocol to preview files in active download_dir + legacy dirs.
                let active_dl = service.download_dir();
                let _ = handle.asset_protocol_scope().allow_directory(&active_dl, true);
                let _ = handle
                    .asset_protocol_scope()
                    .allow_directory(&service.default_download_dir(), true);
                let _ = handle
                    .asset_protocol_scope()
                    .allow_directory(&service.config().preview_cache_dir(), true);
                if let Ok(old_dirs) = service.db().list_attachment_dirs().await {
                    for d in old_dirs {
                        let _ = handle.asset_protocol_scope().allow_directory(Path::new(&d), true);
                    }
                }

                // Load persisted desktop tray / notification prefs.
                if let Ok(Some(v)) = service.db().get_setting("minimize_to_tray").await {
                    state_bg
                        .minimize_to_tray
                        .store(v != "0", Ordering::SeqCst);
                }
                if let Ok(Some(v)) = service.db().get_setting("desktop_notifications").await {
                    state_bg
                        .desktop_notifications
                        .store(v != "0", Ordering::SeqCst);
                }
                if let Ok(Some(v)) = service.db().get_setting("hide_notification_text").await {
                    state_bg
                        .hide_notification_text
                        .store(v == "1", Ordering::SeqCst);
                }
                if let Ok(Some(raw_offer)) = service.db().get_setting("pending_incoming_update").await {
                    if let Ok(offer) = serde_json::from_str::<PendingUpdateOffer>(&raw_offer) {
                        *state_bg.pending_update.write().await = Some(offer);
                    }
                }

                // Register Android SAF export hook & restore opt-in background listener.
                #[cfg(target_os = "android")]
                {
                    let hook_bridge = handle
                        .state::<android_bridge::AndroidBridge<tauri::Wry>>()
                        .inner()
                        .clone();
                    if let Ok(Some(v)) = service.db().get_setting("android_background_listen").await {
                        if v == "1" {
                            let _ = hook_bridge.set_background_listen(true).await;
                        }
                    }
                    if let Ok(Some(v)) = service.db().get_setting("android_charging_sync").await {
                        if v == "1" {
                            let _ = hook_bridge.schedule_charging_sync(true).await;
                        }
                    }
                    let hook_handle = handle.clone();
                    service.set_saf_export_hook(Arc::new(move |temp_path, file_name, mime_type, tree_uri| {
                        let b = hook_bridge.clone();
                        let h = hook_handle.clone();
                        Box::pin(async move {
                            let res = b
                                .export_to_tree_uri(
                                    &temp_path.to_string_lossy(),
                                    &file_name,
                                    &mime_type,
                                    &tree_uri,
                                )
                                .await;
                            if let Err(ref e) = res {
                                let _ = h.emit(
                                    "storage-warning",
                                    format!(
                                        "Saved {file_name} to App Downloads because your chosen folder wasn't accessible ({e})."
                                    ),
                                );
                            }
                            res
                        })
                    }));
                }

                *state_bg.service.write().await = Some(service.clone());
                let _ = handle.emit("engine-ready", true);

                let mut rx = service.subscribe();
                let active_service = service.clone();
                let pending_update = state_bg.pending_update.clone();

                // Decouple slow Android bridge / notification calls from the broadcast receiver loop
                // so high-rate transfer progress ticks never cause BroadcastChannel Lagged drops.
                #[cfg(target_os = "android")]
                #[derive(Clone, Debug)]
                struct FgsSnapshot {
                    count: usize,
                    label: Option<String>,
                    bytes_done: u64,
                    total_bytes: u64,
                    speed_bps: u64,
                    attachment_id: Option<String>,
                }
                #[cfg(target_os = "android")]
                #[derive(Clone, Debug)]
                struct NotifyTask {
                    title: String,
                    body: String,
                    peer_id: Option<String>,
                }

                #[cfg(target_os = "android")]
                let fgs_tx = {
                    let android_bridge = handle
                        .state::<android_bridge::AndroidBridge<tauri::Wry>>()
                        .inner()
                        .clone();
                    let (tx, mut fgs_rx) = tokio::sync::watch::channel(FgsSnapshot {
                        count: 0,
                        label: None,
                        bytes_done: 0,
                        total_bytes: 0,
                        speed_bps: 0,
                        attachment_id: None,
                    });
                    tauri::async_runtime::spawn(async move {
                        let mut last_count = 0usize;
                        let mut last_push = std::time::Instant::now() - std::time::Duration::from_secs(1);
                        while fgs_rx.changed().await.is_ok() {
                            let snap = fgs_rx.borrow().clone();
                            let count_changed = snap.count != last_count;
                            if !count_changed && snap.count > 0 && last_push.elapsed() < std::time::Duration::from_millis(350) {
                                continue;
                            }
                            last_count = snap.count;
                            last_push = std::time::Instant::now();
                            if let Err(e) = android_bridge
                                .set_transfer_active(
                                    snap.count > 0,
                                    snap.count,
                                    snap.label.as_deref(),
                                    snap.bytes_done,
                                    snap.total_bytes,
                                    snap.speed_bps,
                                    snap.attachment_id.as_deref(),
                                )
                                .await
                            {
                                tracing::warn!(%e, "failed to update foreground transfer service");
                            }
                        }
                        if last_count > 0 {
                            let _ = android_bridge
                                .set_transfer_active(false, 0, None, 0, 0, 0, None)
                                .await;
                        }
                    });
                    tx
                };

                #[cfg(target_os = "android")]
                let notify_tx = {
                    let android_bridge = handle
                        .state::<android_bridge::AndroidBridge<tauri::Wry>>()
                        .inner()
                        .clone();
                    let (tx, mut n_rx) = tokio::sync::mpsc::channel::<NotifyTask>(32);
                    tauri::async_runtime::spawn(async move {
                        while let Some(task) = n_rx.recv().await {
                            let _ = android_bridge
                                .show_incoming_notification(
                                    &task.title,
                                    &task.body,
                                    task.peer_id.as_deref(),
                                )
                                .await;
                        }
                    });
                    tx
                };

                #[cfg(target_os = "android")]
                let mut last_active_snap: Option<FgsSnapshot> = None;

                loop {
                    match rx.recv().await {
                        Ok(ev) => {
                            if let InboxEvent::UpdateAvailable {
                                ref peer_id,
                                ref version_name,
                                version_code,
                                size_bytes,
                                ref blake3_hash,
                                ref abi,
                                ref file_name,
                            } = ev
                            {
                                let offer = PendingUpdateOffer {
                                    peer_id: peer_id.clone(),
                                    version_name: version_name.clone(),
                                    version_code,
                                    size_bytes,
                                    blake3_hash: blake3_hash.clone(),
                                    abi: abi.clone(),
                                    file_name: file_name.clone(),
                                };
                                if let Ok(raw) = serde_json::to_string(&offer) {
                                    let svc_p = active_service.clone();
                                    tauri::async_runtime::spawn(async move {
                                        let _ = svc_p.db().set_setting("pending_incoming_update", &raw).await;
                                    });
                                }
                                *pending_update.write().await = Some(offer);
                            }

                            // Immediately forward to WebView before any DB/notification work.
                            let _ = handle.emit("inbox-event", ev.clone());

                            #[cfg(target_os = "android")]
                            {
                                let count = active_service.active_transfer_count();
                                let snap_opt = match &ev {
                                    InboxEvent::TransferProgress {
                                        direction,
                                        bytes_done,
                                        total_bytes,
                                        speed_bps,
                                        attachment_id,
                                        ..
                                    } if count > 0 => {
                                        let s = FgsSnapshot {
                                            count,
                                            label: Some(if direction == "send" {
                                                "sending".to_string()
                                            } else {
                                                "receiving".to_string()
                                            }),
                                            bytes_done: *bytes_done,
                                            total_bytes: *total_bytes,
                                            speed_bps: *speed_bps,
                                            attachment_id: Some(attachment_id.clone()),
                                        };
                                        last_active_snap = Some(s.clone());
                                        Some(s)
                                    }
                                    _ if count > 0 => {
                                        if let Some(prev) = last_active_snap.as_mut() {
                                            if prev.count != count {
                                                prev.count = count;
                                                Some(prev.clone())
                                            } else {
                                                None
                                            }
                                        } else {
                                            let s = FgsSnapshot {
                                                count,
                                                label: Some("active".to_string()),
                                                bytes_done: 0,
                                                total_bytes: 0,
                                                speed_bps: 0,
                                                attachment_id: None,
                                            };
                                            last_active_snap = Some(s.clone());
                                            Some(s)
                                        }
                                    }
                                    _ => {
                                        if last_active_snap.take().is_some() {
                                            Some(FgsSnapshot {
                                                count: 0,
                                                label: None,
                                                bytes_done: 0,
                                                total_bytes: 0,
                                                speed_bps: 0,
                                                attachment_id: None,
                                            })
                                        } else {
                                            None
                                        }
                                    }
                                };
                                if let Some(snap) = snap_opt {
                                    let _ = fgs_tx.send(snap);
                                }

                                let hide_text = state_bg.hide_notification_text.load(Ordering::SeqCst);
                                match ev {
                                    InboxEvent::MessageReceived {
                                        message_id,
                                        peer_id,
                                        kind,
                                    } => {
                                        let svc_n = active_service.clone();
                                        let n_tx = notify_tx.clone();
                                        tauri::async_runtime::spawn(async move {
                                            let sender = svc_n
                                                .db()
                                                .get_peer(&peer_id)
                                                .await
                                                .ok()
                                                .flatten()
                                                .map(|p| p.display_name)
                                                .unwrap_or_else(|| "Paired device".to_string());
                                            let body = if hide_text {
                                                if kind == "text" || kind == "url" || kind == "code" {
                                                    "New encrypted message".to_string()
                                                } else {
                                                    "Incoming file received".to_string()
                                                }
                                            } else {
                                                match svc_n.db().get_message_snippet(&message_id).await.ok().flatten() {
                                                    Some((_, text, first_file)) => {
                                                        let trimmed = text.trim();
                                                        if !trimmed.is_empty() {
                                                            trimmed.chars().take(120).collect::<String>()
                                                        } else if let Some(fname) = first_file {
                                                            format!("Sent {fname}")
                                                        } else {
                                                            "New encrypted message".to_string()
                                                        }
                                                    }
                                                    None => "New encrypted message".to_string(),
                                                }
                                            };
                                            let _ = n_tx.try_send(NotifyTask {
                                                title: sender,
                                                body,
                                                peer_id: Some(peer_id),
                                            });
                                        });
                                    }
                                    InboxEvent::TransferCompleted {
                                        attachment_id,
                                        local_path,
                                        avg_mbps,
                                        ..
                                    } if !local_path.is_empty() && !attachment_id.starts_with("update:") => {
                                        let svc_n = active_service.clone();
                                        let n_tx = notify_tx.clone();
                                        tauri::async_runtime::spawn(async move {
                                            let lookup = svc_n
                                                .db()
                                                .find_peer_and_file_name_for_attachment(&attachment_id)
                                                .await
                                                .ok()
                                                .flatten();
                                            let (peer_id_opt, file_name) = match lookup {
                                                Some((pid, fname)) => (Some(pid), fname),
                                                None => {
                                                    let fallback = Path::new(&local_path)
                                                        .file_name()
                                                        .map(|n| n.to_string_lossy().to_string())
                                                        .unwrap_or_else(|| "file".to_string());
                                                    (None, fallback)
                                                }
                                            };
                                            let body = if hide_text {
                                                format!("File saved ({avg_mbps:.1} Mbps)")
                                            } else {
                                                format!("{file_name} ({avg_mbps:.1} Mbps)")
                                            };
                                            let _ = n_tx.try_send(NotifyTask {
                                                title: "Super Send · File Saved".to_string(),
                                                body,
                                                peer_id: peer_id_opt,
                                            });
                                        });
                                    }
                                    _ => {}
                                }
                            }
                            #[cfg(not(target_os = "android"))]
                            if state_bg.desktop_notifications.load(Ordering::SeqCst) {
                                let should_notify = handle
                                    .get_webview_window("main")
                                    .map(|w| {
                                        !w.is_visible().unwrap_or(true)
                                            || !w.is_focused().unwrap_or(true)
                                    })
                                    .unwrap_or(true);
                                if should_notify {
                                    let hide_text = state_bg.hide_notification_text.load(Ordering::SeqCst);
                                    let h = handle.clone();
                                    let svc_n = active_service.clone();
                                    match ev {
                                        InboxEvent::MessageReceived {
                                            message_id,
                                            peer_id,
                                            kind,
                                        } => {
                                            tauri::async_runtime::spawn(async move {
                                                use tauri_plugin_notification::NotificationExt;
                                                let sender = svc_n
                                                    .db()
                                                    .get_peer(&peer_id)
                                                    .await
                                                    .ok()
                                                    .flatten()
                                                    .map(|p| p.display_name)
                                                    .unwrap_or_else(|| "Paired device".to_string());
                                                let body = if hide_text {
                                                    if kind == "text" || kind == "url" || kind == "code" {
                                                        "New encrypted message".to_string()
                                                    } else {
                                                        "Incoming file received".to_string()
                                                    }
                                                } else {
                                                    match svc_n.db().get_message_snippet(&message_id).await.ok().flatten() {
                                                        Some((_, text, first_file)) => {
                                                            let trimmed = text.trim();
                                                            if !trimmed.is_empty() {
                                                                trimmed.chars().take(120).collect::<String>()
                                                            } else if let Some(fname) = first_file {
                                                                format!("Sent {fname}")
                                                            } else {
                                                                "New encrypted message".to_string()
                                                            }
                                                        }
                                                        None => "New encrypted message".to_string(),
                                                    }
                                                };
                                                let _ = h
                                                    .notification()
                                                    .builder()
                                                    .title(format!("Super Send · {sender}"))
                                                    .body(body)
                                                    .show();
                                            });
                                        }
                                        InboxEvent::TransferCompleted {
                                            attachment_id,
                                            local_path,
                                            avg_mbps,
                                            ..
                                        } if !local_path.is_empty() && !attachment_id.starts_with("update:") => {
                                            tauri::async_runtime::spawn(async move {
                                                use tauri_plugin_notification::NotificationExt;
                                                let name = svc_n
                                                    .db()
                                                    .find_peer_and_file_name_for_attachment(&attachment_id)
                                                    .await
                                                    .ok()
                                                    .flatten()
                                                    .map(|(_, f)| f)
                                                    .or_else(|| {
                                                        Path::new(&local_path)
                                                            .file_name()
                                                            .map(|n| n.to_string_lossy().to_string())
                                                    })
                                                    .unwrap_or_else(|| "file".to_string());
                                                let body = if hide_text {
                                                    format!("File saved ({avg_mbps:.1} Mbps)")
                                                } else {
                                                    format!("{name} ({avg_mbps:.1} Mbps)")
                                                };
                                                let _ = h
                                                    .notification()
                                                    .builder()
                                                    .title("Super Send · Saved")
                                                    .body(body)
                                                    .show();
                                            });
                                        }
                                        _ => {}
                                    }
                                }
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                            tracing::warn!(skipped, "event stream lagged; resyncing state");
                            #[cfg(target_os = "android")]
                            {
                                let count = active_service.active_transfer_count();
                                let _ = fgs_tx.send(FgsSnapshot {
                                    count,
                                    label: if count > 0 { Some("active".to_string()) } else { None },
                                    bytes_done: 0,
                                    total_bytes: 0,
                                    speed_bps: 0,
                                    attachment_id: None,
                                });
                            }
                            continue;
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    }
                }

                let _ = active_service;
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            engine_ready,
            device_info,
            rename_device,
            rename_peer,
            unpair_peer,
            respond_pairing_approval,
            is_peer_online,
            poke_discovery,
            diagnose_peer,
            get_pairing_ticket,
            pair_with_ticket,
            list_peers,
            list_messages,
            list_messages_tab,
            get_message_snippet,
            list_saved_attachments,
            check_missing_attachments,
            search_messages,
            search_messages_tab,
            delete_message,
            send_text,
            send_file,
            send_folder,
            sync_peer,
            set_peer_addr,
            download_attachment,
            preview_attachment,
            cancel_transfer,
            get_auto_accept_policy,
            set_auto_accept_policy,
            get_peer_auto_accept_policy,
            set_peer_auto_accept_policy,
            get_storage_stats,
            clear_preview_cache,
            reclaim_space,
            get_peer_summaries,
            stage_pasted_image,
            read_clipboard_files,
            get_battery_status,
            get_charging_sync,
            set_charging_sync,
            take_pending_open_peer,
            take_pending_shares,
            stage_content_uri,
            list_pending_update,
            clear_pending_update,
            read_ota_metadata,
            get_app_version,
            can_install_updates,
            open_install_permission_settings,
            offer_android_update,
            install_pending_update,
            get_storage_settings,
            set_download_dir,
            reset_download_dir,
            open_download_dir,
            pick_android_save_dir,
            open_received_file,
            share_received_file,
            reveal_received_file,
            get_temp_cache_size,
            clear_temp_cache,
            open_battery_settings,
            get_android_background_listen,
            set_android_background_listen,
            get_desktop_prefs,
            set_desktop_prefs,
            get_onboarding_done,
            complete_onboarding,
            should_skip_onboarding_flag,
            export_chat_history,
            import_chat_history,
        ])
        .run(tauri::generate_context!())
        .expect("error running Super Send");
}

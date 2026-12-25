#[cfg(target_os = "android")]
mod android_bridge;

use local_inbox_core::config::CoreConfig;
use local_inbox_core::db::messages::MessageRecord;
use local_inbox_core::db::peers::PeerRecord;
use local_inbox_core::net::hotspot::detect_default_gateways;
use local_inbox_core::transfer::progress::InboxEvent;
use local_inbox_core::transfer::service::InboxService;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{Emitter, Manager, State};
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

#[cfg(target_os = "android")]
pub use android_bridge::{AppVersionInfo, SharedItem};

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
    svc.db()
        .unpair_peer(&peer_id)
        .await
        .map_err(|e| e.to_string())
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
) -> Result<Vec<MessageRecord>, String> {
    let svc = require_service(&state).await?;
    svc.db()
        .list_messages_tab(&peer_id, &tab, limit.unwrap_or(150))
        .await
        .map_err(|e| e.to_string())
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
    svc.db()
        .delete_message(&message_id)
        .await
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
) -> Result<MessageRecord, String> {
    let svc = require_service(&state).await?;
    svc.send_file_message(&peer_id, &PathBuf::from(file_path), caption)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn sync_peer(state: State<'_, AppState>, peer_id: String) -> Result<(), String> {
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
    Ok(())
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
        let apk_path = svc
            .download_update_apk(&peer_id, &blake3_hash, &updates_dir)
            .await
            .map_err(|e| e.to_string())?;
        let path_str = apk_path.to_string_lossy().to_string();
        bridge
            .install_apk(&path_str, version_code, expected_cert_sha256.as_deref())
            .await?;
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
    tracing_subscriber::fmt().with_env_filter("info").try_init().ok();

    let builder = tauri::Builder::default();
    #[cfg(not(target_os = "android"))]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
        use tauri::Manager;
        if let Some(win) = app.get_webview_window("main") {
            let _ = win.unminimize();
            let _ = win.show();
            let _ = win.set_focus();
        }
    }));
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
    };

    builder
        .manage(app_state.clone())
        .setup(move |app| {
            let handle = app.handle().clone();
            let device_name = if cfg!(target_os = "windows") {
                "Laptop · Windows"
            } else if cfg!(target_os = "android") {
                "Phone · Android"
            } else {
                "Laptop · Linux"
            };
            let mut cfg = CoreConfig::default_for(device_name);
            cfg.listen_port = local_inbox_core::config::DEFAULT_LISTEN_PORT;
            if let Ok(app_dir) = app.path().app_local_data_dir() {
                cfg.data_dir = app_dir;
            }
            if let Ok(dl_dir) = app.path().download_dir() {
                cfg.download_dir = dl_dir.join("SuperSend");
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

                *state_bg.service.write().await = Some(service.clone());
                let _ = handle.emit("engine-ready", true);

                let mut rx = service.subscribe();
                let active_service = service.clone();
                let pending_update = state_bg.pending_update.clone();

                #[cfg(target_os = "android")]
                let mut last_fgs_count: usize = 0;
                #[cfg(target_os = "android")]
                let android_bridge = handle
                    .state::<android_bridge::AndroidBridge<tauri::Wry>>()
                    .inner()
                    .clone();

                #[cfg(target_os = "android")]
                let sync_fgs = |bridge: android_bridge::AndroidBridge<tauri::Wry>,
                                count: usize,
                                label: Option<&'static str>| async move {
                    if let Err(e) = bridge.set_transfer_active(count > 0, count, label).await {
                        tracing::warn!(%e, "failed to update foreground transfer service");
                    }
                };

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
                                *pending_update.write().await = Some(PendingUpdateOffer {
                                    peer_id: peer_id.clone(),
                                    version_name: version_name.clone(),
                                    version_code,
                                    size_bytes,
                                    blake3_hash: blake3_hash.clone(),
                                    abi: abi.clone(),
                                    file_name: file_name.clone(),
                                });
                            }

                            #[cfg(target_os = "android")]
                            {
                                let count = active_service.active_transfer_count();
                                let label = match &ev {
                                    InboxEvent::TransferProgress { direction, .. } if count > 0 => {
                                        Some(if direction == "send" {
                                            "sending"
                                        } else {
                                            "receiving"
                                        })
                                    }
                                    _ if count > 0 => Some("active"),
                                    _ => None,
                                };
                                if (count > 0) != (last_fgs_count > 0) || count != last_fgs_count {
                                    last_fgs_count = count;
                                    sync_fgs(android_bridge.clone(), count, label).await;
                                }
                            }
                            let _ = handle.emit("inbox-event", ev);
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                            tracing::warn!(skipped, "event stream lagged; resyncing state");
                            #[cfg(target_os = "android")]
                            {
                                let count = active_service.active_transfer_count();
                                if (count > 0) != (last_fgs_count > 0) || count != last_fgs_count {
                                    last_fgs_count = count;
                                    let label = if count > 0 { Some("active") } else { None };
                                    sync_fgs(android_bridge.clone(), count, label).await;
                                }
                            }
                            continue;
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    }
                }

                #[cfg(target_os = "android")]
                if last_fgs_count > 0 {
                    let _ = android_bridge.set_transfer_active(false, 0, None).await;
                }
                #[cfg(not(target_os = "android"))]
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
            is_peer_online,
            poke_discovery,
            diagnose_peer,
            get_pairing_ticket,
            pair_with_ticket,
            list_peers,
            list_messages,
            list_messages_tab,
            search_messages,
            search_messages_tab,
            delete_message,
            send_text,
            send_file,
            sync_peer,
            set_peer_addr,
            download_attachment,
            take_pending_shares,
            stage_content_uri,
            list_pending_update,
            clear_pending_update,
            get_app_version,
            can_install_updates,
            open_install_permission_settings,
            offer_android_update,
            install_pending_update,
        ])
        .run(tauri::generate_context!())
        .expect("error running Super Send");
}

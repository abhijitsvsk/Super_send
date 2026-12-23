#[cfg(target_os = "android")]
mod android_bridge;

use local_inbox_core::config::CoreConfig;
use local_inbox_core::db::messages::MessageRecord;
use local_inbox_core::db::peers::PeerRecord;
use local_inbox_core::net::hotspot::detect_default_gateways;
use local_inbox_core::transfer::service::InboxService;
use serde::Serialize;
#[cfg(not(target_os = "android"))]
use serde::Deserialize;
use std::path::PathBuf;
use tauri::{Emitter, Manager, State};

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

#[cfg(target_os = "android")]
pub use android_bridge::SharedItem;

struct AppState {
    service: InboxService,
}

#[derive(Serialize)]
struct DeviceInfo {
    node_id: String,
    display_name: String,
    gateways: Vec<String>,
}

#[derive(Serialize)]
struct PairResult {
    peer: PeerRecord,
    sas: String,
}

#[tauri::command]
async fn device_info(state: State<'_, AppState>) -> Result<DeviceInfo, String> {
    let gateways = tokio::task::spawn_blocking(detect_default_gateways)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|ip| ip.to_string())
        .collect();
    Ok(DeviceInfo {
        node_id: state.service.node_id().to_string(),
        display_name: state.service.config().display_name.clone(),
        gateways,
    })
}

#[tauri::command]
async fn get_pairing_ticket(state: State<'_, AppState>) -> Result<String, String> {
    let (_, encoded) = state
        .service
        .create_pairing_ticket()
        .map_err(|e| e.to_string())?;
    Ok(encoded)
}

#[tauri::command]
async fn pair_with_ticket(state: State<'_, AppState>, ticket: String) -> Result<PairResult, String> {
    let (peer, sas) = state
        .service
        .pair_with_ticket(&ticket)
        .await
        .map_err(|e| e.to_string())?;
    Ok(PairResult { peer, sas })
}

#[tauri::command]
async fn list_peers(state: State<'_, AppState>) -> Result<Vec<PeerRecord>, String> {
    state
        .service
        .db()
        .list_trusted_peers()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn list_messages(
    state: State<'_, AppState>,
    peer_id: String,
    limit: Option<i64>,
) -> Result<Vec<MessageRecord>, String> {
    state
        .service
        .db()
        .list_messages(&peer_id, None, limit.unwrap_or(100))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn search_messages(
    state: State<'_, AppState>,
    query: String,
) -> Result<Vec<MessageRecord>, String> {
    state
        .service
        .db()
        .search_messages(&query, 100)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn send_text(
    state: State<'_, AppState>,
    peer_id: String,
    body: String,
) -> Result<MessageRecord, String> {
    state
        .service
        .send_text_message(&peer_id, body, None)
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
    state
        .service
        .send_file_message(&peer_id, &PathBuf::from(file_path), caption)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn sync_peer(state: State<'_, AppState>, peer_id: String) -> Result<(), String> {
    state
        .service
        .sync_with_peer(&peer_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn download_attachment(
    state: State<'_, AppState>,
    peer_id: String,
    attachment: local_inbox_core::db::messages::AttachmentRecord,
) -> Result<String, String> {
    let path = state
        .service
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

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tracing_subscriber::fmt().with_env_filter("info").try_init().ok();

    let builder = tauri::Builder::default();
    #[cfg(target_os = "android")]
    let builder = builder.plugin(android_bridge::init());

    builder
        .setup(|app| {
            let handle = app.handle().clone();
            let device_name = if cfg!(target_os = "windows") {
                "Laptop · Windows"
            } else if cfg!(target_os = "android") {
                "Phone · Android"
            } else {
                "Laptop · Linux"
            };
            let mut cfg = CoreConfig::default_for(device_name);
            if let Ok(app_dir) = app.path().app_local_data_dir() {
                cfg.data_dir = app_dir;
            }
            if let Ok(dl_dir) = app.path().download_dir() {
                cfg.download_dir = dl_dir.join("SuperSend");
            }

            #[cfg(target_os = "android")]
            let service = {
                let bridge = app.state::<android_bridge::AndroidBridge<tauri::Wry>>().inner().clone();
                let legacy_path = cfg.key_fallback_path();
                let legacy_hex = local_inbox_core::security::keys::read_legacy_key_hex(&legacy_path);
                let seed_hex = bridge
                    .get_or_create_identity_key(legacy_hex.as_deref())
                    .expect("failed to load Android Keystore identity key");
                if legacy_hex.is_some() {
                    let _ = std::fs::remove_file(&legacy_path);
                }
                let secret_key = local_inbox_core::security::keys::secret_key_from_hex(&seed_hex)
                    .expect("invalid Ed25519 seed returned from Android Keystore");
                tauri::async_runtime::block_on(InboxService::start_with_key(cfg, secret_key))
                    .expect("failed to start Super Send core service")
            };

            #[cfg(not(target_os = "android"))]
            let service = tauri::async_runtime::block_on(InboxService::start(cfg))
                .expect("failed to start LocalInbox core service");

            let mut rx = service.subscribe();
            let active_service = service.clone();
            let emit_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                #[cfg(target_os = "android")]
                let mut last_fgs_count: usize = 0;
                #[cfg(target_os = "android")]
                let android_bridge = emit_handle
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
                            #[cfg(target_os = "android")]
                            {
                                let count = active_service.active_transfer_count();
                                let label = match &ev {
                                    local_inbox_core::transfer::progress::InboxEvent::TransferProgress {
                                        direction,
                                        ..
                                    } if count > 0 => Some(if direction == "send" {
                                        "sending"
                                    } else {
                                        "receiving"
                                    }),
                                    _ if count > 0 => Some("active"),
                                    _ => None,
                                };
                                if (count > 0) != (last_fgs_count > 0) || count != last_fgs_count {
                                    last_fgs_count = count;
                                    sync_fgs(android_bridge.clone(), count, label).await;
                                }
                            }
                            let _ = emit_handle.emit("inbox-event", ev);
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

            app.manage(AppState { service });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            device_info,
            get_pairing_ticket,
            pair_with_ticket,
            list_peers,
            list_messages,
            search_messages,
            send_text,
            send_file,
            sync_peer,
            download_attachment,
            take_pending_shares,
        ])
        .run(tauri::generate_context!())
        .expect("error running Super Send");
}

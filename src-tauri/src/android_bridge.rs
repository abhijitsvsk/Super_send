use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tauri::{
    plugin::{Builder, PluginHandle, TauriPlugin},
    Manager, Runtime,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedItem {
    pub kind: String,
    pub text: Option<String>,
    pub path: Option<String>,
    pub file_name: Option<String>,
    pub mime_type: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IdentityKeyResponse {
    seed_hex: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct IdentityKeyRequest<'a> {
    legacy_seed_hex: Option<&'a str>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PendingSharesResponse {
    items: Vec<SharedItem>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TransferStateRequest<'a> {
    active: bool,
    active_count: usize,
    label: Option<&'a str>,
    bytes_done: u64,
    total_bytes: u64,
    speed_bps: u64,
    attachment_id: Option<&'a str>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppVersionInfo {
    pub version_name: String,
    pub version_code: i64,
    pub abi: String,
    pub cert_sha256: Option<String>,
    pub updates_dir: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AllowedResponse {
    allowed: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InstallApkRequest<'a> {
    path: &'a str,
    expected_version_code: i64,
    expected_cert_sha256: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StageUriRequest<'a> {
    uri: &'a str,
}

#[derive(Deserialize)]
struct OkResponse {
    #[allow(dead_code)]
    ok: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BytesResponse {
    bytes: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BytesFreedResponse {
    bytes_freed: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OpenSavedUriRequest<'a> {
    uri_or_path: &'a str,
    mime_type: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PickSaveDirRequest<'a> {
    previous_tree_uri: Option<&'a str>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PickSaveDirResult {
    pub cancelled: bool,
    pub tree_uri: Option<String>,
    pub label: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReleaseSaveDirRequest<'a> {
    tree_uri: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExportToTreeUriRequest<'a> {
    temp_path: &'a str,
    file_name: &'a str,
    mime_type: &'a str,
    tree_uri: &'a str,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ContentUriResponse {
    content_uri: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExportJsonRequest<'a> {
    file_name: &'a str,
    content: &'a str,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportJsonResult {
    pub saved: bool,
    pub cancelled: bool,
    pub uri: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BackgroundListenRequest {
    enabled: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct NotifyMessageRequest<'a> {
    title: &'a str,
    body: &'a str,
    peer_id: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ChargingSyncRequest {
    enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatteryStatus {
    pub power_save_mode: bool,
    pub ignoring_optimizations: bool,
    pub is_charging: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PendingOpenPeerResponse {
    peer_id: Option<String>,
}

/// Thin typed wrapper around `dev.localinbox.app.LocalInboxPlugin` (Kotlin).
pub struct AndroidBridge<R: Runtime>(pub Arc<PluginHandle<R>>);

impl<R: Runtime> Clone for AndroidBridge<R> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<R: Runtime> AndroidBridge<R> {
    pub fn get_or_create_identity_key(&self, legacy_seed_hex: Option<&str>) -> Result<String, String> {
        let resp: IdentityKeyResponse = self
            .0
            .run_mobile_plugin(
                "getOrCreateIdentityKey",
                IdentityKeyRequest { legacy_seed_hex },
            )
            .map_err(|e| e.to_string())?;
        Ok(resp.seed_hex)
    }

    pub async fn take_pending_shares(&self) -> Result<Vec<SharedItem>, String> {
        let resp: PendingSharesResponse = self
            .0
            .run_mobile_plugin_async("takePendingShares", ())
            .await
            .map_err(|e| e.to_string())?;
        Ok(resp.items)
    }

    pub async fn set_transfer_active(
        &self,
        active: bool,
        active_count: usize,
        label: Option<&str>,
        bytes_done: u64,
        total_bytes: u64,
        speed_bps: u64,
        attachment_id: Option<&str>,
    ) -> Result<(), String> {
        let _: OkResponse = self
            .0
            .run_mobile_plugin_async(
                "setTransferActive",
                TransferStateRequest {
                    active,
                    active_count,
                    label,
                    bytes_done,
                    total_bytes,
                    speed_bps,
                    attachment_id,
                },
            )
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub async fn get_app_version(&self) -> Result<AppVersionInfo, String> {
        self.0
            .run_mobile_plugin_async("getAppVersion", ())
            .await
            .map_err(|e| e.to_string())
    }

    pub async fn can_install_updates(&self) -> Result<bool, String> {
        let resp: AllowedResponse = self
            .0
            .run_mobile_plugin_async("canInstallUpdates", ())
            .await
            .map_err(|e| e.to_string())?;
        Ok(resp.allowed)
    }

    pub async fn open_install_permission_settings(&self) -> Result<(), String> {
        let _: OkResponse = self
            .0
            .run_mobile_plugin_async("openInstallPermissionSettings", ())
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub async fn stage_content_uri(&self, uri: &str) -> Result<SharedItem, String> {
        self.0
            .run_mobile_plugin_async("stageContentUri", StageUriRequest { uri })
            .await
            .map_err(|e| e.to_string())
    }

    pub async fn install_apk(
        &self,
        path: &str,
        expected_version_code: i64,
        expected_cert_sha256: Option<&str>,
    ) -> Result<(), String> {
        let _: OkResponse = self
            .0
            .run_mobile_plugin_async(
                "installApk",
                InstallApkRequest {
                    path,
                    expected_version_code,
                    expected_cert_sha256,
                },
            )
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub async fn get_temp_cache_size(&self) -> Result<u64, String> {
        let resp: BytesResponse = self
            .0
            .run_mobile_plugin_async("getTempCacheSize", ())
            .await
            .map_err(|e| e.to_string())?;
        Ok(resp.bytes)
    }

    pub async fn clear_temp_cache(&self) -> Result<u64, String> {
        let resp: BytesFreedResponse = self
            .0
            .run_mobile_plugin_async("clearTempCache", ())
            .await
            .map_err(|e| e.to_string())?;
        Ok(resp.bytes_freed)
    }

    pub async fn open_battery_settings(&self) -> Result<(), String> {
        let _: OkResponse = self
            .0
            .run_mobile_plugin_async("openBatterySettings", ())
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub async fn open_saved_uri(
        &self,
        uri_or_path: &str,
        mime_type: Option<&str>,
    ) -> Result<(), String> {
        let _: OkResponse = self
            .0
            .run_mobile_plugin_async(
                "openSavedUri",
                OpenSavedUriRequest {
                    uri_or_path,
                    mime_type,
                },
            )
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub async fn share_saved_uri(
        &self,
        uri_or_path: &str,
        mime_type: Option<&str>,
    ) -> Result<(), String> {
        let _: OkResponse = self
            .0
            .run_mobile_plugin_async(
                "shareSavedUri",
                OpenSavedUriRequest {
                    uri_or_path,
                    mime_type,
                },
            )
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub async fn pick_save_directory(
        &self,
        previous_tree_uri: Option<&str>,
    ) -> Result<PickSaveDirResult, String> {
        self.0
            .run_mobile_plugin_async(
                "pickSaveDirectory",
                PickSaveDirRequest { previous_tree_uri },
            )
            .await
            .map_err(|e| e.to_string())
    }

    pub async fn release_save_directory(&self, tree_uri: Option<&str>) -> Result<(), String> {
        let _: OkResponse = self
            .0
            .run_mobile_plugin_async("releaseSaveDirectory", ReleaseSaveDirRequest { tree_uri })
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub async fn export_to_tree_uri(
        &self,
        temp_path: &str,
        file_name: &str,
        mime_type: &str,
        tree_uri: &str,
    ) -> Result<String, String> {
        let resp: ContentUriResponse = self
            .0
            .run_mobile_plugin_async(
                "exportToTreeUri",
                ExportToTreeUriRequest {
                    temp_path,
                    file_name,
                    mime_type,
                    tree_uri,
                },
            )
            .await
            .map_err(|e| e.to_string())?;
        Ok(resp.content_uri)
    }

    pub async fn export_json_document(
        &self,
        file_name: &str,
        content: &str,
    ) -> Result<ExportJsonResult, String> {
        self.0
            .run_mobile_plugin_async("exportJsonDocument", ExportJsonRequest { file_name, content })
            .await
            .map_err(|e| e.to_string())
    }

    pub async fn set_background_listen(&self, enabled: bool) -> Result<(), String> {
        let _: OkResponse = self
            .0
            .run_mobile_plugin_async("setBackgroundListen", BackgroundListenRequest { enabled })
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub async fn show_incoming_notification(
        &self,
        title: &str,
        body: &str,
        peer_id: Option<&str>,
    ) -> Result<(), String> {
        let _: OkResponse = self
            .0
            .run_mobile_plugin_async(
                "showIncomingNotification",
                NotifyMessageRequest {
                    title,
                    body,
                    peer_id,
                },
            )
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub async fn get_battery_status(&self) -> Result<BatteryStatus, String> {
        self.0
            .run_mobile_plugin_async("getBatteryStatus", ())
            .await
            .map_err(|e| e.to_string())
    }

    pub async fn schedule_charging_sync(&self, enabled: bool) -> Result<(), String> {
        let _: OkResponse = self
            .0
            .run_mobile_plugin_async("scheduleChargingSync", ChargingSyncRequest { enabled })
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub async fn take_pending_open_peer(&self) -> Result<Option<String>, String> {
        let resp: PendingOpenPeerResponse = self
            .0
            .run_mobile_plugin_async("takePendingOpenPeer", ())
            .await
            .map_err(|e| e.to_string())?;
        Ok(resp.peer_id)
    }
}

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("localinbox")
        .setup(|app, api| {
            let handle = api.register_android_plugin("dev.localinbox.app", "LocalInboxPlugin")?;
            app.manage(AndroidBridge(Arc::new(handle)));
            Ok(())
        })
        .build()
}

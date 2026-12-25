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
    ) -> Result<(), String> {
        let _: OkResponse = self
            .0
            .run_mobile_plugin_async(
                "setTransferActive",
                TransferStateRequest {
                    active,
                    active_count,
                    label,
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

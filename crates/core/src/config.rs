use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::path::PathBuf;

/// Default fixed UDP listen port so restarts keep the same reachable address.
/// Falls back to an ephemeral port (`0`) automatically if already bound.
pub const DEFAULT_LISTEN_PORT: u16 = 42424;

/// Dedicated local-only UDP broadcast beacon port (Ed25519-signed discovery pings).
/// Survives Wi-Fi extenders & OEM Android ROMs that drop mDNS multicast (`224.0.0.251:5353`).
pub const DEFAULT_BEACON_PORT: u16 = 42425;

/// Congestion control algorithm for QUIC transport.
///
/// Defaults to `Bbr3` on **both** desktop and Android to avoid the severe
/// CUBIC LAN throughput collapse documented in `n0-computer/iroh#4286`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CongestionMode {
    #[default]
    Bbr3,
    Cubic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    Windows,
    Linux,
    Macos,
    Android,
    Ios,
    Unknown,
}

impl DeviceKind {
    pub fn current() -> Self {
        if cfg!(target_os = "windows") {
            Self::Windows
        } else if cfg!(target_os = "android") {
            Self::Android
        } else if cfg!(target_os = "linux") {
            Self::Linux
        } else if cfg!(target_os = "macos") {
            Self::Macos
        } else if cfg!(target_os = "ios") {
            Self::Ios
        } else {
            Self::Unknown
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::Linux => "linux",
            Self::Macos => "macos",
            Self::Android => "android",
            Self::Ios => "ios",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoreConfig {
    /// Display name shown to paired devices (e.g., "Laptop · Windows", "Laptop · Fedora").
    pub display_name: String,
    pub device_kind: DeviceKind,
    /// Directory storing the SQLite DB, blob store, and key fallback.
    /// Keep this on a native OS filesystem — NEVER on a dual-boot shared NTFS partition.
    pub data_dir: PathBuf,
    /// Directory where completed received files are exported.
    pub download_dir: PathBuf,
    /// QUIC congestion mode (`Bbr3` default on all platforms).
    pub congestion_mode: CongestionMode,
    /// Enable mDNS LAN discovery in addition to hotspot gateway / manual IP / QR pairing.
    pub enable_mdns: bool,
    /// Optional fixed UDP listen port (`0` = OS ephemeral port).
    pub listen_port: u16,
    /// Optional local-only UDP broadcast beacon port (`None` disables beacon in isolated tests).
    pub beacon_port: Option<u16>,
    /// Optional explicit UDP beacon targets (used by isolated loopback tests instead of LAN broadcast).
    pub beacon_targets: Option<Vec<SocketAddr>>,
    /// Try OS default IPv4 gateway `:42424` as a fallback (phone hotspot SoftAP mode).
    pub enable_gateway_fallback: bool,
    /// Auto-accept and auto-save files from already-paired trusted devices.
    pub auto_accept_paired: bool,
    /// Optional maximum byte size for auto-accept (`None` = unlimited).
    pub auto_accept_max_bytes: Option<u64>,
    /// Interval in seconds for automatic `iroh-blobs` garbage collection of deleted messages.
    pub gc_interval_secs: u64,
    /// Optional override for temporary preview cache directory (used on Android to share `ctx.cacheDir/preview_cache`).
    #[serde(default)]
    pub preview_cache_dir: Option<PathBuf>,
    /// Require explicit user approval (showing the 6-digit SAS code) on the QR-displaying
    /// device before trusting an incoming `PairRequest`. Enabled in the desktop/mobile app.
    #[serde(default)]
    pub require_pairing_approval: bool,
}

impl CoreConfig {
    pub fn db_path(&self) -> PathBuf {
        self.data_dir.join("local-inbox.db")
    }

    pub fn blob_store_dir(&self) -> PathBuf {
        self.data_dir.join("blobs")
    }

    pub fn key_fallback_path(&self) -> PathBuf {
        self.data_dir.join("device.key")
    }

    pub fn preview_cache_dir(&self) -> PathBuf {
        self.preview_cache_dir
            .clone()
            .unwrap_or_else(|| self.data_dir.join("preview_cache"))
    }

    pub fn default_for(display_name: impl Into<String>) -> Self {
        let data_dir = dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("LocalInbox");
        let download_dir = dirs::download_dir()
            .unwrap_or_else(|| data_dir.join("downloads"))
            .join("SuperSend");
        Self {
            display_name: display_name.into(),
            device_kind: DeviceKind::current(),
            data_dir,
            download_dir,
            congestion_mode: CongestionMode::Bbr3,
            enable_mdns: true,
            listen_port: 0,
            beacon_port: Some(DEFAULT_BEACON_PORT),
            beacon_targets: None,
            enable_gateway_fallback: true,
            auto_accept_paired: false,
            auto_accept_max_bytes: None,
            gc_interval_secs: 10,
            preview_cache_dir: None,
            require_pairing_approval: false,
        }
    }
}

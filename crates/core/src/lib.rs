//! LocalInbox Core — Pure-Rust local-only personal inbox engine.
//!
//! Zero cloud, zero accounts, zero public relays (`RelayMode::Disabled`).
//! Built for Android, Windows, and Fedora Linux with first-class phone hotspot support.

pub mod config;
pub mod db;
pub mod error;
pub mod net;
pub mod security;
pub mod transfer;

pub use config::{CongestionMode, CoreConfig, DeviceKind};
pub use error::{InboxError, Result};

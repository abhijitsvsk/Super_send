//! Phone hotspot & local gateway discovery helpers.
//!
//! When a Windows or Fedora laptop connects to an Android phone's mobile hotspot,
//! mDNS multicast packets are frequently dropped by the phone's SoftAP driver.
//! However, **the laptop's default IPv4 gateway IS the phone itself** (e.g.
//! `192.168.43.1` or `192.168.x.1`), so probing that IP lets the laptop find and
//! reconnect to the phone instantly with zero broadcast traffic and zero mobile data.

use std::net::IpAddr;
#[cfg(target_os = "windows")]
use std::net::SocketAddr;
#[cfg(target_os = "windows")]
use std::sync::{Mutex, OnceLock};
#[cfg(target_os = "windows")]
use std::time::{Duration, Instant};

#[cfg(target_os = "windows")]
const GATEWAY_CACHE_TTL: Duration = Duration::from_secs(60);

#[cfg(target_os = "windows")]
struct CachedGateways {
    gateways: Vec<IpAddr>,
    local_ips: Vec<IpAddr>,
    fetched_at: Instant,
}

#[cfg(target_os = "windows")]
fn gateway_cache() -> &'static Mutex<Option<CachedGateways>> {
    static CACHE: OnceLock<Mutex<Option<CachedGateways>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

/// Detects the OS's current default IPv4 gateway IP(s) without blocking the UI thread.
pub fn detect_default_gateways() -> Vec<IpAddr> {
    #[cfg(target_os = "windows")]
    {
        windows_default_gateways()
    }
    #[cfg(target_os = "linux")]
    {
        linux_default_gateways()
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        Vec::new()
    }
}

/// Cached variant used by background beacon loops: on Windows avoids spawning `route.exe`
/// every few seconds while still refreshing immediately if local interface IPs change
/// (e.g. switching between home Wi-Fi and phone hotspot).
pub fn detect_default_gateways_cached(local_addrs: &[std::net::SocketAddr]) -> Vec<IpAddr> {
    #[cfg(target_os = "windows")]
    {
        windows_default_gateways_cached(local_addrs)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = local_addrs;
        detect_default_gateways()
    }
}

#[cfg(target_os = "windows")]
fn windows_default_gateways_cached(local_addrs: &[SocketAddr]) -> Vec<IpAddr> {
    let mut local_ips: Vec<IpAddr> = local_addrs.iter().map(|sa| sa.ip()).collect();
    local_ips.sort();
    local_ips.dedup();
    {
        let guard = gateway_cache().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(ref entry) = *guard {
            let ips_match = local_ips.is_empty() || entry.local_ips == local_ips;
            if ips_match && entry.fetched_at.elapsed() < GATEWAY_CACHE_TTL {
                return entry.gateways.clone();
            }
        }
    }
    let gateways = windows_default_gateways();
    let mut guard = gateway_cache().lock().unwrap_or_else(|e| e.into_inner());
    *guard = Some(CachedGateways {
        gateways: gateways.clone(),
        local_ips,
        fetched_at: Instant::now(),
    });
    gateways
}

#[cfg(target_os = "linux")]
fn linux_default_gateways() -> Vec<IpAddr> {
    use std::net::Ipv4Addr;
    let Ok(content) = std::fs::read_to_string("/proc/net/route") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in content.lines().skip(1) {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() >= 3 && cols[1] == "00000000" {
            if let Ok(gw) = u32::from_str_radix(cols[2], 16) {
                let candidate = Ipv4Addr::from(gw.to_ne_bytes());
                if !candidate.is_unspecified() && !out.contains(&IpAddr::V4(candidate)) {
                    out.push(IpAddr::V4(candidate));
                }
            }
        }
    }
    out
}

#[cfg(target_os = "windows")]
fn windows_default_gateways() -> Vec<IpAddr> {
    use std::net::Ipv4Addr;
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    // Lightweight call on a background task only (never on UI thread, never flash a console).
    let Ok(output) = Command::new("route")
        .args(["print", "-4", "0.0.0.0"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let mut out = Vec::new();
    for line in text.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() >= 4 && cols[0] == "0.0.0.0" && cols[1] == "0.0.0.0" {
            if let Ok(ip) = cols[2].parse::<Ipv4Addr>() {
                if !ip.is_unspecified() && !out.contains(&IpAddr::V4(ip)) {
                    out.push(IpAddr::V4(ip));
                }
            }
        }
    }
    out
}

/// Returns `true` when an IP address belongs to a private/local LAN or hotspot range.
pub fn is_local_ip(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_loopback() || v4.is_link_local(),
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unicast_link_local()
                || (v6.segments()[0] & 0xfe00) == 0xfc00
        }
    }
}

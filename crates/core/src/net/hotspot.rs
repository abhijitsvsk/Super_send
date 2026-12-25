//! Phone hotspot & local gateway discovery helpers.
//!
//! When a Windows or Fedora laptop connects to an Android phone's mobile hotspot,
//! mDNS multicast packets are frequently dropped by the phone's SoftAP driver.
//! However, **the laptop's default IPv4 gateway IS the phone itself** (e.g.
//! `192.168.43.1` or `192.168.x.1`), so probing that IP lets the laptop find and
//! reconnect to the phone instantly with zero broadcast traffic and zero mobile data.

use std::net::IpAddr;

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

//! Ed25519-signed local-only UDP LAN broadcast discovery beacon.
//!
//! Why this exists alongside mDNS:
//! - Home Wi-Fi extenders (e.g. `VEETILE-WIFI-EXT`) and some Android SoftAP / OEM ROMs
//!   silently drop multicast mDNS (`224.0.0.251:5353`).
//! - Sending tiny (~190 B) Ed25519-signed UDP pings to both `255.255.255.255` and each
//!   local IPv4 `/24` directed broadcast (`a.b.c.255`) lets paired devices rediscover
//!   each other automatically when switching between hotspot and Wi-Fi — **with zero
//!   cloud servers, zero internet, and zero extra dependencies**.
//!
//! Security:
//! - Every packet is signed by the sender's `iroh::SecretKey` (Ed25519).
//! - Receivers strictly ignore packets from non-local IPs, self, untrusted peers,
//!   stale timestamps (`> 120 s` skew), oversized payloads (`> 512 B`), or invalid signatures.
//! - The **actual OS-observed UDP source IP** is always used (never an IP inside the payload),
//!   preventing LAN IP-spoofing redirection.

use crate::net::hotspot::is_local_ip;
use chrono::Utc;
use iroh::{EndpointId, SecretKey, Signature};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::str::FromStr;

pub const BEACON_MAGIC: &str = "ss1";
pub const MAX_BEACON_BYTES: usize = 512;
pub const MAX_BEACON_SKEW_SECS: i64 = 120;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BeaconPacket {
    pub magic: String,
    pub node_id: String,
    pub port: u16,
    pub ts: i64,
    pub sig_hex: String,
}

fn signing_message(node_id: &str, port: u16, ts: i64) -> String {
    format!("{BEACON_MAGIC}|{node_id}|{port}|{ts}")
}

/// Builds and signs a beacon packet advertising the device's bound QUIC UDP listen port.
pub fn build_signed_beacon(secret_key: &SecretKey, listen_port: u16, now_secs: i64) -> Vec<u8> {
    let node_id = secret_key.public().to_string();
    let msg = signing_message(&node_id, listen_port, now_secs);
    let sig = secret_key.sign(msg.as_bytes());
    let packet = BeaconPacket {
        magic: BEACON_MAGIC.to_string(),
        node_id,
        port: listen_port,
        ts: now_secs,
        sig_hex: hex::encode(sig.to_bytes()),
    };
    serde_json::to_vec(&packet).unwrap_or_default()
}

/// Validates a received UDP beacon packet and returns `(EndpointId, SocketAddr)` using
/// the real observed UDP source IP (`src_ip`) paired with the signed QUIC listen port.
pub fn verify_beacon(
    bytes: &[u8],
    src_ip: IpAddr,
    now_secs: i64,
    local_id: &EndpointId,
) -> Option<(EndpointId, SocketAddr)> {
    if bytes.is_empty() || bytes.len() > MAX_BEACON_BYTES {
        return None;
    }
    if !is_local_ip(&src_ip) {
        return None;
    }
    let packet: BeaconPacket = serde_json::from_slice(bytes).ok()?;
    if packet.magic != BEACON_MAGIC || packet.port == 0 {
        return None;
    }
    if now_secs.abs_diff(packet.ts) > MAX_BEACON_SKEW_SECS as u64 {
        return None;
    }
    let remote_id = EndpointId::from_str(&packet.node_id).ok()?;
    if &remote_id == local_id {
        return None;
    }
    let sig_bytes = hex::decode(&packet.sig_hex).ok()?;
    let sig_arr: [u8; 64] = sig_bytes.try_into().ok()?;
    let sig = Signature::from_bytes(&sig_arr);
    let msg = signing_message(&packet.node_id, packet.port, packet.ts);
    remote_id.verify(msg.as_bytes(), &sig).ok()?;
    Some((remote_id, SocketAddr::new(src_ip, packet.port)))
}

/// Computes local-only IPv4 broadcast targets (`255.255.255.255` + subnet-accurate directed
/// broadcasts derived from `(ip, netmask)` pairs, falling back to `/24` when no mask matches).
pub fn broadcast_targets_with_masks(
    local_addrs: &[SocketAddr],
    gateways: &[IpAddr],
    ip_masks: &[(Ipv4Addr, Ipv4Addr)],
    target_port: u16,
) -> Vec<SocketAddr> {
    let mut targets = BTreeSet::new();
    targets.insert(SocketAddr::V4(SocketAddrV4::new(
        Ipv4Addr::BROADCAST,
        target_port,
    )));
    for ip in local_addrs
        .iter()
        .map(|sa| sa.ip())
        .chain(gateways.iter().copied())
    {
        if let IpAddr::V4(v4) = ip {
            if v4.is_private() {
                let mask = ip_masks
                    .iter()
                    .find(|(addr, _)| *addr == v4)
                    .map(|(_, m)| *m)
                    .unwrap_or(Ipv4Addr::new(255, 255, 255, 0));
                let bcast = Ipv4Addr::from(u32::from(v4) | !u32::from(mask));
                targets.insert(SocketAddr::V4(SocketAddrV4::new(bcast, target_port)));
            }
        }
    }
    targets.into_iter().collect()
}

/// Queries the OS for `(IPv4 address, subnet mask)` pairs so directed LAN broadcasts match
/// `/16`, `/22`, `/23`, `/24`, `/28`, etc. accurately instead of assuming `/24`.
#[cfg(unix)]
pub fn local_ipv4_masks() -> Vec<(Ipv4Addr, Ipv4Addr)> {
    let mut out = Vec::new();
    unsafe {
        let mut ifap: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut ifap) != 0 || ifap.is_null() {
            return out;
        }
        let mut cur = ifap;
        while !cur.is_null() {
            let ifa = &*cur;
            if !ifa.ifa_addr.is_null() && !ifa.ifa_netmask.is_null() {
                let fam = (*ifa.ifa_addr).sa_family as i32;
                let mfam = (*ifa.ifa_netmask).sa_family as i32;
                if fam == libc::AF_INET && mfam == libc::AF_INET {
                    let sin = &*(ifa.ifa_addr as *const libc::sockaddr_in);
                    let msin = &*(ifa.ifa_netmask as *const libc::sockaddr_in);
                    let ip = Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr));
                    let mask = Ipv4Addr::from(u32::from_be(msin.sin_addr.s_addr));
                    if ip.is_private() && u32::from(mask) != 0 {
                        out.push((ip, mask));
                    }
                }
            }
            cur = ifa.ifa_next;
        }
        libc::freeifaddrs(ifap);
    }
    out
}

#[cfg(target_os = "windows")]
pub fn local_ipv4_masks() -> Vec<(Ipv4Addr, Ipv4Addr)> {
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct MibIpAddrRow {
        dw_addr: u32,
        dw_index: u32,
        dw_mask: u32,
        dw_bcast_addr: u32,
        dw_reasm_size: u32,
        unused1: u16,
        w_type: u16,
    }
    extern "system" {
        fn GetIpAddrTable(
            p_ip_addr_table: *mut u8,
            pdw_size: *mut u32,
            b_order: i32,
        ) -> u32;
    }
    let mut size: u32 = 0;
    let mut out = Vec::new();
    unsafe {
        let _ = GetIpAddrTable(std::ptr::null_mut(), &mut size, 0);
        if size < 4 {
            return out;
        }
        let mut buf = vec![0u8; size as usize];
        if GetIpAddrTable(buf.as_mut_ptr(), &mut size, 0) != 0 {
            return out;
        }
        let count = u32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
        let row_size = std::mem::size_of::<MibIpAddrRow>();
        let mut off = 4usize;
        for _ in 0..count {
            if off + row_size > buf.len() {
                break;
            }
            let row: MibIpAddrRow =
                std::ptr::read_unaligned(buf[off..off + row_size].as_ptr() as *const MibIpAddrRow);
            let ip = Ipv4Addr::from(u32::from_be(row.dw_addr));
            let mask = Ipv4Addr::from(u32::from_be(row.dw_mask));
            if ip.is_private() && u32::from(mask) != 0 {
                out.push((ip, mask));
            }
            off += row_size;
        }
    }
    out
}

#[cfg(not(any(unix, target_os = "windows")))]
pub fn local_ipv4_masks() -> Vec<(Ipv4Addr, Ipv4Addr)> {
    Vec::new()
}

/// Computes local-only IPv4 broadcast targets (`255.255.255.255` + subnet-accurate directed
/// broadcasts using OS interface masks, falling back to `/24`).
pub fn broadcast_targets(
    local_addrs: &[SocketAddr],
    gateways: &[IpAddr],
    target_port: u16,
) -> Vec<SocketAddr> {
    let masks = local_ipv4_masks();
    broadcast_targets_with_masks(local_addrs, gateways, &masks, target_port)
}

pub fn now_unix_secs() -> i64 {
    Utc::now().timestamp()
}

/// Attempts to bind the local-only UDP beacon socket (prefers `0.0.0.0:42425`, falls back to
/// an ephemeral outbound-only port if another local instance already holds `42425`).
pub async fn bind_beacon_socket(port: u16) -> std::io::Result<(tokio::net::UdpSocket, bool)> {
    match tokio::net::UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port)).await {
        Ok(sock) => {
            let _ = sock.set_broadcast(true);
            Ok((sock, true))
        }
        Err(err) if port != 0 => {
            tracing::warn!(port, %err, "beacon port busy; falling back to send-only ephemeral UDP socket");
            let sock =
                tokio::net::UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0)).await?;
            let _ = sock.set_broadcast(true);
            Ok((sock, false))
        }
        Err(err) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DEFAULT_BEACON_PORT;

    #[test]
    fn signs_verifies_and_rejects_bad_beacons() {
        let sender = SecretKey::generate();
        let receiver = SecretKey::generate();
        let receiver_id = receiver.public();
        let now = 1_800_000_000;
        let src_ip = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 19));

        let raw = build_signed_beacon(&sender, 42424, now);
        assert!(raw.len() <= MAX_BEACON_BYTES);

        let (id, addr) = verify_beacon(&raw, src_ip, now + 5, &receiver_id).expect("valid beacon");
        assert_eq!(id, sender.public());
        assert_eq!(addr, SocketAddr::new(src_ip, 42424));

        // Self-echo rejected.
        assert!(verify_beacon(&raw, src_ip, now, &sender.public()).is_none());

        // Stale past timestamp rejected.
        assert!(verify_beacon(&raw, src_ip, now + MAX_BEACON_SKEW_SECS + 10, &receiver_id).is_none());

        // Future skew timestamp rejected.
        assert!(verify_beacon(&raw, src_ip, now - MAX_BEACON_SKEW_SECS - 10, &receiver_id).is_none());

        // Oversized payload (> MAX_BEACON_BYTES) rejected.
        let oversized = vec![b' '; MAX_BEACON_BYTES + 1];
        assert!(verify_beacon(&oversized, src_ip, now, &receiver_id).is_none());

        // Extreme i64::MIN / i64::MAX timestamps never panic or bypass skew check.
        let overflow_min = serde_json::to_vec(&BeaconPacket {
            magic: BEACON_MAGIC.to_string(),
            node_id: sender.public().to_string(),
            port: 42424,
            ts: i64::MIN,
            sig_hex: "00".repeat(64),
        })
        .unwrap();
        assert!(verify_beacon(&overflow_min, src_ip, now, &receiver_id).is_none());
        let overflow_max = serde_json::to_vec(&BeaconPacket {
            magic: BEACON_MAGIC.to_string(),
            node_id: sender.public().to_string(),
            port: 42424,
            ts: i64::MAX,
            sig_hex: "00".repeat(64),
        })
        .unwrap();
        assert!(verify_beacon(&overflow_max, src_ip, now, &receiver_id).is_none());

        // Wrong magic rejected.
        let mut wrong_magic: BeaconPacket = serde_json::from_slice(&raw).unwrap();
        wrong_magic.magic = "xx9".to_string();
        assert!(verify_beacon(&serde_json::to_vec(&wrong_magic).unwrap(), src_ip, now, &receiver_id).is_none());

        // Port == 0 rejected even if validly signed.
        let zero_port = build_signed_beacon(&sender, 0, now);
        assert!(verify_beacon(&zero_port, src_ip, now, &receiver_id).is_none());

        // Non-local public IP rejected.
        let public_ip = IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8));
        assert!(verify_beacon(&raw, public_ip, now, &receiver_id).is_none());

        // Tampered port rejected.
        let mut pkt: BeaconPacket = serde_json::from_slice(&raw).unwrap();
        pkt.port = 55555;
        let tampered = serde_json::to_vec(&pkt).unwrap();
        assert!(verify_beacon(&tampered, src_ip, now, &receiver_id).is_none());

        // Directed /24 fallback broadcast targets computed properly.
        let targets = broadcast_targets_with_masks(
            &[SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 21)), 42424)],
            &[IpAddr::V4(Ipv4Addr::new(10, 20, 215, 1))],
            &[],
            DEFAULT_BEACON_PORT,
        );
        assert!(targets.contains(&"255.255.255.255:42425".parse().unwrap()));
        assert!(targets.contains(&"192.168.1.255:42425".parse().unwrap()));
        assert!(targets.contains(&"10.20.215.255:42425".parse().unwrap()));

        // Subnet-accurate masks (/22 and /16 and /28).
        let masked = broadcast_targets_with_masks(
            &[
                SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 168, 5, 20)), 42424),
                SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 4, 2, 17)), 42424),
            ],
            &[],
            &[
                (Ipv4Addr::new(192, 168, 5, 20), Ipv4Addr::new(255, 255, 252, 0)), // /22 -> 192.168.7.255
                (Ipv4Addr::new(10, 4, 2, 17), Ipv4Addr::new(255, 255, 255, 240)),  // /28 -> 10.4.2.31
            ],
            DEFAULT_BEACON_PORT,
        );
        assert!(masked.contains(&"192.168.7.255:42425".parse().unwrap()));
        assert!(masked.contains(&"10.4.2.31:42425".parse().unwrap()));
    }

    #[tokio::test]
    async fn bind_beacon_socket_falls_back_to_send_only_when_busy() {
        let holder = tokio::net::UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0))
            .await
            .unwrap();
        let busy_port = holder.local_addr().unwrap().port();
        let (fallback, listening) = bind_beacon_socket(busy_port).await.unwrap();
        assert!(!listening);
        assert_ne!(fallback.local_addr().unwrap().port(), busy_port);
        drop(fallback);
        drop(holder);
    }
}

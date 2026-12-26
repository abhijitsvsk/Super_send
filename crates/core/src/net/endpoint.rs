use crate::config::CongestionMode;
use crate::error::{InboxError, Result};
use iroh::address_lookup::memory::MemoryLookup;
use iroh::endpoint::{MtuDiscoveryConfig, QuicTransportConfig, VarInt};
use iroh::{Endpoint, RelayMode, SecretKey};
use iroh_mdns_address_lookup::MdnsAddressLookup;
use noq_proto::congestion::{Bbr3Config, CubicConfig};
use std::sync::Arc;
use std::time::Duration;

/// Builds a QUIC transport profile tuned for high-throughput LAN / 5 GHz phone hotspot transfers.
///
/// Key fixes vs LocalSend / Lightning P2P defaults:
/// - 32 MiB stream / 64 MiB connection receive windows (vs LocalSend's default ~64 KiB h2 window).
/// - `Bbr3Config` enabled on **both** Windows/Fedora and Android (avoiding CUBIC's ~30x LAN slowdown).
pub fn build_transport_config(mode: CongestionMode) -> QuicTransportConfig {
    let mut builder = QuicTransportConfig::builder()
        .stream_receive_window(VarInt::from_u32(32 * 1024 * 1024))
        .receive_window(VarInt::from_u32(64 * 1024 * 1024))
        .send_window(64 * 1024 * 1024)
        .keep_alive_interval(Duration::from_secs(10))
        .max_idle_timeout(Some(
            Duration::from_secs(30)
                .try_into()
                .expect("valid idle timeout"),
        ))
        .mtu_discovery_config(Some(MtuDiscoveryConfig::default()));

    builder = match mode {
        CongestionMode::Bbr3 => {
            builder.congestion_controller_factory(Arc::new(Bbr3Config::default()))
        }
        CongestionMode::Cubic => {
            builder.congestion_controller_factory(Arc::new(CubicConfig::default()))
        }
    };

    builder.build()
}

/// Binds a strictly local-only `iroh` endpoint:
/// - **NO** `presets::N0`
/// - **NO** public DNS discovery
/// - **NO** external relay fallback (`RelayMode::Disabled`)
///
/// Guarantees zero internet dependency and zero mobile-data usage on a phone hotspot.
pub async fn bind_local_only_endpoint(
    secret_key: SecretKey,
    mode: CongestionMode,
    enable_mdns: bool,
    listen_port: u16,
) -> Result<(Endpoint, MemoryLookup, Option<MdnsAddressLookup>)> {
    let memory_lookup = MemoryLookup::new();
    let build_with_port = |port: u16| -> Result<_> {
        // `presets::Minimal` sets ONLY the rustls crypto provider — zero DNS, zero Pkarr, zero relays.
        let mut builder = Endpoint::builder(iroh::endpoint::presets::Minimal)
            .secret_key(secret_key.clone())
            .relay_mode(RelayMode::Disabled)
            .address_lookup(memory_lookup.clone())
            .transport_config(build_transport_config(mode));
        if port != 0 {
            let v4 = std::net::SocketAddrV4::new(std::net::Ipv4Addr::UNSPECIFIED, port);
            builder = builder
                .bind_addr(std::net::SocketAddr::V4(v4))
                .map_err(|e| InboxError::Network(format!("invalid listen port {port}: {e}")))?;
            // Optionally bind IPv6 unspecified socket for link-local IPv6 LAN peers.
            let v6 = std::net::SocketAddrV6::new(std::net::Ipv6Addr::UNSPECIFIED, port, 0, 0);
            builder = builder
                .bind_addr_with_opts(
                    std::net::SocketAddr::V6(v6),
                    iroh::endpoint::BindOpts::default().set_is_required(false),
                )
                .map_err(|e| InboxError::Network(format!("invalid IPv6 listen port {port}: {e}")))?;
        }
        Ok(builder)
    };

    let endpoint = match build_with_port(listen_port)?.bind().await {
        Ok(ep) => ep,
        Err(first_err) if listen_port != 0 => {
            tracing::warn!(port = listen_port, %first_err, "preferred listen port unavailable; falling back to ephemeral port");
            build_with_port(0)?
                .bind()
                .await
                .map_err(|e| InboxError::Network(format!("failed to bind iroh endpoint: {e}")))?
        }
        Err(err) => {
            return Err(InboxError::Network(format!(
                "failed to bind iroh endpoint: {err}"
            )));
        }
    };

    let mdns = if enable_mdns {
        match MdnsAddressLookup::builder().build(endpoint.id()) {
            Ok(mdns) => match endpoint.address_lookup() {
                Ok(services) => {
                    services.add(mdns.clone());
                    Some(mdns)
                }
                Err(err) => {
                    tracing::warn!(%err, "endpoint has no address-lookup registry; using direct/hotspot addrs");
                    None
                }
            },
            Err(err) => {
                tracing::warn!(%err, "mDNS unavailable (common on phone hotspots); using direct/gateway addrs");
                None
            }
        }
    } else {
        None
    };

    Ok((endpoint, memory_lookup, mdns))
}

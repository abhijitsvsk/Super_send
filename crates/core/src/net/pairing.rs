use crate::error::{InboxError, Result};
use crate::net::hotspot::is_local_ip;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chrono::Utc;
use iroh::{EndpointAddr, EndpointId, TransportAddr};
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::str::FromStr;

pub const PAIRING_TTL_SECONDS: i64 = 10 * 60;
pub const MAX_PAIRING_DIRECT_ADDRS: usize = 16;

/// Compact one-time pairing payload encoded into a QR code or pasteable text code.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairingTicket {
    pub version: u8,
    pub node_id: String,
    pub display_name: String,
    pub device_kind: String,
    pub direct_addrs: Vec<SocketAddr>,
    pub nonce_hex: String,
    pub expires_at: i64,
}

impl PairingTicket {
    pub fn create(
        node_id: EndpointId,
        display_name: impl Into<String>,
        device_kind: impl Into<String>,
        direct_addrs: Vec<SocketAddr>,
    ) -> Self {
        let mut nonce = [0u8; 16];
        rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut nonce);
        Self {
            version: 1,
            node_id: node_id.to_string(),
            display_name: display_name.into(),
            device_kind: device_kind.into(),
            direct_addrs,
            nonce_hex: hex::encode(nonce),
            expires_at: Utc::now().timestamp() + PAIRING_TTL_SECONDS,
        }
    }

    pub fn encode(&self) -> Result<String> {
        let json = serde_json::to_vec(self)?;
        Ok(format!("localinbox://pair/{}", URL_SAFE_NO_PAD.encode(json)))
    }

    pub fn decode(raw: &str) -> Result<Self> {
        let payload = raw
            .trim()
            .strip_prefix("localinbox://pair/")
            .ok_or_else(|| InboxError::Pairing("invalid pairing ticket prefix".into()))?;
        let bytes = URL_SAFE_NO_PAD
            .decode(payload)
            .map_err(|e| InboxError::Pairing(format!("invalid base64: {e}")))?;
        let mut ticket: Self = serde_json::from_slice(&bytes)?;
        if ticket.version != 1 {
            return Err(InboxError::Pairing(format!(
                "unsupported pairing ticket version {}",
                ticket.version
            )));
        }
        if Utc::now().timestamp() > ticket.expires_at {
            return Err(InboxError::Pairing("pairing ticket expired".into()));
        }
        ticket
            .direct_addrs
            .retain(|sa| sa.port() > 0 && is_local_ip(&sa.ip()));
        ticket.direct_addrs.truncate(MAX_PAIRING_DIRECT_ADDRS);
        Ok(ticket)
    }

    pub fn endpoint_id(&self) -> Result<EndpointId> {
        EndpointId::from_str(&self.node_id)
            .map_err(|e| InboxError::Pairing(format!("invalid node id: {e}")))
    }

    pub fn endpoint_addr(&self) -> Result<EndpointAddr> {
        let id = self.endpoint_id()?;
        let addrs = self
            .direct_addrs
            .iter()
            .copied()
            .map(TransportAddr::Ip)
            .collect::<Vec<_>>();
        Ok(EndpointAddr::from_parts(id, addrs))
    }

    pub fn nonce(&self) -> Result<[u8; 16]> {
        let raw = hex::decode(&self.nonce_hex)
            .map_err(|e| InboxError::Pairing(format!("invalid nonce hex: {e}")))?;
        raw.try_into()
            .map_err(|_| InboxError::Pairing("invalid nonce length".into()))
    }
}

/// Derives a symmetric 6-digit Short Authentication String (SAS) from both
/// devices' permanent Ed25519 IDs and the pairing nonce. Both screens show the
/// exact same 6 digits so the user confirms there is no MITM during 1-time pairing.
pub fn derive_sas_code(a: EndpointId, b: EndpointId, nonce: &[u8; 16]) -> String {
    let mut first = a.to_string();
    let mut second = b.to_string();
    if first > second {
        std::mem::swap(&mut first, &mut second);
    }
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"local-inbox-sas-v1");
    hasher.update(first.as_bytes());
    hasher.update(b"|");
    hasher.update(second.as_bytes());
    hasher.update(nonce);
    let hash = hasher.finalize();
    let num = u32::from_be_bytes([
        hash.as_bytes()[0],
        hash.as_bytes()[1],
        hash.as_bytes()[2],
        hash.as_bytes()[3],
    ]) % 1_000_000;
    format!("{num:06}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use iroh::SecretKey;

    #[test]
    fn ticket_round_trips_and_sas_is_symmetric() {
        let k1 = SecretKey::generate();
        let k2 = SecretKey::generate();
        let addr: SocketAddr = "192.168.43.1:42000".parse().unwrap();
        let ticket = PairingTicket::create(k1.public(), "Phone", "android", vec![addr]);
        let encoded = ticket.encode().unwrap();
        let decoded = PairingTicket::decode(&encoded).unwrap();
        assert_eq!(decoded.node_id, k1.public().to_string());
        let nonce = decoded.nonce().unwrap();
        assert_eq!(
            derive_sas_code(k1.public(), k2.public(), &nonce),
            derive_sas_code(k2.public(), k1.public(), &nonce)
        );
    }

    #[test]
    fn decode_filters_non_local_ips_and_caps_count() {
        let k1 = SecretKey::generate();
        let mut addrs: Vec<SocketAddr> = (1..=25u16)
            .map(|i| SocketAddr::from(([192, 168, 1, i as u8], 42000)))
            .collect();
        addrs.insert(0, "8.8.8.8:42000".parse().unwrap());
        addrs.insert(1, "1.1.1.1:42000".parse().unwrap());
        addrs.insert(2, "192.168.1.99:0".parse().unwrap());
        let ticket = PairingTicket::create(k1.public(), "Laptop", "windows", addrs);
        let encoded = ticket.encode().unwrap();
        let decoded = PairingTicket::decode(&encoded).unwrap();
        assert_eq!(decoded.direct_addrs.len(), MAX_PAIRING_DIRECT_ADDRS);
        assert!(decoded
            .direct_addrs
            .iter()
            .all(|sa| sa.port() > 0 && is_local_ip(&sa.ip())));
    }
}

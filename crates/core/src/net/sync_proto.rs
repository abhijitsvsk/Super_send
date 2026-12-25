use crate::error::{InboxError, Result};
use iroh::endpoint::{RecvStream, SendStream};
use serde::{Deserialize, Serialize};

pub const SYNC_ALPN: &[u8] = b"local-inbox/sync/1";
pub const MAX_FRAME_BYTES: usize = 512 * 1024; // 512 KiB max control/message frame

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttachmentMeta {
    pub id: String,
    pub blake3_hash: String,
    pub file_name: String,
    pub mime_type: String,
    pub size_bytes: u64,
    /// Optional small inline preview (<= 24 KiB) for instant WhatsApp-like rendering.
    pub thumb_base64: Option<String>,
}

/// Control & messaging protocol frames sent over `local-inbox/sync/1`
/// (separate from bulk `iroh-blobs` data streams so chat stays instant even
/// while multi-GB files transfer in parallel).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SyncFrame {
    PairRequest {
        device_name: String,
        device_kind: String,
        nonce_hex: String,
        direct_addrs: Vec<std::net::SocketAddr>,
    },
    PairResponse {
        device_name: String,
        device_kind: String,
        sas_code: String,
        accepted: bool,
    },
    Hello {
        device_name: String,
        device_kind: String,
        last_seen_seq: u64,
    },
    CursorSyncRequest {
        since_seq: u64,
    },
    Message {
        id: String,
        seq: u64,
        kind: String,
        body: String,
        reply_to_id: Option<String>,
        created_at: i64,
        attachments: Vec<AttachmentMeta>,
    },
    DeliveryAck {
        seq: u64,
        message_id: String,
    },
    TransferSaved {
        attachment_id: String,
        blake3_hash: String,
    },
    /// Offered only between already-paired trusted peers to push an updated Android APK over LAN/hotspot.
    UpdateOffer {
        version_name: String,
        version_code: i32,
        size_bytes: u64,
        blake3_hash: String,
        abi: String,
        file_name: String,
    },
    UpdateAck {
        accepted: bool,
        reason: Option<String>,
    },
    Error {
        reason: String,
    },
}

/// Writes a 4-byte big-endian length-prefixed JSON frame.
pub async fn write_frame(send: &mut SendStream, frame: &SyncFrame) -> Result<()> {
    let payload = serde_json::to_vec(frame)?;
    if payload.len() > MAX_FRAME_BYTES {
        return Err(InboxError::Network(format!(
            "sync frame too large: {} > {MAX_FRAME_BYTES}",
            payload.len()
        )));
    }
    let len = (payload.len() as u32).to_be_bytes();
    send.write_all(&len)
        .await
        .map_err(|e| InboxError::Network(e.to_string()))?;
    send.write_all(&payload)
        .await
        .map_err(|e| InboxError::Network(e.to_string()))?;
    Ok(())
}

/// Reads a single length-prefixed JSON frame (`Ok(None)` on clean EOF).
pub async fn read_frame(recv: &mut RecvStream) -> Result<Option<SyncFrame>> {
    let mut len_buf = [0u8; 4];
    match recv.read_exact(&mut len_buf).await {
        Ok(()) => {}
        Err(iroh::endpoint::ReadExactError::FinishedEarly(0)) => return Ok(None),
        Err(e) => return Err(InboxError::Network(e.to_string())),
    }
    let len = u32::from_be_bytes(len_buf) as usize;
    if len == 0 || len > MAX_FRAME_BYTES {
        return Err(InboxError::Network(format!("invalid frame length: {len}")));
    }
    let mut buf = vec![0u8; len];
    recv.read_exact(&mut buf)
        .await
        .map_err(|e| InboxError::Network(e.to_string()))?;
    let frame: SyncFrame = serde_json::from_slice(&buf)?;
    Ok(Some(frame))
}

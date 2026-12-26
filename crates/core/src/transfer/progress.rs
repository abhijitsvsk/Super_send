use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// Emits UI progress events at most every 100 ms (10 Hz) carrying only scalars
/// so Tauri IPC never becomes a transfer bottleneck.
pub const MAX_PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum InboxEvent {
    PairingApprovalRequired {
        request_id: String,
        node_id: String,
        display_name: String,
        device_kind: String,
        sas: String,
        expires_in_secs: u64,
    },
    PeerPaired {
        node_id: String,
        display_name: String,
        #[serde(default)]
        sas: Option<String>,
    },
    PeerRenamed {
        node_id: String,
        display_name: String,
    },
    PeerOnline {
        node_id: String,
        display_name: String,
    },
    PeerNeedsRepair {
        peer_id: String,
        peer_name: String,
        reason: String,
    },
    MessageReceived {
        message_id: String,
        peer_id: String,
        kind: String,
    },
    MessageDelivered {
        message_id: String,
        peer_id: String,
    },
    TransferProgress {
        transfer_id: String,
        attachment_id: String,
        direction: String,
        phase: String,
        bytes_done: u64,
        total_bytes: u64,
        speed_bps: u64,
    },
    TransferCompleted {
        transfer_id: String,
        attachment_id: String,
        local_path: String,
        bytes_total: u64,
        elapsed_ms: u64,
        avg_mbps: f64,
    },
    TransferFailed {
        transfer_id: String,
        #[serde(default)]
        attachment_id: String,
        error: String,
    },
    TransferCancelled {
        transfer_id: String,
        attachment_id: String,
    },
    TransferSavedOnPeer {
        peer_id: String,
        attachment_id: String,
        blake3_hash: String,
    },
    PeerDownloadedFile {
        peer_id: String,
        blake3_hash: String,
    },
    UpdateAvailable {
        peer_id: String,
        version_name: String,
        version_code: i32,
        size_bytes: u64,
        blake3_hash: String,
        abi: String,
        file_name: String,
    },
}

pub struct ProgressSampler {
    started: Instant,
    last_emit: Instant,
    last_bytes: u64,
}

impl ProgressSampler {
    pub fn new() -> Self {
        let now = Instant::now();
        Self {
            started: now,
            last_emit: now - MAX_PROGRESS_INTERVAL,
            last_bytes: 0,
        }
    }

    /// Returns `Some(speed_bps)` when enough time elapsed to emit a progress tick.
    pub fn sample(&mut self, bytes_done: u64, force: bool) -> Option<u64> {
        let now = Instant::now();
        let dt = now.duration_since(self.last_emit);
        if !force && dt < MAX_PROGRESS_INTERVAL {
            return None;
        }
        let secs = dt.as_secs_f64().max(0.001);
        let delta = bytes_done.saturating_sub(self.last_bytes);
        let speed_bps = (delta as f64 / secs) as u64;
        self.last_emit = now;
        self.last_bytes = bytes_done;
        Some(speed_bps)
    }

    pub fn elapsed_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    pub fn avg_mbps(&self, total_bytes: u64) -> f64 {
        let secs = self.started.elapsed().as_secs_f64().max(0.000_001);
        (total_bytes as f64 * 8.0) / (secs * 1_000_000.0)
    }
}

impl Default for ProgressSampler {
    fn default() -> Self {
        Self::new()
    }
}

use crate::db::Database;
use crate::error::Result;
use chrono::Utc;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransferRecord {
    pub id: String,
    pub attachment_id: String,
    pub direction: String, // "send" | "receive"
    pub peer_id: String,
    pub blake3_hash: String,
    pub state: String, // "preparing" | "active" | "paused" | "verifying" | "completed" | "failed" | "cancelled"
    pub bytes_done: u64,
    pub total_bytes: u64,
    pub last_error: Option<String>,
    pub updated_at: i64,
}

#[derive(sqlx::FromRow)]
struct TransferRow {
    id: String,
    attachment_id: String,
    direction: String,
    peer_id: String,
    blake3_hash: String,
    state: String,
    bytes_done: i64,
    total_bytes: i64,
    last_error: Option<String>,
    updated_at: i64,
}

impl From<TransferRow> for TransferRecord {
    fn from(r: TransferRow) -> Self {
        Self {
            id: r.id,
            attachment_id: r.attachment_id,
            direction: r.direction,
            peer_id: r.peer_id,
            blake3_hash: r.blake3_hash,
            state: r.state,
            bytes_done: r.bytes_done.max(0) as u64,
            total_bytes: r.total_bytes.max(0) as u64,
            last_error: r.last_error,
            updated_at: r.updated_at,
        }
    }
}

impl Database {
    pub async fn upsert_transfer(&self, rec: &TransferRecord) -> Result<()> {
        sqlx::query(
            "INSERT INTO transfers
             (id, attachment_id, direction, peer_id, blake3_hash, state, bytes_done, total_bytes, last_error, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET
                 state = excluded.state,
                 bytes_done = excluded.bytes_done,
                 total_bytes = excluded.total_bytes,
                 last_error = excluded.last_error,
                 updated_at = excluded.updated_at",
        )
        .bind(&rec.id)
        .bind(&rec.attachment_id)
        .bind(&rec.direction)
        .bind(&rec.peer_id)
        .bind(&rec.blake3_hash)
        .bind(&rec.state)
        .bind(rec.bytes_done as i64)
        .bind(rec.total_bytes as i64)
        .bind(&rec.last_error)
        .bind(rec.updated_at)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    pub async fn update_transfer_progress(
        &self,
        transfer_id: &str,
        state: &str,
        bytes_done: u64,
        last_error: Option<&str>,
    ) -> Result<()> {
        let now = Utc::now().timestamp_millis();
        sqlx::query(
            "UPDATE transfers SET state = ?, bytes_done = ?, last_error = ?, updated_at = ? WHERE id = ?",
        )
        .bind(state)
        .bind(bytes_done as i64)
        .bind(last_error)
        .bind(now)
        .bind(transfer_id)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    pub async fn list_incomplete_receives(&self) -> Result<Vec<TransferRecord>> {
        let rows: Vec<TransferRow> = sqlx::query_as(
            "SELECT id, attachment_id, direction, peer_id, blake3_hash, state, bytes_done, total_bytes, last_error, updated_at
             FROM transfers
             WHERE direction = 'receive' AND state IN ('preparing', 'active', 'paused', 'failed')
             ORDER BY updated_at DESC",
        )
        .fetch_all(self.pool())
        .await?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub async fn list_recent_transfers(&self, limit: i64) -> Result<Vec<TransferRecord>> {
        let rows: Vec<TransferRow> = sqlx::query_as(
            "SELECT id, attachment_id, direction, peer_id, blake3_hash, state, bytes_done, total_bytes, last_error, updated_at
             FROM transfers ORDER BY updated_at DESC LIMIT ?",
        )
        .bind(limit)
        .fetch_all(self.pool())
        .await?;
        Ok(rows.into_iter().map(Into::into).collect())
    }
}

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

    /// Updates the most recent outgoing transfer row for `(attachment_id, peer_id)` (or inserts one).
    pub async fn upsert_outgoing_transfer_progress(
        &self,
        attachment_id: &str,
        peer_id: &str,
        blake3_hash: &str,
        state: &str,
        bytes_done: u64,
        total_bytes: u64,
        last_error: Option<&str>,
    ) -> Result<()> {
        let now = Utc::now().timestamp_millis();
        let res = sqlx::query(
            "UPDATE transfers
             SET state = CASE WHEN state = 'saved' THEN 'saved' ELSE ? END,
                 bytes_done = CASE WHEN state = 'saved' THEN MAX(bytes_done, ?) ELSE ? END,
                 total_bytes = MAX(total_bytes, ?),
                 last_error = CASE WHEN state = 'saved' THEN NULL ELSE ? END,
                 updated_at = ?
             WHERE id = (
                 SELECT id FROM transfers
                 WHERE attachment_id = ? AND peer_id = ? AND direction = 'send'
                 ORDER BY updated_at DESC LIMIT 1
             )",
        )
        .bind(state)
        .bind(bytes_done as i64)
        .bind(bytes_done as i64)
        .bind(total_bytes as i64)
        .bind(last_error)
        .bind(now)
        .bind(attachment_id)
        .bind(peer_id)
        .execute(self.pool())
        .await?;
        if res.rows_affected() == 0 {
            sqlx::query(
                "INSERT INTO transfers
                 (id, attachment_id, direction, peer_id, blake3_hash, state, bytes_done, total_bytes, last_error, updated_at)
                 VALUES (?, ?, 'send', ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(ulid::Ulid::new().to_string())
            .bind(attachment_id)
            .bind(peer_id)
            .bind(blake3_hash)
            .bind(state)
            .bind(bytes_done as i64)
            .bind(total_bytes as i64)
            .bind(last_error)
            .bind(now)
            .execute(self.pool())
            .await?;
        }
        Ok(())
    }

    /// Marks an outgoing attachment as permanently saved on `peer_id` strictly if the
    /// `(attachment_id, blake3_hash, peer_id)` triple matches a real outgoing attachment.
    pub async fn mark_transfer_saved_for_peer(
        &self,
        peer_id: &str,
        attachment_id: &str,
        blake3_hash: &str,
    ) -> Result<Option<u64>> {
        let row: Option<(i64,)> = sqlx::query_as(
            "SELECT a.size_bytes FROM attachments a
             JOIN messages m ON m.id = a.message_id
             WHERE a.id = ? AND a.blake3_hash = ? AND m.peer_id = ? AND m.sender_id != ?
             LIMIT 1",
        )
        .bind(attachment_id)
        .bind(blake3_hash)
        .bind(peer_id)
        .bind(peer_id)
        .fetch_optional(self.pool())
        .await?;
        let Some((size_i64,)) = row else {
            return Ok(None);
        };
        let size = size_i64.max(0) as u64;
        self.upsert_outgoing_transfer_progress(
            attachment_id,
            peer_id,
            blake3_hash,
            "saved",
            size,
            size,
            None,
        )
        .await?;
        Ok(Some(size))
    }

    /// Returns attachment IDs that `peer_id` has permanently saved (`state = 'saved'`).
    pub async fn list_saved_attachment_ids(&self, peer_id: &str) -> Result<Vec<String>> {
        let rows: Vec<(String,)> = sqlx::query_as(
            "SELECT DISTINCT attachment_id FROM transfers
             WHERE direction = 'send' AND peer_id = ? AND state = 'saved'",
        )
        .bind(peer_id)
        .fetch_all(self.pool())
        .await?;
        Ok(rows.into_iter().map(|(id,)| id).collect())
    }
}

use crate::db::Database;
use crate::error::Result;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerRecord {
    pub node_id: String,
    pub display_name: String,
    pub device_kind: String,
    pub trusted: bool,
    pub last_addrs: Vec<SocketAddr>,
    pub last_sync_seq: u64,
    pub last_seen_at: i64,
    pub paired_at: Option<i64>,
}

#[derive(sqlx::FromRow)]
struct PeerRow {
    node_id: String,
    display_name: String,
    device_kind: String,
    trusted: i64,
    last_addrs_json: Option<String>,
    last_sync_seq: i64,
    last_seen_at: i64,
    paired_at: Option<i64>,
}

impl From<PeerRow> for PeerRecord {
    fn from(r: PeerRow) -> Self {
        let last_addrs = r
            .last_addrs_json
            .as_deref()
            .and_then(|j| serde_json::from_str::<Vec<SocketAddr>>(j).ok())
            .unwrap_or_default();
        Self {
            node_id: r.node_id,
            display_name: r.display_name,
            device_kind: r.device_kind,
            trusted: r.trusted != 0,
            last_addrs,
            last_sync_seq: r.last_sync_seq.max(0) as u64,
            last_seen_at: r.last_seen_at,
            paired_at: r.paired_at,
        }
    }
}

impl Database {
    /// Saves or refreshes a paired (one-time permanent) peer record.
    pub async fn upsert_paired_peer(
        &self,
        node_id: &str,
        display_name: &str,
        device_kind: &str,
        addrs: &[SocketAddr],
    ) -> Result<PeerRecord> {
        let now = Utc::now().timestamp_millis();
        let addrs_json = serde_json::to_string(addrs)?;

        sqlx::query(
            "INSERT INTO peers (node_id, display_name, device_kind, trusted, last_addrs_json, last_sync_seq, last_seen_at, paired_at)
             VALUES (?, ?, ?, 1, ?, 0, ?, ?)
             ON CONFLICT(node_id) DO UPDATE SET
                 display_name = excluded.display_name,
                 device_kind = excluded.device_kind,
                 trusted = 1,
                 last_addrs_json = CASE WHEN excluded.last_addrs_json != '[]' THEN excluded.last_addrs_json ELSE peers.last_addrs_json END,
                 last_seen_at = excluded.last_seen_at,
                 paired_at = COALESCE(peers.paired_at, excluded.paired_at)",
        )
        .bind(node_id)
        .bind(display_name)
        .bind(device_kind)
        .bind(addrs_json)
        .bind(now)
        .bind(now)
        .execute(self.pool())
        .await?;

        self.get_peer(node_id)
            .await?
            .ok_or_else(|| crate::error::InboxError::NotFound(format!("peer {node_id}")))
    }

    pub async fn get_peer(&self, node_id: &str) -> Result<Option<PeerRecord>> {
        let row: Option<PeerRow> = sqlx::query_as(
            "SELECT node_id, display_name, device_kind, trusted, last_addrs_json, last_sync_seq, last_seen_at, paired_at
             FROM peers WHERE node_id = ?",
        )
        .bind(node_id)
        .fetch_optional(self.pool())
        .await?;
        Ok(row.map(Into::into))
    }

    pub async fn is_peer_trusted(&self, node_id: &str) -> Result<bool> {
        let row: Option<(i64,)> =
            sqlx::query_as("SELECT trusted FROM peers WHERE node_id = ?")
                .bind(node_id)
                .fetch_optional(self.pool())
                .await?;
        Ok(row.map(|r| r.0 != 0).unwrap_or(false))
    }

    pub async fn list_trusted_peers(&self) -> Result<Vec<PeerRecord>> {
        let rows: Vec<PeerRow> = sqlx::query_as(
            "SELECT node_id, display_name, device_kind, trusted, last_addrs_json, last_sync_seq, last_seen_at, paired_at
             FROM peers WHERE trusted = 1 ORDER BY last_seen_at DESC",
        )
        .fetch_all(self.pool())
        .await?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub async fn update_peer_seen(&self, node_id: &str, addrs: &[SocketAddr]) -> Result<()> {
        let now = Utc::now().timestamp_millis();
        if addrs.is_empty() {
            sqlx::query("UPDATE peers SET last_seen_at = ? WHERE node_id = ?")
                .bind(now)
                .bind(node_id)
                .execute(self.pool())
                .await?;
        } else {
            let addrs_json = serde_json::to_string(addrs)?;
            sqlx::query(
                "UPDATE peers SET last_seen_at = ?, last_addrs_json = ? WHERE node_id = ?",
            )
            .bind(now)
            .bind(addrs_json)
            .bind(node_id)
            .execute(self.pool())
            .await?;
        }
        Ok(())
    }

    pub async fn advance_peer_sync_seq(&self, node_id: &str, seq: u64) -> Result<()> {
        sqlx::query(
            "UPDATE peers SET last_sync_seq = MAX(last_sync_seq, ?) WHERE node_id = ?",
        )
        .bind(seq as i64)
        .bind(node_id)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    /// Advances `last_sync_seq` strictly along the highest **contiguous** sequence received
    /// from `node_id` so an out-of-order push (#2 arriving before #1) never skips #1 forever.
    pub async fn advance_peer_sync_seq_contiguous(&self, node_id: &str) -> Result<u64> {
        let mut tx = self.pool().begin_with("BEGIN IMMEDIATE").await?;
        let current: Option<(i64,)> =
            sqlx::query_as("SELECT last_sync_seq FROM peers WHERE node_id = ?")
                .bind(node_id)
                .fetch_optional(&mut *tx)
                .await?;
        let Some((cur_i64,)) = current else {
            tx.commit().await?;
            return Ok(0);
        };
        let mut cursor = cur_i64.max(0) as u64;
        let rows: Vec<(i64,)> = sqlx::query_as(
            "SELECT seq FROM messages
             WHERE sender_id = ? AND peer_id = ? AND seq > ?
             ORDER BY seq ASC",
        )
        .bind(node_id)
        .bind(node_id)
        .bind(cursor as i64)
        .fetch_all(&mut *tx)
        .await?;
        for (s_i64,) in rows {
            let s = s_i64.max(0) as u64;
            if s == cursor + 1 {
                cursor = s;
            } else if s > cursor + 1 {
                break;
            }
        }
        if cursor > cur_i64.max(0) as u64 {
            sqlx::query("UPDATE peers SET last_sync_seq = ? WHERE node_id = ?")
                .bind(cursor as i64)
                .bind(node_id)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(cursor)
    }

    pub async fn rename_peer(&self, node_id: &str, new_name: &str) -> Result<()> {
        let trimmed = new_name.trim();
        if trimmed.is_empty() {
            return Ok(());
        }
        sqlx::query("UPDATE peers SET display_name = ? WHERE node_id = ?")
            .bind(trimmed)
            .bind(node_id)
            .execute(self.pool())
            .await?;
        Ok(())
    }

    pub async fn unpair_peer(&self, node_id: &str) -> Result<()> {
        sqlx::query("UPDATE peers SET trusted = 0 WHERE node_id = ?")
            .bind(node_id)
            .execute(self.pool())
            .await?;
        Ok(())
    }
}

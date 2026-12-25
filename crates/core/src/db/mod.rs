pub mod messages;
pub mod peers;
pub mod transfers;

use crate::error::Result;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::{Pool, Sqlite};
use std::fs;
use std::path::Path;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct Database {
    pool: Pool<Sqlite>,
}

impl Database {
    /// Opens (or creates) the local SQLite database with WAL, foreign keys, and
    /// `NORMAL` sync applied on **every** pooled connection before running migrations.
    pub async fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }

        let opts = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .foreign_keys(true)
            .synchronous(SqliteSynchronous::Normal)
            .busy_timeout(Duration::from_secs(5));

        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect_with(opts)
            .await?;

        sqlx::migrate!("./src/db/migrations").run(&pool).await?;

        Ok(Self { pool })
    }

    pub fn pool(&self) -> &Pool<Sqlite> {
        &self.pool
    }

    pub async fn get_setting(&self, key: &str) -> Result<Option<String>> {
        let row: Option<(String,)> = sqlx::query_as("SELECT value FROM settings WHERE key = ?")
            .bind(key)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(|r| r.0))
    }

    pub async fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        sqlx::query(
            "INSERT INTO settings (key, value) VALUES (?, ?)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )
        .bind(key)
        .bind(value)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Persists an authorized OTA APK blob grant for a trusted peer so pulls survive
    /// sender restarts and >24h delays.
    pub async fn grant_update_blob(&self, peer_id: &str, blake3_hash: &str) -> Result<()> {
        let key = format!("update_grant:{peer_id}:{blake3_hash}");
        self.set_setting(&key, "1").await
    }

    /// Returns `true` if `peer_id` is still trusted and has a persisted update grant for `blake3_hash`.
    pub async fn is_update_blob_authorized_for_peer(
        &self,
        peer_id: &str,
        blake3_hash: &str,
    ) -> Result<bool> {
        let key = format!("update_grant:{peer_id}:{blake3_hash}");
        let row: Option<(i64,)> = sqlx::query_as(
            "SELECT 1 FROM settings s
             JOIN peers p ON p.node_id = ?
             WHERE s.key = ? AND p.trusted = 1
             LIMIT 1",
        )
        .bind(peer_id)
        .bind(key)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.is_some())
    }

    /// Returns the next monotonic sequence number for messages sent by `sender_id`.
    pub async fn next_seq(&self, sender_id: &str) -> Result<u64> {
        let row: (i64,) = sqlx::query_as(
            "SELECT COALESCE(MAX(seq), 0) + 1 FROM messages WHERE sender_id = ?",
        )
        .bind(sender_id)
        .fetch_one(&self.pool)
        .await?;
        Ok(row.0.max(1) as u64)
    }

    pub async fn close(&self) {
        self.pool.close().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::messages::{extract_urls, AttachmentRecord, MessageRecord};

    #[tokio::test]
    async fn wal_fk_fts5_and_cursor_sync_work() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("test.db")).await.unwrap();

        let (mode,): (String,) = sqlx::query_as("PRAGMA journal_mode;")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(mode.to_ascii_lowercase(), "wal");

        let (fk,): (i64,) = sqlx::query_as("PRAGMA foreign_keys;")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(fk, 1);

        let body = "Watch https://youtu.be/abc123 for rust async tips";
        let msg = MessageRecord {
            id: "msg-1".into(),
            peer_id: "phone-1".into(),
            sender_id: "laptop-1".into(),
            seq: db.next_seq("laptop-1").await.unwrap(),
            kind: "url".into(),
            body: body.into(),
            reply_to_id: None,
            extracted_urls: extract_urls(body),
            created_at: 1000,
            delivery_state: "queued".into(),
            attachments: vec![AttachmentRecord {
                id: "att-1".into(),
                message_id: "msg-1".into(),
                blake3_hash: "deadbeef".into(),
                file_name: "notes_final.pdf".into(),
                mime_type: "application/pdf".into(),
                size_bytes: 2048,
                local_path: Some("/tmp/notes_final.pdf".into()),
                thumb_bytes: None,
                created_at: 1000,
            }],
        };

        assert!(db.insert_message(&msg).await.unwrap());
        // Idempotent duplicate insert ignored.
        assert!(!db.insert_message(&msg).await.unwrap());

        assert_eq!(db.search_messages("youtu", 10).await.unwrap().len(), 1);
        assert_eq!(db.search_messages("notes_final", 10).await.unwrap().len(), 1);
        assert_eq!(
            db.messages_since_seq("laptop-1", "phone-1", 0)
                .await
                .unwrap()
                .len(),
            1
        );

        // Cascade delete removes attachment row too.
        db.delete_message("msg-1").await.unwrap();
        let (att_count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM attachments")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(att_count, 0);
        assert_eq!(db.search_messages("youtu", 10).await.unwrap().len(), 0);

        // Persisted update grants require peer trust.
        assert!(!db
            .is_update_blob_authorized_for_peer("peer-u", "hash-u")
            .await
            .unwrap());
        db.upsert_paired_peer("peer-u", "Phone", "android", &[])
            .await
            .unwrap();
        db.grant_update_blob("peer-u", "hash-u").await.unwrap();
        assert!(db
            .is_update_blob_authorized_for_peer("peer-u", "hash-u")
            .await
            .unwrap());
        db.unpair_peer("peer-u").await.unwrap();
        assert!(!db
            .is_update_blob_authorized_for_peer("peer-u", "hash-u")
            .await
            .unwrap());
    }
}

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

    pub async fn delete_setting(&self, key: &str) -> Result<()> {
        sqlx::query("DELETE FROM settings WHERE key = ?")
            .bind(key)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Persists an authorized OTA APK blob grant for a trusted peer so pulls survive
    /// sender restarts and >24h delays. Supersedes any older grant for the same peer so
    /// replaced APK blobs become eligible for garbage collection.
    pub async fn grant_update_blob(&self, peer_id: &str, blake3_hash: &str) -> Result<()> {
        let prefix = format!("update_grant:{peer_id}:");
        let key = format!("{prefix}{blake3_hash}");
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM settings WHERE substr(key, 1, length(?)) = ? AND key != ?")
            .bind(&prefix)
            .bind(&prefix)
            .bind(&key)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO settings (key, value) VALUES (?, '1')
             ON CONFLICT(key) DO UPDATE SET value = '1'",
        )
        .bind(&key)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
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
        let key = format!("last_sent_seq:{sender_id}");
        let stored: Option<(String,)> =
            sqlx::query_as("SELECT value FROM settings WHERE key = ?")
                .bind(&key)
                .fetch_optional(&self.pool)
                .await?;
        let stored_last = stored
            .and_then(|(v,)| v.trim().parse::<u64>().ok())
            .unwrap_or(0);
        let row: (i64,) = sqlx::query_as(
            "SELECT COALESCE(MAX(seq), 0) FROM messages WHERE sender_id = ?",
        )
        .bind(sender_id)
        .fetch_one(&self.pool)
        .await?;
        let max_seq = row.0.max(0) as u64;
        Ok(stored_last.max(max_seq).saturating_add(1).max(1))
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

        // Persisted update grants require peer trust and supersede older grants per peer only.
        assert!(!db
            .is_update_blob_authorized_for_peer("peer-u", "hash-u")
            .await
            .unwrap());
        db.upsert_paired_peer("peer-u", "Phone A", "android", &[])
            .await
            .unwrap();
        db.upsert_paired_peer("peer-v", "Phone B", "android", &[])
            .await
            .unwrap();
        db.grant_update_blob("peer-u", "hash-u").await.unwrap();
        db.grant_update_blob("peer-v", "hash-u").await.unwrap();
        assert!(db
            .is_update_blob_authorized_for_peer("peer-u", "hash-u")
            .await
            .unwrap());
        assert!(db
            .is_update_blob_authorized_for_peer("peer-v", "hash-u")
            .await
            .unwrap());
        db.grant_update_blob("peer-u", "hash-u2").await.unwrap();
        assert!(db
            .is_update_blob_authorized_for_peer("peer-u", "hash-u2")
            .await
            .unwrap());
        assert!(!db
            .is_update_blob_authorized_for_peer("peer-u", "hash-u")
            .await
            .unwrap());
        assert!(db
            .is_update_blob_authorized_for_peer("peer-v", "hash-u")
            .await
            .unwrap());
        db.unpair_peer("peer-u").await.unwrap();
        assert!(!db
            .is_update_blob_authorized_for_peer("peer-u", "hash-u2")
            .await
            .unwrap());
    }

    #[tokio::test]
    async fn tab_filtering_scoped_search_and_peer_rename_work() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("tabs.db")).await.unwrap();

        let mk = |id: &str, peer: &str, kind: &str, body: &str, ts: i64| MessageRecord {
            id: id.into(),
            peer_id: peer.into(),
            sender_id: "me".into(),
            seq: ts as u64,
            kind: kind.into(),
            body: body.into(),
            reply_to_id: None,
            extracted_urls: extract_urls(body),
            created_at: ts,
            delivery_state: "delivered".into(),
            attachments: vec![],
        };

        db.insert_message(&mk("t1", "p1", "text", "plain alpha note", 1))
            .await
            .unwrap();
        db.insert_message(&mk("t2", "p1", "text", "check https://example.com/alpha", 2))
            .await
            .unwrap();
        db.insert_message(&mk("t3", "p1", "file", "report alpha.pdf", 3))
            .await
            .unwrap();
        db.insert_message(&mk("t4", "p1", "archive", "backup.zip", 4))
            .await
            .unwrap();
        db.insert_message(&mk("t5", "p1", "image", "photo alpha.png", 5))
            .await
            .unwrap();
        db.insert_message(&mk("t6", "p1", "video", "clip.mp4", 6))
            .await
            .unwrap();
        db.insert_message(&mk("t7", "p2", "file", "other peer alpha.pdf", 7))
            .await
            .unwrap();

        assert_eq!(db.list_messages_tab("p1", "all", 50).await.unwrap().len(), 6);
        assert_eq!(db.list_messages_tab("p1", "links", 50).await.unwrap().len(), 1);
        assert_eq!(db.list_messages_tab("p1", "files", 50).await.unwrap().len(), 2);
        assert_eq!(db.list_messages_tab("p1", "media", 50).await.unwrap().len(), 2);

        let found_files = db
            .search_messages_tab("p1", "alpha", "files", 50)
            .await
            .unwrap();
        assert_eq!(found_files.len(), 1);
        assert_eq!(found_files[0].id, "t3");

        let found_all = db
            .search_messages_tab("p1", "alpha", "all", 50)
            .await
            .unwrap();
        assert_eq!(found_all.len(), 4);

        db.upsert_paired_peer("p1", "Old Name", "android", &[])
            .await
            .unwrap();
        db.rename_peer("p1", "Pixel Phone").await.unwrap();
        assert_eq!(
            db.get_peer("p1").await.unwrap().unwrap().display_name,
            "Pixel Phone"
        );
    }

    #[tokio::test]
    async fn deleting_latest_outgoing_message_never_reuses_seq() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("seq.db");
        let db = Database::open(&db_path).await.unwrap();

        let mk = |id: &str| MessageRecord {
            id: id.into(),
            peer_id: "phone".into(),
            sender_id: "laptop".into(),
            seq: 0,
            kind: "text".into(),
            body: id.into(),
            reply_to_id: None,
            extracted_urls: vec![],
            created_at: 100,
            delivery_state: "queued".into(),
            attachments: vec![],
        };

        let mut m1 = mk("m1");
        db.insert_outgoing_message(&mut m1).await.unwrap();
        assert_eq!(m1.seq, 1);

        // Delete the latest outgoing message (#1).
        db.delete_message("m1").await.unwrap();
        assert_eq!(db.next_seq("laptop").await.unwrap(), 2);

        // Reopen DB to ensure persistence across restarts.
        db.close().await;
        let db = Database::open(&db_path).await.unwrap();

        let mut m2 = mk("m2");
        db.insert_outgoing_message(&mut m2).await.unwrap();
        assert_eq!(m2.seq, 2, "seq must NEVER be reused after delete");

        let mut m3 = mk("m3");
        db.insert_outgoing_message(&mut m3).await.unwrap();
        assert_eq!(m3.seq, 3);
    }

    #[tokio::test]
    async fn contiguous_cursor_sync_never_skips_out_of_order_seq() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("cursor.db")).await.unwrap();
        db.upsert_paired_peer("phone", "Phone", "android", &[])
            .await
            .unwrap();

        let mk = |seq: u64| MessageRecord {
            id: format!("in-{seq}"),
            peer_id: "phone".into(),
            sender_id: "phone".into(),
            seq,
            kind: "text".into(),
            body: format!("msg {seq}"),
            reply_to_id: None,
            extracted_urls: vec![],
            created_at: seq as i64,
            delivery_state: "delivered".into(),
            attachments: vec![],
        };

        // #2 and #3 arrive before #1: cursor MUST stay at 0.
        db.insert_message(&mk(2)).await.unwrap();
        assert_eq!(db.advance_peer_sync_seq_contiguous("phone").await.unwrap(), 0);
        assert_eq!(db.get_peer("phone").await.unwrap().unwrap().last_sync_seq, 0);

        db.insert_message(&mk(3)).await.unwrap();
        assert_eq!(db.advance_peer_sync_seq_contiguous("phone").await.unwrap(), 0);
        assert_eq!(db.get_peer("phone").await.unwrap().unwrap().last_sync_seq, 0);

        // Once #1 arrives, cursor jumps cleanly across the filled gap to 3.
        db.insert_message(&mk(1)).await.unwrap();
        assert_eq!(db.advance_peer_sync_seq_contiguous("phone").await.unwrap(), 3);
        assert_eq!(db.get_peer("phone").await.unwrap().unwrap().last_sync_seq, 3);
    }
}

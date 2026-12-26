use crate::db::Database;
use crate::error::Result;
use serde::{Deserialize, Serialize};
use url::Url;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttachmentRecord {
    pub id: String,
    pub message_id: String,
    pub blake3_hash: String,
    pub file_name: String,
    pub mime_type: String,
    pub size_bytes: u64,
    pub local_path: Option<String>,
    pub thumb_bytes: Option<Vec<u8>>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerChatSummary {
    pub peer_id: String,
    pub last_body: String,
    pub last_kind: String,
    pub last_file_name: Option<String>,
    pub last_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageRecord {
    pub id: String,
    pub peer_id: String,
    pub sender_id: String,
    pub seq: u64,
    pub kind: String,
    pub body: String,
    pub reply_to_id: Option<String>,
    pub extracted_urls: Vec<String>,
    pub created_at: i64,
    pub delivery_state: String,
    pub attachments: Vec<AttachmentRecord>,
}

#[derive(sqlx::FromRow)]
struct MessageRow {
    id: String,
    peer_id: String,
    sender_id: String,
    seq: i64,
    kind: String,
    body: String,
    reply_to_id: Option<String>,
    extracted_urls: Option<String>,
    created_at: i64,
    delivery_state: String,
}

#[derive(sqlx::FromRow)]
struct AttachmentRow {
    id: String,
    message_id: String,
    blake3_hash: String,
    file_name: String,
    mime_type: String,
    size_bytes: i64,
    local_path: Option<String>,
    thumb_bytes: Option<Vec<u8>>,
    created_at: i64,
}

impl From<AttachmentRow> for AttachmentRecord {
    fn from(r: AttachmentRow) -> Self {
        Self {
            id: r.id,
            message_id: r.message_id,
            blake3_hash: r.blake3_hash,
            file_name: r.file_name,
            mime_type: r.mime_type,
            size_bytes: r.size_bytes.max(0) as u64,
            local_path: r.local_path,
            thumb_bytes: r.thumb_bytes,
            created_at: r.created_at,
        }
    }
}

/// Extracts `http://` and `https://` URLs from text so the Links tab stays instant.
pub fn extract_urls(text: &str) -> Vec<String> {
    let mut urls = Vec::new();
    for token in text.split_whitespace() {
        let trimmed = token.trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']' | '<' | '>' | ',' | ';' | '"' | '\''));
        if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            if let Ok(parsed) = Url::parse(trimmed) {
                let s = parsed.to_string();
                if !urls.contains(&s) {
                    urls.push(s);
                }
            }
        }
    }
    urls
}

/// Infers message kind from body and attachments.
pub fn classify_kind(body: &str, attachments: &[AttachmentRecord]) -> String {
    if let Some(first) = attachments.first() {
        let mime = first.mime_type.as_str();
        if mime.starts_with("image/") {
            return "image".into();
        }
        if mime.starts_with("video/") {
            return "video".into();
        }
        let lower = first.file_name.to_ascii_lowercase();
        if lower.ends_with(".zip")
            || lower.ends_with(".7z")
            || lower.ends_with(".rar")
            || lower.ends_with(".tar")
            || lower.ends_with(".tar.gz")
        {
            return "archive".into();
        }
        return "file".into();
    }
    if body.contains("```") {
        return "code".into();
    }
    if !extract_urls(body).is_empty() {
        return "url".into();
    }
    "text".into()
}

impl Database {
    /// Atomically allocates the next strictly monotonic `seq` for `msg.sender_id` and inserts
    /// the message + attachments + FTS5 index inside ONE SQLite transaction.
    /// Persists `last_sent_seq:{sender_id}` in `settings` (never decremented on delete) so
    /// deleting the latest outgoing message can never reuse a `seq` and cause silent drops.
    pub async fn insert_outgoing_message(&self, msg: &mut MessageRecord) -> Result<()> {
        let mut tx = self.pool().begin_with("BEGIN IMMEDIATE").await?;
        let seq_key = format!("last_sent_seq:{}", msg.sender_id);
        let stored: Option<(String,)> =
            sqlx::query_as("SELECT value FROM settings WHERE key = ?")
                .bind(&seq_key)
                .fetch_optional(&mut *tx)
                .await?;
        let stored_last = stored
            .and_then(|(v,)| v.trim().parse::<u64>().ok())
            .unwrap_or(0);
        let (max_seq_i64,): (i64,) = sqlx::query_as(
            "SELECT COALESCE(MAX(seq), 0) FROM messages WHERE sender_id = ?",
        )
        .bind(&msg.sender_id)
        .fetch_one(&mut *tx)
        .await?;
        let max_seq = max_seq_i64.max(0) as u64;
        let next_seq = stored_last.max(max_seq).saturating_add(1).max(1);
        sqlx::query(
            "INSERT INTO settings (key, value) VALUES (?, ?)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )
        .bind(&seq_key)
        .bind(next_seq.to_string())
        .execute(&mut *tx)
        .await?;
        msg.seq = next_seq;

        let urls_json = serde_json::to_string(&msg.extracted_urls)?;
        sqlx::query(
            "INSERT INTO messages
             (id, peer_id, sender_id, seq, kind, body, reply_to_id, extracted_urls, created_at, delivery_state)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&msg.id)
        .bind(&msg.peer_id)
        .bind(&msg.sender_id)
        .bind(msg.seq as i64)
        .bind(&msg.kind)
        .bind(&msg.body)
        .bind(&msg.reply_to_id)
        .bind(&urls_json)
        .bind(msg.created_at)
        .bind(&msg.delivery_state)
        .execute(&mut *tx)
        .await?;

        let mut file_names = Vec::with_capacity(msg.attachments.len());
        for att in &msg.attachments {
            sqlx::query(
                "INSERT INTO attachments
                 (id, message_id, blake3_hash, file_name, mime_type, size_bytes, local_path, thumb_bytes, created_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(&att.id)
            .bind(&msg.id)
            .bind(&att.blake3_hash)
            .bind(&att.file_name)
            .bind(&att.mime_type)
            .bind(att.size_bytes as i64)
            .bind(&att.local_path)
            .bind(&att.thumb_bytes)
            .bind(att.created_at)
            .execute(&mut *tx)
            .await?;
            file_names.push(att.file_name.as_str());
        }

        let joined_files = file_names.join(" ");
        let joined_urls = msg.extracted_urls.join(" ");
        sqlx::query(
            "INSERT INTO inbox_fts (message_id, body, extracted_urls, file_name)
             VALUES (?, ?, ?, ?)",
        )
        .bind(&msg.id)
        .bind(&msg.body)
        .bind(&joined_urls)
        .bind(&joined_files)
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;
        Ok(())
    }

    /// Returns `true` if `peer_id` is a trusted peer and has an outgoing attachment with `blake3_hash`.
    /// Lets authorized blob pulls survive sender restarts and >24h offline windows.
    pub async fn is_attachment_authorized_for_peer(
        &self,
        peer_id: &str,
        blake3_hash: &str,
    ) -> Result<bool> {
        let row: Option<(i64,)> = sqlx::query_as(
            "SELECT 1 FROM attachments a
             JOIN messages m ON m.id = a.message_id
             JOIN peers p ON p.node_id = m.peer_id
             WHERE m.peer_id = ? AND a.blake3_hash = ? AND p.trusted = 1
             LIMIT 1",
        )
        .bind(peer_id)
        .bind(blake3_hash)
        .fetch_optional(self.pool())
        .await?;
        Ok(row.is_some())
    }

    /// Inserts a message + its attachments + its FTS5 search entry atomically.
    /// Returns `true` if inserted, `false` if `(sender_id, seq)` already existed (idempotent sync).
    pub async fn insert_message(&self, msg: &MessageRecord) -> Result<bool> {
        let mut tx = self.pool().begin().await?;
        let urls_json = serde_json::to_string(&msg.extracted_urls)?;

        let result = sqlx::query(
            "INSERT OR IGNORE INTO messages
             (id, peer_id, sender_id, seq, kind, body, reply_to_id, extracted_urls, created_at, delivery_state)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&msg.id)
        .bind(&msg.peer_id)
        .bind(&msg.sender_id)
        .bind(msg.seq as i64)
        .bind(&msg.kind)
        .bind(&msg.body)
        .bind(&msg.reply_to_id)
        .bind(&urls_json)
        .bind(msg.created_at)
        .bind(&msg.delivery_state)
        .execute(&mut *tx)
        .await?;

        if result.rows_affected() == 0 {
            tx.commit().await?;
            return Ok(false);
        }

        let mut file_names = Vec::with_capacity(msg.attachments.len());
        for att in &msg.attachments {
            sqlx::query(
                "INSERT INTO attachments
                 (id, message_id, blake3_hash, file_name, mime_type, size_bytes, local_path, thumb_bytes, created_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(&att.id)
            .bind(&msg.id)
            .bind(&att.blake3_hash)
            .bind(&att.file_name)
            .bind(&att.mime_type)
            .bind(att.size_bytes as i64)
            .bind(&att.local_path)
            .bind(&att.thumb_bytes)
            .bind(att.created_at)
            .execute(&mut *tx)
            .await?;
            file_names.push(att.file_name.as_str());
        }

        let joined_files = file_names.join(" ");
        let joined_urls = msg.extracted_urls.join(" ");
        sqlx::query(
            "INSERT INTO inbox_fts (message_id, body, extracted_urls, file_name)
             VALUES (?, ?, ?, ?)",
        )
        .bind(&msg.id)
        .bind(&msg.body)
        .bind(&joined_urls)
        .bind(&joined_files)
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;
        Ok(true)
    }

    pub async fn update_delivery_state(&self, message_id: &str, state: &str) -> Result<()> {
        sqlx::query("UPDATE messages SET delivery_state = ? WHERE id = ?")
            .bind(state)
            .bind(message_id)
            .execute(self.pool())
            .await?;
        Ok(())
    }

    pub async fn update_attachment_local_path(&self, attachment_id: &str, local_path: &str) -> Result<()> {
        sqlx::query("UPDATE attachments SET local_path = ? WHERE id = ?")
            .bind(local_path)
            .bind(attachment_id)
            .execute(self.pool())
            .await?;
        Ok(())
    }

    /// Records a persisted Android SAF document URI for an exported attachment.
    pub async fn insert_persisted_uri(&self, attachment_id: &str, content_uri: &str) -> Result<()> {
        let now = chrono::Utc::now().timestamp_millis();
        sqlx::query(
            "INSERT INTO persisted_uris (attachment_id, content_uri, created_at) VALUES (?, ?, ?)",
        )
        .bind(attachment_id)
        .bind(content_uri)
        .bind(now)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    /// Returns `true` if `path` matches a stored attachment `local_path` or persisted SAF URI.
    pub async fn has_attachment_path(&self, path: &str) -> Result<bool> {
        let row: Option<(i64,)> = sqlx::query_as(
            "SELECT 1 FROM attachments WHERE local_path = ?
             UNION ALL
             SELECT 1 FROM persisted_uris WHERE content_uri = ?
             LIMIT 1",
        )
        .bind(path)
        .bind(path)
        .fetch_optional(self.pool())
        .await?;
        Ok(row.is_some())
    }

    /// Returns distinct parent directories of all local (non-`content://`) attachment paths
    /// so Tauri can keep old files previewable after the user switches save folders.
    pub async fn list_attachment_dirs(&self) -> Result<Vec<String>> {
        let rows: Vec<(String,)> = sqlx::query_as(
            "SELECT local_path FROM attachments
             WHERE local_path IS NOT NULL AND local_path != '' AND local_path NOT LIKE 'content://%'",
        )
        .fetch_all(self.pool())
        .await?;
        let mut dirs = std::collections::BTreeSet::new();
        for (raw,) in rows {
            let p = std::path::Path::new(&raw);
            if let Some(parent) = p.parent() {
                let s = parent.to_string_lossy().to_string();
                if !s.is_empty() {
                    dirs.insert(s);
                }
            }
        }
        Ok(dirs.into_iter().collect())
    }

    /// Exports all messages across all chats in chronological order, stripping raw `thumb_bytes`
    /// so offline JSON backups stay compact and readable.
    pub async fn list_all_messages_for_export(&self) -> Result<Vec<MessageRecord>> {
        let rows: Vec<MessageRow> = sqlx::query_as(
            "SELECT id, peer_id, sender_id, seq, kind, body, reply_to_id, extracted_urls, created_at, delivery_state
             FROM messages
             ORDER BY created_at ASC, seq ASC",
        )
        .fetch_all(self.pool())
        .await?;
        let mut msgs = self.hydrate_messages(rows).await?;
        for m in &mut msgs {
            for att in &mut m.attachments {
                att.thumb_bytes = None;
            }
        }
        Ok(msgs)
    }

    /// Loads recent messages for a conversation (`peer_id`) filtered by UI tab:
    /// `"all"`, `"links"`, `"files"`, or `"media"`.
    pub async fn list_messages_tab(
        &self,
        peer_id: &str,
        tab: &str,
        limit: i64,
    ) -> Result<Vec<MessageRecord>> {
        self.list_messages_tab_before(peer_id, tab, limit, None, None)
            .await
    }

    /// Cursor-paginated tab loader. When `before_created_at` (and optionally `before_id`)
    /// are supplied, returns strictly older messages ordered chronologically.
    pub async fn list_messages_tab_before(
        &self,
        peer_id: &str,
        tab: &str,
        limit: i64,
        before_created_at: Option<i64>,
        before_id: Option<&str>,
    ) -> Result<Vec<MessageRecord>> {
        let rows: Vec<MessageRow> = if let Some(before_ts) = before_created_at {
            let before_id_val = before_id.unwrap_or("");
            match tab {
                "links" => {
                    sqlx::query_as(
                        "SELECT id, peer_id, sender_id, seq, kind, body, reply_to_id, extracted_urls, created_at, delivery_state
                         FROM messages
                         WHERE peer_id = ?
                           AND (kind = 'url' OR (extracted_urls IS NOT NULL AND extracted_urls != '[]'))
                           AND (created_at < ? OR (created_at = ? AND id < ?))
                         ORDER BY created_at DESC, id DESC LIMIT ?",
                    )
                    .bind(peer_id)
                    .bind(before_ts)
                    .bind(before_ts)
                    .bind(before_id_val)
                    .bind(limit)
                    .fetch_all(self.pool())
                    .await?
                }
                "files" => {
                    sqlx::query_as(
                        "SELECT id, peer_id, sender_id, seq, kind, body, reply_to_id, extracted_urls, created_at, delivery_state
                         FROM messages
                         WHERE peer_id = ? AND kind IN ('file', 'archive')
                           AND (created_at < ? OR (created_at = ? AND id < ?))
                         ORDER BY created_at DESC, id DESC LIMIT ?",
                    )
                    .bind(peer_id)
                    .bind(before_ts)
                    .bind(before_ts)
                    .bind(before_id_val)
                    .bind(limit)
                    .fetch_all(self.pool())
                    .await?
                }
                "media" => {
                    sqlx::query_as(
                        "SELECT id, peer_id, sender_id, seq, kind, body, reply_to_id, extracted_urls, created_at, delivery_state
                         FROM messages
                         WHERE peer_id = ? AND kind IN ('image', 'video')
                           AND (created_at < ? OR (created_at = ? AND id < ?))
                         ORDER BY created_at DESC, id DESC LIMIT ?",
                    )
                    .bind(peer_id)
                    .bind(before_ts)
                    .bind(before_ts)
                    .bind(before_id_val)
                    .bind(limit)
                    .fetch_all(self.pool())
                    .await?
                }
                _ => {
                    sqlx::query_as(
                        "SELECT id, peer_id, sender_id, seq, kind, body, reply_to_id, extracted_urls, created_at, delivery_state
                         FROM messages
                         WHERE peer_id = ?
                           AND (created_at < ? OR (created_at = ? AND id < ?))
                         ORDER BY created_at DESC, id DESC LIMIT ?",
                    )
                    .bind(peer_id)
                    .bind(before_ts)
                    .bind(before_ts)
                    .bind(before_id_val)
                    .bind(limit)
                    .fetch_all(self.pool())
                    .await?
                }
            }
        } else {
            match tab {
                "links" => {
                    sqlx::query_as(
                        "SELECT id, peer_id, sender_id, seq, kind, body, reply_to_id, extracted_urls, created_at, delivery_state
                         FROM messages
                         WHERE peer_id = ? AND (kind = 'url' OR (extracted_urls IS NOT NULL AND extracted_urls != '[]'))
                         ORDER BY created_at DESC, id DESC LIMIT ?",
                    )
                    .bind(peer_id)
                    .bind(limit)
                    .fetch_all(self.pool())
                    .await?
                }
                "files" => {
                    sqlx::query_as(
                        "SELECT id, peer_id, sender_id, seq, kind, body, reply_to_id, extracted_urls, created_at, delivery_state
                         FROM messages
                         WHERE peer_id = ? AND kind IN ('file', 'archive')
                         ORDER BY created_at DESC, id DESC LIMIT ?",
                    )
                    .bind(peer_id)
                    .bind(limit)
                    .fetch_all(self.pool())
                    .await?
                }
                "media" => {
                    sqlx::query_as(
                        "SELECT id, peer_id, sender_id, seq, kind, body, reply_to_id, extracted_urls, created_at, delivery_state
                         FROM messages
                         WHERE peer_id = ? AND kind IN ('image', 'video')
                         ORDER BY created_at DESC, id DESC LIMIT ?",
                    )
                    .bind(peer_id)
                    .bind(limit)
                    .fetch_all(self.pool())
                    .await?
                }
                _ => {
                    sqlx::query_as(
                        "SELECT id, peer_id, sender_id, seq, kind, body, reply_to_id, extracted_urls, created_at, delivery_state
                         FROM messages
                         WHERE peer_id = ?
                         ORDER BY created_at DESC, id DESC LIMIT ?",
                    )
                    .bind(peer_id)
                    .bind(limit)
                    .fetch_all(self.pool())
                    .await?
                }
            }
        };
        let mut msgs = self.hydrate_messages(rows).await?;
        msgs.reverse();
        Ok(msgs)
    }

    /// Lightweight single-message snippet lookup (zero `thumb_bytes` fetched).
    /// Returns `(kind, body, first_file_name)`.
    pub async fn get_message_snippet(
        &self,
        message_id: &str,
    ) -> Result<Option<(String, String, Option<String>)>> {
        let row: Option<(String, String, Option<String>)> = sqlx::query_as(
            "SELECT m.kind, m.body,
                    (SELECT a.file_name FROM attachments a WHERE a.message_id = m.id ORDER BY a.created_at ASC LIMIT 1)
             FROM messages m
             WHERE m.id = ?
             LIMIT 1",
        )
        .bind(message_id)
        .fetch_optional(self.pool())
        .await?;
        Ok(row)
    }

    /// Looks up `(peer_id, file_name)` for an attachment ID so notifications display the real
    /// filename and deep-link to the right conversation even for opaque Android `content://` URIs.
    pub async fn find_peer_and_file_name_for_attachment(
        &self,
        attachment_id: &str,
    ) -> Result<Option<(String, String)>> {
        let row: Option<(String, String)> = sqlx::query_as(
            "SELECT m.peer_id, a.file_name
             FROM attachments a
             JOIN messages m ON m.id = a.message_id
             WHERE a.id = ?
             LIMIT 1",
        )
        .bind(attachment_id)
        .fetch_optional(self.pool())
        .await?;
        Ok(row)
    }

    /// Finds `(attachment_id, size_bytes, is_outgoing)` for a **trusted** peer and BLAKE3 hash.
    /// Prefers outgoing attachments when both directions share the same hash.
    pub async fn find_attachment_for_peer_hash(
        &self,
        peer_id: &str,
        blake3_hash: &str,
    ) -> Result<Option<(String, u64, bool)>> {
        let row: Option<(String, i64, i64)> = sqlx::query_as(
            "SELECT a.id, a.size_bytes, CASE WHEN m.sender_id != ? THEN 1 ELSE 0 END AS is_outgoing
             FROM attachments a
             JOIN messages m ON m.id = a.message_id
             JOIN peers p ON p.node_id = m.peer_id
             WHERE m.peer_id = ? AND a.blake3_hash = ? AND p.trusted = 1
             ORDER BY is_outgoing DESC, m.created_at DESC
             LIMIT 1",
        )
        .bind(peer_id)
        .bind(peer_id)
        .bind(blake3_hash)
        .fetch_optional(self.pool())
        .await?;
        Ok(row.map(|(id, sz, out)| (id, sz.max(0) as u64, out != 0)))
    }

    /// Lists `(attachment_id, local_path)` for non-`content://` attachments in a conversation
    /// so desktop can flag `TryReference` files that were moved or deleted.
    pub async fn list_local_attachment_paths(
        &self,
        peer_id: &str,
    ) -> Result<Vec<(String, String)>> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT a.id, a.local_path
             FROM attachments a
             JOIN messages m ON m.id = a.message_id
             WHERE m.peer_id = ? AND a.local_path IS NOT NULL AND a.local_path != ''
               AND a.local_path NOT LIKE 'content://%'",
        )
        .bind(peer_id)
        .fetch_all(self.pool())
        .await?;
        Ok(rows)
    }

    /// Idempotently imports backup peers & messages while preserving strict `last_sent_seq`
    /// monotonicity and never auto-trusting unknown peers (backups cannot bypass pairing).
    pub async fn import_backup_data(
        &self,
        peers: &[crate::db::peers::PeerRecord],
        messages: &[MessageRecord],
    ) -> Result<usize> {
        let mut tx = self.pool().begin_with("BEGIN IMMEDIATE").await?;

        for p in peers {
            if p.node_id.trim().is_empty() {
                continue;
            }
            let addrs_json = serde_json::to_string(&p.last_addrs).unwrap_or_else(|_| "[]".into());
            sqlx::query(
                "INSERT OR IGNORE INTO peers
                 (node_id, display_name, device_kind, trusted, last_addrs_json, last_sync_seq, last_seen_at, paired_at)
                 VALUES (?, ?, ?, 0, ?, ?, ?, ?)",
            )
            .bind(&p.node_id)
            .bind(&p.display_name)
            .bind(&p.device_kind)
            .bind(&addrs_json)
            .bind(p.last_sync_seq as i64)
            .bind(p.last_seen_at)
            .bind(p.paired_at)
            .execute(&mut *tx)
            .await?;
        }

        let mut inserted = 0usize;
        let mut max_seq_by_sender: std::collections::HashMap<String, u64> =
            std::collections::HashMap::new();

        for msg in messages {
            if msg.id.trim().is_empty() || msg.peer_id.trim().is_empty() || msg.sender_id.trim().is_empty() {
                continue;
            }
            let entry = max_seq_by_sender.entry(msg.sender_id.clone()).or_insert(0);
            *entry = (*entry).max(msg.seq);

            let urls_json = serde_json::to_string(&msg.extracted_urls)?;
            let res = sqlx::query(
                "INSERT OR IGNORE INTO messages
                 (id, peer_id, sender_id, seq, kind, body, reply_to_id, extracted_urls, created_at, delivery_state)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(&msg.id)
            .bind(&msg.peer_id)
            .bind(&msg.sender_id)
            .bind(msg.seq as i64)
            .bind(&msg.kind)
            .bind(&msg.body)
            .bind(&msg.reply_to_id)
            .bind(&urls_json)
            .bind(msg.created_at)
            .bind(&msg.delivery_state)
            .execute(&mut *tx)
            .await?;

            if res.rows_affected() == 0 {
                continue;
            }
            inserted += 1;

            let mut file_names = Vec::with_capacity(msg.attachments.len());
            for att in &msg.attachments {
                let att_res = sqlx::query(
                    "INSERT OR IGNORE INTO attachments
                     (id, message_id, blake3_hash, file_name, mime_type, size_bytes, local_path, thumb_bytes, created_at)
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
                )
                .bind(&att.id)
                .bind(&msg.id)
                .bind(&att.blake3_hash)
                .bind(&att.file_name)
                .bind(&att.mime_type)
                .bind(att.size_bytes as i64)
                .bind(&att.local_path)
                .bind(&att.thumb_bytes)
                .bind(att.created_at)
                .execute(&mut *tx)
                .await?;
                if att_res.rows_affected() > 0 {
                    file_names.push(att.file_name.as_str());
                }
            }

            let joined_files = file_names.join(" ");
            let joined_urls = msg.extracted_urls.join(" ");
            sqlx::query(
                "INSERT INTO inbox_fts (message_id, body, extracted_urls, file_name)
                 VALUES (?, ?, ?, ?)",
            )
            .bind(&msg.id)
            .bind(&msg.body)
            .bind(&joined_urls)
            .bind(&joined_files)
            .execute(&mut *tx)
            .await?;
        }

        // Preserve strict monotonic last_sent_seq for every sender seen in the backup.
        for (sender_id, imported_max) in max_seq_by_sender {
            let seq_key = format!("last_sent_seq:{sender_id}");
            let stored: Option<(String,)> =
                sqlx::query_as("SELECT value FROM settings WHERE key = ?")
                    .bind(&seq_key)
                    .fetch_optional(&mut *tx)
                    .await?;
            let stored_last = stored
                .and_then(|(v,)| v.trim().parse::<u64>().ok())
                .unwrap_or(0);
            let db_max: (i64,) = sqlx::query_as(
                "SELECT COALESCE(MAX(seq), 0) FROM messages WHERE sender_id = ?",
            )
            .bind(&sender_id)
            .fetch_one(&mut *tx)
            .await?;
            let best = stored_last.max(imported_max).max(db_max.0.max(0) as u64);
            if best > stored_last {
                sqlx::query(
                    "INSERT INTO settings (key, value) VALUES (?, ?)
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                )
                .bind(&seq_key)
                .bind(best.to_string())
                .execute(&mut *tx)
                .await?;
            }
        }

        tx.commit().await?;
        Ok(inserted)
    }

    /// Full-text search scoped to a single conversation (`peer_id`) and UI tab.
    pub async fn search_messages_tab(
        &self,
        peer_id: &str,
        query: &str,
        tab: &str,
        limit: i64,
    ) -> Result<Vec<MessageRecord>> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return self.list_messages_tab(peer_id, tab, limit).await;
        }
        let safe_query = trimmed
            .split_whitespace()
            .map(|tok| format!("\"{}\"*", tok.replace('"', "\"\"")))
            .collect::<Vec<_>>()
            .join(" ");

        let rows: Vec<MessageRow> = match tab {
            "links" => {
                sqlx::query_as(
                    "SELECT m.id, m.peer_id, m.sender_id, m.seq, m.kind, m.body, m.reply_to_id, m.extracted_urls, m.created_at, m.delivery_state
                     FROM inbox_fts f
                     JOIN messages m ON m.id = f.message_id
                     WHERE inbox_fts MATCH ? AND m.peer_id = ?
                       AND (m.kind = 'url' OR (m.extracted_urls IS NOT NULL AND m.extracted_urls != '[]'))
                     ORDER BY m.created_at DESC
                     LIMIT ?",
                )
                .bind(safe_query)
                .bind(peer_id)
                .bind(limit)
                .fetch_all(self.pool())
                .await?
            }
            "files" => {
                sqlx::query_as(
                    "SELECT m.id, m.peer_id, m.sender_id, m.seq, m.kind, m.body, m.reply_to_id, m.extracted_urls, m.created_at, m.delivery_state
                     FROM inbox_fts f
                     JOIN messages m ON m.id = f.message_id
                     WHERE inbox_fts MATCH ? AND m.peer_id = ?
                       AND m.kind IN ('file', 'archive')
                     ORDER BY m.created_at DESC
                     LIMIT ?",
                )
                .bind(safe_query)
                .bind(peer_id)
                .bind(limit)
                .fetch_all(self.pool())
                .await?
            }
            "media" => {
                sqlx::query_as(
                    "SELECT m.id, m.peer_id, m.sender_id, m.seq, m.kind, m.body, m.reply_to_id, m.extracted_urls, m.created_at, m.delivery_state
                     FROM inbox_fts f
                     JOIN messages m ON m.id = f.message_id
                     WHERE inbox_fts MATCH ? AND m.peer_id = ?
                       AND m.kind IN ('image', 'video')
                     ORDER BY m.created_at DESC
                     LIMIT ?",
                )
                .bind(safe_query)
                .bind(peer_id)
                .bind(limit)
                .fetch_all(self.pool())
                .await?
            }
            _ => {
                sqlx::query_as(
                    "SELECT m.id, m.peer_id, m.sender_id, m.seq, m.kind, m.body, m.reply_to_id, m.extracted_urls, m.created_at, m.delivery_state
                     FROM inbox_fts f
                     JOIN messages m ON m.id = f.message_id
                     WHERE inbox_fts MATCH ? AND m.peer_id = ?
                     ORDER BY m.created_at DESC
                     LIMIT ?",
                )
                .bind(safe_query)
                .bind(peer_id)
                .bind(limit)
                .fetch_all(self.pool())
                .await?
            }
        };
        let mut msgs = self.hydrate_messages(rows).await?;
        msgs.reverse();
        Ok(msgs)
    }

    /// Loads recent messages for a conversation (`peer_id`), optionally filtered by `kind`.
    pub async fn list_messages(
        &self,
        peer_id: &str,
        kind_filter: Option<&str>,
        limit: i64,
    ) -> Result<Vec<MessageRecord>> {
        let rows: Vec<MessageRow> = if let Some(kind) = kind_filter {
            sqlx::query_as(
                "SELECT id, peer_id, sender_id, seq, kind, body, reply_to_id, extracted_urls, created_at, delivery_state
                 FROM messages WHERE peer_id = ? AND kind = ?
                 ORDER BY created_at DESC, seq DESC LIMIT ?",
            )
            .bind(peer_id)
            .bind(kind)
            .bind(limit)
            .fetch_all(self.pool())
            .await?
        } else {
            sqlx::query_as(
                "SELECT id, peer_id, sender_id, seq, kind, body, reply_to_id, extracted_urls, created_at, delivery_state
                 FROM messages WHERE peer_id = ?
                 ORDER BY created_at DESC, seq DESC LIMIT ?",
            )
            .bind(peer_id)
            .bind(limit)
            .fetch_all(self.pool())
            .await?
        };
        let mut msgs = self.hydrate_messages(rows).await?;
        msgs.reverse(); // Chronological order for chat timeline
        Ok(msgs)
    }

    /// Loads outgoing messages still waiting in `queued` state so reconnect/retry loops can deliver them.
    pub async fn list_queued_messages(
        &self,
        peer_id: &str,
        limit: i64,
    ) -> Result<Vec<MessageRecord>> {
        let rows: Vec<MessageRow> = sqlx::query_as(
            "SELECT id, peer_id, sender_id, seq, kind, body, reply_to_id, extracted_urls, created_at, delivery_state
             FROM messages WHERE peer_id = ? AND delivery_state = 'queued'
             ORDER BY seq ASC LIMIT ?",
        )
        .bind(peer_id)
        .bind(limit)
        .fetch_all(self.pool())
        .await?;
        self.hydrate_messages(rows).await
    }

    /// Returns all outgoing messages for `sender_id` addressed to `peer_id` with `seq > since_seq`
    /// so offline devices catch up seamlessly on reconnect.
    pub async fn messages_since_seq(
        &self,
        sender_id: &str,
        peer_id: &str,
        since_seq: u64,
    ) -> Result<Vec<MessageRecord>> {
        let rows: Vec<MessageRow> = sqlx::query_as(
            "SELECT id, peer_id, sender_id, seq, kind, body, reply_to_id, extracted_urls, created_at, delivery_state
             FROM messages WHERE sender_id = ? AND peer_id = ? AND seq > ?
             ORDER BY seq ASC",
        )
        .bind(sender_id)
        .bind(peer_id)
        .bind(since_seq as i64)
        .fetch_all(self.pool())
        .await?;
        self.hydrate_messages(rows).await
    }

    /// Instant full-text search across message text, URLs, code snippets, and filenames.
    pub async fn search_messages(&self, query: &str, limit: i64) -> Result<Vec<MessageRecord>> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(vec![]);
        }
        // Escape FTS5 syntax chars by wrapping terms in double quotes for safe prefix match.
        let safe_query = trimmed
            .split_whitespace()
            .map(|tok| format!("\"{}\"*", tok.replace('"', "\"\"")))
            .collect::<Vec<_>>()
            .join(" ");

        let rows: Vec<MessageRow> = sqlx::query_as(
            "SELECT m.id, m.peer_id, m.sender_id, m.seq, m.kind, m.body, m.reply_to_id, m.extracted_urls, m.created_at, m.delivery_state
             FROM inbox_fts f
             JOIN messages m ON m.id = f.message_id
             WHERE inbox_fts MATCH ?
             ORDER BY m.created_at DESC
             LIMIT ?",
        )
        .bind(safe_query)
        .bind(limit)
        .fetch_all(self.pool())
        .await?;
        self.hydrate_messages(rows).await
    }

    /// Returns the latest message preview for each peer conversation in one fast query.
    pub async fn get_peer_summaries(&self) -> Result<Vec<PeerChatSummary>> {
        let rows: Vec<(String, String, String, Option<String>, i64)> = sqlx::query_as(
            "SELECT m.peer_id, m.body, m.kind,
                    (SELECT a.file_name FROM attachments a WHERE a.message_id = m.id ORDER BY a.created_at ASC LIMIT 1) AS file_name,
                    m.created_at
             FROM messages m
             INNER JOIN (
                 SELECT peer_id, MAX(created_at * 100000 + seq) AS rank_key
                 FROM messages
                 GROUP BY peer_id
             ) latest ON m.peer_id = latest.peer_id AND (m.created_at * 100000 + m.seq) = latest.rank_key",
        )
        .fetch_all(self.pool())
        .await?;
        Ok(rows
            .into_iter()
            .map(|(peer_id, last_body, last_kind, last_file_name, last_at)| PeerChatSummary {
                peer_id,
                last_body,
                last_kind,
                last_file_name,
                last_at,
            })
            .collect())
    }

    /// Returns every BLAKE3 hash still referenced by SQLite (`attachments` + persisted
    /// `update_grant:*` settings) so `iroh-blobs` GC only deletes truly orphaned data.
    pub async fn list_referenced_blob_hashes(&self) -> Result<Vec<String>> {
        let mut hashes = std::collections::BTreeSet::new();
        let att_rows: Vec<(String,)> =
            sqlx::query_as("SELECT DISTINCT blake3_hash FROM attachments")
                .fetch_all(self.pool())
                .await?;
        for (h,) in att_rows {
            if !h.is_empty() {
                hashes.insert(h);
            }
        }
        let grant_rows: Vec<(String,)> =
            sqlx::query_as("SELECT key FROM settings WHERE key LIKE 'update_grant:%'")
                .fetch_all(self.pool())
                .await?;
        for (k,) in grant_rows {
            if let Some(h) = k.rsplit(':').next() {
                if !h.is_empty() {
                    hashes.insert(h.to_string());
                }
            }
        }
        Ok(hashes.into_iter().collect())
    }

    pub async fn list_message_attachment_hashes(&self, message_id: &str) -> Result<Vec<String>> {
        let rows: Vec<(String,)> = sqlx::query_as(
            "SELECT DISTINCT blake3_hash FROM attachments WHERE message_id = ?",
        )
        .bind(message_id)
        .fetch_all(self.pool())
        .await?;
        Ok(rows
            .into_iter()
            .map(|(h,)| h)
            .filter(|h| !h.is_empty())
            .collect())
    }

    pub async fn delete_message(&self, message_id: &str) -> Result<()> {
        let mut tx = self.pool().begin().await?;
        sqlx::query("DELETE FROM inbox_fts WHERE message_id = ?")
            .bind(message_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM messages WHERE id = ?")
            .bind(message_id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    async fn hydrate_messages(&self, rows: Vec<MessageRow>) -> Result<Vec<MessageRecord>> {
        if rows.is_empty() {
            return Ok(Vec::new());
        }
        // Batch-fetch attachments in chunks of 500 IDs (safe under SQLite's bind parameter limit)
        // so loading 250 messages or exporting JSON runs 2 queries instead of N+1.
        const CHUNK_SIZE: usize = 500;
        let mut atts_by_msg: std::collections::HashMap<String, Vec<AttachmentRecord>> =
            std::collections::HashMap::with_capacity(rows.len());
        for chunk in rows.chunks(CHUNK_SIZE) {
            let mut qb: sqlx::QueryBuilder<'_, sqlx::Sqlite> = sqlx::QueryBuilder::new(
                "SELECT id, message_id, blake3_hash, file_name, mime_type, size_bytes, local_path, thumb_bytes, created_at
                 FROM attachments WHERE message_id IN (",
            );
            let mut sep = qb.separated(", ");
            for r in chunk {
                sep.push_bind(&r.id);
            }
            sep.push_unseparated(") ORDER BY created_at ASC");
            let att_rows: Vec<AttachmentRow> = qb.build_query_as().fetch_all(self.pool()).await?;
            for att in att_rows {
                let rec: AttachmentRecord = att.into();
                atts_by_msg
                    .entry(rec.message_id.clone())
                    .or_default()
                    .push(rec);
            }
        }

        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            let extracted_urls = r
                .extracted_urls
                .as_deref()
                .and_then(|j| serde_json::from_str::<Vec<String>>(j).ok())
                .unwrap_or_default();
            let attachments = atts_by_msg.remove(&r.id).unwrap_or_default();
            out.push(MessageRecord {
                id: r.id,
                peer_id: r.peer_id,
                sender_id: r.sender_id,
                seq: r.seq.max(0) as u64,
                kind: r.kind,
                body: r.body,
                reply_to_id: r.reply_to_id,
                extracted_urls,
                created_at: r.created_at,
                delivery_state: r.delivery_state,
                attachments,
            });
        }
        Ok(out)
    }
}

-- Transactional DDL ONLY.
-- SQLite PRAGMAs (WAL, foreign_keys, synchronous, busy_timeout) are applied
-- per-connection in SqliteConnectOptions before sqlx::migrate! runs.

CREATE TABLE IF NOT EXISTS peers (
    node_id         TEXT PRIMARY KEY,
    display_name    TEXT NOT NULL,
    device_kind     TEXT NOT NULL,
    trusted         INTEGER NOT NULL DEFAULT 0,
    last_addrs_json TEXT,
    last_sync_seq   INTEGER NOT NULL DEFAULT 0,
    last_seen_at    INTEGER NOT NULL,
    paired_at       INTEGER
);

CREATE TABLE IF NOT EXISTS messages (
    id              TEXT PRIMARY KEY,
    peer_id         TEXT NOT NULL,
    sender_id       TEXT NOT NULL,
    seq             INTEGER NOT NULL,
    kind            TEXT NOT NULL,
    body            TEXT NOT NULL DEFAULT '',
    reply_to_id     TEXT,
    extracted_urls  TEXT,
    created_at      INTEGER NOT NULL,
    delivery_state  TEXT NOT NULL,
    UNIQUE(sender_id, seq)
);

CREATE INDEX IF NOT EXISTS idx_messages_peer_time
    ON messages(peer_id, created_at DESC);

CREATE INDEX IF NOT EXISTS idx_messages_kind
    ON messages(peer_id, kind, created_at DESC);

CREATE TABLE IF NOT EXISTS attachments (
    id              TEXT PRIMARY KEY,
    message_id      TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    blake3_hash     TEXT NOT NULL,
    file_name       TEXT NOT NULL,
    mime_type       TEXT NOT NULL,
    size_bytes      INTEGER NOT NULL,
    local_path      TEXT,
    thumb_bytes     BLOB,
    created_at      INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_attachments_hash
    ON attachments(blake3_hash);

CREATE TABLE IF NOT EXISTS transfers (
    id              TEXT PRIMARY KEY,
    attachment_id   TEXT NOT NULL REFERENCES attachments(id) ON DELETE CASCADE,
    direction       TEXT NOT NULL,
    peer_id         TEXT NOT NULL,
    blake3_hash     TEXT NOT NULL,
    state           TEXT NOT NULL,
    bytes_done      INTEGER NOT NULL DEFAULT 0,
    total_bytes     INTEGER NOT NULL,
    last_error      TEXT,
    updated_at      INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_transfers_state
    ON transfers(state, updated_at DESC);

CREATE TABLE IF NOT EXISTS persisted_uris (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    attachment_id   TEXT NOT NULL REFERENCES attachments(id) ON DELETE CASCADE,
    content_uri     TEXT NOT NULL,
    created_at      INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS settings (
    key             TEXT PRIMARY KEY,
    value           TEXT NOT NULL
);

CREATE VIRTUAL TABLE IF NOT EXISTS inbox_fts USING fts5(
    message_id UNINDEXED,
    body,
    extracted_urls,
    file_name,
    tokenize = 'unicode61'
);

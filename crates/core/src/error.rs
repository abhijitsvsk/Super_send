use thiserror::Error;

pub type Result<T> = std::result::Result<T, InboxError>;

#[derive(Debug, Error)]
pub enum InboxError {
    #[error("database error: {0}")]
    Db(#[from] sqlx::Error),

    #[error("migration error: {0}")]
    Migration(#[from] sqlx::migrate::MigrateError),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("network error: {0}")]
    Network(String),

    #[error("untrusted peer: {0}")]
    UntrustedPeer(String),

    #[error("this device needs re-pairing: {0}")]
    PeerNeedsRepair(String),

    #[error("pairing failed: {0}")]
    Pairing(String),

    #[error("invalid path or filename: {0}")]
    InvalidPath(String),

    #[error("insufficient disk space: need {needed} bytes, have {available} bytes")]
    InsufficientSpace { needed: u64, available: u64 },

    #[error("transfer error: {0}")]
    Transfer(String),

    #[error("key storage error: {0}")]
    KeyStore(String),

    #[error("not found: {0}")]
    NotFound(String),
}

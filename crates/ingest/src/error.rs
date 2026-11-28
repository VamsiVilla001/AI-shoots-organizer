use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum IngestError {
    #[error("{context}: {source}")]
    Io {
        context: String,
        #[source]
        source: std::io::Error,
    },

    /// What was written to disk does not hash to what was read from the source.
    #[error("{path}: the copy on disk does not match what was read (read {expected}, written {actual})")]
    HashMismatch {
        path: PathBuf,
        expected: String,
        actual: String,
    },

    #[error("{path}: the source changed while it was being copied")]
    SourceChanged { path: PathBuf },

    #[error("{path}: expected {expected} bytes but read {actual}")]
    ShortRead { path: PathBuf, expected: u64, actual: u64 },

    /// A different file already has this name. Ingest never overwrites or deletes it.
    #[error("{path} already exists with different content (existing: {existing}, incoming: {incoming}); it is never overwritten")]
    Conflict {
        path: PathBuf,
        existing: String,
        incoming: String,
    },

    #[error("cancelled")]
    Cancelled,

    #[error("invalid name {name:?}: {reason}")]
    InvalidName { name: String, reason: &'static str },

    #[error("invalid destination: {0}")]
    InvalidDestination(String),

    #[error("batch state: {0}")]
    State(String),

    #[error("the card cannot be released: {0}")]
    ReleaseRefused(String),

    #[error("manifest: {0}")]
    Manifest(String),

    #[error("journal: {0}")]
    Journal(String),
}

pub type Result<T> = std::result::Result<T, IngestError>;

/// An I/O error with the action and the path it was about.
pub(crate) fn ioe(action: &str, path: &Path, source: std::io::Error) -> IngestError {
    IngestError::Io {
        context: format!("{action} {}", path.display()),
        source,
    }
}

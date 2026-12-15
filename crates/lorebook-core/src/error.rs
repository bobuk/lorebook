//! The errors of lorebook-core.

/// Everything that can go wrong in the library.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("store: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("store migration: {0}")]
    Migration(#[from] rusqlite_migration::Error),
    /// A file of the export that cannot be read.
    #[error("{path}: {msg}")]
    File { path: String, msg: String },
    /// lorebook.toml is wrong.
    #[error("lorebook.toml: {0}")]
    Config(String),
    #[error("no record or area «{0}»")]
    NotFound(String),
    /// An edit on a version that is no longer the current one (decision 18).
    #[error("{key} is at {current}, not at the base {base}: show it again and redo the edit")]
    Stale {
        key: String,
        base: String,
        current: String,
    },
    /// A rule of the memory is broken (a missing link, a cycle, a taken key, …).
    #[error("{0}")]
    Rule(String),
}

pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn file_err(path: &str, msg: impl Into<String>) -> Error {
    Error::File {
        path: path.to_string(),
        msg: msg.into(),
    }
}

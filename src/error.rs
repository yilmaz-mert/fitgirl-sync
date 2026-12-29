pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Usage(String),
    #[error("this cursor does not belong to this database: read the whole list again")]
    UnknownCursor,
    #[error("there is no database yet: run sync first")]
    NoData,
    #[error("another sync is running")]
    Busy,
    #[error("the site cannot be reached: {0}")]
    Unreachable(String),
    #[error("the site refused the request (HTTP {0})")]
    Blocked(u16),
    #[error("unexpected answer from the site: {0}")]
    UnexpectedAnswer(String),
    #[error("the site's format has changed: {0}")]
    FormatChanged(String),
    #[error("the database was written by a newer version of this program")]
    NewerDatabase,
    #[error("database: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("file: {0}")]
    File(#[from] std::io::Error),
    #[error("JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("internal: {0}")]
    Internal(String),
}

impl Error {
    /// Stable name for programs.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Usage(_) => "usage",
            Self::UnknownCursor => "unknown_cursor",
            Self::NoData => "no_data",
            Self::Busy => "busy",
            Self::Unreachable(_) => "unreachable",
            Self::Blocked(_) => "blocked",
            Self::UnexpectedAnswer(_) => "unexpected_answer",
            Self::FormatChanged(_) => "format_changed",
            Self::NewerDatabase => "newer_database",
            Self::Database(_) => "database",
            Self::File(_) => "file",
            Self::Json(_) | Self::Internal(_) => "internal",
        }
    }

    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Usage(_) | Self::UnknownCursor => 2,
            Self::Busy => 3,
            _ => 1,
        }
    }
}

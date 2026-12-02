//! Storage: per-book SQLite + image files, app-level database, library of books.

mod appdb;
mod book;
mod library;

pub use appdb::{fingerprint, AppDb, EquipmentMap, InstructionVersion, KeyRow, LogRow};
pub use book::{Book, BookStats, ExtractMeta, OpenReport, PageSort, PartGroup};
pub use library::{check_root, BookSummary, Library, RootCheck};

use domain::VerifyBlocker;

#[derive(thiserror::Error, Debug)]
pub enum StoreError {
    #[error("Database error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("File error: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Json(#[from] serde_json::Error),
    /// A message that is safe to show to the user as it is.
    #[error("{0}")]
    Invalid(String),
    #[error("A book named \"{0}\" already exists")]
    BookExists(String),
    #[error("Page {0} was not found")]
    NoPage(i64),
    #[error("This page can't be verified yet")]
    Blocked(Vec<VerifyBlocker>),
}

pub type Result<T> = std::result::Result<T, StoreError>;

pub(crate) fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

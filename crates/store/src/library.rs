//! The root folder: one folder per Register Book, each holding `book.db` and the images.

use crate::{Book, OpenReport, Result, StoreError};
use domain::sanitize_filename;
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const DB_FILE: &str = "book.db";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct RootCheck {
    pub exists: bool,
    pub writable: bool,
    pub warnings: Vec<String>,
}

/// Checks that the folder exists and can be written to, and warns about
/// locations where SQLite files and sync clients do not mix well.
pub fn check_root(root: &Path) -> RootCheck {
    let exists = root.is_dir();
    let mut writable = false;
    if exists {
        let probe = root.join(".regscan_write_test");
        writable = std::fs::write(&probe, b"x").is_ok();
        let _ = std::fs::remove_file(&probe);
    }
    let mut warnings = Vec::new();
    let text = root.to_string_lossy().to_lowercase();
    if text.starts_with("\\\\") {
        warnings.push("This looks like a network location. A local folder is safer for the book databases.".to_string());
    }
    if ["onedrive", "dropbox", "google drive", "googledrive", "icloud"].iter().any(|k| text.contains(k)) {
        warnings.push("This folder looks cloud-synced. Sync clients can lock or corrupt the book databases; use a local folder.".to_string());
    }
    RootCheck { exists, writable, warnings }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct BookSummary {
    pub name: String,
    pub pages: i64,
    pub verified: i64,
    pub empty_pages: i64,
    /// Set when the database could not be read (for example it is open elsewhere).
    pub error: Option<String>,
}

pub struct Library {
    root: PathBuf,
}

impl Library {
    pub fn new(root: impl Into<PathBuf>) -> Result<Library> {
        let root = root.into();
        std::fs::create_dir_all(&root)?;
        Ok(Library { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn folder_names(&self) -> Result<Vec<String>> {
        let mut out = Vec::new();
        for e in std::fs::read_dir(&self.root)? {
            let e = e?;
            if e.file_type()?.is_dir() {
                out.push(e.file_name().to_string_lossy().to_string());
            }
        }
        Ok(out)
    }

    /// Home lists the folders under the root that contain a `book.db`.
    pub fn list_books(&self) -> Result<Vec<BookSummary>> {
        let mut books = Vec::new();
        for name in self.folder_names()? {
            let db = self.root.join(&name).join(DB_FILE);
            if !db.is_file() {
                continue;
            }
            let summary = match Connection::open_with_flags(&db, OpenFlags::SQLITE_OPEN_READ_ONLY).and_then(|c| {
                c.query_row(
                    "SELECT COUNT(*), COALESCE(SUM(verify_state='verified'),0), COALESCE(SUM(is_empty),0) FROM pages",
                    [],
                    |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)),
                )
            }) {
                Ok((pages, verified, empty_pages)) => BookSummary { name: name.clone(), pages, verified, empty_pages, error: None },
                Err(e) => BookSummary { name: name.clone(), pages: 0, verified: 0, empty_pages: 0, error: Some(e.to_string()) },
            };
            books.push(summary);
        }
        books.sort_by_key(|b| domain::natural_key(&b.name));
        Ok(books)
    }

    fn validate_new_name(&self, name: &str, ignore: Option<&str>) -> Result<String> {
        let name = name.trim();
        if name.is_empty() {
            return Err(StoreError::Invalid("Enter a name for the register book".into()));
        }
        let folder = sanitize_filename(name);
        let lower = folder.to_lowercase();
        let clash = self
            .folder_names()?
            .iter()
            .any(|n| n.to_lowercase() == lower && ignore.map(|i| i.to_lowercase() != lower).unwrap_or(true));
        if clash {
            return Err(StoreError::BookExists(folder));
        }
        Ok(folder)
    }

    pub fn create_book(&self, name: &str) -> Result<Book> {
        let folder = self.validate_new_name(name, None)?;
        let dir = self.root.join(&folder);
        std::fs::create_dir_all(&dir)?;
        Book::create(dir, &folder)
    }

    pub fn open_book(&self, name: &str) -> Result<(Book, OpenReport)> {
        let dir = self.root.join(name);
        if !dir.join(DB_FILE).is_file() {
            return Err(StoreError::Invalid(format!("\"{name}\" was not found under the root folder")));
        }
        Book::open(dir)
    }

    /// Renames the book folder. The book must not be open.
    pub fn rename_book(&self, old: &str, new: &str) -> Result<String> {
        let folder = self.validate_new_name(new, Some(old))?;
        if folder == old {
            return Ok(folder);
        }
        std::fs::rename(self.root.join(old), self.root.join(&folder))
            .map_err(|_| StoreError::Invalid("The folder is in use. Close the book and any open files, then try again.".into()))?;
        // Keep the stored name in step with the folder name.
        let db = self.root.join(&folder).join(DB_FILE);
        Connection::open(db)?.execute("UPDATE book SET name=?1 WHERE id=1", [&folder])?;
        Ok(folder)
    }
}

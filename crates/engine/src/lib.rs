//! The application facade: everything the Tauri shell and the CLI call.
//! No UI code and no Windows-only code lives here, so it is fully testable.

mod app;
mod password;
mod secrets;
mod session;

pub use app::{App, AppError, ExtractionPrep, KeyView};
pub use xlsx::SheetPreview;
pub use password::{embedded_hash, hash_password, verify_against, verify_password, UnlockSession, DEFAULT_PASSWORD_HASH};
#[cfg(windows)]
pub use secrets::WindowsSecretStore;
pub use session::{CmdError, CmdResult, ExportProgress, ExtractResult, ImportReport, OpenInfo, Overview, ScannerStatus, Session};
pub use secrets::{FileSecretStore, SecretError, SecretStore};

/// Instruction used until someone saves their own version in Settings.
pub const DEFAULT_INSTRUCTION: &str = include_str!("default_instruction.md");

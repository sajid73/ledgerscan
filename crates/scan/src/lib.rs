//! Scanner access. The app talks to the `Scanner` trait only.
//! - `MockScanner` serves images from a folder (tests, demos, no hardware).
//! - `WiaScanner` (Windows only) drives WIA through a PowerShell bridge.
//!   Its parsing and error mapping are portable and tested here; the live
//!   call needs real hardware and has NOT been run in the build sandbox.

mod jpeg;
mod mock;
mod wia;

pub use jpeg::to_jpeg;
pub use mock::MockScanner;
pub use wia::{map_wia_error, parse_devices, parse_scan_result, scan_script, list_script, WiaScanner};

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ScannerInfo {
    pub id: String,
    pub name: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ScanOptions {
    pub dpi: u32,
    pub color: bool,
    pub jpeg_quality: u8,
}

impl Default for ScanOptions {
    fn default() -> Self {
        ScanOptions { dpi: 300, color: true, jpeg_quality: 90 }
    }
}

#[derive(thiserror::Error, Debug, Clone, PartialEq)]
pub enum ScanError {
    #[error("No scanner found. Connect it and switch it on.")]
    NoScanner,
    #[error("The scanner is switched off or not connected.")]
    Offline,
    #[error("The scanner is busy. Try again in a moment.")]
    Busy,
    #[error("The scanner cover is open or the scanner reported a problem: {0}")]
    Device(String),
    #[error("Scanning is only available on Windows.")]
    Unsupported,
    #[error("The scan could not be read: {0}")]
    BadImage(String),
    #[error("Scanner error: {0}")]
    Other(String),
}

pub trait Scanner: Send + Sync {
    /// Connected scanners; an empty list means none found.
    fn devices(&self) -> Result<Vec<ScannerInfo>, ScanError>;
    /// One page as JPEG bytes. `device_id` None means the first scanner.
    fn scan(&self, device_id: Option<&str>, opts: &ScanOptions) -> Result<Vec<u8>, ScanError>;
}

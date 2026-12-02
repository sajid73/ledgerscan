use crate::{to_jpeg, ScanError, ScanOptions, Scanner, ScannerInfo};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Serves the images of a folder one by one (sorted by name), then reports
/// an empty feeder as `Device`. `connected(false)` simulates a missing scanner.
pub struct MockScanner {
    files: Mutex<Vec<PathBuf>>,
    connected: bool,
}

impl MockScanner {
    pub fn from_folder(dir: &Path) -> std::io::Result<MockScanner> {
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir)?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.extension()
                    .and_then(|e| e.to_str())
                    .map(|e| matches!(e.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png" | "bmp" | "tif" | "tiff"))
                    .unwrap_or(false)
            })
            .collect();
        files.sort();
        files.reverse(); // pop() takes from the end
        Ok(MockScanner { files: Mutex::new(files), connected: true })
    }

    pub fn disconnected() -> MockScanner {
        MockScanner { files: Mutex::new(vec![]), connected: false }
    }

    pub fn remaining(&self) -> usize {
        self.files.lock().unwrap().len()
    }
}

impl Scanner for MockScanner {
    fn devices(&self) -> Result<Vec<ScannerInfo>, ScanError> {
        Ok(if self.connected { vec![ScannerInfo { id: "mock-1".into(), name: "Demo flatbed scanner".into() }] } else { vec![] })
    }

    fn scan(&self, _id: Option<&str>, opts: &ScanOptions) -> Result<Vec<u8>, ScanError> {
        if !self.connected {
            return Err(ScanError::NoScanner);
        }
        let next = self.files.lock().unwrap().pop();
        let path = next.ok_or_else(|| ScanError::Device("no more demo images".into()))?;
        let bytes = std::fs::read(&path).map_err(|e| ScanError::Other(e.to_string()))?;
        to_jpeg(&bytes, opts.jpeg_quality)
    }
}

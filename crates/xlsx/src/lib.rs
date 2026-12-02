//! Excel: the one-way export workbook, and the equipment list import.

mod equipment;
mod export;

pub use equipment::{equipment_from_sheet, read_sheet, sheet_names, EquipmentImport, SheetPreview};
pub use export::export_workbook;

#[derive(thiserror::Error, Debug)]
pub enum XlsxError {
    /// The target file is open in Excel (or otherwise locked).
    #[error("The file is open in Excel. Close it and try again.")]
    FileLocked,
    #[error("Could not write the workbook: {0}")]
    Write(String),
    #[error("Could not read the workbook: {0}")]
    Read(String),
    #[error("{0}")]
    Invalid(String),
}

pub type Result<T> = std::result::Result<T, XlsxError>;

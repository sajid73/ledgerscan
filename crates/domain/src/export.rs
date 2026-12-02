//! Row shapes handed from the store to the Excel exporter.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct ExportPage {
    pub book: String,
    pub part_no: String,
    pub page_no: String,
    pub page_sort_key: String,
    pub image_file: String,
    /// Relative to the root folder, for example `Book 01\PN 101.jpg`.
    pub image_path: String,
    pub scanned_at: String,
    pub verification: String,
    pub empty_page: bool,
    pub verified_by: String,
    pub verified_at: String,
    pub tx_count: i64,
    pub duplicate_page_no: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct ExportTx {
    pub book: String,
    pub part_no: String,
    pub page_no: String,
    pub image_file: String,
    pub issue_slip_no: String,
    pub requested_date: String,
    pub approved_date: String,
    pub consumption_year: Option<i32>,
    pub quantity: Option<f64>,
    pub equipment: String,
    pub issued_to: String,
    pub remark: String,
    pub balance_before: Option<f64>,
    pub remaining_balance: Option<f64>,
    pub balance_check: String,
    pub source: String,
    pub needs_review: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct OverviewRow {
    pub book: String,
    pub pages: i64,
    pub verified: i64,
    pub not_verified: i64,
    pub empty_pages: i64,
    pub transactions: i64,
    pub rows_needing_review: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct ExportData {
    pub pages: Vec<ExportPage>,
    pub transactions: Vec<ExportTx>,
    pub overview: Vec<OverviewRow>,
}

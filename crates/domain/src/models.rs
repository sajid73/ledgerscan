//! Shared data types used by every crate.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    EquipmentNo,
    IssueSlipNo,
    RequestedDate,
    ApprovedDate,
    Quantity,
    IssuedTo,
    Remark,
    BalanceBefore,
    RemainingBalance,
}

impl Field {
    pub const ALL: [Field; 9] = [
        Field::EquipmentNo,
        Field::IssueSlipNo,
        Field::RequestedDate,
        Field::ApprovedDate,
        Field::Quantity,
        Field::IssuedTo,
        Field::Remark,
        Field::BalanceBefore,
        Field::RemainingBalance,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Field::EquipmentNo => "equipment_no",
            Field::IssueSlipNo => "issue_slip_no",
            Field::RequestedDate => "requested_date",
            Field::ApprovedDate => "approved_date",
            Field::Quantity => "quantity",
            Field::IssuedTo => "issued_to",
            Field::Remark => "remark",
            Field::BalanceBefore => "balance_before",
            Field::RemainingBalance => "remaining_balance",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Field::EquipmentNo => "Equipment no",
            Field::IssueSlipNo => "Issue slip no",
            Field::RequestedDate => "Requested date",
            Field::ApprovedDate => "Approved date",
            Field::Quantity => "Quantity",
            Field::IssuedTo => "Issued to",
            Field::Remark => "Remark",
            Field::BalanceBefore => "Balance before",
            Field::RemainingBalance => "Remaining balance",
        }
    }

    /// Default "required" set from the plan.
    pub fn default_required() -> Vec<Field> {
        vec![
            Field::EquipmentNo,
            Field::IssueSlipNo,
            Field::ApprovedDate,
            Field::Quantity,
            Field::IssuedTo,
        ]
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum QuantityMode {
    #[default]
    Whole,
    Fractional,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TxSource {
    Extracted,
    Manual,
    Edited,
}

impl TxSource {
    pub fn as_str(self) -> &'static str {
        match self {
            TxSource::Extracted => "extracted",
            TxSource::Manual => "manual",
            TxSource::Edited => "edited",
        }
    }
    pub fn parse(s: &str) -> TxSource {
        match s {
            "extracted" => TxSource::Extracted,
            "edited" => TxSource::Edited,
            _ => TxSource::Manual,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ExtractState {
    /// Never tried.
    None,
    Running,
    /// Tried and failed or cancelled; Extract again still works.
    Pending,
    Done,
    /// The user typed the rows by hand.
    Manual,
}

impl ExtractState {
    pub fn as_str(self) -> &'static str {
        match self {
            ExtractState::None => "none",
            ExtractState::Running => "running",
            ExtractState::Pending => "pending",
            ExtractState::Done => "done",
            ExtractState::Manual => "manual",
        }
    }
    pub fn parse(s: &str) -> ExtractState {
        match s {
            "running" => ExtractState::Running,
            "pending" => ExtractState::Pending,
            "done" => ExtractState::Done,
            "manual" => ExtractState::Manual,
            _ => ExtractState::None,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum VerifyState {
    NotVerified,
    Verified,
}

impl VerifyState {
    pub fn as_str(self) -> &'static str {
        match self {
            VerifyState::NotVerified => "not_verified",
            VerifyState::Verified => "verified",
        }
    }
    pub fn parse(s: &str) -> VerifyState {
        if s == "verified" {
            VerifyState::Verified
        } else {
            VerifyState::NotVerified
        }
    }
}

/// One equipment number on a transaction, resolved against the imported list.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct EquipmentRef {
    pub equipment_no: String,
    pub in_list: bool,
}

/// What the UI or the extractor hands to the store. `id` is set for rows that
/// already exist, so edits can be diffed into the edit log.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct TxInput {
    #[serde(default)]
    pub id: Option<i64>,
    #[serde(default)]
    pub equipment: Vec<String>,
    #[serde(default)]
    pub issue_slip_no: Option<String>,
    #[serde(default)]
    pub requested_date: Option<String>,
    #[serde(default)]
    pub approved_date: Option<String>,
    #[serde(default)]
    pub quantity: Option<f64>,
    #[serde(default)]
    pub balance_before: Option<f64>,
    #[serde(default)]
    pub remaining_balance: Option<f64>,
    #[serde(default)]
    pub issued_to: Option<String>,
    #[serde(default)]
    pub remark: Option<String>,
    /// Fields still waiting for the verifier to confirm or replace.
    #[serde(default)]
    pub uncertain: Vec<Field>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Tx {
    pub id: i64,
    pub page_id: i64,
    pub row_order: i64,
    pub equipment: Vec<EquipmentRef>,
    pub issue_slip_no: Option<String>,
    pub requested_date: Option<String>,
    pub approved_date: Option<String>,
    pub quantity: Option<f64>,
    pub balance_before: Option<f64>,
    pub remaining_balance: Option<f64>,
    pub issued_to: Option<String>,
    pub remark: Option<String>,
    pub source: TxSource,
    pub uncertain: Vec<Field>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Page {
    pub id: i64,
    pub page_no: String,
    pub part_no: String,
    pub image_file: String,
    pub scanned_at: String,
    pub extract_state: ExtractState,
    pub extract_model: Option<String>,
    pub extract_key_label: Option<String>,
    pub extract_ms: Option<i64>,
    pub extracted_at: Option<String>,
    pub is_empty: bool,
    pub verify_state: VerifyState,
    pub verified_by: Option<String>,
    pub verified_at: Option<String>,
    pub tx_count: i64,
    /// Another page in the same book has the same page number.
    pub duplicate_page_no: bool,
}

/// Looks up the canonical equipment number from the imported list.
pub trait EquipmentLookup {
    fn canonical(&self, raw: &str) -> Option<String>;
}

pub struct NoEquipment;
impl EquipmentLookup for NoEquipment {
    fn canonical(&self, _raw: &str) -> Option<String> {
        None
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum KeyState {
    Available,
    DailyLimit,
    Invalid,
}

impl KeyState {
    pub fn as_str(self) -> &'static str {
        match self {
            KeyState::Available => "available",
            KeyState::DailyLimit => "daily_limit",
            KeyState::Invalid => "invalid",
        }
    }
    pub fn parse(s: &str) -> KeyState {
        match s {
            "daily_limit" => KeyState::DailyLimit,
            "invalid" => KeyState::Invalid,
            _ => KeyState::Available,
        }
    }
}

/// Everything under Settings. Stored as one JSON value in the app database.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub root_folder: Option<String>,
    pub quantity_mode: QuantityMode,
    pub model: String,
    pub required_fields: Vec<Field>,
    /// Attempts per key on server or network errors.
    pub retry_attempts: u32,
    /// Seconds between attempts.
    pub retry_wait_seconds: u32,
    /// Minutes the Settings screen stays unlocked.
    pub unlock_minutes: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            root_folder: None,
            quantity_mode: QuantityMode::Whole,
            model: "gemini-3.5-flash-lite".to_string(),
            required_fields: Field::default_required(),
            retry_attempts: 5,
            retry_wait_seconds: 10,
            unlock_minutes: 10,
        }
    }
}

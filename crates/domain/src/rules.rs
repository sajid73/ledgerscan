//! Verification and balance rules.

use crate::models::{Field, Tx};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BalanceCheck {
    Ok,
    Mismatch,
    Unknown,
}

/// `balance_before - quantity == remaining_balance`. A warning only; it never blocks.
pub fn balance_check(before: Option<f64>, qty: Option<f64>, remaining: Option<f64>) -> BalanceCheck {
    match (before, qty, remaining) {
        (Some(b), Some(q), Some(r)) => {
            if ((b - q) - r).abs() < 1e-6 {
                BalanceCheck::Ok
            } else {
                BalanceCheck::Mismatch
            }
        }
        _ => BalanceCheck::Unknown,
    }
}

fn has_value(tx: &Tx, f: Field) -> bool {
    let text = |o: &Option<String>| o.as_ref().map(|s| !s.trim().is_empty()).unwrap_or(false);
    match f {
        Field::EquipmentNo => !tx.equipment.is_empty(),
        Field::IssueSlipNo => text(&tx.issue_slip_no),
        Field::RequestedDate => text(&tx.requested_date),
        Field::ApprovedDate => text(&tx.approved_date),
        Field::Quantity => tx.quantity.is_some(),
        Field::IssuedTo => text(&tx.issued_to),
        Field::Remark => text(&tx.remark),
        Field::BalanceBefore => tx.balance_before.is_some(),
        Field::RemainingBalance => tx.remaining_balance.is_some(),
    }
}

/// A field is unresolved when it is flagged uncertain, or when it is required and empty.
pub fn unresolved_fields(tx: &Tx, required: &[Field]) -> Vec<Field> {
    Field::ALL
        .into_iter()
        .filter(|f| tx.uncertain.contains(f) || (required.contains(f) && !has_value(tx, *f)))
        .collect()
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum VerifyBlocker {
    /// No rows and not marked empty.
    NoTransactions,
    /// Row `row` (1-based) still has fields to confirm or fill.
    Unresolved { row: usize, fields: Vec<Field> },
}

/// Mark Verified is allowed only when every required field holds checked data,
/// and the page has rows or has been marked empty.
pub fn verify_blockers(is_empty: bool, txs: &[Tx], required: &[Field]) -> Vec<VerifyBlocker> {
    let mut out = Vec::new();
    if txs.is_empty() {
        if !is_empty {
            out.push(VerifyBlocker::NoTransactions);
        }
        return out;
    }
    for (i, tx) in txs.iter().enumerate() {
        let fields = unresolved_fields(tx, required);
        if !fields.is_empty() {
            out.push(VerifyBlocker::Unresolved { row: i + 1, fields });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{EquipmentRef, TxSource};

    fn tx() -> Tx {
        Tx {
            id: 1,
            page_id: 1,
            row_order: 0,
            equipment: vec![EquipmentRef { equipment_no: "RST-4527".into(), in_list: true }],
            issue_slip_no: Some("IR-196".into()),
            requested_date: None,
            approved_date: Some("2025-04-29".into()),
            quantity: Some(1.0),
            balance_before: Some(9.0),
            remaining_balance: Some(8.0),
            issued_to: Some("Azam".into()),
            remark: None,
            source: TxSource::Extracted,
            uncertain: vec![],
        }
    }

    #[test]
    fn balance() {
        assert_eq!(balance_check(Some(9.0), Some(1.0), Some(8.0)), BalanceCheck::Ok);
        assert_eq!(balance_check(Some(9.0), Some(2.0), Some(8.0)), BalanceCheck::Mismatch);
        assert_eq!(balance_check(None, Some(2.0), Some(8.0)), BalanceCheck::Unknown);
        assert_eq!(balance_check(Some(0.3), Some(0.1), Some(0.2)), BalanceCheck::Ok);
    }

    #[test]
    fn complete_row_passes_with_default_required() {
        let req = Field::default_required();
        assert!(verify_blockers(false, &[tx()], &req).is_empty());
    }

    #[test]
    fn optional_fields_do_not_block() {
        // requested_date and remark are empty but not required
        let req = Field::default_required();
        assert!(unresolved_fields(&tx(), &req).is_empty());
    }

    #[test]
    fn uncertain_or_missing_required_blocks() {
        let req = Field::default_required();
        let mut t = tx();
        t.uncertain = vec![Field::ApprovedDate];
        t.issue_slip_no = None;
        let b = verify_blockers(false, &[t], &req);
        assert_eq!(
            b,
            vec![VerifyBlocker::Unresolved {
                row: 1,
                fields: vec![Field::IssueSlipNo, Field::ApprovedDate]
            }]
        );
    }

    #[test]
    fn empty_page_rules() {
        let req = Field::default_required();
        assert_eq!(verify_blockers(false, &[], &req), vec![VerifyBlocker::NoTransactions]);
        assert!(verify_blockers(true, &[], &req).is_empty());
    }

    #[test]
    fn an_uncertain_optional_field_still_blocks() {
        let req = Field::default_required();
        let mut t = tx();
        t.uncertain = vec![Field::Remark];
        assert_eq!(unresolved_fields(&t, &req), vec![Field::Remark]);
    }
}

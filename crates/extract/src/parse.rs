//! Gemini response schema and a lenient, validating parser.

use domain::{is_iso_date, is_marker, Field, QuantityMode, TxInput};
use serde_json::{json, Value};

#[derive(thiserror::Error, Debug, PartialEq)]
pub enum ParseError {
    #[error("the answer is not valid JSON")]
    NotJson,
    #[error("the answer is JSON but not a list of transactions")]
    NotAList,
    #[error("item {0} is not an object")]
    NotAnObject(usize),
}

/// Structured-output schema sent to Gemini (OpenAPI subset). All nine fields; nullable where unknown.
pub fn response_schema(mode: QuantityMode) -> Value {
    let num = match mode {
        QuantityMode::Whole => "INTEGER",
        QuantityMode::Fractional => "NUMBER",
    };
    let nullable_text = json!({"type": "STRING", "nullable": true});
    let nullable_num = json!({"type": num, "nullable": true});
    json!({
        "type": "ARRAY",
        "items": {
            "type": "OBJECT",
            "properties": {
                "equipment_no": {"type": "ARRAY", "items": {"type": "STRING"}},
                "issue_slip_number": nullable_text,
                "requested_date": nullable_text,
                "approved_date": nullable_text,
                "consumption_quantity": nullable_num,
                "issued_to": nullable_text,
                "remark": nullable_text,
                "balance_before": nullable_num,
                "remaining_balance": nullable_num,
                "uncertain": {"type": "ARRAY", "items": {"type": "STRING"}}
            },
            "required": ["equipment_no", "issue_slip_number", "requested_date", "approved_date",
                         "consumption_quantity", "issued_to", "remark", "balance_before",
                         "remaining_balance", "uncertain"]
        }
    })
}

fn field_from_name(s: &str) -> Option<Field> {
    Some(match s.trim() {
        "equipment_no" | "equipment" => Field::EquipmentNo,
        "issue_slip_number" | "issue_slip_no" => Field::IssueSlipNo,
        "requested_date" => Field::RequestedDate,
        "approved_date" => Field::ApprovedDate,
        "consumption_quantity" | "quantity" => Field::Quantity,
        "issued_to" => Field::IssuedTo,
        "remark" => Field::Remark,
        "balance_before" => Field::BalanceBefore,
        "remaining_balance" => Field::RemainingBalance,
        _ => return None,
    })
}

fn strip_fences(text: &str) -> &str {
    let t = text.trim();
    let t = t.strip_prefix("```json").or_else(|| t.strip_prefix("```")).unwrap_or(t);
    t.strip_suffix("```").unwrap_or(t).trim()
}

fn mark(unc: &mut Vec<Field>, f: Field) {
    if !unc.contains(&f) {
        unc.push(f);
    }
}

fn text_field(obj: &Value, key: &str, f: Field, unc: &mut Vec<Field>) -> Option<String> {
    match obj.get(key) {
        Some(Value::String(s)) => {
            let t = s.trim();
            if t.is_empty() {
                None
            } else if is_marker(t) {
                mark(unc, f);
                None
            } else {
                Some(t.to_string())
            }
        }
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    }
}

fn date_field(obj: &Value, key: &str, f: Field, unc: &mut Vec<Field>) -> Option<String> {
    let v = text_field(obj, key, f, unc)?;
    if is_iso_date(&v) {
        Some(v)
    } else {
        mark(unc, f);
        None
    }
}

fn num_field(obj: &Value, key: &str, f: Field, mode: QuantityMode, unc: &mut Vec<Field>) -> Option<f64> {
    let v = match obj.get(key) {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) if is_marker(s) => {
            mark(unc, f);
            return None;
        }
        Some(Value::String(s)) => s.trim().parse::<f64>().ok(),
        _ => return None,
    };
    match v {
        Some(x) if x.is_finite() && x >= 0.0 => {
            if mode == QuantityMode::Whole && x.fract() != 0.0 {
                // A fraction in whole-number mode cannot be trusted; the verifier decides.
                mark(unc, f);
                None
            } else {
                Some(x)
            }
        }
        Some(_) => {
            mark(unc, f);
            None
        }
        None => {
            if obj.get(key).map(|v| !v.is_null()).unwrap_or(false) {
                mark(unc, f);
            }
            None
        }
    }
}

/// Parses Gemini's answer into rows. Old-style `[[...]]` markers become empty values flagged uncertain.
pub fn parse_response(text: &str, mode: QuantityMode) -> Result<Vec<TxInput>, ParseError> {
    let v: Value = serde_json::from_str(strip_fences(text)).map_err(|_| ParseError::NotJson)?;
    let list = v.as_array().ok_or(ParseError::NotAList)?;
    let mut out = Vec::with_capacity(list.len());
    for (i, item) in list.iter().enumerate() {
        if !item.is_object() {
            return Err(ParseError::NotAnObject(i + 1));
        }
        let mut unc: Vec<Field> = Vec::new();
        let mut equipment = Vec::new();
        match item.get("equipment_no") {
            Some(Value::Array(a)) => {
                for e in a {
                    match e.as_str().map(str::trim) {
                        Some(s) if is_marker(s) => mark(&mut unc, Field::EquipmentNo),
                        Some(s) if !s.is_empty() => equipment.push(s.to_string()),
                        _ => {}
                    }
                }
            }
            Some(Value::String(s)) if is_marker(s) => mark(&mut unc, Field::EquipmentNo),
            Some(Value::String(s)) if !s.trim().is_empty() => equipment.push(s.trim().to_string()),
            _ => {}
        }
        let row = TxInput {
            id: None,
            equipment,
            issue_slip_no: text_field(item, "issue_slip_number", Field::IssueSlipNo, &mut unc),
            requested_date: date_field(item, "requested_date", Field::RequestedDate, &mut unc),
            approved_date: date_field(item, "approved_date", Field::ApprovedDate, &mut unc),
            quantity: num_field(item, "consumption_quantity", Field::Quantity, mode, &mut unc),
            balance_before: num_field(item, "balance_before", Field::BalanceBefore, mode, &mut unc),
            remaining_balance: num_field(item, "remaining_balance", Field::RemainingBalance, mode, &mut unc),
            issued_to: text_field(item, "issued_to", Field::IssuedTo, &mut unc),
            remark: text_field(item, "remark", Field::Remark, &mut unc),
            uncertain: vec![],
        };
        if let Some(Value::Array(u)) = item.get("uncertain") {
            for name in u.iter().filter_map(|x| x.as_str()) {
                if let Some(f) = field_from_name(name) {
                    mark(&mut unc, f);
                }
            }
        }
        out.push(TxInput { uncertain: unc, ..row });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_answer() {
        let t = r#"[{"equipment_no":["RST4527","RST4530"],"issue_slip_number":"IR-196","requested_date":null,
            "approved_date":"2025-04-29","consumption_quantity":1,"issued_to":"Azam","remark":null,
            "balance_before":9,"remaining_balance":8,"uncertain":[]}]"#;
        let rows = parse_response(t, QuantityMode::Whole).unwrap();
        assert_eq!(rows.len(), 1);
        let r = &rows[0];
        assert_eq!(r.equipment, vec!["RST4527", "RST4530"]);
        assert_eq!(r.issue_slip_no.as_deref(), Some("IR-196"));
        assert_eq!(r.requested_date, None);
        assert_eq!(r.quantity, Some(1.0));
        assert!(r.uncertain.is_empty());
    }

    #[test]
    fn code_fences_and_empty_list() {
        assert_eq!(parse_response("```json\n[]\n```", QuantityMode::Whole).unwrap().len(), 0);
        assert_eq!(parse_response("[]", QuantityMode::Whole).unwrap().len(), 0);
    }

    #[test]
    fn old_markers_become_uncertain_empty_values() {
        let t = r#"[{"equipment_no":["[[EQP-UNKNOWN]]"],"issue_slip_number":"[[IR-UNKNOWN]]","requested_date":"[[YYYY-MM-DD]]",
            "approved_date":"2018-09-06","consumption_quantity":6,"issued_to":"Pangaon ICT, Dhaka","remark":"[[REMARK_UNKNOWN]]"}]"#;
        let r = &parse_response(t, QuantityMode::Whole).unwrap()[0];
        assert!(r.equipment.is_empty());
        assert_eq!(r.issue_slip_no, None);
        assert_eq!(r.remark, None);
        assert_eq!(r.approved_date.as_deref(), Some("2018-09-06"));
        for f in [Field::EquipmentNo, Field::IssueSlipNo, Field::RequestedDate, Field::Remark] {
            assert!(r.uncertain.contains(&f), "{f:?}");
        }
        assert!(!r.uncertain.contains(&Field::ApprovedDate));
    }

    #[test]
    fn uncertain_list_is_honoured_and_aliases_work() {
        let t = r#"[{"equipment_no":["SC-145"],"issue_slip_number":"IR-1","approved_date":"2025-01-02",
            "consumption_quantity":2,"issued_to":"X","uncertain":["issue_slip_number","consumption_quantity","nonsense"]}]"#;
        let r = &parse_response(t, QuantityMode::Whole).unwrap()[0];
        assert_eq!(r.uncertain, vec![Field::IssueSlipNo, Field::Quantity]);
        assert_eq!(r.issue_slip_no.as_deref(), Some("IR-1")); // value kept, still to be confirmed
    }

    #[test]
    fn bad_dates_and_whole_number_mode() {
        let t = r#"[{"approved_date":"29/04/2025","consumption_quantity":2.5,"balance_before":"7","remaining_balance":5}]"#;
        let r = &parse_response(t, QuantityMode::Whole).unwrap()[0];
        assert_eq!(r.approved_date, None);
        assert_eq!(r.quantity, None);
        assert_eq!(r.balance_before, Some(7.0));
        assert!(r.uncertain.contains(&Field::ApprovedDate));
        assert!(r.uncertain.contains(&Field::Quantity));
        let r = &parse_response(t, QuantityMode::Fractional).unwrap()[0];
        assert_eq!(r.quantity, Some(2.5));
    }

    #[test]
    fn broken_answers_are_errors() {
        assert_eq!(parse_response("not json", QuantityMode::Whole), Err(ParseError::NotJson));
        assert_eq!(parse_response("{\"a\":1}", QuantityMode::Whole), Err(ParseError::NotAList));
        assert_eq!(parse_response("[1]", QuantityMode::Whole), Err(ParseError::NotAnObject(1)));
        assert_eq!(parse_response("", QuantityMode::Whole), Err(ParseError::NotJson));
    }

    #[test]
    fn schema_follows_quantity_mode() {
        let whole = response_schema(QuantityMode::Whole);
        let frac = response_schema(QuantityMode::Fractional);
        assert_eq!(whole["items"]["properties"]["consumption_quantity"]["type"], "INTEGER");
        assert_eq!(frac["items"]["properties"]["consumption_quantity"]["type"], "NUMBER");
        assert!(whole["items"]["properties"].get("page_number").is_none());
        assert!(whole["items"]["properties"].get("part_number").is_none());
        assert!(whole["items"]["properties"].get("consumption_year").is_none());
    }
}

use crate::{Result, XlsxError};
use calamine::{open_workbook_auto, Data, Reader};
use domain::normalize_equipment;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::path::Path;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SheetPreview {
    pub sheet: String,
    /// First non-empty row.
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

fn cell(d: &Data) -> String {
    match d {
        Data::Empty => String::new(),
        other => other.to_string().trim().to_string(),
    }
}

pub fn sheet_names(path: &Path) -> Result<Vec<String>> {
    let wb = open_workbook_auto(path).map_err(|e| XlsxError::Read(e.to_string()))?;
    Ok(wb.sheet_names().to_vec())
}

/// Reads one sheet (the first by default). The import screen shows `headers`
/// and lets the user choose the equipment number column.
pub fn read_sheet(path: &Path, sheet: Option<&str>) -> Result<SheetPreview> {
    let mut wb = open_workbook_auto(path).map_err(|e| XlsxError::Read(e.to_string()))?;
    let name = match sheet {
        Some(s) => s.to_string(),
        None => wb.sheet_names().first().cloned().ok_or_else(|| XlsxError::Invalid("The workbook has no sheets".into()))?,
    };
    let range = wb.worksheet_range(&name).map_err(|e| XlsxError::Read(e.to_string()))?;
    let mut all: Vec<Vec<String>> = range.rows().map(|r| r.iter().map(cell).collect()).collect();
    // Title rows above the table are common: the header is the first of the
    // fullest rows among the first ten non-empty rows.
    let filled = |r: &Vec<String>| r.iter().filter(|c| !c.is_empty()).count();
    let candidates: Vec<usize> = (0..all.len()).filter(|&i| filled(&all[i]) > 0).take(10).collect();
    let best = candidates.iter().map(|&i| filled(&all[i])).max().ok_or_else(|| XlsxError::Invalid("The sheet is empty".into()))?;
    let first = *candidates.iter().find(|&&i| filled(&all[i]) == best).unwrap();
    let mut all: Vec<Vec<String>> = all.split_off(first);
    let headers = all.remove(0);
    // Drop trailing columns with no header and no data? Keep as is; the user picks columns by name.
    Ok(SheetPreview { sheet: name, headers, rows: all })
}

#[derive(Debug, Clone, PartialEq)]
pub struct EquipmentImport {
    /// (equipment number, chosen extra columns by header name)
    pub rows: Vec<(String, Map<String, Value>)>,
    /// (1-based sheet row, reason)
    pub skipped: Vec<(usize, String)>,
    /// Numbers that matched an earlier row once hyphens and spaces are ignored.
    pub duplicates: Vec<String>,
}

pub fn equipment_from_sheet(p: &SheetPreview, number_col: usize, keep_cols: &[usize]) -> Result<EquipmentImport> {
    if number_col >= p.headers.len() {
        return Err(XlsxError::Invalid("Choose the column that holds the equipment number".into()));
    }
    let mut seen = HashSet::new();
    let mut out = EquipmentImport { rows: vec![], skipped: vec![], duplicates: vec![] };
    for (i, row) in p.rows.iter().enumerate() {
        let sheet_row = i + 2; // header is row 1 of the data we kept
        let no = row.get(number_col).map(|s| s.trim()).unwrap_or("");
        if no.is_empty() {
            if row.iter().any(|c| !c.is_empty()) {
                out.skipped.push((sheet_row, "no equipment number".into()));
            }
            continue;
        }
        let key = normalize_equipment(no);
        if !seen.insert(key) {
            out.duplicates.push(no.to_string());
            continue;
        }
        let mut extra = Map::new();
        for &c in keep_cols {
            if c == number_col || c >= p.headers.len() {
                continue;
            }
            let v = row.get(c).cloned().unwrap_or_default();
            if !v.is_empty() {
                extra.insert(p.headers[c].clone(), Value::String(v));
            }
        }
        out.rows.push((no.to_string(), extra));
    }
    if out.rows.is_empty() {
        return Err(XlsxError::Invalid("No equipment numbers were found in that column".into()));
    }
    Ok(out)
}

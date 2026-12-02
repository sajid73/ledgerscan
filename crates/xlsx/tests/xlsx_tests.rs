use calamine::{open_workbook_auto, Data, Reader};
use domain::*;
use regscan_xlsx::*;
use std::io::Read;
use tempfile::tempdir;

fn sample() -> ExportData {
    ExportData {
        pages: vec![
            ExportPage { book: "Book 01".into(), part_no: "007".into(), page_no: "17A".into(), page_sort_key: natural_key("17A"), image_file: "PN 007.jpg".into(), image_path: "Book 01\\PN 007.jpg".into(), scanned_at: "2026-12-02T10:00:00Z".into(), verification: "verified".into(), empty_page: false, verified_by: "sam".into(), verified_at: "2026-12-02T11:00:00Z".into(), tx_count: 2, duplicate_page_no: true },
            ExportPage { book: "Book 01".into(), part_no: "W6141618".into(), page_no: "168".into(), page_sort_key: natural_key("168"), image_file: "PN W6141618.jpg".into(), image_path: "Book 01\\PN W6141618.jpg".into(), scanned_at: "".into(), verification: "not_verified".into(), empty_page: true, ..Default::default() },
        ],
        transactions: vec![ExportTx { book: "Book 01".into(), part_no: "007".into(), page_no: "17A".into(), image_file: "PN 007.jpg".into(), issue_slip_no: "IR-196".into(), approved_date: "2025-04-29".into(), consumption_year: Some(2025), quantity: Some(1.0), equipment: "RST-4527, RST-4530".into(), issued_to: "Azam".into(), balance_before: Some(9.0), remaining_balance: Some(8.0), balance_check: "ok".into(), source: "extracted".into(), needs_review: false, ..Default::default() }],
        overview: vec![OverviewRow { book: "Book 01".into(), pages: 2, verified: 1, not_verified: 1, empty_pages: 1, transactions: 1, rows_needing_review: 0 }],
    }
}

#[test]
fn export_has_three_sheets_text_cells_numbers_filters_and_frozen_headers() {
    let d = tempdir().unwrap();
    let path = d.path().join("export.xlsx");
    let steps = std::sync::Mutex::new(vec![]);
    export_workbook(&path, &sample(), &|n, t, m| steps.lock().unwrap().push((n, t, m.to_string()))).unwrap();
    assert_eq!(steps.lock().unwrap().len(), 3);
    assert_eq!(steps.lock().unwrap()[2], (3, 3, "Writing Overview".to_string()));

    let mut wb = open_workbook_auto(&path).unwrap();
    assert_eq!(wb.sheet_names(), vec!["Pages", "Transactions", "Overview"]);
    let pages = wb.worksheet_range("Pages").unwrap();
    let rows: Vec<Vec<Data>> = pages.rows().map(|r| r.to_vec()).collect();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0][1], Data::String("Part no".into()));
    // text stays text: leading zeros and suffixes survive
    assert_eq!(rows[1][1], Data::String("007".into()));
    assert_eq!(rows[1][2], Data::String("17A".into()));
    assert_eq!(rows[1][7], Data::String("Verified".into()));
    assert_eq!(rows[1][12], Data::String("Yes".into()));
    assert_eq!(rows[1][11], Data::Float(2.0)); // counts are numbers
    assert_eq!(rows[2][7], Data::String("Not verified".into()));
    assert_eq!(rows[2][8], Data::String("Yes".into()));

    let tx = wb.worksheet_range("Transactions").unwrap();
    let r: Vec<Data> = tx.rows().nth(1).unwrap().to_vec();
    assert_eq!(r[4], Data::String("IR-196".into()));
    assert_eq!(r[7], Data::Float(2025.0));
    assert_eq!(r[8], Data::Float(1.0));
    assert_eq!(r[9], Data::String("RST-4527, RST-4530".into()));
    assert_eq!(r[16], Data::String("No".into()));
    assert_eq!(tx.rows().next().unwrap().len(), 17);

    // autofilter and a frozen header row exist in the sheet XML
    let file = std::fs::File::open(&path).unwrap();
    let mut zip = zip::ZipArchive::new(file).unwrap();
    for i in 1..=3 {
        let mut xml = String::new();
        zip.by_name(&format!("xl/worksheets/sheet{i}.xml")).unwrap().read_to_string(&mut xml).unwrap();
        assert!(xml.contains("<autoFilter"), "sheet{i} has no autofilter");
        assert!(xml.contains("state=\"frozen\"") || xml.contains("topLeftCell=\"A2\""), "sheet{i} header is not frozen");
    }
}

#[test]
fn export_with_no_data_still_produces_a_valid_workbook() {
    let d = tempdir().unwrap();
    let path = d.path().join("empty.xlsx");
    export_workbook(&path, &ExportData::default(), &|_, _, _| {}).unwrap();
    let mut wb = open_workbook_auto(&path).unwrap();
    assert_eq!(wb.worksheet_range("Pages").unwrap().rows().count(), 1);
}

#[cfg(unix)]
#[test]
fn a_locked_target_is_reported_as_open_in_excel() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempdir().unwrap();
    let dir = d.path().join("ro");
    std::fs::create_dir(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    let r = export_workbook(&dir.join("x.xlsx"), &sample(), &|_, _, _| {});
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    // running as root can bypass permissions; accept either outcome but never a panic
    if let Err(e) = r {
        assert!(matches!(e, XlsxError::FileLocked | XlsxError::Write(_)));
    }
}

fn write_equipment_xlsx(path: &std::path::Path) {
    use rust_xlsxwriter::Workbook;
    let mut wb = Workbook::new();
    let ws = wb.add_worksheet();
    ws.write_string(0, 0, "Title row that is not the header").unwrap();
    // row 1 is empty on purpose is not needed; header comes after the title row
    ws.write_string(1, 0, "SL").unwrap();
    ws.write_string(1, 1, "Equipment No").unwrap();
    ws.write_string(1, 2, "Equipment Name").unwrap();
    ws.write_string(1, 3, "Load Capacity").unwrap();
    let data = [(1.0, "RST-4527", "KONECRANES REACHSTACKER", "45 TON"), (2.0, "SC-145", "TEREX 4-H STRADDLE CARRIER", "40 TON"), (3.0, "rst4527", "dup of first", "45 TON"), (4.0, "", "no number", "")];
    for (i, (sl, no, name, cap)) in data.iter().enumerate() {
        let r = i as u32 + 2;
        ws.write_number(r, 0, *sl).unwrap();
        if !no.is_empty() {
            ws.write_string(r, 1, *no).unwrap();
        }
        ws.write_string(r, 2, *name).unwrap();
        ws.write_string(r, 3, *cap).unwrap();
    }
    ws.write_number(6, 0, 5.0).unwrap();
    ws.write_number(6, 1, 4003.0).unwrap(); // a number typed as a number
    wb.save(path).unwrap();
}

#[test]
fn equipment_import_picks_columns_skips_blanks_and_reports_duplicates() {
    let d = tempdir().unwrap();
    let path = d.path().join("equipment.xlsx");
    write_equipment_xlsx(&path);
    assert_eq!(sheet_names(&path).unwrap(), vec!["Sheet1"]);
    let preview = read_sheet(&path, None).unwrap();
    assert_eq!(preview.headers, vec!["SL", "Equipment No", "Equipment Name", "Load Capacity"]);
    let imp = equipment_from_sheet(&preview, 1, &[2, 3]).unwrap();
    let numbers: Vec<&str> = imp.rows.iter().map(|r| r.0.as_str()).collect();
    assert_eq!(numbers, vec!["RST-4527", "SC-145", "4003"]);
    assert_eq!(imp.duplicates, vec!["rst4527"]);
    assert_eq!(imp.skipped.len(), 1);
    assert_eq!(imp.skipped[0].1, "no equipment number");
    assert_eq!(imp.rows[0].1.get("Equipment Name").and_then(|v| v.as_str()), Some("KONECRANES REACHSTACKER"));
    assert_eq!(imp.rows[0].1.get("Load Capacity").and_then(|v| v.as_str()), Some("45 TON"));
    assert!(imp.rows[0].1.get("SL").is_none());
    // wrong column choice
    assert!(equipment_from_sheet(&preview, 9, &[]).is_err());
    assert!(equipment_from_sheet(&preview, 3, &[]).is_ok()); // capacity column picked: still imports text
}

#[test]
fn reading_a_missing_or_broken_file_is_an_error_not_a_panic() {
    let d = tempdir().unwrap();
    assert!(read_sheet(&d.path().join("nope.xlsx"), None).is_err());
    let bad = d.path().join("bad.xlsx");
    std::fs::write(&bad, b"not a workbook").unwrap();
    assert!(read_sheet(&bad, None).is_err());
}

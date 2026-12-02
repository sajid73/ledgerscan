use domain::*;
use regscan_store::*;
use tempfile::tempdir;

const JPG: &[u8] = b"\xff\xd8\xff\xe0fake-jpeg\xff\xd9";

fn lib() -> (tempfile::TempDir, Library) {
    let d = tempdir().unwrap();
    let l = Library::new(d.path().join("Scans")).unwrap();
    (d, l)
}

struct Eq1;
impl EquipmentLookup for Eq1 {
    fn canonical(&self, raw: &str) -> Option<String> {
        (normalize_equipment(raw) == "RST4527").then(|| "RST-4527".to_string())
    }
}

fn row(slip: &str, qty: f64) -> TxInput {
    TxInput {
        equipment: vec!["RST4527".into()],
        issue_slip_no: Some(slip.into()),
        approved_date: Some("2025-04-29".into()),
        quantity: Some(qty),
        issued_to: Some("Azam".into()),
        balance_before: Some(9.0),
        remaining_balance: Some(9.0 - qty),
        ..Default::default()
    }
}

#[test]
fn files_are_named_after_the_part_number_with_numbers_for_repeats() {
    let (_d, l) = lib();
    let mut b = l.create_book("Book 01").unwrap();
    assert_eq!(b.plan_image_name("101").unwrap(), "PN 101.jpg");
    let p1 = b.add_page("168", "101", JPG).unwrap();
    let p2 = b.add_page("169", "101", JPG).unwrap();
    let p3 = b.add_page("169", "101", JPG).unwrap(); // same page number again: allowed
    let p4 = b.add_page("17A", "W6141618", JPG).unwrap();
    assert_eq!(p1.image_file, "PN 101.jpg");
    assert_eq!(p2.image_file, "PN 101 (1).jpg");
    assert_eq!(p3.image_file, "PN 101 (2).jpg");
    assert_eq!(p4.image_file, "PN W6141618.jpg");
    for p in [&p1, &p2, &p3, &p4] {
        assert!(b.dir().join(&p.image_file).is_file());
    }
    // no temp files left behind
    let leftovers: Vec<_> = std::fs::read_dir(b.dir()).unwrap().filter_map(|e| e.ok()).filter(|e| e.file_name().to_string_lossy().ends_with(".tmp")).collect();
    assert!(leftovers.is_empty());
    // duplicate page number is flagged, not blocked
    assert!(b.get_page(p2.id).unwrap().duplicate_page_no);
    assert!(!b.get_page(p1.id).unwrap().duplicate_page_no);
}

#[test]
fn part_number_collisions_ignore_case_and_unsafe_characters_become_underscores() {
    let (_d, l) = lib();
    let mut b = l.create_book("B").unwrap();
    let a = b.add_page("1", "abc", JPG).unwrap();
    let c = b.add_page("2", "ABC", JPG).unwrap();
    assert_eq!(a.image_file, "PN abc.jpg");
    assert_eq!(c.image_file, "PN ABC (1).jpg");
    let s = b.add_page("3", "A/B:1", JPG).unwrap();
    assert_eq!(s.image_file, "PN A_B_1.jpg");
    assert_eq!(s.part_no, "A/B:1"); // the real value is kept
}

#[test]
fn both_numbers_are_mandatory() {
    let (_d, l) = lib();
    let mut b = l.create_book("B").unwrap();
    assert!(b.add_page("  ", "101", JPG).is_err());
    assert!(b.add_page("1", "", JPG).is_err());
    assert_eq!(b.stats().unwrap().pages, 0);
    assert!(std::fs::read_dir(b.dir()).unwrap().filter_map(|e| e.ok()).all(|e| e.file_name() == "book.db"));
}

#[test]
fn changing_the_part_number_renames_the_file_and_leaves_other_files_alone() {
    let (_d, l) = lib();
    let mut b = l.create_book("B").unwrap();
    let p1 = b.add_page("1", "101", JPG).unwrap();
    let p2 = b.add_page("2", "101", JPG).unwrap(); // PN 101 (1)
    let p3 = b.add_page("3", "101", JPG).unwrap(); // PN 101 (2)
    let moved = b.update_tags(p2.id, "2", "202").unwrap();
    assert_eq!(moved.image_file, "PN 202.jpg");
    assert!(b.dir().join("PN 202.jpg").is_file());
    assert!(!b.dir().join("PN 101 (1).jpg").exists());
    // others untouched; the gap is reused by the next page
    assert_eq!(b.get_page(p1.id).unwrap().image_file, "PN 101.jpg");
    assert_eq!(b.get_page(p3.id).unwrap().image_file, "PN 101 (2).jpg");
    assert_eq!(b.add_page("4", "101", JPG).unwrap().image_file, "PN 101 (1).jpg");
    // changing only the page number leaves the file alone
    let same = b.update_tags(p1.id, "1A", "101").unwrap();
    assert_eq!(same.image_file, "PN 101.jpg");
    assert_eq!(same.page_no, "1A");
}

#[test]
fn a_failed_rename_rolls_the_tags_back() {
    let (_d, l) = lib();
    let mut b = l.create_book("B").unwrap();
    let p = b.add_page("1", "101", JPG).unwrap();
    std::fs::remove_file(b.dir().join(&p.image_file)).unwrap(); // rename will fail
    let err = b.update_tags(p.id, "1", "999").unwrap_err();
    assert!(err.to_string().contains("could not be renamed"));
    let after = b.get_page(p.id).unwrap();
    assert_eq!(after.part_no, "101");
    assert_eq!(after.image_file, "PN 101.jpg");
}

#[test]
fn an_interrupted_rename_is_finished_when_the_book_opens() {
    let (_d, l) = lib();
    let dir;
    {
        let mut b = l.create_book("B").unwrap();
        let p = b.add_page("1", "101", JPG).unwrap();
        dir = b.dir().to_path_buf();
        b.close().unwrap();
        // simulate a crash after the database was updated but before the file was renamed
        let c = rusqlite::Connection::open(dir.join("book.db")).unwrap();
        c.execute(
            "UPDATE pages SET part_no='202', part_no_key='202', image_file='PN 202.jpg', pending_rename_from='PN 101.jpg' WHERE id=?1",
            [p.id],
        )
        .unwrap();
    }
    let (b, report) = l.open_book("B").unwrap();
    assert_eq!(report.completed_renames, 1);
    assert!(report.missing_files.is_empty());
    assert!(b.dir().join("PN 202.jpg").is_file());
    assert!(!b.dir().join("PN 101.jpg").exists());
}

#[test]
fn missing_image_files_are_reported_on_open() {
    let (_d, l) = lib();
    let mut b = l.create_book("B").unwrap();
    let p = b.add_page("1", "101", JPG).unwrap();
    let dir = b.dir().to_path_buf();
    b.close().unwrap();
    std::fs::remove_file(dir.join(&p.image_file)).unwrap();
    let (_b, report) = l.open_book("B").unwrap();
    assert_eq!(report.missing_files, vec!["PN 101.jpg".to_string()]);
}

#[test]
fn rescan_keeps_the_name_and_clears_extraction_and_verification() {
    let (_d, l) = lib();
    let mut b = l.create_book("B").unwrap();
    let p = b.add_page("1", "101", JPG).unwrap();
    b.replace_extracted(p.id, &[row("IR-1", 1.0)], &ExtractMeta { model: "m".into(), key_label: "Key 1".into(), ms: 5, instruction_version: Some(1) }, &Eq1).unwrap();
    b.mark_verified(p.id, "sam", &Field::default_required()).unwrap();
    let new_bytes = b"\xff\xd8NEW\xff\xd9";
    let after = b.replace_image(p.id, new_bytes).unwrap();
    assert_eq!(after.image_file, "PN 101.jpg");
    assert_eq!(std::fs::read(b.dir().join("PN 101.jpg")).unwrap(), new_bytes);
    assert_eq!(after.tx_count, 0);
    assert_eq!(after.extract_state, ExtractState::None);
    assert_eq!(after.verify_state, VerifyState::NotVerified);
    assert!(!after.is_empty);
}

#[test]
fn extraction_edit_log_and_verification_rules() {
    let (_d, l) = lib();
    let mut b = l.create_book("B").unwrap();
    let p = b.add_page("1", "101", JPG).unwrap();
    let meta = ExtractMeta { model: "m".into(), key_label: "Key 1".into(), ms: 5, instruction_version: None };

    // Gemini left the approved date uncertain and the slip number empty
    let mut r = row("IR-1", 1.0);
    r.issue_slip_no = None;
    r.approved_date = None;
    r.uncertain = vec![Field::IssueSlipNo, Field::ApprovedDate];
    let txs = b.replace_extracted(p.id, &[r, row("IR-2", 2.0)], &meta, &Eq1).unwrap();
    assert_eq!(txs.len(), 2);
    assert_eq!(txs[0].source, TxSource::Extracted);
    assert_eq!(txs[0].equipment, vec![EquipmentRef { equipment_no: "RST-4527".into(), in_list: true }]);
    assert_eq!(b.get_page(p.id).unwrap().extract_state, ExtractState::Done);

    // blocked: row 1 still has unresolved fields
    match b.mark_verified(p.id, "sam", &Field::default_required()).unwrap_err() {
        StoreError::Blocked(list) => assert_eq!(list, vec![VerifyBlocker::Unresolved { row: 1, fields: vec![Field::IssueSlipNo, Field::ApprovedDate] }]),
        e => panic!("unexpected {e}"),
    }

    // the verifier fills the markers
    let mut edit0 = TxInput { id: Some(txs[0].id), ..row("IR-1", 1.0) };
    edit0.uncertain = vec![Field::IssueSlipNo, Field::ApprovedDate];
    let edit1 = TxInput { id: Some(txs[1].id), ..row("IR-2", 2.0) };
    let saved = b.save_rows(p.id, &[edit0, edit1], "sam", &Eq1).unwrap();
    assert_eq!(saved[0].source, TxSource::Edited);
    assert_eq!(saved[1].source, TxSource::Extracted); // unchanged row stays extracted
    assert!(saved[0].uncertain.is_empty()); // edited fields are no longer uncertain
    assert_eq!(b.edit_log_count().unwrap(), 2); // issue slip + approved date
    b.mark_verified(p.id, "sam", &Field::default_required()).unwrap();
    assert_eq!(b.get_page(p.id).unwrap().verify_state, VerifyState::Verified);

    // any later change un-verifies the page
    let mut again = saved.iter().map(|t| TxInput { id: Some(t.id), equipment: vec!["RST4527".into()], issue_slip_no: t.issue_slip_no.clone(), approved_date: t.approved_date.clone(), quantity: t.quantity, issued_to: t.issued_to.clone(), ..Default::default() }).collect::<Vec<_>>();
    again[1].quantity = Some(3.0);
    b.save_rows(p.id, &again, "sam", &Eq1).unwrap();
    assert_eq!(b.get_page(p.id).unwrap().verify_state, VerifyState::NotVerified);
}

#[test]
fn rows_can_be_added_and_removed_by_hand() {
    let (_d, l) = lib();
    let mut b = l.create_book("B").unwrap();
    let p = b.add_page("1", "101", JPG).unwrap();
    // extraction failed; the user types a row by hand
    b.set_extract_state(p.id, ExtractState::Pending).unwrap();
    let rows = b.save_rows(p.id, &[row("IR-9", 1.0)], "sam", &Eq1).unwrap();
    assert_eq!(rows[0].source, TxSource::Manual);
    assert_eq!(b.get_page(p.id).unwrap().extract_state, ExtractState::Manual);
    // remove it again
    let rows = b.save_rows(p.id, &[], "sam", &Eq1).unwrap();
    assert!(rows.is_empty());
    assert_eq!(b.edit_log_count().unwrap(), 2); // added, removed
}

#[test]
fn marking_a_page_empty_follows_the_rules() {
    let (_d, l) = lib();
    let mut b = l.create_book("B").unwrap();
    let p = b.add_page("1", "101", JPG).unwrap();
    // not empty and no rows: cannot be verified
    assert!(matches!(b.mark_verified(p.id, "sam", &Field::default_required()), Err(StoreError::Blocked(_))));
    let e = b.mark_empty(p.id, true).unwrap();
    assert!(e.is_empty);
    assert_eq!(e.verify_state, VerifyState::NotVerified); // empty does not verify the page
    b.mark_verified(p.id, "sam", &Field::default_required()).unwrap();
    // adding a row clears the empty flag
    b.save_rows(p.id, &[row("IR-1", 1.0)], "sam", &Eq1).unwrap();
    assert!(!b.get_page(p.id).unwrap().is_empty);
    // and a page with rows cannot be marked empty
    assert!(b.mark_empty(p.id, true).is_err());
}

#[test]
fn bad_dates_and_numbers_are_rejected_and_markers_are_never_stored() {
    let (_d, l) = lib();
    let mut b = l.create_book("B").unwrap();
    let p = b.add_page("1", "101", JPG).unwrap();
    let mut r = row("IR-1", 1.0);
    r.approved_date = Some("2025-02-30".into());
    assert!(b.save_rows(p.id, &[r], "sam", &Eq1).is_err());
    let mut r = row("IR-1", 1.0);
    r.quantity = Some(-2.0);
    assert!(b.save_rows(p.id, &[r], "sam", &Eq1).is_err());
    let mut r = row("[[IR-UNKNOWN]]", 1.0);
    r.requested_date = Some("[[YYYY-MM-DD]]".into());
    r.equipment = vec!["[[EQP-UNKNOWN]]".into()];
    let rows = b.save_rows(p.id, &[r], "sam", &Eq1).unwrap();
    assert_eq!(rows[0].issue_slip_no, None);
    assert_eq!(rows[0].requested_date, None);
    assert!(rows[0].equipment.is_empty());
}

#[test]
fn grouping_sorting_and_suggestions() {
    let (_d, l) = lib();
    let mut b = l.create_book("B").unwrap();
    for (pg, pt) in [("10", "B7"), ("2", "B7"), ("17A", "A1"), ("17", "A1"), ("3", "b7")] {
        b.add_page(pg, pt, JPG).unwrap();
    }
    let by_page: Vec<String> = b.list_pages(PageSort::PageNo).unwrap().into_iter().map(|p| p.page_no).collect();
    assert_eq!(by_page, vec!["2", "3", "10", "17", "17A"]);
    let by_part: Vec<(String, String)> = b.list_pages(PageSort::PartNo).unwrap().into_iter().map(|p| (p.part_no, p.page_no)).collect();
    assert_eq!(by_part[0], ("A1".to_string(), "17".to_string()));
    let groups = b.grouped().unwrap();
    assert_eq!(groups.len(), 2); // B7 and b7 are one part number
    assert_eq!(groups[0].part_no, "A1");
    assert_eq!(groups[1].pages.iter().map(|p| p.page_no.as_str()).collect::<Vec<_>>(), vec!["2", "3", "10"]);
    // suggestions
    let infos = b.part_infos().unwrap();
    let prev = b.previous_part_no().unwrap();
    assert_eq!(prev.as_deref(), Some("b7"));
    let s = suggest(&infos, "b", prev.as_deref(), 10);
    assert_eq!(s.len(), 1);
    assert_eq!(s[0].pages, 3);
    assert!(s[0].is_previous);
}

#[test]
fn next_unverified_wraps_and_skips_verified_pages() {
    let (_d, l) = lib();
    let mut b = l.create_book("B").unwrap();
    let p1 = b.add_page("1", "A", JPG).unwrap();
    let p2 = b.add_page("2", "A", JPG).unwrap();
    let p3 = b.add_page("3", "A", JPG).unwrap();
    b.mark_empty(p2.id, true).unwrap();
    b.mark_verified(p2.id, "sam", &Field::default_required()).unwrap();
    assert_eq!(b.next_unverified(Some(p1.id), PageSort::PageNo).unwrap().unwrap().id, p3.id);
    assert_eq!(b.next_unverified(Some(p3.id), PageSort::PageNo).unwrap().unwrap().id, p1.id);
    assert_eq!(b.next_unverified(None, PageSort::PageNo).unwrap().unwrap().id, p1.id);
}

#[test]
fn library_lists_books_creates_unique_names_and_renames_folders() {
    let (_d, l) = lib();
    let mut b = l.create_book("Book 01").unwrap();
    b.add_page("1", "101", JPG).unwrap();
    b.close().unwrap();
    assert!(matches!(l.create_book("book 01"), Err(StoreError::BookExists(_))));
    assert!(l.create_book("   ").is_err());
    let odd = l.create_book("Reg: 2/3").unwrap();
    assert_eq!(odd.name(), "Reg_ 2_3");
    odd.close().unwrap();
    std::fs::create_dir(l.root().join("not a book")).unwrap();
    let books = l.list_books().unwrap();
    assert_eq!(books.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(), vec!["Book 01", "Reg_ 2_3"]);
    assert_eq!(books[0].pages, 1);
    assert_eq!(l.rename_book("Book 01", "Book 1").unwrap(), "Book 1");
    let (b, _) = l.open_book("Book 1").unwrap();
    assert_eq!(b.name(), "Book 1");
    assert!(b.dir().join("PN 101.jpg").is_file());
    assert!(l.open_book("Book 01").is_err());
}

#[test]
fn the_book_folder_is_self_contained_and_closing_leaves_no_journal_files() {
    let (_d, l) = lib();
    let mut b = l.create_book("B").unwrap();
    b.add_page("1", "101", JPG).unwrap();
    let dir = b.dir().to_path_buf();
    b.close().unwrap();
    let mut names: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).collect();
    names.sort();
    assert_eq!(names, vec!["PN 101.jpg", "book.db"]);
}

#[test]
fn root_check_warns_about_cloud_folders() {
    let d = tempdir().unwrap();
    let ok = check_root(d.path());
    assert!(ok.exists && ok.writable && ok.warnings.is_empty());
    let od = d.path().join("OneDrive").join("scans");
    std::fs::create_dir_all(&od).unwrap();
    assert_eq!(check_root(&od).warnings.len(), 1);
    assert!(!check_root(&d.path().join("missing")).exists);
}

#[test]
fn export_rows_count_review_and_balance() {
    let (_d, l) = lib();
    let mut b = l.create_book("B").unwrap();
    let p = b.add_page("168", "101", JPG).unwrap();
    let mut bad = row("IR-2", 2.0);
    bad.remaining_balance = Some(100.0); // wrong balance: warning only
    bad.uncertain = vec![Field::IssuedTo];
    b.replace_extracted(p.id, &[row("IR-1", 1.0), bad], &ExtractMeta::default(), &Eq1).unwrap();
    let data = b.export_data(&Field::default_required()).unwrap();
    assert_eq!(data.pages.len(), 1);
    assert_eq!(data.pages[0].image_path, "B\\PN 101.jpg");
    assert_eq!(data.transactions.len(), 2);
    assert_eq!(data.transactions[0].balance_check, "ok");
    assert_eq!(data.transactions[1].balance_check, "mismatch");
    assert!(data.transactions[1].needs_review);
    assert!(!data.transactions[0].needs_review);
    assert_eq!(data.transactions[0].consumption_year, Some(2025));
    assert_eq!(data.overview[0].rows_needing_review, 1);
}

#[test]
fn app_db_settings_keys_equipment_instruction_and_log() {
    let d = tempdir().unwrap();
    let mut db = AppDb::open(&d.path().join("app").join("app.db")).unwrap();
    // settings
    assert_eq!(db.settings().unwrap(), Settings::default());
    let mut s = Settings::default();
    s.quantity_mode = QuantityMode::Fractional;
    s.root_folder = Some("D:\\Scans".into());
    db.set_settings(&s).unwrap();
    assert_eq!(db.settings().unwrap(), s);
    // keys
    db.upsert_key(1, "Key one").unwrap();
    db.upsert_key(2, "Key two").unwrap();
    db.set_key_state(1, KeyState::DailyLimit, Some("2026-12-03T08:05:00Z"), Some("429 daily")).unwrap();
    db.set_key_state(2, KeyState::Invalid, None, Some("401")).unwrap();
    let keys = db.keys().unwrap();
    assert_eq!(keys[0].state, KeyState::DailyLimit);
    assert_eq!(keys[1].state, KeyState::Invalid);
    db.upsert_key(2, "Key two (fixed)").unwrap(); // editing clears Invalid
    assert_eq!(db.keys().unwrap()[1].state, KeyState::Available);
    // equipment
    let rows = vec![("RST-4527".to_string(), serde_json::Map::new()), ("SC-145".to_string(), serde_json::Map::new()), ("".to_string(), serde_json::Map::new())];
    assert_eq!(db.replace_equipment(&rows).unwrap(), 2);
    let map = db.equipment_map().unwrap();
    assert_eq!(map.canonical("rst4527").as_deref(), Some("RST-4527"));
    assert_eq!(map.canonical("SC 145").as_deref(), Some("SC-145"));
    assert_eq!(map.canonical("SC-999"), None);
    // instruction versions
    assert!(db.active_instruction().unwrap().is_none());
    let v1 = db.save_instruction("rules v1").unwrap();
    assert_eq!(db.save_instruction("rules v1").unwrap(), v1); // identical text: no new version
    let v2 = db.save_instruction("rules v2").unwrap();
    assert!(v2 > v1);
    assert_eq!(db.active_instruction().unwrap().unwrap().1, "rules v2");
    assert_eq!(db.instruction_versions().unwrap().len(), 2);
    assert_eq!(db.instruction_version_content(v1).unwrap().as_deref(), Some("rules v1"));
    // log
    for i in 0..10 {
        db.log_event(Some("B"), Some(1), Some("Key 1"), "server_error", &format!("n{i}")).unwrap();
    }
    assert_eq!(db.recent_log(Some(1), None, 3).unwrap().len(), 3);
    db.prune_log(4).unwrap();
    assert_eq!(db.recent_log(None, None, 100).unwrap().len(), 4);
}

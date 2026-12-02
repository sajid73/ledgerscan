use domain::{Settings, TxInput};
use extract::{Event, HttpError, Request, Transport};
use image::{ImageBuffer, Rgb};
use regscan_engine::*;
use scan::MockScanner;
use std::collections::VecDeque;
use std::future::Future;
use std::sync::{Arc, Mutex};
use store::PageSort;
use tempfile::tempdir;

const PW: &str = "pw-for-tests";

struct Fake(Mutex<VecDeque<Result<String, HttpError>>>);
impl Transport for Fake {
    fn generate(&self, _k: &str, _r: &Request) -> impl Future<Output = Result<String, HttpError>> + Send {
        let mut q = self.0.lock().unwrap();
        let r = if q.len() > 1 { q.pop_front().unwrap() } else { q.front().cloned().unwrap() };
        async move { r }
    }
    fn online(&self) -> impl Future<Output = bool> + Send {
        async { true }
    }
}
fn fake(v: Vec<Result<String, HttpError>>) -> Fake {
    Fake(Mutex::new(v.into()))
}
fn answer() -> Result<String, HttpError> {
    Ok(r#"[{"equipment_no":["rst4527"],"issue_slip_number":"IR-1","requested_date":null,"approved_date":"2025-01-02","consumption_quantity":1,"issued_to":"Azam","remark":null,"balance_before":5,"remaining_balance":4,"uncertain":[]}]"#.to_string())
}

struct Rig {
    _d: tempfile::TempDir,
    s: Session,
    root: std::path::PathBuf,
    shots: std::path::PathBuf,
}

fn rig(pages: usize) -> Rig {
    let d = tempdir().unwrap();
    let shots = d.path().join("shots");
    std::fs::create_dir_all(&shots).unwrap();
    for i in 0..pages {
        let img: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::from_fn(20, 20, |x, y| Rgb([(i * 40) as u8, x as u8 * 8, y as u8 * 8]));
        img.save(shots.join(format!("{i:02}.png"))).unwrap();
    }
    let root = d.path().join("root");
    std::fs::create_dir_all(&root).unwrap();
    let data = d.path().join("data");
    let hash = hash_password(PW);
    let app = App::open_with(&data, Box::new(FileSecretStore::new(data.join("s.json"))), UnlockSession::with_hash(&hash)).unwrap();
    let scanner: Arc<dyn scan::Scanner> = Arc::new(MockScanner::from_folder(&shots).unwrap());
    Rig { s: Session::new(app, scanner), root, shots, _d: d }
}

fn configure(r: &Rig, keys: usize) {
    r.s.app.unlock(PW).unwrap();
    let mut st = Settings::default();
    st.root_folder = Some(r.root.to_string_lossy().to_string());
    r.s.app.save_settings(&st).unwrap();
    for i in 0..keys {
        r.s.app.add_key("", &format!("secret-{i}")).unwrap();
    }
}

#[test]
fn home_overview_reports_scanner_root_and_books() {
    let r = rig(0);
    let ov = r.s.overview().unwrap();
    assert!(ov.root.is_none() && ov.books.is_empty());
    assert_eq!(ov.scanner.state, "ready");
    configure(&r, 0);
    r.s.create_book("Book 01").unwrap();
    r.s.create_book("Book 02").unwrap();
    assert!(r.s.create_book("book 01").is_err());
    let ov = r.s.overview().unwrap();
    assert_eq!(ov.books.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(), vec!["Book 01", "Book 02"]);
    r.s.rename_book("Book 02", "Book 03").unwrap();
}

#[test]
fn scanner_states_map_to_home_labels() {
    let d = tempdir().unwrap();
    let app = App::open_with(d.path(), Box::new(FileSecretStore::new(d.path().join("s.json"))), UnlockSession::with_hash(&hash_password(PW))).unwrap();
    let s = Session::new(app, Arc::new(MockScanner::disconnected()));
    assert_eq!(s.scanner_status().state, "none");
    #[cfg(not(windows))]
    {
        let s = Session::new(App::open_with(&d.path().join("b"), Box::new(FileSecretStore::new(d.path().join("b.json"))), UnlockSession::with_hash(&hash_password(PW))).unwrap(), Arc::new(scan::WiaScanner::new()));
        let st = s.scanner_status();
        assert_eq!(st.state, "error");
        assert!(st.message.unwrap().contains("Windows"));
    }
}

#[test]
fn scan_save_naming_and_suggestions() {
    let r = rig(3);
    configure(&r, 0);
    r.s.create_book("B").unwrap();
    assert!(r.s.pages(PageSort::PageNo).is_err()); // no book open
    let info = r.s.open_book("B").unwrap();
    assert_eq!(info.stats.pages, 0);
    assert!(r.s.save_scan("1", "007").is_err()); // nothing scanned yet
    let url = r.s.scan_preview().unwrap();
    assert!(url.starts_with("data:image/jpeg;base64,"));
    assert_eq!(r.s.plan_name("007").unwrap(), "PN 007.jpg");
    let p1 = r.s.save_scan("1", "007").unwrap();
    assert_eq!(p1.image_file, "PN 007.jpg");
    r.s.scan_preview().unwrap();
    assert!(r.s.save_scan("  ", "007").is_err()); // page number is mandatory
    let p2 = r.s.save_scan("17A", "007").unwrap();
    assert_eq!(p2.image_file, "PN 007 (1).jpg");
    assert!(r.root.join("B").join("PN 007 (1).jpg").is_file());
    let sug = r.s.suggest("00").unwrap();
    assert_eq!(sug[0].part_no, "007");
    assert_eq!(sug[0].pages, 2);
    assert!(sug[0].is_previous);
    // a discarded scan is gone
    r.s.scan_preview().unwrap();
    r.s.discard_scan();
    assert!(r.s.save_scan("3", "9").is_err());
    let groups = r.s.groups().unwrap();
    assert_eq!(groups.len(), 1);
    assert!(r.s.page_image(p1.id).unwrap().starts_with("data:image/jpeg"));
    // book must be closed before renaming
    assert!(r.s.rename_book("B", "C").is_err());
    r.s.close_book().unwrap();
    r.s.rename_book("B", "C").unwrap();
    let _ = &r.shots;
}

#[test]
fn verify_rules_surface_as_blockers_in_the_error() {
    let r = rig(1);
    configure(&r, 0);
    r.s.create_book("B").unwrap();
    r.s.open_book("B").unwrap();
    r.s.scan_preview().unwrap();
    let p = r.s.save_scan("1", "5").unwrap();
    let e = r.s.mark_verified(p.id).unwrap_err();
    assert!(serde_json::to_string(&e).unwrap().contains("no_transactions"));
    let row = TxInput { equipment: vec!["rst 4527".into()], issue_slip_no: Some("IR-1".into()), approved_date: Some("2025-01-01".into()), quantity: Some(1.0), ..Default::default() };
    let saved = r.s.save_rows(p.id, &[row]).unwrap();
    assert_eq!(saved[0].equipment[0].equipment_no, "rst 4527"); // no equipment list imported yet: kept as typed
    let e = r.s.mark_verified(p.id).unwrap_err(); // issued_to is required and empty
    let json = serde_json::to_string(&e).unwrap();
    assert!(json.contains("unresolved") && json.contains("issued_to"), "{json}");
    let row = TxInput { id: Some(saved[0].id), equipment: vec!["RST-4527".into()], issue_slip_no: Some("IR-1".into()), approved_date: Some("2025-01-01".into()), quantity: Some(1.0), issued_to: Some("Azam".into()), ..Default::default() };
    r.s.save_rows(p.id, &[row]).unwrap();
    let v = r.s.mark_verified(p.id).unwrap();
    assert_eq!(v.verify_state, domain::VerifyState::Verified);
    assert!(r.s.next_unverified(Some(p.id), PageSort::PageNo).unwrap().is_none());
    // editing un-verifies
    let mut rows = r.s.transactions(p.id).unwrap().iter().map(|t| TxInput { id: Some(t.id), equipment: t.equipment.iter().map(|e| e.equipment_no.clone()).collect(), issue_slip_no: t.issue_slip_no.clone(), approved_date: t.approved_date.clone(), quantity: Some(2.0), issued_to: t.issued_to.clone(), ..Default::default() }).collect::<Vec<_>>();
    rows[0].quantity = Some(2.0);
    r.s.save_rows(p.id, &rows).unwrap();
    assert_eq!(r.s.get_page(p.id).unwrap().verify_state, domain::VerifyState::NotVerified);
}

fn write_equipment(path: &std::path::Path) {
    let mut wb = rust_xlsxwriter::Workbook::new();
    let ws = wb.add_worksheet();
    ws.write_string(0, 0, "Equipment No").unwrap();
    ws.write_string(1, 0, "RST-4527").unwrap();
    ws.write_string(2, 0, "SC-145").unwrap();
    wb.save(path).unwrap();
}

#[tokio::test(start_paused = true)]
async fn extraction_with_equipment_import_cancel_and_single_run_guard() {
    let r = rig(2);
    configure(&r, 1);
    let xl = r.root.join("eq.xlsx");
    write_equipment(&xl);
    let prev = r.s.equipment_preview(xl.to_str().unwrap(), None).unwrap();
    assert_eq!(prev.headers, vec!["Equipment No"]);
    let rep = r.s.equipment_import(xl.to_str().unwrap(), None, 0, &[]).unwrap();
    assert_eq!(rep.imported, 2);
    r.s.create_book("B").unwrap();
    r.s.open_book("B").unwrap();
    r.s.scan_preview().unwrap();
    let p = r.s.save_scan("1", "5").unwrap();

    let events = Mutex::new(vec![]);
    let ok = fake(vec![answer()]);
    let res = r.s.extract_page(p.id, &ok, &|e: Event| events.lock().unwrap().push(e)).await.unwrap();
    assert_eq!(res.outcome, "done");
    assert_eq!(res.rows.len(), 1);
    assert_eq!(res.rows[0].equipment[0].equipment_no, "RST-4527");
    assert!(res.rows[0].equipment[0].in_list);
    assert!(events.lock().unwrap().iter().any(|e| serde_json::to_string(e).unwrap().contains("\"state\":\"calling\"")));

    // failing server + cancel after 3 s: outcome cancelled, page pending, old rows kept
    let bad = fake(vec![Err(HttpError::Status { code: 503, body: "x".into() })]);
    let (res, _) = tokio::join!(r.s.extract_page(p.id, &bad, &|_| {}), async {
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        // a second run is refused while the first one is active
        let other = fake(vec![answer()]);
        let e = r.s.extract_page(p.id, &other, &|_| {}).await.unwrap_err();
        assert!(e.message.contains("already running"));
        r.s.extract_cancel();
    });
    assert_eq!(res.unwrap().outcome, "cancelled");
    assert_eq!(r.s.get_page(p.id).unwrap().extract_state, domain::ExtractState::Pending);
    assert_eq!(r.s.transactions(p.id).unwrap().len(), 1);
    // control is cleared: another run works
    let again = r.s.extract_page(p.id, &ok, &|_| {}).await.unwrap();
    assert_eq!(again.outcome, "done");
    // try_now / cancel with nothing running are harmless
    r.s.extract_try_now();
    r.s.extract_cancel();
    assert!(!r.s.recent_log(p.id).unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn extraction_without_keys_is_reported_not_raised() {
    let r = rig(1);
    configure(&r, 0);
    r.s.create_book("B").unwrap();
    r.s.open_book("B").unwrap();
    r.s.scan_preview().unwrap();
    let p = r.s.save_scan("1", "5").unwrap();
    let res = r.s.extract_page(p.id, &fake(vec![answer()]), &|_| {}).await.unwrap();
    assert_eq!(res.outcome, "no_keys");
}

#[test]
fn rescan_replaces_the_image_and_clears_rows() {
    let r = rig(3);
    configure(&r, 0);
    r.s.create_book("B").unwrap();
    r.s.open_book("B").unwrap();
    r.s.scan_preview().unwrap();
    let p = r.s.save_scan("1", "5").unwrap();
    let before = std::fs::read(r.root.join("B").join(&p.image_file)).unwrap();
    r.s.save_rows(p.id, &[TxInput { issue_slip_no: Some("IR-1".into()), ..Default::default() }]).unwrap();
    r.s.mark_empty(p.id, false).unwrap();
    let after_page = r.s.rescan_page(p.id).unwrap();
    assert_eq!(after_page.image_file, p.image_file);
    assert!(r.s.transactions(p.id).unwrap().is_empty());
    let after = std::fs::read(r.root.join("B").join(&p.image_file)).unwrap();
    assert_ne!(before, after);
}

#[test]
fn export_reports_progress_through_the_session() {
    let r = rig(1);
    configure(&r, 0);
    r.s.create_book("B").unwrap();
    r.s.open_book("B").unwrap();
    r.s.scan_preview().unwrap();
    r.s.save_scan("1", "5").unwrap();
    let out = r.root.join("out.xlsx");
    let steps = Mutex::new(vec![]);
    r.s.export_all(out.to_str().unwrap(), &|p| steps.lock().unwrap().push(p.step)).unwrap();
    assert_eq!(*steps.lock().unwrap(), vec![1, 2, 3]);
    assert!(out.is_file());
}

// Compile-time guarantees the Tauri shell relies on: the session can be shared
// between threads and the extraction future can run on the async runtime.
#[allow(dead_code)]
fn shell_requirements(s: &'static Session, t: &'static Fake) {
    fn send_sync<T: Send + Sync>(_: &T) {}
    fn is_send<F: Send>(_: F) {}
    send_sync(s);
    is_send(s.extract_page(1, t, &|_| {}));
}

/// Writes real serialized DTOs so a script can compare their field names with the TypeScript types.
#[tokio::test(start_paused = true)]
async fn contract_dump() {
    let r = rig(2);
    configure(&r, 1);
    let xl = r.root.join("eq.xlsx");
    write_equipment(&xl);
    r.s.equipment_import(xl.to_str().unwrap(), None, 0, &[]).unwrap();
    r.s.create_book("B").unwrap();
    r.s.open_book("B").unwrap();
    r.s.scan_preview().unwrap();
    let page = r.s.save_scan("1", "5").unwrap();
    let res = r.s.extract_page(page.id, &fake(vec![answer()]), &|_| {}).await.unwrap();
    let rep = r.s.equipment_import(xl.to_str().unwrap(), None, 0, &[]).unwrap();
    let out = serde_json::json!({
        "Page": r.s.get_page(page.id).unwrap(),
        "Tx": r.s.transactions(page.id).unwrap()[0],
        "KeyView": r.s.app.keys().unwrap()[0],
        "Settings": r.s.settings().unwrap(),
        "Overview": r.s.overview().unwrap(),
        "ScannerStatus": r.s.overview().unwrap().scanner,
        "BookSummary": r.s.overview().unwrap().books[0],
        "OpenInfo": r.s.open_book("B").unwrap(),
        "ExtractResult": res,
        "LogRow": r.s.recent_log(page.id).unwrap()[0],
        "ImportReport": rep,
        "SheetPreview": r.s.equipment_preview(xl.to_str().unwrap(), None).unwrap(),
        "PartGroup": r.s.groups().unwrap()[0],
        "Suggestion": r.s.suggest("5").unwrap()[0],
    });
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    std::fs::write(dir.join("contract.json"), serde_json::to_string_pretty(&out).unwrap()).unwrap();
}

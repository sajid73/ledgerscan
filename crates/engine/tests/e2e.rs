use chrono::Utc;
use domain::{ExtractState, KeyState, Settings, VerifyState};
use extract::{Control, Event, HttpError, Outcome, Request, Transport};
use regscan_engine::*;
use scan::{MockScanner, ScanOptions, Scanner};
use std::collections::VecDeque;
use std::future::Future;
use std::sync::Mutex;
use tempfile::tempdir;

const PW: &str = "test-password";

struct Fake {
    steps: Mutex<VecDeque<Result<String, HttpError>>>,
    seen_keys: Mutex<Vec<String>>,
    seen_system: Mutex<Vec<String>>,
}

impl Fake {
    fn new(steps: Vec<Result<String, HttpError>>) -> Fake {
        Fake { steps: Mutex::new(steps.into()), seen_keys: Mutex::new(vec![]), seen_system: Mutex::new(vec![]) }
    }
}

impl Transport for Fake {
    fn generate(&self, key: &str, req: &Request) -> impl Future<Output = Result<String, HttpError>> + Send {
        self.seen_keys.lock().unwrap().push(key.to_string());
        self.seen_system.lock().unwrap().push(req.system.clone());
        let mut q = self.steps.lock().unwrap();
        let r = if q.len() > 1 { q.pop_front().unwrap() } else { q.front().cloned().unwrap() };
        async move { r }
    }
    fn online(&self) -> impl Future<Output = bool> + Send {
        async { true }
    }
}

fn answer() -> Result<String, HttpError> {
    Ok(r#"[
      {"equipment_no":["rst 4527"],"issue_slip_number":"IR-196","requested_date":null,"approved_date":"2025-04-29","consumption_quantity":1,"issued_to":"Azam","remark":null,"balance_before":9,"remaining_balance":8,"uncertain":["requested_date"]},
      {"equipment_no":["ZZ-1"],"issue_slip_number":"IR-197","requested_date":null,"approved_date":"2025-05-01","consumption_quantity":2,"issued_to":"Rahim","remark":null,"balance_before":8,"remaining_balance":5,"uncertain":[]}
    ]"#
    .to_string())
}

fn limit() -> Result<String, HttpError> {
    Err(HttpError::Status { code: 429, body: "Quota exceeded: requests per day".into() })
}

struct Rig {
    _dir: tempfile::TempDir,
    app: App,
    root: std::path::PathBuf,
}

fn rig() -> Rig {
    let dir = tempdir().unwrap();
    let data = dir.path().join("data");
    let root = dir.path().join("scans");
    std::fs::create_dir_all(&root).unwrap();
    let hash = hash_password(PW);
    let app = App::open_with(&data, Box::new(FileSecretStore::new(data.join("secrets.json"))), UnlockSession::with_hash(&hash)).unwrap();
    Rig { _dir: dir, app, root }
}

fn jpeg() -> Vec<u8> {
    let dir = tempdir().unwrap();
    let img: image::ImageBuffer<image::Rgb<u8>, Vec<u8>> = image::ImageBuffer::from_fn(32, 24, |x, y| image::Rgb([x as u8 * 5, y as u8 * 5, 120]));
    img.save(dir.path().join("a.png")).unwrap();
    MockScanner::from_folder(dir.path()).unwrap().scan(None, &ScanOptions::default()).unwrap()
}

fn unlocked(r: &Rig) {
    r.app.unlock(PW).unwrap();
}

#[test]
fn settings_screen_functions_need_the_password() {
    let r = rig();
    assert!(matches!(r.app.add_key("k", "secret"), Err(AppError::Locked)));
    assert!(matches!(r.app.save_settings(&Settings::default()), Err(AppError::Locked)));
    assert!(matches!(r.app.save_instruction("x"), Err(AppError::Locked)));
    assert!(matches!(r.app.import_equipment(&[]), Err(AppError::Locked)));
    assert!(matches!(r.app.unlock("wrong"), Err(AppError::WrongPassword)));
    assert!(!r.app.is_unlocked());
    r.app.unlock(PW).unwrap();
    assert!(r.app.is_unlocked());
    r.app.lock();
    assert!(matches!(r.app.delete_key(1), Err(AppError::Locked)));
    // reading is allowed while locked
    assert!(r.app.settings().is_ok());
    assert!(r.app.keys().unwrap().is_empty());
}

#[test]
fn default_build_accepts_the_documented_default_password_only() {
    assert!(verify_against("change-me-now", DEFAULT_PASSWORD_HASH));
    assert!(!verify_against("other", DEFAULT_PASSWORD_HASH));
    assert!(!verify_against("x", "not a hash"));
}

#[test]
fn unlock_expires() {
    let s = UnlockSession::with_hash(&hash_password("p"));
    let t0 = std::time::Instant::now();
    assert!(s.unlock_at("p", 10, t0));
    assert!(s.is_unlocked_at(t0 + std::time::Duration::from_secs(599)));
    assert!(!s.is_unlocked_at(t0 + std::time::Duration::from_secs(601)));
    assert!(!s.unlock_at("bad", 10, t0));
}

#[test]
fn root_folder_must_exist_and_validates_numbers() {
    let r = rig();
    unlocked(&r);
    let mut s = Settings::default();
    assert!(matches!(r.app.library(), Err(AppError::NoRoot)));
    s.root_folder = Some(r._dir.path().join("missing").to_string_lossy().to_string());
    assert!(matches!(r.app.save_settings(&s), Err(AppError::Invalid(_))));
    s.root_folder = Some(r.root.to_string_lossy().to_string());
    s.retry_attempts = 0;
    assert!(r.app.save_settings(&s).is_err());
    s.retry_attempts = 3;
    s.retry_wait_seconds = 7;
    r.app.save_settings(&s).unwrap();
    assert_eq!(r.app.settings().unwrap().retry_wait_seconds, 7);
    assert!(r.app.library().is_ok());
}

#[test]
fn keys_keep_secrets_out_of_the_database_and_show_only_a_hint() {
    let r = rig();
    unlocked(&r);
    let n1 = r.app.add_key("", "AIzaSyAAAAAAAAAAAAAAAA1234").unwrap();
    let n2 = r.app.add_key("Office key", " AIzaSyBBBBBBBBBBBBBBBB5678 ").unwrap();
    assert_eq!((n1, n2), (1, 2));
    let keys = r.app.keys().unwrap();
    assert_eq!(keys[0].label, "Key 1");
    assert_eq!(keys[0].hint, "1234");
    assert_eq!(keys[1].hint, "5678");
    assert!(keys.iter().all(|k| k.has_secret));
    // the app database file does not contain the secret text
    let db_bytes = std::fs::read(r._dir.path().join("data/app.db")).unwrap();
    assert!(!String::from_utf8_lossy(&db_bytes).contains("AIzaSy"));
    assert!(r.app.add_key("x", "  ").is_err());
    r.app.delete_key(n1).unwrap();
    assert_eq!(r.app.keys().unwrap().len(), 1);
}

#[test]
fn instruction_defaults_then_versions_then_reset() {
    let r = rig();
    unlocked(&r);
    let (v, text) = r.app.active_instruction().unwrap();
    assert_eq!(v, None);
    assert!(text.contains("{{EQUIPMENT_LIST}}"));
    assert!(r.app.save_instruction("   ").is_err());
    let v1 = r.app.save_instruction("My rules {{EQUIPMENT_LIST}}").unwrap();
    assert_eq!(r.app.active_instruction().unwrap(), (Some(v1), "My rules {{EQUIPMENT_LIST}}".into()));
    let v2 = r.app.reset_instruction().unwrap();
    assert!(v2 > v1);
    assert_eq!(r.app.active_instruction().unwrap().1, DEFAULT_INSTRUCTION);
}

fn setup_book(r: &Rig, keys: &[&str]) -> (store::Book, i64) {
    unlocked(r);
    let mut s = Settings::default();
    s.root_folder = Some(r.root.to_string_lossy().to_string());
    s.retry_wait_seconds = 10;
    r.app.save_settings(&s).unwrap();
    for (i, k) in keys.iter().enumerate() {
        r.app.add_key(&format!("Key {}", i + 1), k).unwrap();
    }
    r.app.import_equipment(&[("RST-4527".into(), Default::default()), ("SC-145".into(), Default::default())]).unwrap();
    let lib = r.app.library().unwrap();
    let mut book = lib.create_book("Book 01").unwrap();
    let page = book.add_page("17A", "007", &jpeg()).unwrap();
    (book, page.id)
}

#[tokio::test(start_paused = true)]
async fn full_flow_scan_extract_verify_export() {
    let r = rig();
    let (mut book, id) = setup_book(&r, &["key-one", "key-two"]);
    let fake = Fake::new(vec![answer()]);
    let events = Mutex::new(vec![]);
    let (outcome, txs) = r.app.extract_page(&mut book, id, &fake, &Control::new(), &|e: Event| events.lock().unwrap().push(e)).await.unwrap();
    assert!(matches!(outcome, Outcome::Done { key_number: 1, .. }));
    assert_eq!(txs.len(), 2);
    // equipment was matched against the imported list, even with a different spelling
    assert_eq!(txs[0].equipment[0].equipment_no, "RST-4527");
    assert!(txs[0].equipment[0].in_list);
    assert!(!txs[1].equipment[0].in_list);
    assert_eq!(book.get_page(id).unwrap().extract_state, ExtractState::Done);
    // the prompt carried the equipment numbers and nothing else was substituted away
    let sys = fake.seen_system.lock().unwrap()[0].clone();
    assert!(sys.contains("RST-4527\nSC-145") && !sys.contains("{{EQUIPMENT_LIST}}"));
    assert!(events.lock().unwrap().iter().any(|e| matches!(e, Event::Calling { .. })));

    // verifier: row 1 has an uncertain requested_date (not required), row 2 is complete
    let rows: Vec<domain::TxInput> = txs.iter().map(|t| domain::TxInput { id: Some(t.id), equipment: t.equipment.iter().map(|e| e.equipment_no.clone()).collect(), issue_slip_no: t.issue_slip_no.clone(), requested_date: t.requested_date.clone(), approved_date: t.approved_date.clone(), quantity: t.quantity, balance_before: t.balance_before, remaining_balance: t.remaining_balance, issued_to: t.issued_to.clone(), remark: t.remark.clone(), uncertain: vec![] }).collect();
    book.save_rows(id, &rows, "sam", &r.app_equipment()).unwrap();
    let page = book.mark_verified(id, "sam", &r.app.settings().unwrap().required_fields).unwrap();
    assert_eq!(page.verify_state, VerifyState::Verified);
    book.close().unwrap();

    let out = r.root.join("export.xlsx");
    let steps = Mutex::new(0);
    r.app.export_all(&out, &|_, _, _| *steps.lock().unwrap() += 1).unwrap();
    assert!(out.metadata().unwrap().len() > 1000);
    assert_eq!(*steps.lock().unwrap(), 3);
}

impl Rig {
    fn app_equipment(&self) -> impl domain::EquipmentLookup {
        // same list the app holds, rebuilt for direct store calls
        struct L;
        impl domain::EquipmentLookup for L {
            fn canonical(&self, raw: &str) -> Option<String> {
                match domain::normalize_equipment(raw).as_str() {
                    "RST4527" => Some("RST-4527".into()),
                    "SC145" => Some("SC-145".into()),
                    _ => None,
                }
            }
        }
        L
    }
}

#[tokio::test(start_paused = true)]
async fn daily_limit_is_saved_and_the_next_extraction_skips_that_key() {
    let r = rig();
    let (mut book, id) = setup_book(&r, &["key-one", "key-two"]);
    let fake = Fake::new(vec![limit(), answer()]);
    let (outcome, _) = r.app.extract_page(&mut book, id, &fake, &Control::new(), &|_| {}).await.unwrap();
    assert!(matches!(outcome, Outcome::Done { key_number: 2, .. }));
    let keys = r.app.keys().unwrap();
    assert_eq!(keys[0].state, KeyState::DailyLimit);
    let until = chrono::DateTime::parse_from_rfc3339(keys[0].available_at.as_deref().unwrap()).unwrap();
    assert!(until > Utc::now());
    assert!(keys[1].last_used.is_some());
    // second run: key 1 is resting, so only key 2 is called
    let fake2 = Fake::new(vec![answer()]);
    r.app.extract_page(&mut book, id, &fake2, &Control::new(), &|_| {}).await.unwrap();
    assert_eq!(fake2.seen_keys.lock().unwrap().as_slice(), ["key-two"]);
    // editing key 1 clears the rest mark
    unlocked(&r);
    r.app.update_key(1, "Key 1", Some("new-secret")).unwrap();
    assert_eq!(r.app.keys().unwrap()[0].state, KeyState::Available);
}

#[tokio::test(start_paused = true)]
async fn failures_leave_the_page_pending_and_keep_old_rows_untouched() {
    let r = rig();
    let (mut book, id) = setup_book(&r, &["key-one"]);
    let ok = Fake::new(vec![answer()]);
    r.app.extract_page(&mut book, id, &ok, &Control::new(), &|_| {}).await.unwrap();
    assert_eq!(book.transactions(id).unwrap().len(), 2);
    let bad = Fake::new(vec![Err(HttpError::Status { code: 503, body: "busy".into() })]);
    let (outcome, txs) = r.app.extract_page(&mut book, id, &bad, &Control::new(), &|_| {}).await.unwrap();
    assert!(matches!(outcome, Outcome::AllFailed { .. }));
    assert!(txs.is_empty());
    assert_eq!(book.get_page(id).unwrap().extract_state, ExtractState::Pending);
    // a failed re-run does not wipe what was there
    assert_eq!(book.transactions(id).unwrap().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn no_keys_configured_reports_it_without_calling_anything() {
    let r = rig();
    let (mut book, id) = setup_book(&r, &[]);
    let fake = Fake::new(vec![answer()]);
    let (outcome, _) = r.app.extract_page(&mut book, id, &fake, &Control::new(), &|_| {}).await.unwrap();
    assert_eq!(outcome, Outcome::NoKeys);
    assert!(fake.seen_keys.lock().unwrap().is_empty());
    assert_eq!(book.get_page(id).unwrap().extract_state, ExtractState::Pending);
}

#[test]
fn file_secret_store_roundtrip() {
    let d = tempdir().unwrap();
    let s = FileSecretStore::new(d.path().join("s/secrets.json"));
    assert_eq!(s.get(1).unwrap(), None);
    s.set(1, "a").unwrap();
    s.set(2, "b").unwrap();
    s.delete(1).unwrap();
    assert_eq!(s.get(1).unwrap(), None);
    assert_eq!(s.get(2).unwrap().as_deref(), Some("b"));
    s.delete(99).unwrap();
}

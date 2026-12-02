//! One running copy of the application: the open book, a scan waiting to be
//! saved, and the extraction in progress. Every UI command is a method here,
//! so the Tauri shell stays glue and this logic is tested on any platform.

use crate::{App, AppError};
use base64::Engine as _;
use domain::{ExtractState, Page, Settings, Tx, TxInput};
use extract::{Control, Event, KeyChange, Outcome, Transport};
use scan::{ScanError, ScanOptions, Scanner};
use serde::Serialize;
use std::path::Path;
use std::sync::{Arc, Mutex};
use store::{Book, BookStats, BookSummary, PageSort};

#[derive(Serialize, Debug, Clone)]
pub struct CmdError {
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blockers: Option<Vec<domain::VerifyBlocker>>,
}

impl CmdError {
    pub fn new(m: impl Into<String>) -> CmdError {
        CmdError { message: m.into(), blockers: None }
    }
}

impl From<AppError> for CmdError {
    fn from(e: AppError) -> Self {
        match e {
            AppError::Store(s) => s.into(),
            other => CmdError::new(other.to_string()),
        }
    }
}
impl From<store::StoreError> for CmdError {
    fn from(e: store::StoreError) -> Self {
        match e {
            store::StoreError::Blocked(b) => CmdError { message: "This page can't be verified yet".into(), blockers: Some(b) },
            other => CmdError::new(other.to_string()),
        }
    }
}
impl From<ScanError> for CmdError {
    fn from(e: ScanError) -> Self {
        CmdError::new(e.to_string())
    }
}
impl From<xlsx::XlsxError> for CmdError {
    fn from(e: xlsx::XlsxError) -> Self {
        CmdError::new(e.to_string())
    }
}

pub type CmdResult<T> = Result<T, CmdError>;

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct ScannerStatus {
    pub state: &'static str, // ready | none | error
    pub name: Option<String>,
    pub message: Option<String>,
}

#[derive(Serialize, Debug, Clone)]
pub struct Overview {
    pub scanner: ScannerStatus,
    pub root: Option<String>,
    pub root_warnings: Vec<String>,
    pub books: Vec<BookSummary>,
}

#[derive(Serialize, Debug, Clone)]
pub struct OpenInfo {
    pub name: String,
    pub stats: BookStats,
    pub missing_files: Vec<String>,
    pub completed_renames: u32,
}

#[derive(Serialize, Debug, Clone)]
pub struct ExtractResult {
    pub outcome: &'static str,
    pub message: Option<String>,
    pub next_available: Option<String>,
    pub key_label: Option<String>,
    pub ms: Option<u64>,
    pub rows: Vec<Tx>,
}

#[derive(Serialize, Debug, Clone)]
pub struct ImportReport {
    pub imported: usize,
    pub skipped: Vec<(usize, String)>,
    pub duplicates: Vec<String>,
}

#[derive(Serialize, Debug, Clone)]
pub struct ExportProgress {
    pub step: u32,
    pub total: u32,
    pub message: String,
}

pub struct Session {
    pub app: App,
    scanner: Arc<dyn Scanner>,
    book: Mutex<Option<Book>>,
    pending_scan: Mutex<Option<Vec<u8>>>,
    control: Mutex<Option<Control>>,
    user: String,
    scan_options: ScanOptions,
}

fn data_url(jpeg: &[u8]) -> String {
    format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(jpeg))
}

fn rfc(t: chrono::DateTime<chrono::Utc>) -> String {
    t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

impl Session {
    pub fn new(app: App, scanner: Arc<dyn Scanner>) -> Session {
        let user = std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_else(|_| "operator".into());
        Session { app, scanner, book: Mutex::new(None), pending_scan: Mutex::new(None), control: Mutex::new(None), user, scan_options: ScanOptions::default() }
    }

    fn with_book<T>(&self, f: impl FnOnce(&mut Book, &App) -> CmdResult<T>) -> CmdResult<T> {
        let mut g = self.book.lock().unwrap();
        let book = g.as_mut().ok_or_else(|| CmdError::new("No book is open"))?;
        f(book, &self.app)
    }

    fn eq(&self) -> CmdResult<store::EquipmentMap> {
        Ok(self.app.equipment_map()?)
    }

    // ---- home ---------------------------------------------------------
    pub fn scanner_status(&self) -> ScannerStatus {
        match self.scanner.devices() {
            Ok(d) => match d.into_iter().next() {
                Some(s) => ScannerStatus { state: "ready", name: Some(s.name), message: None },
                None => ScannerStatus { state: "none", name: None, message: None },
            },
            Err(ScanError::NoScanner) | Err(ScanError::Offline) => ScannerStatus { state: "none", name: None, message: None },
            Err(e) => ScannerStatus { state: "error", name: None, message: Some(e.to_string()) },
        }
    }

    pub fn overview(&self) -> CmdResult<Overview> {
        let settings = self.app.settings()?;
        let (books, warnings) = match &settings.root_folder {
            Some(root) => {
                let check = store::check_root(Path::new(root));
                let mut w = check.warnings.clone();
                if !check.exists {
                    w.push("The root folder was not found. Check Settings.".into());
                    (vec![], w)
                } else if !check.writable {
                    w.push("The root folder cannot be written to.".into());
                    (self.app.library()?.list_books()?, w)
                } else {
                    (self.app.library()?.list_books()?, w)
                }
            }
            None => (vec![], vec![]),
        };
        Ok(Overview { scanner: self.scanner_status(), root: settings.root_folder, root_warnings: warnings, books })
    }

    pub fn create_book(&self, name: &str) -> CmdResult<()> {
        let b = self.app.library()?.create_book(name)?;
        b.close()?;
        Ok(())
    }

    pub fn rename_book(&self, old: &str, new: &str) -> CmdResult<()> {
        if self.book.lock().unwrap().as_ref().map(|b| b.name() == old).unwrap_or(false) {
            return Err(CmdError::new("Close the book before renaming it"));
        }
        self.app.library()?.rename_book(old, new)?;
        Ok(())
    }

    pub fn open_book(&self, name: &str) -> CmdResult<OpenInfo> {
        self.close_book()?;
        let (book, report) = self.app.library()?.open_book(name)?;
        let stats = book.stats()?;
        *self.book.lock().unwrap() = Some(book);
        Ok(OpenInfo { name: name.to_string(), stats, missing_files: report.missing_files, completed_renames: report.completed_renames })
    }

    pub fn close_book(&self) -> CmdResult<()> {
        *self.pending_scan.lock().unwrap() = None;
        if let Some(b) = self.book.lock().unwrap().take() {
            b.close()?;
        }
        Ok(())
    }

    // ---- pages --------------------------------------------------------
    pub fn pages(&self, sort: PageSort) -> CmdResult<Vec<Page>> {
        self.with_book(|b, _| Ok(b.list_pages(sort)?))
    }
    pub fn groups(&self) -> CmdResult<Vec<store::PartGroup>> {
        self.with_book(|b, _| Ok(b.grouped()?))
    }
    pub fn page_image(&self, id: i64) -> CmdResult<String> {
        self.with_book(|b, _| Ok(data_url(&b.read_image(id)?)))
    }
    pub fn get_page(&self, id: i64) -> CmdResult<Page> {
        self.with_book(|b, _| Ok(b.get_page(id)?))
    }
    pub fn transactions(&self, id: i64) -> CmdResult<Vec<Tx>> {
        self.with_book(|b, _| Ok(b.transactions(id)?))
    }
    pub fn plan_name(&self, part_no: &str) -> CmdResult<String> {
        self.with_book(|b, _| Ok(b.plan_image_name(part_no)?))
    }
    pub fn suggest(&self, query: &str) -> CmdResult<Vec<domain::Suggestion>> {
        self.with_book(|b, _| Ok(domain::suggest(&b.part_infos()?, query, b.previous_part_no()?.as_deref(), 8)))
    }
    pub fn next_unverified(&self, after: Option<i64>, sort: PageSort) -> CmdResult<Option<Page>> {
        self.with_book(|b, _| Ok(b.next_unverified(after, sort)?))
    }
    pub fn update_tags(&self, id: i64, page_no: &str, part_no: &str) -> CmdResult<Page> {
        self.with_book(|b, _| Ok(b.update_tags(id, page_no, part_no)?))
    }

    // ---- scanning -----------------------------------------------------
    /// Runs the scanner; the page waits in memory until `save_scan`.
    pub fn scan_preview(&self) -> CmdResult<String> {
        let jpeg = self.scanner.scan(None, &self.scan_options)?;
        let url = data_url(&jpeg);
        *self.pending_scan.lock().unwrap() = Some(jpeg);
        Ok(url)
    }
    pub fn discard_scan(&self) {
        *self.pending_scan.lock().unwrap() = None;
    }
    pub fn save_scan(&self, page_no: &str, part_no: &str) -> CmdResult<Page> {
        let jpeg = self.pending_scan.lock().unwrap().clone().ok_or_else(|| CmdError::new("Scan a page first"))?;
        let page = self.with_book(|b, _| Ok(b.add_page(page_no, part_no, &jpeg)?))?;
        *self.pending_scan.lock().unwrap() = None;
        Ok(page)
    }
    pub fn rescan_page(&self, id: i64) -> CmdResult<Page> {
        let jpeg = self.scanner.scan(None, &self.scan_options)?;
        self.with_book(|b, _| Ok(b.replace_image(id, &jpeg)?))
    }

    // ---- verification -------------------------------------------------
    pub fn save_rows(&self, id: i64, rows: &[TxInput]) -> CmdResult<Vec<Tx>> {
        let eq = self.eq()?;
        let user = self.user.clone();
        self.with_book(|b, _| Ok(b.save_rows(id, rows, &user, &eq)?))
    }
    pub fn mark_empty(&self, id: i64, empty: bool) -> CmdResult<Page> {
        self.with_book(|b, _| Ok(b.mark_empty(id, empty)?))
    }
    pub fn mark_verified(&self, id: i64) -> CmdResult<Page> {
        let required = self.app.settings()?.required_fields;
        let user = self.user.clone();
        self.with_book(|b, _| Ok(b.mark_verified(id, &user, &required)?))
    }
    pub fn mark_unverified(&self, id: i64) -> CmdResult<Page> {
        self.with_book(|b, _| Ok(b.mark_unverified(id)?))
    }

    // ---- extraction ---------------------------------------------------
    pub fn extract_try_now(&self) {
        if let Some(c) = self.control.lock().unwrap().as_ref() {
            c.try_now();
        }
    }
    pub fn extract_cancel(&self) {
        if let Some(c) = self.control.lock().unwrap().as_ref() {
            c.cancel();
        }
    }

    /// Runs extraction for a page. The book is not locked while waiting on the network.
    pub async fn extract_page<T: Transport>(&self, id: i64, transport: &T, emit: &(dyn Fn(Event) + Send + Sync)) -> CmdResult<ExtractResult> {
        if self.control.lock().unwrap().is_some() {
            return Err(CmdError::new("An extraction is already running"));
        }
        let control = Control::new();
        *self.control.lock().unwrap() = Some(control.clone());
        let result = self.extract_inner(id, transport, &control, emit).await;
        *self.control.lock().unwrap() = None;
        result
    }

    async fn extract_inner<T: Transport>(&self, id: i64, transport: &T, control: &Control, emit: &(dyn Fn(Event) + Send + Sync)) -> CmdResult<ExtractResult> {
        let mut prep = self.with_book(|b, app| {
            b.set_extract_state(id, ExtractState::Running)?;
            match app.prepare_extraction(b, id) {
                Ok(p) => Ok(p),
                Err(e) => {
                    let _ = b.set_extract_state(id, ExtractState::Pending);
                    Err(e.into())
                }
            }
        })?;
        let changes: Mutex<Vec<KeyChange>> = Mutex::new(vec![]);
        let on_key = |c: KeyChange| changes.lock().unwrap().push(c);
        let hooks = extract::Hooks { emit, on_key: &on_key };
        let outcome = prep.engine.run(transport, &mut prep.pool, &prep.request, control, &hooks).await;
        let changes = changes.into_inner().unwrap();
        let rows = self.with_book(|b, app| Ok(app.finish_extraction(b, &prep, &outcome, &changes)?))?;
        Ok(to_result(outcome, rows))
    }

    // ---- settings -----------------------------------------------------
    pub fn equipment_preview(&self, path: &str, sheet: Option<&str>) -> CmdResult<xlsx::SheetPreview> {
        Ok(xlsx::read_sheet(Path::new(path), sheet)?)
    }

    pub fn equipment_import(&self, path: &str, sheet: Option<&str>, number_col: usize, keep: &[usize]) -> CmdResult<ImportReport> {
        let preview = xlsx::read_sheet(Path::new(path), sheet)?;
        let imp = xlsx::equipment_from_sheet(&preview, number_col, keep)?;
        let n = self.app.import_equipment(&imp.rows)?;
        Ok(ImportReport { imported: n, skipped: imp.skipped, duplicates: imp.duplicates })
    }

    pub fn export_all(&self, path: &str, progress: &dyn Fn(ExportProgress)) -> CmdResult<()> {
        // an open book is saved on every change, so exporting while one is open is safe
        Ok(self.app.export_all(Path::new(path), &|step, total, m| progress(ExportProgress { step, total, message: m.to_string() }))?)
    }

    pub fn recent_log(&self, page_id: i64) -> CmdResult<Vec<store::LogRow>> {
        Ok(self.app.recent_log(page_id)?)
    }

    pub fn settings(&self) -> CmdResult<Settings> {
        Ok(self.app.settings()?)
    }
}

fn to_result(o: Outcome, rows: Vec<Tx>) -> ExtractResult {
    let mut r = ExtractResult { outcome: "done", message: None, next_available: None, key_label: None, ms: None, rows };
    match o {
        Outcome::Done { key_label, ms, .. } => {
            r.key_label = Some(key_label);
            r.ms = Some(ms);
        }
        Outcome::Cancelled => r.outcome = "cancelled",
        Outcome::NoInternet => r.outcome = "no_internet",
        Outcome::NoKeys => r.outcome = "no_keys",
        Outcome::AllFailed { reason, next_available } => {
            r.outcome = "all_failed";
            r.message = Some(reason);
            r.next_available = next_available.map(rfc);
        }
        Outcome::AllUnavailable { next_available } => {
            r.outcome = "all_unavailable";
            r.next_available = next_available.map(rfc);
        }
        Outcome::ModelNotFound { message } => {
            r.outcome = "model_not_found";
            r.message = Some(message);
        }
        Outcome::Rejected { message } => {
            r.outcome = "rejected";
            r.message = Some(message);
        }
    }
    r
}

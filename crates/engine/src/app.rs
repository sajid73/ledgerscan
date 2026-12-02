use crate::{password::UnlockSession, secrets::SecretStore, SecretError, DEFAULT_INSTRUCTION};
use chrono::{DateTime, SecondsFormat, Utc};
use domain::{Settings, Tx};
use extract::{build_system_prompt, response_schema, Control, Engine, EngineConfig, Event, Hooks, KeyChange, KeyEntry, KeyPool, Outcome, Request, Transport};
use serde::Serialize;
use std::path::Path;
use std::sync::Mutex;
use store::{AppDb, Book, ExtractMeta, Library, StoreError};
use xlsx::XlsxError;

#[derive(thiserror::Error, Debug)]
pub enum AppError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Secret(#[from] SecretError),
    #[error(transparent)]
    Xlsx(#[from] XlsxError),
    #[error("Settings are locked. Enter the password first.")]
    Locked,
    #[error("Wrong password.")]
    WrongPassword,
    #[error("Choose the root folder in Settings first.")]
    NoRoot,
    #[error("{0}")]
    Invalid(String),
}

pub type Result<T> = std::result::Result<T, AppError>;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct KeyView {
    pub number: i64,
    pub label: String,
    pub state: domain::KeyState,
    pub available_at: Option<String>,
    pub last_used: Option<String>,
    pub last_error: Option<String>,
    /// False when the secret is missing from the credential store.
    pub has_secret: bool,
    /// Last four characters only, so keys can be told apart on screen.
    pub hint: String,
}

/// Everything an extraction needs, gathered before the long network wait so no
/// database stays borrowed while waiting.
pub struct ExtractionPrep {
    pub page_id: i64,
    pub request: Request,
    pub pool: KeyPool,
    pub engine: Engine,
    pub model: String,
    pub instruction_version: Option<i64>,
}

pub struct App {
    db: Mutex<AppDb>,
    secrets: Box<dyn SecretStore>,
    unlock: UnlockSession,
}

fn rfc3339(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Secs, true)
}

impl App {
    pub fn open(data_dir: &Path, secrets: Box<dyn SecretStore>) -> Result<App> {
        Self::open_with(data_dir, secrets, UnlockSession::new())
    }

    pub fn open_with(data_dir: &Path, secrets: Box<dyn SecretStore>, unlock: UnlockSession) -> Result<App> {
        let db = AppDb::open(&data_dir.join("app.db"))?;
        Ok(App { db: Mutex::new(db), secrets, unlock })
    }

    fn db(&self) -> std::sync::MutexGuard<'_, AppDb> {
        self.db.lock().unwrap()
    }

    // ---- password gate -------------------------------------------------

    pub fn unlock(&self, password: &str) -> Result<()> {
        let minutes = self.db().settings()?.unlock_minutes;
        if self.unlock.unlock(password, minutes) {
            Ok(())
        } else {
            Err(AppError::WrongPassword)
        }
    }

    pub fn lock(&self) {
        self.unlock.lock();
    }

    pub fn is_unlocked(&self) -> bool {
        self.unlock.is_unlocked()
    }

    fn require_unlocked(&self) -> Result<()> {
        if self.unlock.is_unlocked() {
            Ok(())
        } else {
            Err(AppError::Locked)
        }
    }

    // ---- settings ------------------------------------------------------

    /// Reading is allowed while locked: scanning and verifying need the root folder and rules.
    pub fn settings(&self) -> Result<Settings> {
        Ok(self.db().settings()?)
    }

    pub fn save_settings(&self, s: &Settings) -> Result<()> {
        self.require_unlocked()?;
        if s.retry_attempts == 0 || s.retry_attempts > 50 {
            return Err(AppError::Invalid("Attempts per key must be between 1 and 50".into()));
        }
        if s.retry_wait_seconds > 600 {
            return Err(AppError::Invalid("Wait between attempts must be 600 seconds or less".into()));
        }
        if s.unlock_minutes == 0 {
            return Err(AppError::Invalid("Unlock time must be at least 1 minute".into()));
        }
        if let Some(root) = &s.root_folder {
            let c = store::check_root(Path::new(root));
            if !c.exists {
                return Err(AppError::Invalid("That folder does not exist".into()));
            }
            if !c.writable {
                return Err(AppError::Invalid("That folder cannot be written to".into()));
            }
        }
        self.db().set_settings(s)?;
        Ok(())
    }

    pub fn library(&self) -> Result<Library> {
        let root = self.db().settings()?.root_folder.ok_or(AppError::NoRoot)?;
        Ok(Library::new(root)?)
    }

    // ---- API keys ------------------------------------------------------

    pub fn keys(&self) -> Result<Vec<KeyView>> {
        let rows = self.db().keys()?;
        let mut out = Vec::new();
        for r in rows {
            let secret = self.secrets.get(r.number)?;
            let hint = secret.as_deref().map(|s| s.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect()).unwrap_or_default();
            out.push(KeyView { number: r.number, label: r.label, state: r.state, available_at: r.available_at, last_used: r.last_used, last_error: r.last_error, has_secret: secret.is_some(), hint });
        }
        Ok(out)
    }

    pub fn add_key(&self, label: &str, secret: &str) -> Result<i64> {
        self.require_unlocked()?;
        let secret = secret.trim();
        if secret.is_empty() {
            return Err(AppError::Invalid("Paste the API key".into()));
        }
        let db = self.db();
        let number = db.keys()?.iter().map(|k| k.number).max().unwrap_or(0) + 1;
        let label = if label.trim().is_empty() { format!("Key {number}") } else { label.trim().to_string() };
        self.secrets.set(number, secret)?;
        db.upsert_key(number, &label)?;
        Ok(number)
    }

    /// Editing a key clears an Invalid or daily-limit mark, because it may be a different key now.
    pub fn update_key(&self, number: i64, label: &str, new_secret: Option<&str>) -> Result<()> {
        self.require_unlocked()?;
        let db = self.db();
        if !db.keys()?.iter().any(|k| k.number == number) {
            return Err(AppError::Invalid("That key does not exist".into()));
        }
        db.upsert_key(number, label.trim())?;
        if let Some(s) = new_secret.map(str::trim).filter(|s| !s.is_empty()) {
            self.secrets.set(number, s)?;
            db.set_key_state(number, domain::KeyState::Available, None, None)?;
        }
        Ok(())
    }

    pub fn delete_key(&self, number: i64) -> Result<()> {
        self.require_unlocked()?;
        self.secrets.delete(number)?;
        self.db().delete_key(number)?;
        Ok(())
    }

    // ---- instruction and equipment -------------------------------------

    pub fn default_instruction(&self) -> &'static str {
        DEFAULT_INSTRUCTION
    }

    /// (version id, text). Version None means the built-in default is in use.
    pub fn active_instruction(&self) -> Result<(Option<i64>, String)> {
        Ok(match self.db().active_instruction()? {
            Some((id, text)) => (Some(id), text),
            None => (None, DEFAULT_INSTRUCTION.to_string()),
        })
    }

    pub fn save_instruction(&self, text: &str) -> Result<i64> {
        self.require_unlocked()?;
        if text.trim().is_empty() {
            return Err(AppError::Invalid("The instruction cannot be empty".into()));
        }
        Ok(self.db().save_instruction(text)?)
    }

    pub fn reset_instruction(&self) -> Result<i64> {
        self.save_instruction(DEFAULT_INSTRUCTION)
    }

    pub fn import_equipment(&self, rows: &[(String, serde_json::Map<String, serde_json::Value>)]) -> Result<usize> {
        self.require_unlocked()?;
        Ok(self.db.lock().unwrap().replace_equipment(rows)?)
    }

    pub fn equipment_map(&self) -> Result<store::EquipmentMap> {
        Ok(self.db().equipment_map()?)
    }

    pub fn recent_log(&self, page_id: i64) -> Result<Vec<store::LogRow>> {
        Ok(self.db().recent_log(Some(page_id), None, 12)?)
    }

    pub fn equipment_numbers(&self) -> Result<Vec<String>> {
        Ok(self.db().equipment_numbers()?)
    }

    // ---- extraction ----------------------------------------------------

    pub fn prepare_extraction(&self, book: &Book, page_id: i64) -> Result<ExtractionPrep> {
        let image = book.read_image(page_id)?;
        let db = self.db();
        let settings = db.settings()?;
        let (version, instruction) = match db.active_instruction()? {
            Some((id, t)) => (Some(id), t),
            None => (None, DEFAULT_INSTRUCTION.to_string()),
        };
        let equipment = db.equipment_numbers()?;
        let now = Utc::now();
        let mut entries = Vec::new();
        for r in db.keys()? {
            let Some(secret) = self.secrets.get(r.number)? else { continue };
            entries.push(KeyEntry {
                number: r.number,
                label: r.label,
                secret,
                state: r.state,
                available_at: r.available_at.as_deref().and_then(|s| DateTime::parse_from_rfc3339(s).ok()).map(|d| d.with_timezone(&Utc)),
                last_error: r.last_error,
            });
        }
        let mut pool = KeyPool::new(entries);
        pool.refresh(now);
        Ok(ExtractionPrep {
            page_id,
            request: Request { model: settings.model.clone(), system: build_system_prompt(&instruction, &equipment), image, mime: "image/jpeg".into(), schema: response_schema(settings.quantity_mode) },
            pool,
            engine: Engine::new(EngineConfig::new(settings.retry_attempts, settings.retry_wait_seconds, settings.quantity_mode)),
            model: settings.model,
            instruction_version: version,
        })
    }

    /// Stores what the run learned about the keys and either the extracted rows or the failure.
    pub fn finish_extraction(&self, book: &mut Book, prep: &ExtractionPrep, outcome: &Outcome, changes: &[KeyChange]) -> Result<Vec<Tx>> {
        let db = self.db();
        for c in changes {
            db.set_key_state(c.number, c.state, c.available_at.map(rfc3339).as_deref(), c.error.as_deref())?;
        }
        let label_of = |n: i64| prep.pool.keys.iter().find(|k| k.number == n).map(|k| k.label.clone());
        match outcome {
            Outcome::Done { rows, key_number, key_label, ms } => {
                db.touch_key(*key_number)?;
                let eq = db.equipment_map()?;
                let meta = ExtractMeta { model: prep.model.clone(), key_label: key_label.clone(), ms: *ms as i64, instruction_version: prep.instruction_version };
                let txs = book.replace_extracted(prep.page_id, rows, &meta, &eq)?;
                db.log_event(Some(book.name()), Some(prep.page_id), label_of(*key_number).as_deref(), "extracted", &format!("{} rows in {} ms", txs.len(), ms))?;
                Ok(txs)
            }
            other => {
                book.set_extract_state(prep.page_id, domain::ExtractState::Pending)?;
                db.log_event(Some(book.name()), Some(prep.page_id), None, "extract_failed", &format!("{other:?}"))?;
                Ok(vec![])
            }
        }
    }

    /// Convenience: prepare, run, finish. `emit` receives live status events.
    pub async fn extract_page<T: Transport>(&self, book: &mut Book, page_id: i64, transport: &T, control: &Control, emit: &(dyn Fn(Event) + Send + Sync)) -> Result<(Outcome, Vec<Tx>)> {
        book.set_extract_state(page_id, domain::ExtractState::Running)?;
        let mut prep = match self.prepare_extraction(book, page_id) {
            Ok(p) => p,
            Err(e) => {
                let _ = book.set_extract_state(page_id, domain::ExtractState::Pending);
                return Err(e);
            }
        };
        let changes: Mutex<Vec<KeyChange>> = Mutex::new(vec![]);
        let on_key = |c: KeyChange| changes.lock().unwrap().push(c);
        let hooks = Hooks { emit, on_key: &on_key };
        let outcome = prep.engine.run(transport, &mut prep.pool, &prep.request, control, &hooks).await;
        let changes = changes.into_inner().unwrap();
        let txs = self.finish_extraction(book, &prep, &outcome, &changes)?;
        Ok((outcome, txs))
    }

    // ---- export --------------------------------------------------------

    /// One workbook with every book under the root folder.
    pub fn export_all(&self, path: &Path, progress: &dyn Fn(u32, u32, &str)) -> Result<()> {
        let lib = self.library()?;
        let required = self.settings()?.required_fields;
        let mut data = domain::ExportData::default();
        for b in lib.list_books()? {
            let (book, _) = lib.open_book(&b.name)?;
            let d = book.export_data(&required)?;
            data.pages.extend(d.pages);
            data.transactions.extend(d.transactions);
            data.overview.extend(d.overview);
            book.close()?;
        }
        Ok(xlsx::export_workbook(path, &data, progress)?)
    }
}

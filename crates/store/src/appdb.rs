//! App-level database (lives in the app data folder, not in the root folder):
//! settings, API key status, equipment list, instruction versions, extraction log.

use crate::{now, Result};
use domain::{normalize_equipment, EquipmentLookup, KeyState, Settings};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

const SCHEMA_V1: &str = "
CREATE TABLE kv(key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE api_keys(
    number INTEGER PRIMARY KEY,
    label TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'available',
    available_at TEXT,
    last_used TEXT,
    last_error TEXT
);
CREATE TABLE equipment(
    key TEXT PRIMARY KEY,
    equipment_no TEXT NOT NULL,
    extra TEXT NOT NULL DEFAULT '{}'
);
CREATE TABLE instruction_versions(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    fingerprint TEXT NOT NULL,
    content TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE TABLE extraction_log(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    at TEXT NOT NULL,
    book TEXT,
    page_id INTEGER,
    key_label TEXT,
    event TEXT NOT NULL,
    details TEXT
);
";

/// FNV-1a 64-bit, shown as hex. It identifies an instruction version; it is not a security hash.
pub fn fingerprint(s: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct KeyRow {
    pub number: i64,
    pub label: String,
    pub state: KeyState,
    /// RFC 3339; set while the key rests until its daily reset.
    pub available_at: Option<String>,
    pub last_used: Option<String>,
    pub last_error: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct InstructionVersion {
    pub id: i64,
    pub fingerprint: String,
    pub created_at: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct LogRow {
    pub at: String,
    pub book: Option<String>,
    pub page_id: Option<i64>,
    pub key_label: Option<String>,
    pub event: String,
    pub details: Option<String>,
}

/// Equipment list held in memory for matching: normalised key -> canonical number.
#[derive(Default, Clone, Debug)]
pub struct EquipmentMap {
    map: HashMap<String, String>,
}

impl EquipmentMap {
    pub fn len(&self) -> usize {
        self.map.len()
    }
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

impl EquipmentLookup for EquipmentMap {
    fn canonical(&self, raw: &str) -> Option<String> {
        self.map.get(&normalize_equipment(raw)).cloned()
    }
}

pub struct AppDb {
    conn: Connection,
}

impl AppDb {
    pub fn open(path: &Path) -> Result<AppDb> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.execute_batch("PRAGMA journal_mode=DELETE; PRAGMA synchronous=FULL;")?;
        let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if v < 1 {
            conn.execute_batch(SCHEMA_V1)?;
            conn.pragma_update(None, "user_version", 1)?;
        }
        Ok(AppDb { conn })
    }

    // ----- settings -------------------------------------------------------------------------

    pub fn settings(&self) -> Result<Settings> {
        let v: Option<String> = self
            .conn
            .query_row("SELECT value FROM kv WHERE key='settings'", [], |r| r.get(0))
            .map(Some)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                e => Err(e),
            })?;
        Ok(match v {
            Some(s) => serde_json::from_str(&s).unwrap_or_default(),
            None => Settings::default(),
        })
    }

    pub fn set_settings(&self, s: &Settings) -> Result<()> {
        self.conn.execute(
            "INSERT INTO kv(key,value) VALUES('settings',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            [serde_json::to_string(s)?],
        )?;
        Ok(())
    }

    // ----- API keys (secrets are kept elsewhere) --------------------------------------------

    pub fn keys(&self) -> Result<Vec<KeyRow>> {
        let mut s = self.conn.prepare("SELECT number,label,state,available_at,last_used,last_error FROM api_keys ORDER BY number")?;
        let rows = s.query_map([], |r| {
            Ok(KeyRow {
                number: r.get(0)?,
                label: r.get(1)?,
                state: KeyState::parse(&r.get::<_, String>(2)?),
                available_at: r.get(3)?,
                last_used: r.get(4)?,
                last_error: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Adds a key, or changes its label and clears an Invalid or limit state (the user fixed it).
    pub fn upsert_key(&self, number: i64, label: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO api_keys(number,label) VALUES(?1,?2)
             ON CONFLICT(number) DO UPDATE SET label=excluded.label, state='available', available_at=NULL, last_error=NULL",
            params![number, label],
        )?;
        Ok(())
    }

    pub fn delete_key(&self, number: i64) -> Result<()> {
        self.conn.execute("DELETE FROM api_keys WHERE number=?1", [number])?;
        Ok(())
    }

    pub fn set_key_state(&self, number: i64, state: KeyState, available_at: Option<&str>, last_error: Option<&str>) -> Result<()> {
        self.conn.execute(
            "UPDATE api_keys SET state=?2, available_at=?3, last_error=COALESCE(?4,last_error) WHERE number=?1",
            params![number, state.as_str(), available_at, last_error],
        )?;
        Ok(())
    }

    pub fn touch_key(&self, number: i64) -> Result<()> {
        self.conn.execute("UPDATE api_keys SET last_used=?2 WHERE number=?1", params![number, now()])?;
        Ok(())
    }

    // ----- equipment ------------------------------------------------------------------------

    /// Replaces the whole list. Each entry: equipment number plus the extra columns chosen at import.
    pub fn replace_equipment(&mut self, rows: &[(String, serde_json::Map<String, serde_json::Value>)]) -> Result<usize> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM equipment", [])?;
        let mut n = 0;
        for (no, extra) in rows {
            let no = no.trim();
            let key = normalize_equipment(no);
            if key.is_empty() {
                continue;
            }
            tx.execute(
                "INSERT OR REPLACE INTO equipment(key,equipment_no,extra) VALUES(?1,?2,?3)",
                params![key, no, serde_json::to_string(extra)?],
            )?;
            n += 1;
        }
        tx.commit()?;
        Ok(n)
    }

    pub fn equipment_numbers(&self) -> Result<Vec<String>> {
        let mut s = self.conn.prepare("SELECT equipment_no FROM equipment ORDER BY equipment_no")?;
        let rows = s.query_map([], |r| r.get::<_, String>(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn equipment_map(&self) -> Result<EquipmentMap> {
        let mut s = self.conn.prepare("SELECT key, equipment_no FROM equipment")?;
        let rows = s.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut map = HashMap::new();
        for r in rows {
            let (k, v) = r?;
            map.insert(k, v);
        }
        Ok(EquipmentMap { map })
    }

    // ----- instruction ----------------------------------------------------------------------

    /// Saves a new version unless the text is identical to the latest one. Returns the version id.
    pub fn save_instruction(&self, content: &str) -> Result<i64> {
        let fp = fingerprint(content);
        if let Some((id, latest_fp)) = self.latest_instruction_meta()? {
            if latest_fp == fp {
                return Ok(id);
            }
        }
        self.conn.execute(
            "INSERT INTO instruction_versions(fingerprint,content,created_at) VALUES(?1,?2,?3)",
            params![fp, content, now()],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    fn latest_instruction_meta(&self) -> Result<Option<(i64, String)>> {
        match self.conn.query_row("SELECT id, fingerprint FROM instruction_versions ORDER BY id DESC LIMIT 1", [], |r| Ok((r.get(0)?, r.get(1)?))) {
            Ok(v) => Ok(Some(v)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// The editable copy currently in force, if the user ever saved one.
    pub fn active_instruction(&self) -> Result<Option<(i64, String)>> {
        match self.conn.query_row("SELECT id, content FROM instruction_versions ORDER BY id DESC LIMIT 1", [], |r| Ok((r.get(0)?, r.get(1)?))) {
            Ok(v) => Ok(Some(v)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub fn instruction_versions(&self) -> Result<Vec<InstructionVersion>> {
        let mut s = self.conn.prepare("SELECT id, fingerprint, created_at FROM instruction_versions ORDER BY id DESC")?;
        let rows = s.query_map([], |r| Ok(InstructionVersion { id: r.get(0)?, fingerprint: r.get(1)?, created_at: r.get(2)? }))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn instruction_version_content(&self, id: i64) -> Result<Option<String>> {
        match self.conn.query_row("SELECT content FROM instruction_versions WHERE id=?1", [id], |r| r.get(0)) {
            Ok(v) => Ok(Some(v)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    // ----- extraction log -------------------------------------------------------------------

    pub fn log_event(&self, book: Option<&str>, page_id: Option<i64>, key_label: Option<&str>, event: &str, details: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO extraction_log(at,book,page_id,key_label,event,details) VALUES(?1,?2,?3,?4,?5,?6)",
            params![now(), book, page_id, key_label, event, details],
        )?;
        Ok(())
    }

    pub fn recent_log(&self, page_id: Option<i64>, book: Option<&str>, limit: i64) -> Result<Vec<LogRow>> {
        let mut s = self.conn.prepare(
            "SELECT at,book,page_id,key_label,event,details FROM extraction_log
             WHERE (?1 IS NULL OR page_id=?1) AND (?2 IS NULL OR book=?2) ORDER BY id DESC LIMIT ?3",
        )?;
        let rows = s.query_map(params![page_id, book, limit], |r| {
            Ok(LogRow { at: r.get(0)?, book: r.get(1)?, page_id: r.get(2)?, key_label: r.get(3)?, event: r.get(4)?, details: r.get(5)? })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Keeps only the newest `keep` rows.
    pub fn prune_log(&self, keep: i64) -> Result<usize> {
        Ok(self.conn.execute(
            "DELETE FROM extraction_log WHERE id <= (SELECT COALESCE(MAX(id),0) FROM extraction_log) - ?1",
            [keep],
        )?)
    }
}

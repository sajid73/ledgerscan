//! One Register Book: `book.db` plus the page images in the same folder.

use crate::{library::DB_FILE, now, Result, StoreError};
use domain::{
    is_iso_date, is_marker, natural_key, next_free_image_name, verify_blockers, EquipmentLookup, EquipmentRef, ExportData,
    ExportPage, ExportTx, ExtractState, Field, OverviewRow, Page, PartInfo, Tx, TxInput, TxSource, VerifyState,
};
use rusqlite::{params, Connection, Transaction};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

const SCHEMA_V1: &str = "
CREATE TABLE book(
    id INTEGER PRIMARY KEY CHECK(id = 1),
    name TEXT NOT NULL,
    created_at TEXT NOT NULL,
    closed_at TEXT
);
CREATE TABLE pages(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    page_no TEXT NOT NULL,
    page_no_key TEXT NOT NULL,
    part_no TEXT NOT NULL,
    part_no_key TEXT NOT NULL,
    image_file TEXT NOT NULL UNIQUE COLLATE NOCASE,
    pending_rename_from TEXT,
    scanned_at TEXT NOT NULL,
    extract_state TEXT NOT NULL DEFAULT 'none',
    extract_model TEXT,
    extract_key_label TEXT,
    extract_ms INTEGER,
    extracted_at TEXT,
    instruction_version INTEGER,
    is_empty INTEGER NOT NULL DEFAULT 0,
    verify_state TEXT NOT NULL DEFAULT 'not_verified',
    verified_by TEXT,
    verified_at TEXT
);
CREATE INDEX pages_page_key ON pages(page_no_key);
CREATE INDEX pages_part_key ON pages(part_no_key, page_no_key);
CREATE TABLE transactions(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    page_id INTEGER NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
    row_order INTEGER NOT NULL,
    issue_slip_no TEXT,
    requested_date TEXT,
    approved_date TEXT,
    quantity REAL,
    balance_before REAL,
    remaining_balance REAL,
    issued_to TEXT,
    remark TEXT,
    source TEXT NOT NULL,
    uncertain_fields TEXT NOT NULL DEFAULT '[]'
);
CREATE INDEX tx_page ON transactions(page_id, row_order);
CREATE TABLE transaction_equipment(
    transaction_id INTEGER NOT NULL REFERENCES transactions(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    equipment_no TEXT NOT NULL,
    in_list INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY(transaction_id, position)
);
CREATE TABLE edit_log(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    page_id INTEGER,
    transaction_id INTEGER,
    field TEXT NOT NULL,
    old_value TEXT,
    new_value TEXT,
    edited_by TEXT,
    edited_at TEXT NOT NULL
);
";

const PAGE_SELECT: &str = "SELECT p.id, p.page_no, p.part_no, p.image_file, p.scanned_at, p.extract_state,
    p.extract_model, p.extract_key_label, p.extract_ms, p.extracted_at, p.is_empty, p.verify_state,
    p.verified_by, p.verified_at,
    (SELECT COUNT(*) FROM transactions t WHERE t.page_id = p.id),
    EXISTS(SELECT 1 FROM pages q WHERE q.page_no_key = p.page_no_key AND q.id <> p.id)
    FROM pages p";

fn row_to_page(r: &rusqlite::Row) -> rusqlite::Result<Page> {
    Ok(Page {
        id: r.get(0)?,
        page_no: r.get(1)?,
        part_no: r.get(2)?,
        image_file: r.get(3)?,
        scanned_at: r.get(4)?,
        extract_state: ExtractState::parse(&r.get::<_, String>(5)?),
        extract_model: r.get(6)?,
        extract_key_label: r.get(7)?,
        extract_ms: r.get(8)?,
        extracted_at: r.get(9)?,
        is_empty: r.get::<_, i64>(10)? != 0,
        verify_state: VerifyState::parse(&r.get::<_, String>(11)?),
        verified_by: r.get(12)?,
        verified_at: r.get(13)?,
        tx_count: r.get(14)?,
        duplicate_page_no: r.get::<_, i64>(15)? != 0,
    })
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PageSort {
    /// Default: scanning happens one page at a time.
    PageNo,
    PartNo,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PartGroup {
    pub part_no: String,
    pub pages: Vec<Page>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct BookStats {
    pub pages: i64,
    pub verified: i64,
    pub empty_pages: i64,
    pub with_transactions: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct OpenReport {
    /// Image files named in the database but not found in the folder.
    pub missing_files: Vec<String>,
    /// Renames that were interrupted last time and have now been finished.
    pub completed_renames: u32,
}

#[derive(Clone, Debug, Default)]
pub struct ExtractMeta {
    pub model: String,
    pub key_label: String,
    pub ms: i64,
    pub instruction_version: Option<i64>,
}

pub struct Book {
    dir: PathBuf,
    name: String,
    conn: Connection,
}

fn dir_names_lower(dir: &Path) -> Result<HashSet<String>> {
    let mut set = HashSet::new();
    for e in std::fs::read_dir(dir)? {
        set.insert(e?.file_name().to_string_lossy().to_lowercase());
    }
    Ok(set)
}

fn clean_text(s: &Option<String>) -> Option<String> {
    s.as_ref().map(|t| t.trim().to_string()).filter(|t| !t.is_empty() && !is_marker(t))
}

fn fmt_num(n: Option<f64>) -> String {
    match n {
        None => String::new(),
        Some(v) if v.fract() == 0.0 => format!("{}", v as i64),
        Some(v) => format!("{v}"),
    }
}

fn value_str(tx: &Tx, f: Field) -> String {
    let t = |o: &Option<String>| o.clone().unwrap_or_default();
    match f {
        Field::EquipmentNo => tx.equipment.iter().map(|e| e.equipment_no.clone()).collect::<Vec<_>>().join(", "),
        Field::IssueSlipNo => t(&tx.issue_slip_no),
        Field::RequestedDate => t(&tx.requested_date),
        Field::ApprovedDate => t(&tx.approved_date),
        Field::Quantity => fmt_num(tx.quantity),
        Field::IssuedTo => t(&tx.issued_to),
        Field::Remark => t(&tx.remark),
        Field::BalanceBefore => fmt_num(tx.balance_before),
        Field::RemainingBalance => fmt_num(tx.remaining_balance),
    }
}

/// Validate and normalise one input row into a `Tx` (id and page set by the caller).
fn clean_row(row: &TxInput, eq: &dyn EquipmentLookup) -> Result<Tx> {
    let date = |label: &str, v: &Option<String>| -> Result<Option<String>> {
        match clean_text(v) {
            Some(d) if !is_iso_date(&d) => Err(StoreError::Invalid(format!("{label} must be a real date written YYYY-MM-DD"))),
            other => Ok(other),
        }
    };
    let num = |label: &str, v: Option<f64>| -> Result<Option<f64>> {
        match v {
            Some(x) if !x.is_finite() || x < 0.0 => Err(StoreError::Invalid(format!("{label} must be zero or more"))),
            other => Ok(other),
        }
    };
    let mut equipment = Vec::new();
    for raw in &row.equipment {
        let raw = raw.trim();
        if raw.is_empty() || is_marker(raw) {
            continue;
        }
        match eq.canonical(raw) {
            Some(c) => equipment.push(EquipmentRef { equipment_no: c, in_list: true }),
            None => equipment.push(EquipmentRef { equipment_no: raw.to_string(), in_list: false }),
        }
    }
    Ok(Tx {
        id: row.id.unwrap_or(0),
        page_id: 0,
        row_order: 0,
        equipment,
        issue_slip_no: clean_text(&row.issue_slip_no),
        requested_date: date("Requested date", &row.requested_date)?,
        approved_date: date("Approved date", &row.approved_date)?,
        quantity: num("Quantity", row.quantity)?,
        balance_before: num("Balance before", row.balance_before)?,
        remaining_balance: num("Remaining balance", row.remaining_balance)?,
        issued_to: clean_text(&row.issued_to),
        remark: clean_text(&row.remark),
        source: TxSource::Manual,
        uncertain: row.uncertain.clone(),
    })
}

fn insert_tx(tx: &Transaction, page_id: i64, order: i64, c: &Tx, source: TxSource) -> Result<i64> {
    tx.execute(
        "INSERT INTO transactions(page_id,row_order,issue_slip_no,requested_date,approved_date,quantity,balance_before,
            remaining_balance,issued_to,remark,source,uncertain_fields) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
        params![
            page_id,
            order,
            c.issue_slip_no,
            c.requested_date,
            c.approved_date,
            c.quantity,
            c.balance_before,
            c.remaining_balance,
            c.issued_to,
            c.remark,
            source.as_str(),
            serde_json::to_string(&c.uncertain)?
        ],
    )?;
    let id = tx.last_insert_rowid();
    write_equipment(tx, id, &c.equipment)?;
    Ok(id)
}

fn write_equipment(tx: &Transaction, tx_id: i64, eq: &[EquipmentRef]) -> Result<()> {
    tx.execute("DELETE FROM transaction_equipment WHERE transaction_id=?1", [tx_id])?;
    for (i, e) in eq.iter().enumerate() {
        tx.execute(
            "INSERT INTO transaction_equipment(transaction_id,position,equipment_no,in_list) VALUES (?1,?2,?3,?4)",
            params![tx_id, i as i64, e.equipment_no, e.in_list as i64],
        )?;
    }
    Ok(())
}

fn log_edit(tx: &Transaction, page_id: i64, tx_id: i64, field: &str, old: &str, new: &str, user: &str) -> Result<()> {
    tx.execute(
        "INSERT INTO edit_log(page_id,transaction_id,field,old_value,new_value,edited_by,edited_at) VALUES (?1,?2,?3,?4,?5,?6,?7)",
        params![page_id, tx_id, field, old, new, user, now()],
    )?;
    Ok(())
}

fn load_txs(conn: &Connection, page_id: i64) -> Result<Vec<Tx>> {
    let mut stmt = conn.prepare(
        "SELECT id,page_id,row_order,issue_slip_no,requested_date,approved_date,quantity,balance_before,
            remaining_balance,issued_to,remark,source,uncertain_fields
         FROM transactions WHERE page_id=?1 ORDER BY row_order, id",
    )?;
    let mut eq_stmt = conn.prepare("SELECT equipment_no,in_list FROM transaction_equipment WHERE transaction_id=?1 ORDER BY position")?;
    let rows = stmt.query_map([page_id], |r| {
        Ok((
            Tx {
                id: r.get(0)?,
                page_id: r.get(1)?,
                row_order: r.get(2)?,
                equipment: vec![],
                issue_slip_no: r.get(3)?,
                requested_date: r.get(4)?,
                approved_date: r.get(5)?,
                quantity: r.get(6)?,
                balance_before: r.get(7)?,
                remaining_balance: r.get(8)?,
                issued_to: r.get(9)?,
                remark: r.get(10)?,
                source: TxSource::parse(&r.get::<_, String>(11)?),
                uncertain: vec![],
            },
            r.get::<_, String>(12)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (mut tx, unc) = row?;
        tx.uncertain = serde_json::from_str(&unc).unwrap_or_default();
        let eqs = eq_stmt.query_map([tx.id], |r| Ok(EquipmentRef { equipment_no: r.get(0)?, in_list: r.get::<_, i64>(1)? != 0 }))?;
        for e in eqs {
            tx.equipment.push(e?);
        }
        out.push(tx);
    }
    Ok(out)
}

impl Book {
    fn setup(conn: &Connection) -> Result<()> {
        conn.execute_batch("PRAGMA foreign_keys=ON; PRAGMA journal_mode=DELETE; PRAGMA synchronous=FULL;")?;
        let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if v < 1 {
            conn.execute_batch(SCHEMA_V1)?;
            conn.pragma_update(None, "user_version", 1)?;
        }
        Ok(())
    }

    pub(crate) fn create(dir: PathBuf, name: &str) -> Result<Book> {
        let conn = Connection::open(dir.join(DB_FILE))?;
        Self::setup(&conn)?;
        conn.execute("INSERT OR IGNORE INTO book(id,name,created_at) VALUES (1,?1,?2)", params![name, now()])?;
        Ok(Book { dir, name: name.to_string(), conn })
    }

    /// Opens the book, finishes any interrupted renames, and reports missing image files.
    pub(crate) fn open(dir: PathBuf) -> Result<(Book, OpenReport)> {
        let conn = Connection::open(dir.join(DB_FILE))?;
        Self::setup(&conn)?;
        let name: String = conn.query_row("SELECT name FROM book WHERE id=1", [], |r| r.get(0))?;
        conn.execute("UPDATE book SET closed_at=NULL WHERE id=1", [])?;
        let mut book = Book { dir, name, conn };
        let report = book.reconcile()?;
        Ok((book, report))
    }

    fn reconcile(&mut self) -> Result<OpenReport> {
        let mut report = OpenReport::default();
        let files = dir_names_lower(&self.dir)?;
        let pending: Vec<(i64, String, String)> = {
            let mut s = self.conn.prepare("SELECT id, image_file, pending_rename_from FROM pages WHERE pending_rename_from IS NOT NULL")?;
            let rows = s.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for (id, new, old) in pending {
            let new_there = files.contains(&new.to_lowercase());
            let old_there = files.contains(&old.to_lowercase());
            if new_there {
                self.conn.execute("UPDATE pages SET pending_rename_from=NULL WHERE id=?1", [id])?;
            } else if old_there {
                std::fs::rename(self.dir.join(&old), self.dir.join(&new))?;
                self.conn.execute("UPDATE pages SET pending_rename_from=NULL WHERE id=?1", [id])?;
                report.completed_renames += 1;
            }
        }
        let files = dir_names_lower(&self.dir)?;
        let mut s = self.conn.prepare("SELECT image_file FROM pages ORDER BY id")?;
        for f in s.query_map([], |r| r.get::<_, String>(0))? {
            let f = f?;
            if !files.contains(&f.to_lowercase()) {
                report.missing_files.push(f);
            }
        }
        Ok(report)
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Sets `closed_at` and releases the database so the folder can be copied safely.
    pub fn close(self) -> Result<()> {
        self.conn.execute("UPDATE book SET closed_at=?1 WHERE id=1", [now()])?;
        self.conn.close().map_err(|(_, e)| StoreError::Db(e))?;
        Ok(())
    }

    // ----- naming ---------------------------------------------------------------------------

    fn taken_names(&self, ignore_file: Option<&str>) -> Result<HashSet<String>> {
        let mut set = dir_names_lower(&self.dir)?;
        let mut s = self.conn.prepare("SELECT image_file FROM pages")?;
        for f in s.query_map([], |r| r.get::<_, String>(0))? {
            set.insert(f?.to_lowercase());
        }
        if let Some(ig) = ignore_file {
            set.remove(&ig.to_lowercase());
        }
        Ok(set)
    }

    /// The name a new page with this part number would get ("Will be saved as ...").
    pub fn plan_image_name(&self, part_no: &str) -> Result<String> {
        let taken = self.taken_names(None)?;
        Ok(next_free_image_name(part_no.trim(), |n| taken.contains(n)))
    }

    fn write_temp(&self, final_name: &str, bytes: &[u8]) -> Result<PathBuf> {
        let tmp = self.dir.join(format!("{final_name}.tmp"));
        std::fs::write(&tmp, bytes)?;
        Ok(tmp)
    }

    // ----- pages ----------------------------------------------------------------------------

    fn tags(page_no: &str, part_no: &str) -> Result<(String, String)> {
        let (a, b) = (page_no.trim(), part_no.trim());
        if a.is_empty() {
            return Err(StoreError::Invalid("Enter the page number".into()));
        }
        if b.is_empty() {
            return Err(StoreError::Invalid("Enter the part number".into()));
        }
        Ok((a.to_string(), b.to_string()))
    }

    /// Saves a scanned page. The image is written first (through a temporary file), then the row.
    pub fn add_page(&mut self, page_no: &str, part_no: &str, jpeg: &[u8]) -> Result<Page> {
        let (page_no, part_no) = Self::tags(page_no, part_no)?;
        let name = self.plan_image_name(&part_no)?;
        let tmp = self.write_temp(&name, jpeg)?;
        let final_path = self.dir.join(&name);
        std::fs::rename(&tmp, &final_path)?;
        let res = self.conn.execute(
            "INSERT INTO pages(page_no,page_no_key,part_no,part_no_key,image_file,scanned_at) VALUES (?1,?2,?3,?4,?5,?6)",
            params![page_no, natural_key(&page_no), part_no, natural_key(&part_no), name, now()],
        );
        match res {
            Ok(_) => self.get_page(self.conn.last_insert_rowid()),
            Err(e) => {
                let _ = std::fs::remove_file(&final_path);
                Err(e.into())
            }
        }
    }

    pub fn get_page(&self, id: i64) -> Result<Page> {
        self.conn
            .query_row(&format!("{PAGE_SELECT} WHERE p.id=?1"), [id], row_to_page)
            .map_err(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => StoreError::NoPage(id),
                e => e.into(),
            })
    }

    pub fn list_pages(&self, sort: PageSort) -> Result<Vec<Page>> {
        let order = match sort {
            PageSort::PageNo => "p.page_no_key, p.id",
            PageSort::PartNo => "p.part_no_key, p.page_no_key, p.id",
        };
        let mut s = self.conn.prepare(&format!("{PAGE_SELECT} ORDER BY {order}"))?;
        let rows = s.query_map([], row_to_page)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Pages grouped by part number (case-insensitive); groups by part, pages by page number.
    pub fn grouped(&self) -> Result<Vec<PartGroup>> {
        let pages = self.list_pages(PageSort::PageNo)?;
        let mut order: Vec<String> = Vec::new();
        let mut map: HashMap<String, PartGroup> = HashMap::new();
        for p in pages {
            let k = p.part_no.to_lowercase();
            map.entry(k.clone())
                .or_insert_with(|| {
                    order.push(k.clone());
                    PartGroup { part_no: p.part_no.clone(), pages: vec![] }
                })
                .pages
                .push(p);
        }
        let mut groups: Vec<PartGroup> = order.into_iter().filter_map(|k| map.remove(&k)).collect();
        groups.sort_by_key(|g| natural_key(&g.part_no));
        Ok(groups)
    }

    pub fn part_infos(&self) -> Result<Vec<PartInfo>> {
        let mut s = self.conn.prepare("SELECT part_no, scanned_at FROM pages ORDER BY id")?;
        let mut map: HashMap<String, PartInfo> = HashMap::new();
        for r in s.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            let (part, at) = r?;
            let e = map.entry(part.to_lowercase()).or_insert(PartInfo { part_no: part.clone(), pages: 0, last_used: at.clone() });
            e.pages += 1;
            e.part_no = part;
            if at >= e.last_used {
                e.last_used = at;
            }
        }
        Ok(map.into_values().collect())
    }

    /// Part number of the most recently scanned page.
    pub fn previous_part_no(&self) -> Result<Option<String>> {
        let v = self.conn.query_row("SELECT part_no FROM pages ORDER BY scanned_at DESC, id DESC LIMIT 1", [], |r| r.get(0));
        match v {
            Ok(s) => Ok(Some(s)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub fn image_path(&self, page_id: i64) -> Result<PathBuf> {
        Ok(self.dir.join(self.get_page(page_id)?.image_file))
    }

    pub fn read_image(&self, page_id: i64) -> Result<Vec<u8>> {
        Ok(std::fs::read(self.image_path(page_id)?)?)
    }

    /// Re-Scan: same file name, new image. The old extraction, empty flag and verification are cleared.
    pub fn replace_image(&mut self, page_id: i64, jpeg: &[u8]) -> Result<Page> {
        let page = self.get_page(page_id)?;
        let tmp = self.write_temp(&page.image_file, jpeg)?;
        let final_path = self.dir.join(&page.image_file);
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM transactions WHERE page_id=?1", [page_id])?;
        tx.execute(
            "UPDATE pages SET extract_state='none', extract_model=NULL, extract_key_label=NULL, extract_ms=NULL,
                extracted_at=NULL, instruction_version=NULL, is_empty=0, verify_state='not_verified',
                verified_by=NULL, verified_at=NULL, scanned_at=?2 WHERE id=?1",
            params![page_id, now()],
        )?;
        if let Err(e) = std::fs::rename(&tmp, &final_path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e.into());
        }
        tx.commit()?;
        self.get_page(page_id)
    }

    /// Changes page number and/or part number. A new part number renames the image file.
    pub fn update_tags(&mut self, page_id: i64, page_no: &str, part_no: &str) -> Result<Page> {
        let (page_no, part_no) = Self::tags(page_no, part_no)?;
        let old = self.get_page(page_id)?;
        if part_no == old.part_no {
            self.conn.execute(
                "UPDATE pages SET page_no=?2, page_no_key=?3 WHERE id=?1",
                params![page_id, page_no, natural_key(&page_no)],
            )?;
            return self.get_page(page_id);
        }
        let taken = self.taken_names(Some(&old.image_file))?;
        let new_file = next_free_image_name(&part_no, |n| taken.contains(n));
        let rename_needed = new_file != old.image_file;
        self.conn.execute(
            "UPDATE pages SET page_no=?2, page_no_key=?3, part_no=?4, part_no_key=?5, image_file=?6, pending_rename_from=?7 WHERE id=?1",
            params![
                page_id,
                page_no,
                natural_key(&page_no),
                part_no,
                natural_key(&part_no),
                new_file,
                if rename_needed { Some(old.image_file.clone()) } else { None }
            ],
        )?;
        if rename_needed {
            if let Err(e) = std::fs::rename(self.dir.join(&old.image_file), self.dir.join(&new_file)) {
                // Roll the tags back so the database never points at a file that was not renamed.
                self.conn.execute(
                    "UPDATE pages SET page_no=?2, page_no_key=?3, part_no=?4, part_no_key=?5, image_file=?6, pending_rename_from=NULL WHERE id=?1",
                    params![page_id, old.page_no, natural_key(&old.page_no), old.part_no, natural_key(&old.part_no), old.image_file],
                )?;
                return Err(StoreError::Invalid(format!("The image file could not be renamed ({e}). Nothing was changed.")));
            }
            self.conn.execute("UPDATE pages SET pending_rename_from=NULL WHERE id=?1", [page_id])?;
        }
        self.get_page(page_id)
    }

    // ----- transactions ---------------------------------------------------------------------

    pub fn transactions(&self, page_id: i64) -> Result<Vec<Tx>> {
        load_txs(&self.conn, page_id)
    }

    pub fn set_extract_state(&self, page_id: i64, state: ExtractState) -> Result<()> {
        self.conn.execute("UPDATE pages SET extract_state=?2 WHERE id=?1", params![page_id, state.as_str()])?;
        Ok(())
    }

    /// Stores rows from a successful extraction, replacing whatever was there.
    pub fn replace_extracted(&mut self, page_id: i64, rows: &[TxInput], meta: &ExtractMeta, eq: &dyn EquipmentLookup) -> Result<Vec<Tx>> {
        self.get_page(page_id)?;
        let cleaned: Vec<Tx> = rows.iter().map(|r| clean_row(r, eq)).collect::<Result<_>>()?;
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM transactions WHERE page_id=?1", [page_id])?;
        for (i, c) in cleaned.iter().enumerate() {
            insert_tx(&tx, page_id, i as i64, c, TxSource::Extracted)?;
        }
        tx.execute(
            "UPDATE pages SET extract_state='done', extract_model=?2, extract_key_label=?3, extract_ms=?4, extracted_at=?5,
                instruction_version=?6, is_empty=0, verify_state='not_verified', verified_by=NULL, verified_at=NULL WHERE id=?1",
            params![page_id, meta.model, meta.key_label, meta.ms, now(), meta.instruction_version],
        )?;
        tx.commit()?;
        self.transactions(page_id)
    }

    /// Saves the verifier's table. Changes to extracted rows go to the edit log; a verified page becomes unverified again.
    pub fn save_rows(&mut self, page_id: i64, rows: &[TxInput], user: &str, eq: &dyn EquipmentLookup) -> Result<Vec<Tx>> {
        let page = self.get_page(page_id)?;
        let old = load_txs(&self.conn, page_id)?;
        let cleaned: Vec<Tx> = rows.iter().map(|r| clean_row(r, eq)).collect::<Result<_>>()?;
        let tx = self.conn.transaction()?;
        let mut changed = false;
        let keep: HashSet<i64> = rows.iter().filter_map(|r| r.id).collect();
        for o in old.iter().filter(|o| !keep.contains(&o.id)) {
            let summary = format!("{} / {}", value_str(o, Field::IssueSlipNo), value_str(o, Field::Quantity));
            log_edit(&tx, page_id, o.id, "row", &summary, "(removed)", user)?;
            tx.execute("DELETE FROM transactions WHERE id=?1", [o.id])?;
            changed = true;
        }
        for (i, c) in cleaned.iter().enumerate() {
            let existing = rows[i].id.and_then(|id| old.iter().find(|o| o.id == id));
            match existing {
                Some(o) => {
                    let diffs: Vec<(Field, String, String)> = Field::ALL
                        .into_iter()
                        .filter_map(|f| {
                            let (a, b) = (value_str(o, f), value_str(c, f));
                            (a != b).then_some((f, a, b))
                        })
                        .collect();
                    let mut uncertain = c.uncertain.clone();
                    uncertain.retain(|f| !diffs.iter().any(|d| d.0 == *f));
                    let source = if !diffs.is_empty() && o.source == TxSource::Extracted { TxSource::Edited } else { o.source };
                    tx.execute(
                        "UPDATE transactions SET row_order=?2, issue_slip_no=?3, requested_date=?4, approved_date=?5, quantity=?6,
                            balance_before=?7, remaining_balance=?8, issued_to=?9, remark=?10, source=?11, uncertain_fields=?12 WHERE id=?1",
                        params![
                            o.id,
                            i as i64,
                            c.issue_slip_no,
                            c.requested_date,
                            c.approved_date,
                            c.quantity,
                            c.balance_before,
                            c.remaining_balance,
                            c.issued_to,
                            c.remark,
                            source.as_str(),
                            serde_json::to_string(&uncertain)?
                        ],
                    )?;
                    write_equipment(&tx, o.id, &c.equipment)?;
                    for (f, a, b) in &diffs {
                        log_edit(&tx, page_id, o.id, f.as_str(), a, b, user)?;
                    }
                    if !diffs.is_empty() || uncertain != o.uncertain || o.row_order != i as i64 {
                        changed = true;
                    }
                }
                None => {
                    let id = insert_tx(&tx, page_id, i as i64, c, TxSource::Manual)?;
                    log_edit(&tx, page_id, id, "row", "", "(added)", user)?;
                    changed = true;
                }
            }
        }
        let new_state = match page.extract_state {
            ExtractState::None | ExtractState::Pending | ExtractState::Running if !rows.is_empty() => ExtractState::Manual,
            s => s,
        };
        tx.execute("UPDATE pages SET extract_state=?2 WHERE id=?1", params![page_id, new_state.as_str()])?;
        if !rows.is_empty() {
            tx.execute("UPDATE pages SET is_empty=0 WHERE id=?1", [page_id])?;
        }
        if changed {
            tx.execute("UPDATE pages SET verify_state='not_verified', verified_by=NULL, verified_at=NULL WHERE id=?1", [page_id])?;
        }
        tx.commit()?;
        load_txs(&self.conn, page_id)
    }

    /// Marks the page as having no consumption transactions. Only offered when the table has no rows.
    pub fn mark_empty(&mut self, page_id: i64, empty: bool) -> Result<Page> {
        let page = self.get_page(page_id)?;
        if empty && page.tx_count > 0 {
            return Err(StoreError::Invalid("Remove the transactions first, then mark the page as empty".into()));
        }
        self.conn.execute(
            "UPDATE pages SET is_empty=?2, verify_state='not_verified', verified_by=NULL, verified_at=NULL WHERE id=?1",
            params![page_id, empty as i64],
        )?;
        self.get_page(page_id)
    }

    pub fn mark_verified(&mut self, page_id: i64, user: &str, required: &[Field]) -> Result<Page> {
        let page = self.get_page(page_id)?;
        let txs = load_txs(&self.conn, page_id)?;
        let blockers = verify_blockers(page.is_empty, &txs, required);
        if !blockers.is_empty() {
            return Err(StoreError::Blocked(blockers));
        }
        self.conn.execute(
            "UPDATE pages SET verify_state='verified', verified_by=?2, verified_at=?3 WHERE id=?1",
            params![page_id, user, now()],
        )?;
        self.get_page(page_id)
    }

    pub fn mark_unverified(&mut self, page_id: i64) -> Result<Page> {
        self.get_page(page_id)?;
        self.conn.execute("UPDATE pages SET verify_state='not_verified', verified_by=NULL, verified_at=NULL WHERE id=?1", [page_id])?;
        self.get_page(page_id)
    }

    /// Next page that is not verified, after `after_page_id` in the given order (wraps around).
    pub fn next_unverified(&self, after_page_id: Option<i64>, sort: PageSort) -> Result<Option<Page>> {
        let pages = self.list_pages(sort)?;
        let start = after_page_id.and_then(|id| pages.iter().position(|p| p.id == id)).map(|i| i + 1).unwrap_or(0);
        let n = pages.len();
        for k in 0..n {
            let p = &pages[(start + k) % n];
            if p.verify_state == VerifyState::NotVerified && Some(p.id) != after_page_id {
                return Ok(Some(p.clone()));
            }
        }
        Ok(None)
    }

    pub fn stats(&self) -> Result<BookStats> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*), COALESCE(SUM(verify_state='verified'),0), COALESCE(SUM(is_empty),0),
                    COALESCE(SUM((SELECT COUNT(*) FROM transactions t WHERE t.page_id=p.id) > 0),0) FROM pages p",
            [],
            |r| Ok(BookStats { pages: r.get(0)?, verified: r.get(1)?, empty_pages: r.get(2)?, with_transactions: r.get(3)? }),
        )?)
    }

    pub fn edit_log_count(&self) -> Result<i64> {
        Ok(self.conn.query_row("SELECT COUNT(*) FROM edit_log", [], |r| r.get(0))?)
    }

    /// Rows for the Excel export. `required` decides which rows "need review".
    pub fn export_data(&self, required: &[Field]) -> Result<ExportData> {
        let mut data = ExportData::default();
        let pages = {
            let mut p = self.list_pages(PageSort::PartNo)?;
            p.sort_by_key(|p| (natural_key(&p.part_no), natural_key(&p.page_no), p.id));
            p
        };
        let mut overview = OverviewRow { book: self.name.clone(), ..Default::default() };
        for p in &pages {
            let txs = load_txs(&self.conn, p.id)?;
            data.pages.push(ExportPage {
                book: self.name.clone(),
                part_no: p.part_no.clone(),
                page_no: p.page_no.clone(),
                page_sort_key: natural_key(&p.page_no),
                image_file: p.image_file.clone(),
                image_path: format!("{}\\{}", self.name, p.image_file),
                scanned_at: p.scanned_at.clone(),
                verification: p.verify_state.as_str().to_string(),
                empty_page: p.is_empty,
                verified_by: p.verified_by.clone().unwrap_or_default(),
                verified_at: p.verified_at.clone().unwrap_or_default(),
                tx_count: p.tx_count,
                duplicate_page_no: p.duplicate_page_no,
            });
            overview.pages += 1;
            match p.verify_state {
                VerifyState::Verified => overview.verified += 1,
                VerifyState::NotVerified => overview.not_verified += 1,
            }
            if p.is_empty {
                overview.empty_pages += 1;
            }
            for t in &txs {
                let review = !domain::unresolved_fields(t, required).is_empty();
                overview.transactions += 1;
                if review {
                    overview.rows_needing_review += 1;
                }
                data.transactions.push(ExportTx {
                    book: self.name.clone(),
                    part_no: p.part_no.clone(),
                    page_no: p.page_no.clone(),
                    image_file: p.image_file.clone(),
                    issue_slip_no: t.issue_slip_no.clone().unwrap_or_default(),
                    requested_date: t.requested_date.clone().unwrap_or_default(),
                    approved_date: t.approved_date.clone().unwrap_or_default(),
                    consumption_year: domain::consumption_year(t.approved_date.as_deref()),
                    quantity: t.quantity,
                    equipment: value_str(t, Field::EquipmentNo),
                    issued_to: t.issued_to.clone().unwrap_or_default(),
                    remark: t.remark.clone().unwrap_or_default(),
                    balance_before: t.balance_before,
                    remaining_balance: t.remaining_balance,
                    balance_check: format!("{:?}", domain::balance_check(t.balance_before, t.quantity, t.remaining_balance)).to_lowercase(),
                    source: t.source.as_str().to_string(),
                    needs_review: review,
                });
            }
        }
        data.overview.push(overview);
        Ok(data)
    }
}

use crate::{Result, XlsxError};
use domain::ExportData;
use rust_xlsxwriter::{Format, Workbook, Worksheet};
use std::path::Path;

fn yn(b: bool) -> &'static str {
    if b {
        "Yes"
    } else {
        "No"
    }
}

fn map<T>(r: std::result::Result<T, rust_xlsxwriter::XlsxError>) -> Result<T> {
    r.map_err(|e| XlsxError::Write(e.to_string()))
}

struct Sheet<'a> {
    ws: &'a mut Worksheet,
    header: Format,
    row: u32,
}

impl<'a> Sheet<'a> {
    fn new(ws: &'a mut Worksheet, name: &str, headers: &[(&str, f64)]) -> Result<Sheet<'a>> {
        let header = Format::new().set_bold().set_background_color(0xD9E1F2);
        map(ws.set_name(name))?;
        for (c, (h, w)) in headers.iter().enumerate() {
            map(ws.write_string_with_format(0, c as u16, *h, &header))?;
            map(ws.set_column_width(c as u16, *w))?;
        }
        map(ws.set_freeze_panes(1, 0))?;
        Ok(Sheet { ws, header, row: 1 })
    }

    /// Always a text cell, so "17A" and leading zeros survive.
    fn text(&mut self, col: u16, v: &str) -> Result<()> {
        map(self.ws.write_string(self.row, col, v)).map(|_| ())
    }

    fn num(&mut self, col: u16, v: Option<f64>) -> Result<()> {
        if let Some(n) = v {
            map(self.ws.write_number(self.row, col, n))?;
        }
        Ok(())
    }

    fn next(&mut self) {
        self.row += 1;
    }

    fn finish(self, ncols: u16) -> Result<()> {
        let _ = &self.header;
        map(self.ws.autofilter(0, 0, self.row.saturating_sub(1), ncols - 1)).map(|_| ())
    }
}

/// Writes the workbook. `progress(step, total, message)` reports "Writing sheet N of 3".
pub fn export_workbook(path: &Path, data: &ExportData, progress: &dyn Fn(u32, u32, &str)) -> Result<()> {
    let mut wb = Workbook::new();

    progress(1, 3, "Writing Pages");
    {
        let headers = [
            ("Book", 22.0), ("Part no", 16.0), ("Page no", 10.0), ("Page sort key", 14.0), ("Image file name", 26.0),
            ("Image path", 36.0), ("Scanned at", 22.0), ("Verification status", 18.0), ("Empty page", 11.0),
            ("Verified by", 16.0), ("Verified at", 22.0), ("Transaction count", 18.0), ("Duplicate page no", 18.0),
        ];
        let mut s = Sheet::new(wb.add_worksheet(), "Pages", &headers)?;
        for p in &data.pages {
            s.text(0, &p.book)?;
            s.text(1, &p.part_no)?;
            s.text(2, &p.page_no)?;
            s.text(3, &p.page_sort_key)?;
            s.text(4, &p.image_file)?;
            s.text(5, &p.image_path)?;
            s.text(6, &p.scanned_at)?;
            s.text(7, if p.verification == "verified" { "Verified" } else { "Not verified" })?;
            s.text(8, yn(p.empty_page))?;
            s.text(9, &p.verified_by)?;
            s.text(10, &p.verified_at)?;
            s.num(11, Some(p.tx_count as f64))?;
            s.text(12, yn(p.duplicate_page_no))?;
            s.next();
        }
        s.finish(headers.len() as u16)?;
    }

    progress(2, 3, "Writing Transactions");
    {
        let headers = [
            ("Book", 22.0), ("Part no", 16.0), ("Page no", 10.0), ("Image file name", 26.0), ("Issue slip no", 14.0),
            ("Requested date", 14.0), ("Approved date", 14.0), ("Consumption year", 16.0), ("Quantity", 10.0),
            ("Equipment", 24.0), ("Issued to", 28.0), ("Remark", 24.0), ("Balance before", 14.0),
            ("Remaining balance", 16.0), ("Balance check", 14.0), ("Source", 12.0), ("Needs review", 13.0),
        ];
        let mut s = Sheet::new(wb.add_worksheet(), "Transactions", &headers)?;
        for t in &data.transactions {
            s.text(0, &t.book)?;
            s.text(1, &t.part_no)?;
            s.text(2, &t.page_no)?;
            s.text(3, &t.image_file)?;
            s.text(4, &t.issue_slip_no)?;
            s.text(5, &t.requested_date)?;
            s.text(6, &t.approved_date)?;
            s.num(7, t.consumption_year.map(|y| y as f64))?;
            s.num(8, t.quantity)?;
            s.text(9, &t.equipment)?;
            s.text(10, &t.issued_to)?;
            s.text(11, &t.remark)?;
            s.num(12, t.balance_before)?;
            s.num(13, t.remaining_balance)?;
            s.text(14, &t.balance_check)?;
            s.text(15, &t.source)?;
            s.text(16, yn(t.needs_review))?;
            s.next();
        }
        s.finish(headers.len() as u16)?;
    }

    progress(3, 3, "Writing Overview");
    {
        let headers = [
            ("Book", 22.0), ("Pages", 10.0), ("Verified", 10.0), ("Not verified", 13.0), ("Empty pages", 12.0),
            ("Transactions", 13.0), ("Rows needing review", 20.0),
        ];
        let mut s = Sheet::new(wb.add_worksheet(), "Overview", &headers)?;
        for o in &data.overview {
            s.text(0, &o.book)?;
            s.num(1, Some(o.pages as f64))?;
            s.num(2, Some(o.verified as f64))?;
            s.num(3, Some(o.not_verified as f64))?;
            s.num(4, Some(o.empty_pages as f64))?;
            s.num(5, Some(o.transactions as f64))?;
            s.num(6, Some(o.rows_needing_review as f64))?;
            s.next();
        }
        s.finish(headers.len() as u16)?;
    }

    wb.save(path).map_err(|e| match e {
        rust_xlsxwriter::XlsxError::IoError(io) if io.kind() == std::io::ErrorKind::PermissionDenied => XlsxError::FileLocked,
        e => XlsxError::Write(e.to_string()),
    })
}

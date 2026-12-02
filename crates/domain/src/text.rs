//! Text rules: natural sort keys, Windows-safe file names, image naming with
//! collision numbering, equipment normalisation, quantity and date parsing.

use crate::models::QuantityMode;

/// Natural-order sort key. Digit runs compare as numbers, everything else
/// case-insensitively, so `2 < 10 < 17 < 17A < 18 < 100`.
/// The displayed text is never altered; this key is stored beside it.
pub fn natural_key(s: &str) -> String {
    let lower = s.trim().to_lowercase();
    let mut out = String::with_capacity(lower.len() + 8);
    let mut digits = String::new();
    let flush = |digits: &mut String, out: &mut String| {
        if digits.is_empty() {
            return;
        }
        let stripped = digits.trim_start_matches('0');
        let len = stripped.len().min(99);
        // Two-digit length prefix: a longer number always sorts after a shorter one.
        out.push_str(&format!("{:02}{}", len, stripped));
        digits.clear();
    };
    for ch in lower.chars() {
        if ch.is_ascii_digit() {
            digits.push(ch);
        } else {
            flush(&mut digits, &mut out);
            out.push(ch);
        }
    }
    flush(&mut digits, &mut out);
    out
}

const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Replace what Windows does not allow in a file or folder name with `_`.
pub fn sanitize_filename(s: &str) -> String {
    let mut out: String = s
        .trim()
        .chars()
        .map(|c| match c {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    while out.ends_with('.') || out.ends_with(' ') {
        out.pop();
    }
    if out.is_empty() {
        return "_".to_string();
    }
    let stem = out.split('.').next().unwrap_or("").to_uppercase();
    if RESERVED.contains(&stem.as_str()) {
        out.push('_');
    }
    out
}

/// `PN 101.jpg` for n = 0, `PN 101 (1).jpg` for n = 1, and so on.
pub fn image_file_name(part_no: &str, n: u32) -> String {
    let base = format!("PN {}", sanitize_filename(part_no));
    if n == 0 {
        format!("{base}.jpg")
    } else {
        format!("{base} ({n}).jpg")
    }
}

/// Lowest free name for this part number. `taken` receives the lower-cased
/// candidate (Windows file names are case-insensitive).
pub fn next_free_image_name(part_no: &str, taken: impl Fn(&str) -> bool) -> String {
    let mut n = 0;
    loop {
        let name = image_file_name(part_no, n);
        if !taken(&name.to_lowercase()) {
            return name;
        }
        n += 1;
    }
}

/// Equipment numbers compare without hyphens, spaces or dots, upper-cased:
/// `RST4527` matches `RST-4527`.
pub fn normalize_equipment(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_uppercase())
        .collect()
}

/// Parse a quantity typed by the user or returned by Gemini.
pub fn parse_quantity(mode: QuantityMode, text: &str) -> Result<f64, String> {
    let t = text.trim();
    if t.is_empty() {
        return Err("Enter a quantity".into());
    }
    let v: f64 = t.parse().map_err(|_| format!("\"{t}\" is not a number"))?;
    if !v.is_finite() || v < 0.0 {
        return Err("Quantity must be zero or more".into());
    }
    if mode == QuantityMode::Whole && v.fract() != 0.0 {
        return Err("Quantity must be a whole number".into());
    }
    Ok(v)
}

/// `YYYY-MM-DD` that is a real calendar date.
pub fn is_iso_date(s: &str) -> bool {
    chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok()
}

/// Consumption year is computed from the approved date, never stored.
pub fn consumption_year(approved_date: Option<&str>) -> Option<i32> {
    let d = approved_date?;
    chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d")
        .ok()
        .map(|d| chrono::Datelike::year(&d))
}

/// Gemini may still return the old `[[...]]` markers. They are never stored.
pub fn is_marker(s: &str) -> bool {
    let t = s.trim();
    t.starts_with("[[") && t.ends_with("]]")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order() {
        let mut v = vec!["100", "18", "17A", "17", "2", "10", "17a2", "B5", "b10"];
        v.sort_by_key(|s| natural_key(s));
        assert_eq!(v, vec!["2", "10", "17", "17A", "17a2", "18", "100", "B5", "b10"]);
    }

    #[test]
    fn natural_key_ignores_leading_zeros_and_case() {
        assert_eq!(natural_key("007"), natural_key("7"));
        assert_eq!(natural_key("W61A"), natural_key("w61a"));
    }

    #[test]
    fn sanitize() {
        assert_eq!(sanitize_filename("A/B:C*D?"), "A_B_C_D_");
        assert_eq!(sanitize_filename("name. "), "name");
        assert_eq!(sanitize_filename("CON"), "CON_");
        assert_eq!(sanitize_filename("   "), "_");
        assert_eq!(sanitize_filename("Book 01"), "Book 01");
    }

    #[test]
    fn image_names() {
        assert_eq!(image_file_name("101", 0), "PN 101.jpg");
        assert_eq!(image_file_name("101", 2), "PN 101 (2).jpg");
        assert_eq!(image_file_name("W61/4", 0), "PN W61_4.jpg");
    }

    #[test]
    fn next_free_uses_lowest_gap_and_ignores_case() {
        let existing = ["pn 101.jpg", "pn 101 (2).jpg"];
        let name = next_free_image_name("101", |n| existing.contains(&n));
        assert_eq!(name, "PN 101 (1).jpg");
        let name = next_free_image_name("101", |n| existing.contains(&n) || n == "pn 101 (1).jpg");
        assert_eq!(name, "PN 101 (3).jpg");
        assert_eq!(next_free_image_name("55", |_| false), "PN 55.jpg");
    }

    #[test]
    fn equipment_matching() {
        assert_eq!(normalize_equipment("RST4527"), normalize_equipment("rst-4527"));
        assert_eq!(normalize_equipment("7T/H-4003"), "7TH4003");
    }

    #[test]
    fn quantity_modes() {
        assert_eq!(parse_quantity(QuantityMode::Whole, " 7 "), Ok(7.0));
        assert!(parse_quantity(QuantityMode::Whole, "7.5").is_err());
        assert_eq!(parse_quantity(QuantityMode::Fractional, "7.5"), Ok(7.5));
        assert!(parse_quantity(QuantityMode::Whole, "-1").is_err());
        assert!(parse_quantity(QuantityMode::Whole, "abc").is_err());
    }

    #[test]
    fn dates_and_year() {
        assert!(is_iso_date("2025-04-29"));
        assert!(!is_iso_date("2025-02-30"));
        assert_eq!(consumption_year(Some("2019-11-24")), Some(2019));
        assert_eq!(consumption_year(None), None);
        assert!(is_marker("[[IR-UNKNOWN]]"));
        assert!(!is_marker("IR-196"));
    }
}

//! Part number suggestions for the dropdown.

use crate::text::natural_key;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PartInfo {
    pub part_no: String,
    pub pages: i64,
    /// Latest scan time (RFC 3339), used for "recently used".
    pub last_used: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Suggestion {
    pub part_no: String,
    pub pages: i64,
    pub is_previous: bool,
}

/// Starts-with matches come before contains matches. Within each group:
/// the previous page's part number first, then most recently used, then natural order.
pub fn suggest(parts: &[PartInfo], query: &str, previous: Option<&str>, limit: usize) -> Vec<Suggestion> {
    let q = query.trim().to_lowercase();
    let prev = previous.map(|p| p.to_lowercase());
    let mut scored: Vec<(u8, bool, &PartInfo)> = parts
        .iter()
        .filter_map(|p| {
            let lower = p.part_no.to_lowercase();
            let rank = if q.is_empty() || lower.starts_with(&q) {
                0
            } else if lower.contains(&q) {
                1
            } else {
                return None;
            };
            let is_prev = prev.as_deref() == Some(lower.as_str());
            Some((rank, is_prev, p))
        })
        .collect();
    scored.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then(b.1.cmp(&a.1))
            .then(b.2.last_used.cmp(&a.2.last_used))
            .then(natural_key(&a.2.part_no).cmp(&natural_key(&b.2.part_no)))
    });
    scored
        .into_iter()
        .take(limit)
        .map(|(_, is_previous, p)| Suggestion { part_no: p.part_no.clone(), pages: p.pages, is_previous })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(no: &str, pages: i64, t: &str) -> PartInfo {
        PartInfo { part_no: no.into(), pages, last_used: t.into() }
    }

    #[test]
    fn ordering() {
        let parts = vec![
            p("W6141618", 2, "2025-01-01"),
            p("3046204", 1, "2025-03-01"),
            p("1010", 3, "2025-02-01"),
            p("A101", 1, "2025-04-01"),
        ];
        // empty query: previous first, then recent
        let s = suggest(&parts, "", Some("1010"), 10);
        assert_eq!(s[0].part_no, "1010");
        assert!(s[0].is_previous);
        assert_eq!(s[1].part_no, "A101");
        // starts-with before contains
        let s = suggest(&parts, "101", None, 10);
        assert_eq!(s.iter().map(|x| x.part_no.as_str()).collect::<Vec<_>>(), vec!["1010", "A101"]);
        // no match
        assert!(suggest(&parts, "zzz", None, 10).is_empty());
        // limit
        assert_eq!(suggest(&parts, "", None, 2).len(), 2);
    }
}

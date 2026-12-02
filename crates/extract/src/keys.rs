//! API key pool: use the current key until it fails, then the next. Status is saved by the caller.

use chrono::{DateTime, Duration, TimeZone, Utc};
use chrono_tz::America::Los_Angeles;
use domain::KeyState;
use std::collections::HashSet;

#[derive(Debug, Clone)]
pub struct KeyEntry {
    pub number: i64,
    pub label: String,
    pub secret: String,
    pub state: KeyState,
    /// While `DailyLimit`: when the key becomes usable again.
    pub available_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
}

#[derive(Debug, Default)]
pub struct KeyPool {
    pub keys: Vec<KeyEntry>,
    pub current: usize,
}

/// Gemini daily quotas reset at midnight Pacific time; the key rests until five minutes after that.
pub fn next_daily_reset(now: DateTime<Utc>) -> DateTime<Utc> {
    let pt = now.with_timezone(&Los_Angeles);
    let tomorrow = pt.date_naive() + Duration::days(1);
    let local = tomorrow.and_hms_opt(0, 5, 0).expect("valid time");
    match Los_Angeles.from_local_datetime(&local).earliest() {
        Some(t) => t.with_timezone(&Utc),
        None => now + Duration::hours(24),
    }
}

impl KeyPool {
    pub fn new(mut keys: Vec<KeyEntry>) -> KeyPool {
        keys.sort_by_key(|k| k.number);
        KeyPool { keys, current: 0 }
    }

    /// A key whose daily rest is over becomes available again.
    pub fn refresh(&mut self, now: DateTime<Utc>) {
        for k in &mut self.keys {
            if k.state == KeyState::DailyLimit && k.available_at.map(|t| t <= now).unwrap_or(true) {
                k.state = KeyState::Available;
                k.available_at = None;
            }
        }
    }

    fn usable(&self, i: usize, tried: &HashSet<i64>) -> bool {
        let k = &self.keys[i];
        k.state == KeyState::Available && !tried.contains(&k.number)
    }

    /// First usable key starting at the current one (sticky), skipping keys already tried in this run.
    pub fn pick(&self, tried: &HashSet<i64>) -> Option<usize> {
        let n = self.keys.len();
        (0..n).map(|o| (self.current + o) % n).find(|&i| self.usable(i, tried))
    }

    pub fn usable_untried(&self, tried: &HashSet<i64>) -> usize {
        (0..self.keys.len()).filter(|&i| self.usable(i, tried)).count()
    }

    pub fn mark_daily(&mut self, idx: usize, until: DateTime<Utc>, error: &str) {
        let k = &mut self.keys[idx];
        k.state = KeyState::DailyLimit;
        k.available_at = Some(until);
        k.last_error = Some(error.to_string());
        self.current = (idx + 1) % self.keys.len();
    }

    pub fn mark_invalid(&mut self, idx: usize, error: &str) {
        let k = &mut self.keys[idx];
        k.state = KeyState::Invalid;
        k.last_error = Some(error.to_string());
        self.current = (idx + 1) % self.keys.len();
    }

    /// Moves the sticky pointer on after a key was given up on for another reason.
    pub fn advance_from(&mut self, idx: usize) {
        self.current = (idx + 1) % self.keys.len();
    }

    /// Earliest time any daily-limited key comes back, if there is one.
    pub fn earliest_available(&self) -> Option<DateTime<Utc>> {
        self.keys.iter().filter(|k| k.state == KeyState::DailyLimit).filter_map(|k| k.available_at).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(n: i64) -> KeyEntry {
        KeyEntry { number: n, label: format!("Key {n}"), secret: "s".into(), state: KeyState::Available, available_at: None, last_error: None }
    }

    #[test]
    fn reset_is_next_midnight_pacific_plus_five_minutes() {
        // 2026-12-02 14:00 UTC = 06:00 PST -> 2026-12-03 00:05 PST = 08:05 UTC
        let now = Utc.with_ymd_and_hms(2026, 12, 2, 14, 0, 0).unwrap();
        assert_eq!(next_daily_reset(now), Utc.with_ymd_and_hms(2026, 12, 3, 8, 5, 0).unwrap());
        // summer: 2026-07-01 12:00 UTC = 05:00 PDT -> 2026-07-02 00:05 PDT = 07:05 UTC
        let now = Utc.with_ymd_and_hms(2026, 7, 1, 12, 0, 0).unwrap();
        assert_eq!(next_daily_reset(now), Utc.with_ymd_and_hms(2026, 7, 2, 7, 5, 0).unwrap());
        // just after midnight Pacific still waits for the next one
        let now = Utc.with_ymd_and_hms(2026, 12, 2, 8, 1, 0).unwrap();
        assert_eq!(next_daily_reset(now), Utc.with_ymd_and_hms(2026, 12, 3, 8, 5, 0).unwrap());
    }

    #[test]
    fn sticky_pick_then_rotate() {
        let mut p = KeyPool::new(vec![key(2), key(1), key(3)]);
        assert_eq!(p.keys[0].number, 1); // sorted by number
        let mut tried = HashSet::new();
        assert_eq!(p.pick(&tried), Some(0));
        p.mark_daily(0, Utc::now() + Duration::hours(5), "429");
        assert_eq!(p.pick(&tried), Some(1)); // moves on to the next key
        tried.insert(2);
        assert_eq!(p.pick(&tried), Some(2));
        p.mark_invalid(2, "401");
        assert_eq!(p.pick(&tried), None);
        assert!(p.earliest_available().is_some());
    }

    #[test]
    fn refresh_releases_rested_keys() {
        let mut p = KeyPool::new(vec![key(1)]);
        let t = Utc::now();
        p.mark_daily(0, t + Duration::hours(1), "429");
        p.refresh(t);
        assert_eq!(p.keys[0].state, KeyState::DailyLimit);
        p.refresh(t + Duration::hours(2));
        assert_eq!(p.keys[0].state, KeyState::Available);
    }
}

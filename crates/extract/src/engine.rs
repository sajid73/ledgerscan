//! The retry and key-rotation engine. It never sleeps blindly: every second of waiting is
//! reported as an event, and the user can say "try again now" or "cancel" at any moment.

use crate::classify::{classify, Failure, HttpError};
use crate::keys::{next_daily_reset, KeyPool};
use crate::parse::parse_response;
use chrono::{DateTime, Utc};
use domain::{KeyState, QuantityMode, TxInput};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashSet;
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Notify;

/// What the transport needs for one call. The image is borrowed so retries do not copy it.
pub struct Request {
    pub model: String,
    pub system: String,
    pub image: Vec<u8>,
    pub mime: String,
    pub schema: Value,
}

pub trait Transport: Send + Sync {
    fn generate(&self, api_key: &str, req: &Request) -> impl Future<Output = Result<String, HttpError>> + Send;

    /// Quick connectivity check, used only after a key's network attempts are used up.
    fn online(&self) -> impl Future<Output = bool> + Send {
        async { true }
    }
}

#[derive(Clone, Debug)]
pub struct EngineConfig {
    pub attempts_per_key: u32,
    pub wait: Duration,
    pub bad_json_retries: u32,
    pub quantity_mode: QuantityMode,
}

impl EngineConfig {
    pub fn new(attempts_per_key: u32, wait_seconds: u32, mode: QuantityMode) -> Self {
        EngineConfig { attempts_per_key: attempts_per_key.max(1), wait: Duration::from_secs(wait_seconds as u64), bad_json_retries: 1, quantity_mode: mode }
    }
}

/// "Try again now" and "Cancel" from the user.
#[derive(Clone, Default)]
pub struct Control {
    cancelled: Arc<AtomicBool>,
    cancel_notify: Arc<Notify>,
    try_now: Arc<Notify>,
}

impl Control {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.cancel_notify.notify_waiters();
    }
    /// Skips the current wait. Does nothing when the engine is not waiting.
    pub fn try_now(&self) {
        self.try_now.notify_waiters();
    }
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
    async fn cancelled(&self) {
        loop {
            let n = self.cancel_notify.notified();
            tokio::pin!(n);
            n.as_mut().enable();
            if self.is_cancelled() {
                return;
            }
            n.await;
        }
    }
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ChipStatus {
    Ready,
    InUse,
    Retrying,
    DailyLimit,
    Invalid,
    Failed,
    NotTried,
    Used,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct KeyChip {
    pub number: i64,
    pub label: String,
    pub status: ChipStatus,
    pub note: Option<String>,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SwitchReason {
    DailyLimit,
    OtherLimit,
    /// All attempts on the key failed.
    GaveUp,
}

/// Everything the status panel needs to show.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Event {
    Calling { key_number: i64, key_label: String, attempt: u32 },
    Waiting {
        key_number: i64,
        key_label: String,
        /// Failed attempts so far on this key.
        attempt: u32,
        max_attempts: u32,
        seconds_left: u32,
        wait_seconds: u32,
        reason: String,
        /// About how long until the app moves to the next key.
        key_change_in_seconds: u32,
        /// About how long in the worst case across all remaining keys (counts only the waits).
        worst_case_seconds: u32,
    },
    Switching {
        from_key_number: i64,
        from_label: String,
        reason: SwitchReason,
        resets_at: Option<DateTime<Utc>>,
        to_key_number: Option<i64>,
        to_label: Option<String>,
    },
    BadAnswerRetry { key_number: i64, key_label: String, retry: u32, of: u32 },
    InvalidKey { key_number: i64, key_label: String },
    Keys { chips: Vec<KeyChip> },
}

/// A change the caller should save so it survives a restart.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyChange {
    pub number: i64,
    pub state: KeyState,
    pub available_at: Option<DateTime<Utc>>,
    pub error: Option<String>,
}

pub struct Hooks<'a> {
    pub emit: &'a (dyn Fn(Event) + Send + Sync),
    pub on_key: &'a (dyn Fn(KeyChange) + Send + Sync),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Done { rows: Vec<TxInput>, key_number: i64, key_label: String, ms: u64 },
    Cancelled,
    NoInternet,
    NoKeys,
    /// Every key was tried and failed (server, network or unreadable answers).
    AllFailed { reason: String, next_available: Option<DateTime<Utc>> },
    /// No key could be used at all (daily limits or invalid keys).
    AllUnavailable { next_available: Option<DateTime<Utc>> },
    ModelNotFound { message: String },
    Rejected { message: String },
}

enum KeyResult {
    Ok(Vec<TxInput>, u64),
    Cancelled,
    Limit { daily: bool, error: String },
    Invalid(String),
    GaveUp { reason: String, last_was_network: bool },
    ModelNotFound(String),
    Rejected(String),
}

pub struct Engine {
    pub cfg: EngineConfig,
}

struct Runner<'a, T: Transport> {
    cfg: &'a EngineConfig,
    transport: &'a T,
    req: &'a Request,
    control: &'a Control,
    hooks: &'a Hooks<'a>,
    chips: Vec<KeyChip>,
}

impl<'a, T: Transport> Runner<'a, T> {
    fn emit_chips(&self) {
        (self.hooks.emit)(Event::Keys { chips: self.chips.clone() });
    }

    fn set_chip(&mut self, idx: usize, status: ChipStatus, note: Option<String>) {
        self.chips[idx].status = status;
        self.chips[idx].note = note;
        self.emit_chips();
    }

    async fn attempt_key(&mut self, idx: usize, number: i64, label: &str, secret: &str, remaining_keys: u32) -> KeyResult {
        let mut failed: u32 = 0;
        let mut bad_answers: u32 = 0;
        let mut calls: u32 = 0;
        let max = self.cfg.attempts_per_key;
        let wait_s = self.cfg.wait.as_secs() as u32;
        loop {
            calls += 1;
            (self.hooks.emit)(Event::Calling { key_number: number, key_label: label.to_string(), attempt: calls });
            let started = Instant::now();
            let res = tokio::select! {
                r = self.transport.generate(secret, self.req) => r,
                _ = self.control.cancelled() => return KeyResult::Cancelled,
            };
            let err = match res {
                Ok(text) => match parse_response(&text, self.cfg.quantity_mode) {
                    Ok(rows) => return KeyResult::Ok(rows, started.elapsed().as_millis() as u64),
                    Err(e) => {
                        if bad_answers < self.cfg.bad_json_retries {
                            bad_answers += 1;
                            (self.hooks.emit)(Event::BadAnswerRetry {
                                key_number: number,
                                key_label: label.to_string(),
                                retry: bad_answers,
                                of: self.cfg.bad_json_retries,
                            });
                            continue;
                        }
                        return KeyResult::GaveUp { reason: format!("unreadable answer ({e})"), last_was_network: false };
                    }
                },
                Err(e) => e,
            };
            let (reason, is_network) = match classify(&err) {
                Failure::DailyLimit => return KeyResult::Limit { daily: true, error: "Daily limit reached".into() },
                Failure::OtherLimit => return KeyResult::Limit { daily: false, error: "Rate limited".into() },
                Failure::InvalidKey => return KeyResult::Invalid(describe(&err)),
                Failure::ModelNotFound => return KeyResult::ModelNotFound(describe(&err)),
                Failure::Rejected(code, msg) => return KeyResult::Rejected(format!("The request was refused ({code}): {msg}")),
                Failure::Server(code) => (format!("Server error {code}"), false),
                Failure::Network => (if err == HttpError::Timeout { "Request timed out".to_string() } else { "Network error".to_string() }, true),
            };
            failed += 1;
            if failed >= max {
                return KeyResult::GaveUp { reason: format!("{reason} after {max} attempts"), last_was_network: is_network };
            }
            self.set_chip(idx, ChipStatus::Retrying, Some(format!("attempt {failed} of {max} failed")));
            // Waits still to come on this key, including the one starting now.
            let waits_left = max - failed;
            for s in (1..=wait_s).rev() {
                let key_change = s + (waits_left - 1) * wait_s;
                let worst = key_change + remaining_keys * (max - 1) * wait_s;
                (self.hooks.emit)(Event::Waiting {
                    key_number: number,
                    key_label: label.to_string(),
                    attempt: failed,
                    max_attempts: max,
                    seconds_left: s,
                    wait_seconds: wait_s,
                    reason: reason.clone(),
                    key_change_in_seconds: key_change,
                    worst_case_seconds: worst,
                });
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(1)) => {}
                    _ = self.control.try_now.notified() => break,
                    _ = self.control.cancelled() => return KeyResult::Cancelled,
                }
            }
            if self.control.is_cancelled() {
                return KeyResult::Cancelled;
            }
            self.set_chip(idx, ChipStatus::InUse, None);
        }
    }
}

fn describe(e: &HttpError) -> String {
    match e {
        HttpError::Status { code, body } => {
            let msg = serde_json::from_str::<Value>(body)
                .ok()
                .and_then(|v| v.pointer("/error/message").and_then(|m| m.as_str()).map(|s| s.to_string()))
                .unwrap_or_else(|| body.chars().take(200).collect());
            format!("HTTP {code}: {msg}")
        }
        HttpError::Network(m) => m.clone(),
        HttpError::Timeout => "timed out".into(),
    }
}

impl Engine {
    pub fn new(cfg: EngineConfig) -> Engine {
        Engine { cfg }
    }

    pub async fn run<T: Transport>(&self, transport: &T, pool: &mut KeyPool, req: &Request, control: &Control, hooks: &Hooks<'_>) -> Outcome {
        pool.refresh(Utc::now());
        if pool.keys.is_empty() {
            return Outcome::NoKeys;
        }
        let chips = pool
            .keys
            .iter()
            .map(|k| {
                let (status, note) = match k.state {
                    KeyState::Available => (ChipStatus::Ready, None),
                    KeyState::DailyLimit => (ChipStatus::DailyLimit, k.available_at.map(|t| format!("resets {}", t.format("%H:%M UTC")))),
                    KeyState::Invalid => (ChipStatus::Invalid, None),
                };
                KeyChip { number: k.number, label: k.label.clone(), status, note }
            })
            .collect();
        let mut r = Runner { cfg: &self.cfg, transport, req, control, hooks, chips };
        r.emit_chips();

        let mut tried: HashSet<i64> = HashSet::new();
        let mut failures: Vec<String> = Vec::new();
        let mut first = true;
        while let Some(idx) = pool.pick(&tried) {
            if control.is_cancelled() {
                return Outcome::Cancelled;
            }
            pool.current = idx;
            let (number, label, secret) = (pool.keys[idx].number, pool.keys[idx].label.clone(), pool.keys[idx].secret.clone());
            tried.insert(number);
            let remaining = pool.usable_untried(&tried) as u32;
            r.set_chip(idx, ChipStatus::InUse, None);
            let result = r.attempt_key(idx, number, &label, &secret, remaining).await;
            let next_label = |pool: &KeyPool, tried: &HashSet<i64>| pool.pick(tried).map(|i| (pool.keys[i].number, pool.keys[i].label.clone()));
            match result {
                KeyResult::Ok(rows, ms) => {
                    r.set_chip(idx, ChipStatus::Used, None);
                    return Outcome::Done { rows, key_number: number, key_label: label, ms };
                }
                KeyResult::Cancelled => return Outcome::Cancelled,
                KeyResult::ModelNotFound(m) => return Outcome::ModelNotFound { message: m },
                KeyResult::Rejected(m) => return Outcome::Rejected { message: m },
                KeyResult::Limit { daily, error } => {
                    let until = daily.then(|| next_daily_reset(Utc::now()));
                    if let Some(u) = until {
                        pool.mark_daily(idx, u, &error);
                        (hooks.on_key)(KeyChange { number, state: KeyState::DailyLimit, available_at: Some(u), error: Some(error) });
                        r.set_chip(idx, ChipStatus::DailyLimit, Some(format!("resets {}", u.format("%H:%M UTC"))));
                    } else {
                        // A per-minute style limit is not tracked: the key stays available.
                        pool.advance_from(idx);
                        r.set_chip(idx, ChipStatus::Failed, Some("rate limited".into()));
                    }
                    let nx = next_label(pool, &tried);
                    (hooks.emit)(Event::Switching {
                        from_key_number: number,
                        from_label: label,
                        reason: if daily { SwitchReason::DailyLimit } else { SwitchReason::OtherLimit },
                        resets_at: until,
                        to_key_number: nx.as_ref().map(|n| n.0),
                        to_label: nx.map(|n| n.1),
                    });
                }
                KeyResult::Invalid(error) => {
                    pool.mark_invalid(idx, &error);
                    (hooks.on_key)(KeyChange { number, state: KeyState::Invalid, available_at: None, error: Some(error) });
                    r.set_chip(idx, ChipStatus::Invalid, None);
                    (hooks.emit)(Event::InvalidKey { key_number: number, key_label: label });
                }
                KeyResult::GaveUp { reason, last_was_network } => {
                    // Server and network errors are not the key's fault: it stays available.
                    pool.advance_from(idx);
                    r.set_chip(idx, ChipStatus::Failed, None);
                    if first && last_was_network && !transport.online().await {
                        return Outcome::NoInternet;
                    }
                    failures.push(format!("{label}: {reason}"));
                    let nx = next_label(pool, &tried);
                    (hooks.emit)(Event::Switching {
                        from_key_number: number,
                        from_label: label,
                        reason: SwitchReason::GaveUp,
                        resets_at: None,
                        to_key_number: nx.as_ref().map(|n| n.0),
                        to_label: nx.map(|n| n.1),
                    });
                }
            }
            first = false;
        }
        let next_available = pool.earliest_available();
        if failures.is_empty() {
            Outcome::AllUnavailable { next_available }
        } else {
            Outcome::AllFailed { reason: failures.join("; "), next_available }
        }
    }
}

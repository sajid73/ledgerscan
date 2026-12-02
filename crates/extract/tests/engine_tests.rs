use chrono::Utc;
use domain::{KeyState, QuantityMode};
use regscan_extract::*;
use serde_json::json;
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::sync::Mutex;
use std::time::Duration;

#[derive(Clone)]
enum Step {
    Ok(String),
    Err(HttpError),
    Hang,
}

struct Fake {
    script: Mutex<HashMap<String, VecDeque<Step>>>,
    calls: Mutex<Vec<String>>,
    online: bool,
}

impl Fake {
    fn new(online: bool) -> Fake {
        Fake { script: Mutex::new(HashMap::new()), calls: Mutex::new(vec![]), online }
    }
    fn on(self, key: &str, steps: Vec<Step>) -> Fake {
        self.script.lock().unwrap().insert(key.to_string(), steps.into());
        self
    }
    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
    fn calls_for(&self, key: &str) -> usize {
        self.calls().iter().filter(|k| *k == key).count()
    }
}

impl Transport for Fake {
    fn generate(&self, api_key: &str, _req: &Request) -> impl Future<Output = Result<String, HttpError>> + Send {
        self.calls.lock().unwrap().push(api_key.to_string());
        let step = {
            let mut s = self.script.lock().unwrap();
            let q = s.entry(api_key.to_string()).or_default();
            if q.len() > 1 {
                q.pop_front().unwrap()
            } else {
                q.front().cloned().unwrap_or(Step::Ok(good_answer()))
            }
        };
        async move {
            match step {
                Step::Ok(t) => Ok(t),
                Step::Err(e) => Err(e),
                Step::Hang => std::future::pending().await,
            }
        }
    }
    fn online(&self) -> impl Future<Output = bool> + Send {
        let o = self.online;
        async move { o }
    }
}

fn good_answer() -> String {
    r#"[{"equipment_no":["RST4527"],"issue_slip_number":"IR-196","approved_date":"2025-04-29","consumption_quantity":1,"issued_to":"Azam","balance_before":9,"remaining_balance":8,"uncertain":[]}]"#.to_string()
}

fn server(code: u16) -> Step {
    Step::Err(HttpError::Status { code, body: "overloaded".into() })
}

fn daily_429() -> Step {
    Step::Err(HttpError::Status { code: 429, body: "Quota exceeded: requests per day".into() })
}

fn pool(n: i64) -> KeyPool {
    KeyPool::new(
        (1..=n)
            .map(|i| KeyEntry { number: i, label: format!("Key {i}"), secret: format!("k{i}"), state: KeyState::Available, available_at: None, last_error: None })
            .collect(),
    )
}

fn req() -> Request {
    Request { model: "m".into(), system: "s".into(), image: vec![1, 2, 3], mime: "image/jpeg".into(), schema: json!({}) }
}

fn engine() -> Engine {
    Engine::new(EngineConfig::new(5, 10, QuantityMode::Whole))
}

struct Capture {
    events: Mutex<Vec<Event>>,
    changes: Mutex<Vec<KeyChange>>,
}

impl Capture {
    fn new() -> Capture {
        Capture { events: Mutex::new(vec![]), changes: Mutex::new(vec![]) }
    }
}

async fn run(fake: &Fake, pool: &mut KeyPool, control: &Control, cap: &Capture) -> Outcome {
    let emit = |e: Event| cap.events.lock().unwrap().push(e);
    let on_key = |c: KeyChange| cap.changes.lock().unwrap().push(c);
    let hooks = Hooks { emit: &emit, on_key: &on_key };
    engine().run(fake, pool, &req(), control, &hooks).await
}

fn done_key(o: &Outcome) -> i64 {
    match o {
        Outcome::Done { key_number, .. } => *key_number,
        other => panic!("expected Done, got {other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn success_on_the_first_key() {
    let fake = Fake::new(true);
    let mut p = pool(3);
    let cap = Capture::new();
    let o = run(&fake, &mut p, &Control::new(), &cap).await;
    assert_eq!(done_key(&o), 1);
    if let Outcome::Done { rows, .. } = &o {
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].issue_slip_no.as_deref(), Some("IR-196"));
    }
    assert_eq!(fake.calls(), vec!["k1"]);
}

#[tokio::test(start_paused = true)]
async fn server_errors_wait_ten_seconds_and_retry_on_the_same_key() {
    let fake = Fake::new(true).on("k1", vec![server(503), server(503), Step::Ok(good_answer())]);
    let mut p = pool(2);
    let cap = Capture::new();
    let t0 = tokio::time::Instant::now();
    let o = run(&fake, &mut p, &Control::new(), &cap).await;
    assert_eq!(done_key(&o), 1);
    assert_eq!(t0.elapsed(), Duration::from_secs(20));
    assert_eq!(fake.calls_for("k1"), 3);
    assert_eq!(fake.calls_for("k2"), 0);
    // the key was never marked bad
    assert_eq!(p.keys[0].state, KeyState::Available);
    assert!(cap.changes.lock().unwrap().is_empty());
    // the countdown was reported second by second
    let waits: Vec<(u32, u32)> = cap
        .events
        .lock()
        .unwrap()
        .iter()
        .filter_map(|e| match e {
            Event::Waiting { attempt, seconds_left, .. } => Some((*attempt, *seconds_left)),
            _ => None,
        })
        .collect();
    assert_eq!(waits.len(), 20);
    assert_eq!(waits[0], (1, 10));
    assert_eq!(waits[9], (1, 1));
    assert_eq!(waits[10], (2, 10));
}

#[tokio::test(start_paused = true)]
async fn waiting_events_say_how_long_until_the_key_changes_and_the_worst_case() {
    let fake = Fake::new(true).on("k1", vec![server(503)]).on("k2", vec![server(503)]).on("k3", vec![server(503)]);
    let mut p = pool(3);
    let cap = Capture::new();
    run(&fake, &mut p, &Control::new(), &cap).await;
    let events = cap.events.lock().unwrap().clone();
    // first wait on key 1: attempt 1 failed, 10 s left; 3 more waits after this one on this key -> 10 + 3*10 = 40 s
    // then 2 more keys, each 4 waits of 10 s -> 80 s
    let first = events.iter().find_map(|e| if let Event::Waiting { attempt: 1, seconds_left: 10, key_number: 1, key_change_in_seconds, worst_case_seconds, max_attempts, .. } = e { Some((*key_change_in_seconds, *worst_case_seconds, *max_attempts)) } else { None }).unwrap();
    assert_eq!(first, (40, 120, 5));
    // the last wait on the last key: nothing after it
    let last = events.iter().rev().find_map(|e| if let Event::Waiting { key_number: 3, key_change_in_seconds, worst_case_seconds, .. } = e { Some((*key_change_in_seconds, *worst_case_seconds)) } else { None }).unwrap();
    assert_eq!(last, (1, 1));
}

#[tokio::test(start_paused = true)]
async fn after_five_failed_attempts_the_next_key_is_used_and_the_first_stays_available() {
    let fake = Fake::new(true).on("k1", vec![server(500)]);
    let mut p = pool(3);
    let cap = Capture::new();
    let t0 = tokio::time::Instant::now();
    let o = run(&fake, &mut p, &Control::new(), &cap).await;
    assert_eq!(done_key(&o), 2);
    assert_eq!(fake.calls_for("k1"), 5);
    assert_eq!(t0.elapsed(), Duration::from_secs(40)); // 4 waits of 10 s
    assert_eq!(p.keys[0].state, KeyState::Available);
    let switched = cap.events.lock().unwrap().iter().any(|e| matches!(e, Event::Switching { reason: SwitchReason::GaveUp, from_key_number: 1, to_key_number: Some(2), .. }));
    assert!(switched);
}

#[tokio::test(start_paused = true)]
async fn when_every_key_fails_the_outcome_is_all_failed_and_takes_the_expected_time() {
    let fake = Fake::new(true).on("k1", vec![server(503)]).on("k2", vec![server(503)]);
    let mut p = pool(2);
    let cap = Capture::new();
    let t0 = tokio::time::Instant::now();
    let o = run(&fake, &mut p, &Control::new(), &cap).await;
    match o {
        Outcome::AllFailed { reason, .. } => {
            assert!(reason.contains("Key 1") && reason.contains("Key 2"));
            assert!(reason.contains("Server error 503"));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(t0.elapsed(), Duration::from_secs(80));
}

#[tokio::test(start_paused = true)]
async fn daily_limit_marks_the_key_with_its_reset_time_and_switches() {
    let fake = Fake::new(true).on("k1", vec![daily_429()]);
    let mut p = pool(2);
    let cap = Capture::new();
    let before = Utc::now();
    let o = run(&fake, &mut p, &Control::new(), &cap).await;
    assert_eq!(done_key(&o), 2);
    assert_eq!(p.keys[0].state, KeyState::DailyLimit);
    let until = p.keys[0].available_at.unwrap();
    assert!(until > before && until <= before + chrono::Duration::hours(25));
    let ch = cap.changes.lock().unwrap().clone();
    assert_eq!(ch.len(), 1);
    assert_eq!(ch[0].number, 1);
    assert_eq!(ch[0].state, KeyState::DailyLimit);
    assert!(cap.events.lock().unwrap().iter().any(|e| matches!(e, Event::Switching { reason: SwitchReason::DailyLimit, resets_at: Some(_), .. })));
}

#[tokio::test(start_paused = true)]
async fn a_per_minute_limit_only_moves_on_and_records_nothing() {
    let fake = Fake::new(true).on("k1", vec![Step::Err(HttpError::Status { code: 429, body: "slow down".into() })]);
    let mut p = pool(2);
    let cap = Capture::new();
    let t0 = tokio::time::Instant::now();
    let o = run(&fake, &mut p, &Control::new(), &cap).await;
    assert_eq!(done_key(&o), 2);
    assert_eq!(t0.elapsed(), Duration::ZERO); // no cooldown, no waiting
    assert_eq!(p.keys[0].state, KeyState::Available);
    assert!(cap.changes.lock().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn an_invalid_key_is_marked_invalid_and_skipped() {
    let fake = Fake::new(true).on("k1", vec![Step::Err(HttpError::Status { code: 400, body: "API key not valid".into() })]);
    let mut p = pool(2);
    let cap = Capture::new();
    let o = run(&fake, &mut p, &Control::new(), &cap).await;
    assert_eq!(done_key(&o), 2);
    assert_eq!(p.keys[0].state, KeyState::Invalid);
    assert_eq!(cap.changes.lock().unwrap()[0].state, KeyState::Invalid);
}

#[tokio::test(start_paused = true)]
async fn all_keys_at_their_limit_gives_all_unavailable_with_the_earliest_reset() {
    let fake = Fake::new(true).on("k1", vec![daily_429()]).on("k2", vec![daily_429()]);
    let mut p = pool(2);
    let cap = Capture::new();
    let o = run(&fake, &mut p, &Control::new(), &cap).await;
    match o {
        Outcome::AllUnavailable { next_available } => assert!(next_available.is_some()),
        other => panic!("{other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn keys_that_are_already_resting_are_not_called_at_all() {
    let fake = Fake::new(true);
    let mut p = pool(2);
    p.keys[0].state = KeyState::DailyLimit;
    p.keys[0].available_at = Some(Utc::now() + chrono::Duration::hours(3));
    let cap = Capture::new();
    let o = run(&fake, &mut p, &Control::new(), &cap).await;
    assert_eq!(done_key(&o), 2);
    assert_eq!(fake.calls(), vec!["k2"]);
    // a key whose rest is over is used again
    let mut p = pool(2);
    p.keys[0].state = KeyState::DailyLimit;
    p.keys[0].available_at = Some(Utc::now() - chrono::Duration::minutes(1));
    let fake = Fake::new(true);
    let o = run(&fake, &mut p, &Control::new(), &Capture::new()).await;
    assert_eq!(done_key(&o), 1);
}

#[tokio::test(start_paused = true)]
async fn no_keys_configured() {
    let o = run(&Fake::new(true), &mut KeyPool::new(vec![]), &Control::new(), &Capture::new()).await;
    assert_eq!(o, Outcome::NoKeys);
}

#[tokio::test(start_paused = true)]
async fn no_internet_stops_after_the_first_key_and_never_cycles_the_others() {
    let net = Step::Err(HttpError::Network("dns error".into()));
    let fake = Fake::new(false).on("k1", vec![net.clone()]).on("k2", vec![net.clone()]).on("k3", vec![net]);
    let mut p = pool(3);
    let cap = Capture::new();
    let t0 = tokio::time::Instant::now();
    let o = run(&fake, &mut p, &Control::new(), &cap).await;
    assert_eq!(o, Outcome::NoInternet);
    assert_eq!(fake.calls_for("k1"), 5);
    assert_eq!(fake.calls_for("k2") + fake.calls_for("k3"), 0);
    assert_eq!(t0.elapsed(), Duration::from_secs(40));
}

#[tokio::test(start_paused = true)]
async fn network_errors_with_internet_up_still_rotate() {
    let net = Step::Err(HttpError::Timeout);
    let fake = Fake::new(true).on("k1", vec![net]);
    let o = run(&fake, &mut pool(2), &Control::new(), &Capture::new()).await;
    assert_eq!(done_key(&o), 2);
}

#[tokio::test(start_paused = true)]
async fn try_again_now_skips_the_wait() {
    let fake = Fake::new(true).on("k1", vec![server(503), Step::Ok(good_answer())]);
    let mut p = pool(1);
    let cap = Capture::new();
    let control = Control::new();
    let c2 = control.clone();
    let t0 = tokio::time::Instant::now();
    let (o, _) = tokio::join!(run(&fake, &mut p, &control, &cap), async move {
        tokio::time::sleep(Duration::from_millis(2500)).await;
        c2.try_now();
    });
    assert_eq!(done_key(&o), 1);
    assert_eq!(fake.calls_for("k1"), 2);
    let e = t0.elapsed();
    assert!(e >= Duration::from_millis(2500) && e < Duration::from_secs(3), "elapsed {e:?}");
}

#[tokio::test(start_paused = true)]
async fn try_now_when_not_waiting_does_nothing() {
    let fake = Fake::new(true).on("k1", vec![server(503), Step::Ok(good_answer())]);
    let control = Control::new();
    control.try_now(); // nobody is waiting yet
    let t0 = tokio::time::Instant::now();
    let o = run(&fake, &mut pool(1), &control, &Capture::new()).await;
    assert_eq!(done_key(&o), 1);
    assert_eq!(t0.elapsed(), Duration::from_secs(10)); // the full wait still happened
}

#[tokio::test(start_paused = true)]
async fn cancel_during_a_wait_stops_everything_and_marks_no_key() {
    let fake = Fake::new(true).on("k1", vec![server(503)]);
    let mut p = pool(2);
    let cap = Capture::new();
    let control = Control::new();
    let c2 = control.clone();
    let t0 = tokio::time::Instant::now();
    let (o, _) = tokio::join!(run(&fake, &mut p, &control, &cap), async move {
        tokio::time::sleep(Duration::from_millis(3500)).await;
        c2.cancel();
    });
    assert_eq!(o, Outcome::Cancelled);
    assert!(t0.elapsed() < Duration::from_secs(5));
    assert_eq!(fake.calls_for("k2"), 0);
    assert_eq!(p.keys[0].state, KeyState::Available);
    assert!(cap.changes.lock().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn cancel_while_a_request_is_in_flight() {
    let fake = Fake::new(true).on("k1", vec![Step::Hang]);
    let control = Control::new();
    let c2 = control.clone();
    let mut p = pool(2);
    let cap = Capture::new();
    let (o, _) = tokio::join!(run(&fake, &mut p, &control, &cap), async move {
        tokio::time::sleep(Duration::from_secs(2)).await;
        c2.cancel();
    });
    assert_eq!(o, Outcome::Cancelled);
}

#[tokio::test(start_paused = true)]
async fn unreadable_answers_are_retried_once_then_the_next_key_is_used() {
    // one bad answer, then good: same key
    let fake = Fake::new(true).on("k1", vec![Step::Ok("not json".into()), Step::Ok(good_answer())]);
    let cap = Capture::new();
    let o = run(&fake, &mut pool(2), &Control::new(), &cap).await;
    assert_eq!(done_key(&o), 1);
    assert!(cap.events.lock().unwrap().iter().any(|e| matches!(e, Event::BadAnswerRetry { retry: 1, of: 1, .. })));
    // always bad: gives up on the key and moves on
    let fake = Fake::new(true).on("k1", vec![Step::Ok("nope".into())]);
    let o = run(&fake, &mut pool(2), &Control::new(), &Capture::new()).await;
    assert_eq!(done_key(&o), 2);
    assert_eq!(fake.calls_for("k1"), 2);
}

#[tokio::test(start_paused = true)]
async fn model_not_found_and_rejected_requests_stop_without_blaming_the_key() {
    let fake = Fake::new(true).on("k1", vec![Step::Err(HttpError::Status { code: 404, body: "models/x is not found".into() })]);
    let mut p = pool(2);
    let o = run(&fake, &mut p, &Control::new(), &Capture::new()).await;
    assert!(matches!(o, Outcome::ModelNotFound { .. }));
    assert_eq!(fake.calls_for("k2"), 0);
    assert_eq!(p.keys[0].state, KeyState::Available);
    let fake = Fake::new(true).on("k1", vec![Step::Err(HttpError::Status { code: 400, body: r#"{"error":{"message":"bad schema"}}"#.into() })]);
    let o = run(&fake, &mut pool(2), &Control::new(), &Capture::new()).await;
    match o {
        Outcome::Rejected { message } => assert!(message.contains("bad schema")),
        other => panic!("{other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn the_sticky_key_is_used_again_next_time_until_it_fails() {
    let fake = Fake::new(true).on("k1", vec![daily_429()]);
    let mut p = pool(3);
    run(&fake, &mut p, &Control::new(), &Capture::new()).await;
    assert_eq!(p.current, 1);
    // second run reuses key 2 straight away
    let fake2 = Fake::new(true);
    let o = run(&fake2, &mut p, &Control::new(), &Capture::new()).await;
    assert_eq!(done_key(&o), 2);
    assert_eq!(fake2.calls(), vec!["k2"]);
}

#[tokio::test(start_paused = true)]
async fn chips_describe_every_key() {
    let fake = Fake::new(true).on("k1", vec![daily_429()]);
    let mut p = pool(3);
    p.keys[2].state = KeyState::Invalid;
    let cap = Capture::new();
    run(&fake, &mut p, &Control::new(), &cap).await;
    let last = cap.events.lock().unwrap().iter().rev().find_map(|e| if let Event::Keys { chips } = e { Some(chips.clone()) } else { None }).unwrap();
    assert_eq!(last[0].status, ChipStatus::DailyLimit);
    assert_eq!(last[1].status, ChipStatus::Used);
    assert_eq!(last[2].status, ChipStatus::Invalid);
}

mod common;
use common::*;
use csvedit_ai::features::*;
use csvedit_ai::payload::{ColumnMeta, Payload, Task};
use csvedit_ai::{AiClient, AiConfig, AiError, KillSwitch, MemoryKeyStore, ProviderKind, RetryPolicy, SentLog};
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const KEY: &str = "sk-ant-TESTKEY-1234567890abcdef";

struct Env {
    client: AiClient,
    log_path: std::path::PathBuf,
    _dir: tempfile::TempDir,
}
fn env(url: &str, mutate: impl FnOnce(&mut AiConfig), key: bool) -> Env {
    let dir = tempfile::tempdir().unwrap();
    let log_path = dir.path().join("sent.log");
    let mut cfg = AiConfig::default();
    cfg.enabled = true;
    cfg.base_url = Some(url.into());
    cfg.retry = RetryPolicy { max_retries: 0, base_delay: Duration::from_millis(5) };
    cfg.timeout = Duration::from_secs(5);
    mutate(&mut cfg);
    let store = MemoryKeyStore::default();
    if key {
        store.put(ProviderKind::Anthropic, KEY);
    }
    let client = AiClient::builder(cfg)
        .key_store(Arc::new(store))
        .sent_log(SentLog::open(&log_path).unwrap())
        .kill_switch(KillSwitch::new())
        .build()
        .unwrap();
    Env { client, log_path, _dir: dir }
}
fn lines(e: &Env) -> Vec<serde_json::Value> {
    std::fs::read_to_string(&e.log_path).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
}
fn payload() -> Payload {
    Payload::builder(Task::NlToSql)
        .system("You write SQL.")
        .columns(vec![ColumnMeta::new("email", "Text")])
        .sample_rows(vec![vec!["jean@secret.org".into()]])
        .prompt("rows of jean@secret.org")
        .response_schema(serde_json::json!({"type":"object"}))
        .build()
}
async fn go(e: &Env, p: Payload) -> Result<csvedit_ai::Completion, AiError> {
    e.client.complete_text(p.approve(), &CancellationToken::new()).await
}

#[tokio::test]
async fn placeholders_never_leave_and_come_back_locally() {
    let reply = serde_json::json!({"sql":"SELECT * FROM data WHERE email = '<EMAIL_1>'","explanation":"e","assumptions":[]}).to_string();
    let m = start(vec![one(anthropic_sse(&[&reply], "end_turn"))]).await;
    let e = env(&m.url, |_| {}, true);
    let c = go(&e, payload()).await.unwrap();
    assert!(c.text.contains("<EMAIL_1>"));
    assert!(c.local_text.contains("jean@secret.org") && !c.local_text.contains("<EMAIL_1>"));
    assert_eq!(c.unmasked, 1);
    let s = parse_sql_proposal(&c.local_text, &Accept).unwrap();
    assert!(s.sql.contains("jean@secret.org"));
    assert!(!m.last().body.contains("secret.org"));
    let log = std::fs::read_to_string(&e.log_path).unwrap();
    assert!(!log.contains("secret.org") && log.contains("<EMAIL_1>"), "{log}");
}
struct Accept;
impl SqlValidator for Accept {
    fn validate(&self, _: &str) -> Result<(), String> { Ok(()) }
}

#[tokio::test]
async fn result_line_has_tokens_costs_status_model_and_hash() {
    let m = start(vec![one(anthropic_sse(&["{}"], "end_turn"))]).await;
    let e = env(&m.url, |_| {}, true);
    let p = payload();
    let sha = p.sha256();
    let c = go(&e, p).await.unwrap();
    let l = lines(&e);
    let (a, r) = (&l[0], &l[1]);
    assert_eq!((a["event"].as_str(), r["event"].as_str()), (Some("attempt"), Some("result")));
    assert_eq!(a["request_id"], r["request_id"]);
    assert_eq!(a["sha256"], sha.as_str());
    assert_eq!(r["status"], "ok");
    assert_eq!((r["tokens_in"].as_u64(), r["tokens_out"].as_u64()), (Some(123), Some(45)));
    let actual = (123.0 * 2.0 + 45.0 * 10.0) / 1e6;
    assert!((r["actual_cost_usd"].as_f64().unwrap() - actual).abs() < 1e-12);
    assert!(r["est_cost_usd"].as_f64().unwrap() > actual);
    assert_eq!(r["model_actual"], "claude-sonnet-5-5");
    assert_eq!(r["model_requested"], "claude-sonnet-5-5");
    assert_eq!(c.model.as_deref(), Some("claude-sonnet-5-5"));
    assert!(!c.fallback_used);
    assert!((c.actual_cost_usd.unwrap() - actual).abs() < 1e-12);
    assert_eq!(c.request_id, r["request_id"].as_str().unwrap());
}

#[tokio::test]
async fn the_model_that_actually_answered_is_reported_and_priced() {
    let m = start(vec![one(anthropic_sse_model(&["{}"], "end_turn", "claude-opus-4-8"))]).await;
    let e = env(&m.url, |_| {}, true);
    let c = go(&e, payload()).await.unwrap();
    assert_eq!(c.model.as_deref(), Some("claude-opus-4-8"));
    assert_eq!(c.requested_model, "claude-sonnet-5-5");
    assert!(c.fallback_used);
    assert!((c.actual_cost_usd.unwrap() - (123.0 * 5.0 + 45.0 * 25.0) / 1e6).abs() < 1e-12);
    let r = &lines(&e)[1];
    assert_eq!(r["model_actual"], "claude-opus-4-8");
    assert_eq!(r["fallback_used"], true);
}

#[tokio::test]
async fn fallback_iteration_in_usage_is_detected() {
    let sse = anthropic_sse(&["{}"], "end_turn").replace(
        "\"usage\":{\"output_tokens\":45}",
        "\"usage\":{\"output_tokens\":45,\"iterations\":[{\"type\":\"message\"},{\"type\":\"fallback_message\",\"model\":\"claude-opus-4-8\"}]}",
    );
    let m = start(vec![one(sse)]).await;
    let e = env(&m.url, |_| {}, true);
    let c = go(&e, payload()).await.unwrap();
    assert!(c.fallback_used);
    assert_eq!(c.model.as_deref(), Some("claude-opus-4-8"));
}

#[tokio::test]
async fn failed_and_cancelled_requests_are_logged_with_status() {
    let m = start(vec![Reply::Json(401, vec![], r#"{"error":{"message":"bad key"}}"#.into())]).await;
    let e = env(&m.url, |_| {}, true);
    assert!(go(&e, payload()).await.is_err());
    let r = lines(&e).pop().unwrap();
    assert_eq!((r["event"].as_str(), r["status"].as_str(), r["error_class"].as_str()), (Some("result"), Some("failed"), Some("auth")));
    assert!(r.get("actual_cost_usd").is_none() || r["actual_cost_usd"].is_null());

    let m = start(vec![Reply::Silence]).await;
    let e = env(&m.url, |c| c.timeout = Duration::from_secs(20), true);
    let cancel = CancellationToken::new();
    let c2 = cancel.clone();
    tokio::spawn(async move { tokio::time::sleep(Duration::from_millis(100)).await; c2.cancel(); });
    assert!(e.client.complete_text(payload().approve(), &cancel).await.is_err());
    assert_eq!(lines(&e).pop().unwrap()["status"], "cancelled");

    let m = start(vec![Reply::Json(429, vec![], "{}".into())]).await;
    let e = env(&m.url, |_| {}, true);
    let _ = go(&e, payload()).await;
    assert_eq!(lines(&e).pop().unwrap()["error_class"], "rate_limit");
}

#[tokio::test]
async fn spend_uses_actual_cost_once_known_else_the_estimate() {
    let m = start(vec![one(anthropic_sse(&["{}"], "end_turn"))]).await;
    let e = env(&m.url, |_| {}, true);
    go(&e, payload()).await.unwrap();
    let actual = (123.0 * 2.0 + 45.0 * 10.0) / 1e6;
    assert!((e.client.month_spend_usd() - actual).abs() < 1e-12);
    let m = start(vec![Reply::Json(400, vec![], "{}".into())]).await;
    let e = env(&m.url, |_| {}, true);
    let _ = go(&e, payload()).await;
    assert!(e.client.month_spend_usd() > 0.01, "a failed request keeps its upper-bound estimate");
}

#[tokio::test]
async fn per_request_cap_blocks_big_estimates_before_network() {
    let m = start(vec![one(anthropic_sse(&["{}"], "end_turn"))]).await;
    let e = env(&m.url, |c| { c.max_output_tokens = 4000; c.per_request_cap_usd = Some(0.01); }, true);
    match go(&e, payload()).await {
        Err(AiError::RequestCapExceeded { estimate_usd, cap_usd }) => assert!(estimate_usd > 0.01 && cap_usd == 0.01),
        other => panic!("{other:?}"),
    }
    assert_eq!(m.count(), 0);
    assert!(lines(&e).is_empty());
}

#[tokio::test]
async fn unknown_price_with_an_active_cap_refuses_without_cap_it_sends() {
    let m = start(vec![one(anthropic_sse_model(&["{}"], "end_turn", "mystery"))]).await;
    let e = env(&m.url, |c| { c.model = Some("mystery".into()); c.monthly_cap_usd = None; c.per_request_cap_usd = Some(1.0); }, true);
    assert!(matches!(go(&e, payload()).await, Err(AiError::Unpriced(_))));
    assert_eq!(m.count(), 0);
    let e = env(&m.url, |c| { c.model = Some("mystery".into()); c.monthly_cap_usd = None; }, true);
    let c = go(&e, payload()).await.unwrap();
    assert!(c.actual_cost_usd.is_none());
    assert_eq!(m.count(), 1);
}

#[tokio::test]
async fn key_test_ping_is_minimal_explicit_and_logged() {
    let m = start(vec![one(anthropic_sse(&["ok"], "end_turn"))]).await;
    let e = env(&m.url, |_| {}, true);
    let shown = csvedit_ai::payload::ping_payload();
    assert!(shown.outbound_text().contains("ping") && shown.sample_row_count() == 0 && shown.cell_count() == 0);
    let t = e.client.test_key(&CancellationToken::new()).await.unwrap();
    assert_eq!(t.model.as_deref(), Some("claude-sonnet-5-5"));
    let b = m.last().json();
    assert_eq!(b["max_tokens"], 16);
    assert!(b.get("output_config").is_none());
    assert_eq!(b["messages"][0]["content"], shown.user());
    let l = lines(&e);
    assert_eq!(l[0]["task"], "ping");
    assert_eq!(l[0]["text"], shown.outbound_text());
}

#[tokio::test]
async fn key_test_needs_a_key_and_the_opt_in() {
    let m = start(vec![one(anthropic_sse(&["ok"], "end_turn"))]).await;
    let e = env(&m.url, |_| {}, false);
    assert!(matches!(e.client.test_key(&CancellationToken::new()).await, Err(AiError::NoKey(_))));
    let e = env(&m.url, |c| c.enabled = false, true);
    assert!(matches!(e.client.test_key(&CancellationToken::new()).await, Err(AiError::Disabled)));
    assert_eq!(m.count(), 0);
}

#[test]
fn error_classes_for_the_ui() {
    assert_eq!(AiError::Http { status: 401, message: String::new() }.class(), "auth");
    assert_eq!(AiError::Http { status: 429, message: String::new() }.class(), "rate_limit");
    assert_eq!(AiError::Timeout.class(), "timeout");
    assert_eq!(AiError::Malformed(String::new()).class(), "bad_output");
    assert_eq!(AiError::CapReached { spent_usd: 0.0, cap_usd: 0.0, estimate_usd: 0.0 }.class(), "cap");
}

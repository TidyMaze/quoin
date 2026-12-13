mod common;
use common::*;
use csvedit_ai::payload::{ColumnMeta, Payload, Task};
use csvedit_ai::{AiClient, AiConfig, AiError, KillSwitch, MemoryKeyStore, ProviderKind, RetryPolicy, SentLog};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

const KEY: &str = "sk-ant-TESTKEY-1234567890abcdef";

fn payload() -> Payload {
    Payload::builder(Task::NlToSql)
        .system("You write SQL.")
        .columns(vec![ColumnMeta::new("amount", "Float")])
        .sample_rows(vec![vec!["1.5".into()]])
        .prompt("sum of amount")
        .response_schema(serde_json::json!({"type":"object","properties":{"sql":{"type":"string"}},"required":["sql"],"additionalProperties":false}))
        .build()
}

struct Env {
    client: AiClient,
    log_path: std::path::PathBuf,
    _dir: tempfile::TempDir,
}

fn env(url: Option<&str>, mutate: impl FnOnce(&mut AiConfig), key: Option<&str>, ks: KillSwitch) -> Env {
    let dir = tempfile::tempdir().unwrap();
    let log_path = dir.path().join("sent.log");
    let mut cfg = AiConfig::default();
    cfg.enabled = true;
    cfg.base_url = url.map(String::from);
    cfg.retry = RetryPolicy { max_retries: 2, base_delay: Duration::from_millis(5) };
    cfg.timeout = Duration::from_secs(5);
    mutate(&mut cfg);
    let store = MemoryKeyStore::default();
    if let Some(k) = key {
        store.put(ProviderKind::Anthropic, k);
        store.put(ProviderKind::OpenAi, k);
    }
    let client = AiClient::builder(cfg)
        .key_store(Arc::new(store))
        .sent_log(SentLog::open(&log_path).unwrap())
        .kill_switch(ks)
        .build()
        .unwrap();
    Env { client, log_path, _dir: dir }
}

async fn run(e: &Env) -> Result<(String, Vec<String>), AiError> {
    let mut deltas = vec![];
    let c = e
        .client
        .complete(payload().approve(), &CancellationToken::new(), &mut |d| deltas.push(d.to_string()))
        .await?;
    Ok((c.text, deltas))
}

#[tokio::test]
async fn off_by_default_sends_nothing() {
    let m = start(vec![one(anthropic_sse(&["x"], "end_turn"))]).await;
    let e = env(Some(&m.url), |c| c.enabled = false, Some(KEY), KillSwitch::new());
    assert!(AiConfig::default().enabled == false);
    assert!(matches!(run(&e).await, Err(AiError::Disabled)));
    assert_eq!(m.count(), 0);
}

#[tokio::test]
async fn kill_switch_blocks_everything() {
    let m = start(vec![one(anthropic_sse(&["x"], "end_turn"))]).await;
    let ks = KillSwitch::new();
    let e = env(Some(&m.url), |_| {}, Some(KEY), ks.clone());
    ks.engage();
    assert!(matches!(run(&e).await, Err(AiError::KillSwitch)));
    assert_eq!(m.count(), 0);
    ks.release();
    assert!(run(&e).await.is_ok());
    assert_eq!(m.count(), 1);
}

#[tokio::test]
async fn missing_key_sends_nothing() {
    let m = start(vec![one(anthropic_sse(&["x"], "end_turn"))]).await;
    let e = env(Some(&m.url), |_| {}, None, KillSwitch::new());
    assert!(matches!(run(&e).await, Err(AiError::NoKey(_))));
    assert_eq!(m.count(), 0);
}

#[tokio::test]
async fn anthropic_streams_and_request_is_exactly_the_payload() {
    let m = start(vec![one(anthropic_sse(&["{\"sql\":", "\"SELECT 1\"}"], "end_turn"))]).await;
    let e = env(Some(&m.url), |_| {}, Some(KEY), KillSwitch::new());
    let (text, deltas) = run(&e).await.unwrap();
    assert_eq!(text, "{\"sql\":\"SELECT 1\"}");
    assert_eq!(deltas, vec!["{\"sql\":", "\"SELECT 1\"}"]);
    let r = m.last();
    assert_eq!(r.path, "/v1/messages");
    assert_eq!(r.header("x-api-key"), Some(KEY));
    assert!(r.header("anthropic-version").is_some());
    let b = r.json();
    let p = payload();
    assert_eq!(b["model"], "claude-sonnet-5-5");
    assert_eq!(b["stream"], true);
    assert_eq!(b["system"], p.system());
    assert_eq!(b["messages"][0]["role"], "user");
    assert_eq!(b["messages"][0]["content"], p.user());
    assert_eq!(b["output_config"]["format"]["type"], "json_schema");
    assert_eq!(&b["output_config"]["format"]["schema"], p.response_schema().unwrap());
    // the preview shown before approval is the very body that goes out
    assert_eq!(e.client.preview_body(&p), b);
    assert!(b.get("temperature").is_none());
}

#[tokio::test]
async fn sent_log_records_each_attempt_without_key_or_content() {
    let m = start(vec![
        Reply::Json(429, vec![], "{}".into()),
        one(anthropic_sse(&["ok"], "end_turn")),
    ])
    .await;
    let e = env(Some(&m.url), |_| {}, Some(KEY), KillSwitch::new());
    run(&e).await.unwrap();
    let log = std::fs::read_to_string(&e.log_path).unwrap();
    let all = lines(&e);
    assert_eq!(all.iter().filter(|l| l["event"] == "attempt").count(), 2, "{log}");
    assert_eq!(all.iter().filter(|l| l["event"] == "result").count(), 1, "{log}");
    let v = all[0].clone();
    assert_eq!(v["provider"], "anthropic");
    assert_eq!(v["task"], "nl_to_sql");
    assert!(v["bytes"].as_u64().unwrap() > 50);
    let ts = v["ts"].as_str().unwrap();
    assert!(regex::Regex::new(r"^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ$").unwrap().is_match(ts), "{ts}");
    assert!(!log.contains(KEY));
    assert_eq!(v["text"], payload().outbound_text());
    assert_eq!(v["approval"], "preview");
    assert!(v["est_cost_usd"].as_f64().unwrap() > 0.0);
}

#[tokio::test]
async fn sent_log_is_append_only_across_opens() {
    let m = start(vec![one(anthropic_sse(&["ok"], "end_turn"))]).await;
    let e = env(Some(&m.url), |_| {}, Some(KEY), KillSwitch::new());
    run(&e).await.unwrap();
    let first = std::fs::read_to_string(&e.log_path).unwrap();
    let _again = SentLog::open(&e.log_path).unwrap();
    run(&e).await.unwrap();
    let second = std::fs::read_to_string(&e.log_path).unwrap();
    assert!(second.starts_with(&first) && second.lines().count() == 2 * first.lines().count());
}

#[tokio::test]
async fn unwritable_sent_log_blocks_the_send() {
    let m = start(vec![one(anthropic_sse(&["x"], "end_turn"))]).await;
    let e = env(Some(&m.url), |_| {}, Some(KEY), KillSwitch::new());
    std::fs::remove_file(&e.log_path).ok();
    // replace the log by a directory: appending must fail
    std::fs::create_dir(&e.log_path).unwrap();
    assert!(matches!(run(&e).await, Err(AiError::SentLog(_))));
    assert_eq!(m.count(), 0);
}

#[tokio::test]
async fn retries_429_and_5xx_with_backoff_then_succeeds() {
    let m = start(vec![
        Reply::Json(429, vec![("retry-after", "0".into())], "{}".into()),
        Reply::Json(529, vec![], "{}".into()),
        one(anthropic_sse(&["ok"], "end_turn")),
    ])
    .await;
    let e = env(Some(&m.url), |_| {}, Some(KEY), KillSwitch::new());
    assert_eq!(run(&e).await.unwrap().0, "ok");
    assert_eq!(m.count(), 3);
}

#[tokio::test]
async fn gives_up_after_max_retries() {
    let m = start(vec![Reply::Json(429, vec![], r#"{"error":{"message":"slow down"}}"#.into())]).await;
    let e = env(Some(&m.url), |_| {}, Some(KEY), KillSwitch::new());
    match run(&e).await {
        Err(AiError::Http { status: 429, message }) => assert!(message.contains("slow down")),
        other => panic!("{other:?}"),
    }
    assert_eq!(m.count(), 3);
}

#[tokio::test]
async fn client_errors_are_not_retried() {
    let m = start(vec![Reply::Json(400, vec![], r#"{"error":{"message":"bad"}}"#.into())]).await;
    let e = env(Some(&m.url), |_| {}, Some(KEY), KillSwitch::new());
    assert!(matches!(run(&e).await, Err(AiError::Http { status: 400, .. })));
    assert_eq!(m.count(), 1);
}

#[tokio::test]
async fn key_echoed_by_server_never_reaches_errors() {
    let body = format!(r#"{{"error":{{"message":"invalid x-api-key {KEY} and sk-ant-OTHERSECRET123456"}}}}"#);
    let m = start(vec![Reply::Json(401, vec![], body)]).await;
    let e = env(Some(&m.url), |_| {}, Some(KEY), KillSwitch::new());
    let err = run(&e).await.unwrap_err();
    let shown = format!("{err} / {err:?}");
    assert!(!shown.contains("TESTKEY") && !shown.contains("OTHERSECRET"), "{shown}");
    let log = std::fs::read_to_string(&e.log_path).unwrap();
    assert!(!log.contains("TESTKEY"));
    let dbg = format!("{:?}", e.client);
    assert!(!dbg.contains("TESTKEY"), "{dbg}");
}

#[tokio::test]
async fn cancel_mid_stream_returns_promptly() {
    let first = anthropic_sse(&["{\"sql\":"], "end_turn");
    let first = first.split("event: content_block_stop").next().unwrap().to_string();
    let m = start(vec![Reply::Sse { chunks: vec![(first, Duration::ZERO)], hang: true }]).await;
    let e = env(Some(&m.url), |c| c.timeout = Duration::from_secs(20), Some(KEY), KillSwitch::new());
    let cancel = CancellationToken::new();
    let c2 = cancel.clone();
    let t0 = Instant::now();
    let mut got = vec![];
    let r = e
        .client
        .complete(payload().approve(), &cancel, &mut |d| {
            got.push(d.to_string());
            c2.cancel();
        })
        .await;
    assert!(matches!(r, Err(AiError::Cancelled)), "{r:?}");
    assert_eq!(got, vec!["{\"sql\":"]);
    assert!(t0.elapsed() < Duration::from_secs(3));
}

#[tokio::test]
async fn cancel_before_response_returns_promptly() {
    let m = start(vec![Reply::Silence]).await;
    let e = env(Some(&m.url), |c| c.timeout = Duration::from_secs(20), Some(KEY), KillSwitch::new());
    let cancel = CancellationToken::new();
    let c2 = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        c2.cancel();
    });
    let t0 = Instant::now();
    let r = e.client.complete(payload().approve(), &cancel, &mut |_| {}).await;
    assert!(matches!(r, Err(AiError::Cancelled)), "{r:?}");
    assert!(t0.elapsed() < Duration::from_secs(3));
}

#[tokio::test]
async fn silence_times_out() {
    let m = start(vec![Reply::Silence]).await;
    let e = env(Some(&m.url), |c| { c.timeout = Duration::from_millis(200); c.retry.max_retries = 0 }, Some(KEY), KillSwitch::new());
    assert!(matches!(run(&e).await, Err(AiError::Timeout)));
}

#[tokio::test]
async fn refusal_and_truncation_are_errors() {
    let m = start(vec![one(anthropic_sse(&[""], "refusal"))]).await;
    let e = env(Some(&m.url), |_| {}, Some(KEY), KillSwitch::new());
    assert!(matches!(run(&e).await, Err(AiError::Refused(_))));
    let m = start(vec![one(anthropic_sse(&["{\"sql\":"], "max_tokens"))]).await;
    let e = env(Some(&m.url), |_| {}, Some(KEY), KillSwitch::new());
    assert!(matches!(run(&e).await, Err(AiError::Truncated(_))));
}

#[test]
fn plain_http_to_a_remote_host_is_refused_at_build() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = AiConfig::default();
    cfg.enabled = true;
    cfg.base_url = Some("http://example.com".into());
    let r = AiClient::builder(cfg)
        .key_store(Arc::new(MemoryKeyStore::default()))
        .sent_log(SentLog::open(dir.path().join("l")).unwrap())
        .build();
    assert!(matches!(r, Err(AiError::BadEndpoint(_))));
}

#[tokio::test]
async fn openai_streams_via_responses_api() {
    let sse = concat!(
        "event: response.created\ndata: {\"type\":\"response.created\"}\n\n",
        "event: response.output_text.delta\ndata: {\"type\":\"response.output_text.delta\",\"delta\":\"{\\\"sql\\\":\"}\n\n",
        "event: response.output_text.delta\ndata: {\"type\":\"response.output_text.delta\",\"delta\":\"\\\"SELECT 2\\\"}\"}\n\n",
        "event: response.completed\ndata: {\"type\":\"response.completed\",\"response\":{\"status\":\"completed\",\"usage\":{\"input_tokens\":10,\"output_tokens\":5}}}\n\n",
    );
    let m = start(vec![one(sse.into())]).await;
    let e = env(Some(&m.url), |c| { c.provider = ProviderKind::OpenAi; }, Some("sk-proj-OPENAIKEY1234567890"), KillSwitch::new());
    let (text, _) = run(&e).await.unwrap();
    assert_eq!(text, "{\"sql\":\"SELECT 2\"}");
    let r = m.last();
    assert_eq!(r.path, "/v1/responses");
    assert_eq!(r.header("authorization"), Some("Bearer sk-proj-OPENAIKEY1234567890"));
    let b = r.json();
    assert_eq!(b["stream"], true);
    assert_eq!(b["input"], payload().user());
    assert_eq!(b["instructions"], payload().system());
    assert_eq!(b["text"]["format"]["type"], "json_schema");
    assert_eq!(b["text"]["format"]["strict"], true);
}

#[tokio::test]
async fn end_to_end_nl_to_sql_through_the_mock() {
    use csvedit_ai::features::*;
    let reply = serde_json::json!({"sql":"SELECT SUM(amount) FROM data","explanation":"total","assumptions":[]}).to_string();
    let m = start(vec![one(anthropic_sse(&[&reply[..10], &reply[10..]], "end_turn"))]).await;
    let e = env(Some(&m.url), |_| {}, Some(KEY), KillSwitch::new());
    let ctx = TableContext {
        table: "data".into(),
        columns: vec![ColumnMeta::new("amount", "Float"), ColumnMeta::new("iban", "Text")],
        sample_rows: vec![vec!["1.5".into(), "FR7630006000011234567890189".into()]],
        policy: { let mut p = csvedit_ai::redact::RedactionPolicy::default(); p.exclude_column("iban"); p },
    };
    let payload = nl_to_sql_payload(&ctx, "sum of amount");
    let shown = payload.outbound_text(); // what the UI shows for approval
    let c = e.client.complete_text(payload.approve(), &CancellationToken::new()).await.unwrap();
    let s = parse_sql_proposal(&c.text, &AcceptAll).unwrap();
    assert_eq!(s.sql, "SELECT SUM(amount) FROM data");
    let sent = m.last().body;
    assert!(sent.contains("sum of amount") && !sent.contains("FR76") && !sent.contains("iban"), "{sent}");
    assert!(shown.contains("sum of amount"));
    assert_eq!(c.usage.output_tokens, 45);
}
struct AcceptAll;
impl csvedit_ai::features::SqlValidator for AcceptAll {
    fn validate(&self, _: &str) -> Result<(), String> { Ok(()) }
}

// ------------------------------------------------------------------ owner decisions: spend cap, log text

fn lines(e: &Env) -> Vec<serde_json::Value> {
    std::fs::read_to_string(&e.log_path).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
}

#[test]
fn defaults_are_five_dollars_and_text_logged() {
    let c = AiConfig::default();
    assert_eq!(c.monthly_cap_usd, Some(5.0));
    assert_eq!(c.per_request_cap_usd, None);
    assert!(c.log_text);
}

#[tokio::test]
async fn hard_monthly_cap_blocks_before_any_network() {
    // failed requests keep their estimate (they may have been billed), so they eat the cap
    let m = start(vec![Reply::Json(400, vec![], "{}".into())]).await;
    let e = env(Some(&m.url), |c| { c.max_output_tokens = 4000; c.monthly_cap_usd = Some(0.09); }, Some(KEY), KillSwitch::new());
    assert!(matches!(run(&e).await, Err(AiError::Http { status: 400, .. })));
    assert!(matches!(run(&e).await, Err(AiError::Http { status: 400, .. })));
    match run(&e).await {
        Err(AiError::CapReached { spent_usd, cap_usd, estimate_usd }) => {
            assert!(spent_usd > 0.07 && spent_usd < 0.09, "{spent_usd}");
            assert_eq!(cap_usd, 0.09);
            assert!(estimate_usd > 0.04);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(m.count(), 2);
    assert_eq!(lines(&e).iter().filter(|l| l["event"] == "attempt").count(), 2, "a blocked request leaves no log line");
}

#[tokio::test]
async fn cap_is_changeable_by_config_and_ignores_past_months() {
    let m = start(vec![one(anthropic_sse(&["ok"], "end_turn"))]).await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("l");
    std::fs::write(&path, "{\"ts\":\"2020-01-01T00:00:00Z\",\"provider\":\"anthropic\",\"est_cost_usd\":100.0,\"bytes\":1}\n").unwrap();
    let mut cfg = AiConfig::default();
    cfg.enabled = true;
    cfg.base_url = Some(m.url.clone());
    let store = MemoryKeyStore::default();
    store.put(ProviderKind::Anthropic, KEY);
    let client = AiClient::builder(cfg).key_store(Arc::new(store)).sent_log(SentLog::open(&path).unwrap()).kill_switch(KillSwitch::new()).build().unwrap();
    client.complete_text(payload().approve(), &CancellationToken::new()).await.unwrap();
    assert!(client.month_spend_usd() > 0.0 && client.month_spend_usd() < 1.0);
    let _ = client.sent_log();
}

#[tokio::test]
async fn unpriced_model_is_refused_unless_a_price_is_given() {
    let m = start(vec![one(anthropic_sse(&["ok"], "end_turn"))]).await;
    let e = env(Some(&m.url), |c| c.model = Some("mystery-model".into()), Some(KEY), KillSwitch::new());
    assert!(matches!(run(&e).await, Err(AiError::Unpriced(_))));
    assert_eq!(m.count(), 0);
    let e = env(Some(&m.url), |c| { c.model = Some("mystery-model".into()); c.prices.set(ProviderKind::Anthropic, "mystery-model", 1.0, 2.0); }, Some(KEY), KillSwitch::new());
    assert!(run(&e).await.is_ok());
}

#[tokio::test]
async fn log_text_off_stores_sizes_only() {
    let m = start(vec![one(anthropic_sse(&["ok"], "end_turn"))]).await;
    let e = env(Some(&m.url), |c| c.log_text = false, Some(KEY), KillSwitch::new());
    run(&e).await.unwrap();
    let raw = std::fs::read_to_string(&e.log_path).unwrap();
    assert!(!raw.contains("sum of amount") && lines(&e)[0].get("text").is_none());
    assert!(lines(&e)[0]["bytes"].as_u64().unwrap() > 0);
}

#[tokio::test]
async fn erasing_texts_keeps_cost_so_the_cap_still_holds_and_erase_all_resets() {
    let m = start(vec![one(anthropic_sse(&["ok"], "end_turn"))]).await;
    let e = env(Some(&m.url), |_| {}, Some(KEY), KillSwitch::new());
    run(&e).await.unwrap();
    let spent = e.client.month_spend_usd();
    assert!(spent > 0.0);
    e.client.sent_log().erase_texts().unwrap();
    let l = lines(&e);
    assert_eq!(l.len(), 2); // attempt + result
    assert!(l[0].get("text").is_none() && l[0]["est_cost_usd"].as_f64().unwrap() > 0.0);
    assert!(!std::fs::read_to_string(&e.log_path).unwrap().contains("sum of amount"));
    assert!((e.client.month_spend_usd() - spent).abs() < 1e-12);
    e.client.sent_log().erase_all().unwrap();
    assert_eq!(lines(&e).len(), 0);
    assert_eq!(e.client.month_spend_usd(), 0.0);
    run(&e).await.unwrap(); // still appendable after erasing
    assert_eq!(lines(&e).len(), 2);
}

#[tokio::test]
async fn scope_approval_sends_and_is_logged_as_scope() {
    use csvedit_ai::payload::ApprovalScope;
    let m = start(vec![one(anthropic_sse(&["ok"], "end_turn"))]).await;
    let e = env(Some(&m.url), |_| {}, Some(KEY), KillSwitch::new());
    let scope = ApprovalScope::new(Task::NlToSql).allow_schema().max_bytes(10_000);
    let p = Payload::builder(Task::NlToSql).columns(vec![ColumnMeta::new("a", "Text")]).prompt("x").build();
    let ap = scope.approve(p).unwrap();
    e.client.complete_text(ap, &CancellationToken::new()).await.unwrap();
    assert_eq!(lines(&e)[0]["approval"], "scope");
}

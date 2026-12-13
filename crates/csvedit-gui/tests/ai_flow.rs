#![cfg(feature = "ai")]
use csvedit_ai::features::{describe_payload, regex_payload, TableContext};
use csvedit_ai::payload::{ApprovedPayload, ColumnMeta, Payload};
use csvedit_ai::provider::Completion;
use csvedit_ai::redact::RedactionPolicy;
use csvedit_ai::AiError;
use csvedit_gui::ai_flow::*;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

struct Fake { reply: Mutex<Result<String, String>>, seen: Mutex<Vec<String>>, off: Mutex<Option<String>>, delay: u64 }
impl Fake {
    fn new(reply: &str) -> Arc<Fake> { Arc::new(Fake { reply: Mutex::new(Ok(reply.into())), seen: Mutex::new(vec![]), off: Mutex::new(None), delay: 0 }) }
}
impl AiBackend for Fake {
    fn availability(&self) -> Result<(), String> { match &*self.off.lock().unwrap() { Some(r) => Err(r.clone()), None => Ok(()) } }
    fn label(&self) -> String { "Fake · test".into() }
    fn estimate(&self, _: &Payload) -> Estimate { Estimate { input_tokens: 100, max_output_tokens: 50, usd_max: Some(0.001) } }
    fn send(&self, a: ApprovedPayload, cancel: &CancellationToken) -> Result<Completion, AiError> {
        self.seen.lock().unwrap().push(a.payload().outbound_text());
        for _ in 0..self.delay { if cancel.is_cancelled() { return Err(AiError::Cancelled) } std::thread::sleep(Duration::from_millis(10)) }
        match &*self.reply.lock().unwrap() { Ok(t) => Ok(Completion { text: t.clone(), local_text: t.clone(), ..Default::default() }), Err(e) => Err(AiError::Network(e.clone())) }
    }
}
fn ctx() -> TableContext {
    TableContext { table: "data".into(), columns: vec![ColumnMeta::new("email", "text"), ColumnMeta::new("age", "int")], sample_rows: vec![vec!["a@b.fr".into(), "3".into()]], policy: RedactionPolicy::default() }
}
fn wait(f: &mut AiFlow) { for _ in 0..500 { f.poll(); if !matches!(f.phase(), Phase::Sending) { return } std::thread::sleep(Duration::from_millis(5)) } panic!("still sending") }
fn regex_req() -> Request { Request::Regex { must_match: vec!["ab1".into()], must_not_match: vec!["abc".into()] } }

#[test]
fn nothing_is_sent_without_preview_and_explicit_send() {
    let b = Fake::new("{}");
    let mut f = AiFlow::new(b.clone());
    assert!(matches!(f.phase(), Phase::Idle));
    assert!(f.send().is_err(), "send without a preview must be refused");
    f.prepare(regex_payload(&ctx(), "digits", &["ab1".into()], &["abc".into()]), regex_req()).unwrap();
    assert!(matches!(f.phase(), Phase::Preview { .. }));
    assert!(b.seen.lock().unwrap().is_empty(), "preparing must not send");
}
#[test]
fn preview_text_is_exactly_what_is_sent() {
    let b = Fake::new(r#"{"pattern":"ab[0-9]","explanation":"x"}"#);
    let mut f = AiFlow::new(b.clone());
    let p = regex_payload(&ctx(), "digits", &["ab1".into()], &["abc".into()]);
    let want = p.outbound_text();
    f.prepare(p, regex_req()).unwrap();
    let Phase::Preview { text, bytes, .. } = f.phase() else { panic!() };
    assert_eq!(text, &want);
    assert_eq!(*bytes, want.len());
    f.send().unwrap();
    wait(&mut f);
    assert_eq!(b.seen.lock().unwrap().as_slice(), &[want]);
}
#[test]
fn regex_proposal_is_validated_and_never_applied() {
    let b = Fake::new(r#"{"pattern":"^ab[0-9]$","explanation":"ab then a digit"}"#);
    let mut f = AiFlow::new(b);
    f.prepare(regex_payload(&ctx(), "digits", &["ab1".into()], &["abc".into()]), regex_req()).unwrap();
    f.send().unwrap(); wait(&mut f);
    let Phase::Proposal(Proposal::Regex(r)) = f.phase() else { panic!("{:?}", f.phase()) };
    assert_eq!(r.pattern, "^ab[0-9]$");
    assert!(f.take_proposal().is_some(), "the caller takes it explicitly");
    assert!(matches!(f.phase(), Phase::Idle));
}
#[test]
fn a_proposal_that_fails_the_examples_is_an_error_not_a_proposal() {
    let b = Fake::new(r#"{"pattern":"ab.","explanation":"too loose"}"#);
    let mut f = AiFlow::new(b);
    f.prepare(regex_payload(&ctx(), "digits", &["ab1".into()], &["abc".into()]), regex_req()).unwrap();
    f.send().unwrap(); wait(&mut f);
    assert!(matches!(f.phase(), Phase::Failed(m) if m.contains("forbidden")));
}
#[test]
fn describe_rejects_unknown_columns_and_accepts_known() {
    let b = Fake::new(r#"{"summary":"people","columns":[{"name":"age","description":"years"}]}"#);
    let mut f = AiFlow::new(b);
    f.prepare(describe_payload(&ctx()), Request::Describe { columns: vec!["email".into(), "age".into()] }).unwrap();
    f.send().unwrap(); wait(&mut f);
    assert!(matches!(f.phase(), Phase::Proposal(Proposal::Describe(d)) if d.summary == "people"));
    let b2 = Fake::new(r#"{"summary":"x","columns":[{"name":"ghost","description":"?"}]}"#);
    let mut f2 = AiFlow::new(b2);
    f2.prepare(describe_payload(&ctx()), Request::Describe { columns: vec!["email".into(), "age".into()] }).unwrap();
    f2.send().unwrap(); wait(&mut f2);
    assert!(matches!(f2.phase(), Phase::Failed(_)));
}
#[test]
fn disabled_backend_refuses_with_the_reason_and_sends_nothing() {
    let b = Fake::new("{}");
    *b.off.lock().unwrap() = Some("kill switch engaged".into());
    let mut f = AiFlow::new(b.clone());
    let e = f.prepare(describe_payload(&ctx()), Request::Describe { columns: vec![] }).unwrap_err();
    assert!(e.contains("kill switch"));
    assert!(b.seen.lock().unwrap().is_empty());
}
#[test]
fn cancel_stops_a_request_and_keeps_nothing() {
    let b = Arc::new(Fake { reply: Mutex::new(Ok("{}".into())), seen: Mutex::new(vec![]), off: Mutex::new(None), delay: 300 });
    let mut f = AiFlow::new(b);
    f.prepare(describe_payload(&ctx()), Request::Describe { columns: vec![] }).unwrap();
    f.send().unwrap();
    f.cancel();
    wait(&mut f);
    assert!(matches!(f.phase(), Phase::Idle), "{:?}", f.phase());
}
#[test]
fn network_error_is_reported_and_discard_returns_to_idle() {
    let b = Fake::new("");
    *b.reply.lock().unwrap() = Err("boom".into());
    let mut f = AiFlow::new(b);
    f.prepare(describe_payload(&ctx()), Request::Describe { columns: vec![] }).unwrap();
    f.send().unwrap(); wait(&mut f);
    assert!(matches!(f.phase(), Phase::Failed(m) if m.contains("boom")));
    f.discard();
    assert!(matches!(f.phase(), Phase::Idle));
}

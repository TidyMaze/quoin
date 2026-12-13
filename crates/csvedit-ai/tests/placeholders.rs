use csvedit_ai::payload::{ColumnMeta, Payload, Task};
use csvedit_ai::redact::RedactionPolicy;

fn cols() -> Vec<ColumnMeta> {
    vec![ColumnMeta::new("id", "Int"), ColumnMeta::new("secret code", "Text"), ColumnMeta::new("email", "Text")]
}
fn rows() -> Vec<Vec<String>> {
    vec![
        vec!["1".into(), "S1".into(), "ann@x.org".into()],
        vec!["2".into(), "S2".into(), "ann@x.org".into()],
        vec!["3".into(), "S3".into(), "cy@x.org".into()],
    ]
}
fn p() -> Payload {
    Payload::builder(Task::NlToSql).columns(cols()).sample_rows(rows()).prompt("rows for ann@x.org").build()
}

#[test]
fn numbered_placeholders_are_stable_per_value() {
    let t = p().outbound_text();
    assert_eq!(t.matches("<EMAIL_1>").count(), 3, "{t}"); // two cells + the prompt
    assert_eq!(t.matches("<EMAIL_2>").count(), 1, "{t}");
    assert!(!t.contains("x.org"));
}

#[test]
fn unmask_maps_back_locally_and_leaves_unknown_tokens() {
    let p = p();
    let u = p.unmask("WHERE email = '<EMAIL_1>' OR email = '<EMAIL_2>' OR '<EMAIL_9>'");
    assert_eq!(u.text, "WHERE email = 'ann@x.org' OR email = 'cy@x.org' OR '<EMAIL_9>'");
    assert_eq!(u.replaced, 2);
}

#[test]
fn mapping_is_not_in_the_text_nor_in_debug() {
    let p = p();
    assert!(!format!("{p:?}").contains("ann@x.org"));
    assert!(!p.outbound_text().contains("ann@x.org"));
}

#[test]
fn excluded_column_is_renamed_col_n_and_never_named() {
    let mut pol = RedactionPolicy::default();
    pol.exclude_column("secret code");
    let p = Payload::builder(Task::NlToSql).columns(cols()).sample_rows(rows()).policy(pol).build();
    let t = p.outbound_text();
    assert!(t.contains("col_2 (Text)"), "{t}");
    assert!(!t.contains("secret code") && !t.contains("S1") && !t.contains("S2"), "{t}");
    assert!(t.contains("id (Int)") && t.contains("email (Text)"));
}

#[test]
fn col_n_maps_back_quoted_when_needed() {
    let mut pol = RedactionPolicy::default();
    pol.exclude_column("secret code");
    let p = Payload::builder(Task::NlToSql).columns(cols()).policy(pol).build();
    assert_eq!(p.unmask("SELECT col_2 FROM data").text, "SELECT secret code FROM data");
    assert_eq!(p.unmask("SELECT \"col_2\" FROM data").text, "SELECT \"secret code\" FROM data");
    // inside JSON text the quotes are escaped, and the JSON stays valid
    let raw = r#"{"sql":"SELECT \"col_2\" FROM data","n":"col_2"}"#;
    let u = p.unmask_json(raw);
    let v: serde_json::Value = serde_json::from_str(&u.text).expect("still JSON");
    assert_eq!(v["sql"], "SELECT \"secret code\" FROM data");
    assert_eq!(v["n"], "secret code");
    // a simple name needs no quotes; lookalikes are untouched
    let mut pol = RedactionPolicy::default();
    pol.exclude_column("id");
    let p = Payload::builder(Task::NlToSql).columns(cols()).policy(pol).build();
    assert_eq!(p.unmask("col_1 mycol_1 col_10").text, "id mycol_1 col_10");
}

#[test]
fn unmask_json_escapes_original_values() {
    let p = p();
    let u = p.unmask_json(r#"{"sql":"... '<EMAIL_1>'"}"#);
    let v: serde_json::Value = serde_json::from_str(&u.text).unwrap();
    assert_eq!(v["sql"], "... 'ann@x.org'");
}

#[test]
fn sha256_is_of_the_outbound_text() {
    let p = p();
    assert_eq!(p.sha256().len(), 64);
    assert!(p.sha256().chars().all(|c| c.is_ascii_hexdigit()));
    assert_eq!(p.sha256(), p.clone().sha256());
    let q = Payload::builder(Task::NlToSql).prompt("other").build();
    assert_ne!(p.sha256(), q.sha256());
}

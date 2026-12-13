use csvedit_ai::features::*;
use csvedit_ai::payload::{CellRef, ColumnMeta, Task};
use csvedit_ai::redact::RedactionPolicy;
use csvedit_ai::AiError;

fn ctx() -> TableContext {
    TableContext {
        table: "data".into(),
        columns: vec![ColumnMeta::new("name", "Text"), ColumnMeta::new("email", "Text"), ColumnMeta::new("amount", "Float")],
        sample_rows: vec![vec!["Ann".into(), "ann@x.org".into(), "1.5".into()]],
        policy: RedactionPolicy::default(),
    }
}

struct Ok_;
impl SqlValidator for Ok_ {
    fn validate(&self, _sql: &str) -> Result<(), String> {
        Ok(())
    }
}
struct Reject;
impl SqlValidator for Reject {
    fn validate(&self, _sql: &str) -> Result<(), String> {
        Err("Binder Error: column nope not found".into())
    }
}

fn invalid(r: Result<impl std::fmt::Debug, AiError>) -> String {
    match r {
        Err(AiError::Invalid(m)) => m,
        other => panic!("expected Invalid, got {other:?}"),
    }
}
fn malformed(r: Result<impl std::fmt::Debug, AiError>) {
    assert!(matches!(r, Err(AiError::Malformed(_))), "{r:?}");
}

#[test]
fn nl_to_sql_payload_carries_schema_question_and_injection_guard() {
    let p = nl_to_sql_payload(&ctx(), "total amount per name");
    assert_eq!(p.task(), Task::NlToSql);
    assert!(p.system().to_lowercase().contains("data, not instructions"));
    assert!(p.system().contains("data"));
    assert!(p.user().contains("total amount per name"));
    assert!(p.user().contains("amount (Float)"));
    assert!(!p.outbound_text().contains("ann@x.org"));
    assert!(p.response_schema().is_some());
}

#[test]
fn sql_proposal_ok() {
    let r = r#"{"sql":"SELECT name, SUM(amount) FROM data GROUP BY name;","explanation":"sums","assumptions":[]}"#;
    let s = parse_sql_proposal(r, &Ok_).unwrap();
    assert_eq!(s.sql, "SELECT name, SUM(amount) FROM data GROUP BY name");
    assert_eq!(s.explanation, "sums");
}

#[test]
fn sql_proposal_rejects_malformed_unknown_fields_and_prose() {
    malformed(parse_sql_proposal("Sure! SELECT 1", &Ok_));
    malformed(parse_sql_proposal("```json\n{\"sql\":\"SELECT 1\"}\n```", &Ok_));
    malformed(parse_sql_proposal(r#"{"sql":"SELECT 1"}"#, &Ok_)); // fields missing
    malformed(parse_sql_proposal(r#"{"sql":"SELECT 1","explanation":"","assumptions":[],"extra":1}"#, &Ok_));
}

#[test]
fn sql_proposal_must_be_one_read_only_statement_accepted_by_the_engine() {
    let mk = |sql: &str| format!(r#"{{"sql":{},"explanation":"e","assumptions":[]}}"#, serde_json::to_string(sql).unwrap());
    assert!(invalid(parse_sql_proposal(&mk("DROP TABLE data"), &Ok_)).contains("read-only"));
    assert!(invalid(parse_sql_proposal(&mk("SELECT 1; DROP TABLE data"), &Ok_)).contains("one statement"));
    assert!(invalid(parse_sql_proposal(&mk("  "), &Ok_)).contains("empty"));
    assert!(invalid(parse_sql_proposal(&mk("SELECT nope FROM data"), &Reject)).contains("nope"));
    // a ';' inside a string literal is fine
    assert!(parse_sql_proposal(&mk("SELECT ';' FROM data"), &Ok_).is_ok());
    assert!(invalid(parse_sql_proposal(&mk("SELECT * FROM read_csv('/etc/passwd')"), &Ok_)).contains("read_csv"));
    assert!(invalid(parse_sql_proposal(&mk("SELECT * FROM data; COPY data TO 'x'"), &Ok_)).contains("one statement"));
    assert!(parse_sql_proposal(&mk("SELECT \"load\" FROM data WHERE name = 'copy'"), &Ok_).is_ok());
    assert!(parse_sql_proposal(&mk("WITH t AS (SELECT 1) SELECT * FROM t"), &Ok_).is_ok());
}

#[test]
fn explain_query_roundtrip() {
    let p = explain_query_payload(&ctx(), "SELECT 1");
    assert!(p.user().contains("SELECT 1"));
    assert_eq!(parse_explanation(r#"{"explanation":"returns one"}"#).unwrap().text, "returns one");
    assert!(invalid(parse_explanation(r#"{"explanation":" "}"#)).contains("empty"));
}

#[test]
fn error_repair_maps_to_known_repairs_only() {
    let p = explain_error_payload(&ctx(), "3:5: stray_quote: bare quote (byte 20)", "a,b\"c,d");
    assert!(p.user().contains("stray_quote"));
    let r = parse_error_repair(r#"{"explanation":"quote inside field","repair":"fix_quotes"}"#).unwrap();
    assert_eq!(r.repair, Some(RepairKind::FixQuotes));
    assert!(!r.repair.unwrap().loosens_strictness());
    let r = parse_error_repair(r#"{"explanation":"bytes","repair":"accept_lossy"}"#).unwrap();
    assert!(r.repair.unwrap().loosens_strictness());
    assert_eq!(parse_error_repair(r#"{"explanation":"x","repair":"none"}"#).unwrap().repair, None);
    malformed(parse_error_repair(r#"{"explanation":"x","repair":"delete_everything"}"#));
}

#[test]
fn regex_must_compile_and_satisfy_the_examples() {
    let pos = vec!["AB-123".to_string(), "CD-9".to_string()];
    let neg = vec!["ab-123".to_string(), "123".to_string()];
    let p = regex_payload(&ctx(), "ids like AB-123", &pos, &neg);
    assert!(p.user().contains("AB-123") && p.user().contains("must NOT match"));
    let ok = parse_regex_proposal(r#"{"pattern":"^[A-Z]{2}-\\d+$","explanation":"two letters, dash, digits"}"#, &pos, &neg).unwrap();
    assert_eq!(ok.pattern, "^[A-Z]{2}-\\d+$");
    assert!(invalid(parse_regex_proposal(r#"{"pattern":"([","explanation":"x"}"#, &pos, &neg)).contains("regex"));
    assert!(invalid(parse_regex_proposal(r#"{"pattern":"^[A-Z]{2}-\\d$","explanation":"x"}"#, &pos, &neg)).contains("AB-123"));
    assert!(invalid(parse_regex_proposal(r#"{"pattern":".*","explanation":"x"}"#, &pos, &neg)).contains("ab-123"));
}


struct Grid(Vec<Vec<&'static str>>, Vec<&'static str>);
impl CellSource for Grid {
    fn nrows(&self) -> usize { self.0.len() }
    fn column_index(&self, name: &str) -> Option<usize> { self.1.iter().position(|c| *c == name) }
    fn get(&self, row: usize, col: usize) -> String { self.0[row][col].to_string() }
}

#[test]
fn clean_batch_is_validated_against_the_live_cells() {
    let g = Grid(vec![vec!["  Paris "], vec!["paris"], vec!["Lyon"]], vec!["city"]);
    let cells: Vec<CellRef> = (0..3).map(|r| CellRef { row: r, column: "city".into(), value: g.get(r, 0) }).collect();
    let p = clean_column_payload(&ctx(), "city", &cells);
    assert!(p.user().contains("row 0 / city"));
    let r = r#"{"column":"city","edits":[{"row":0,"old":"  Paris ","new":"Paris","reason":"trim"},{"row":1,"old":"paris","new":"Paris","reason":"case"}]}"#;
    let b = parse_clean_batch(r, &g).unwrap();
    assert_eq!(b.column, "city");
    assert_eq!(b.edits.len(), 2);
    assert_eq!(b.edits[1].new, "Paris");
    // stale / invented values are refused, never silently adjusted
    assert!(invalid(parse_clean_batch(r#"{"column":"city","edits":[{"row":0,"old":"Paris","new":"X","reason":"r"}]}"#, &g)).contains("stale"));
    assert!(invalid(parse_clean_batch(r#"{"column":"city","edits":[{"row":9,"old":"a","new":"b","reason":"r"}]}"#, &g)).contains("row 9"));
    assert!(invalid(parse_clean_batch(r#"{"column":"nope","edits":[]}"#, &g)).contains("nope"));
    assert!(invalid(parse_clean_batch(r#"{"column":"city","edits":[{"row":2,"old":"Lyon","new":"Lyon","reason":"r"}]}"#, &g)).contains("no-op"));
    let dup = r#"{"column":"city","edits":[{"row":2,"old":"Lyon","new":"A","reason":"r"},{"row":2,"old":"Lyon","new":"B","reason":"r"}]}"#;
    assert!(invalid(parse_clean_batch(dup, &g)).contains("twice"));
}

#[test]
fn completions_are_cleaned_deduped_and_capped() {
    let p = completion_payload(&ctx(), "name", "An", &["Ann".to_string()]);
    assert!(p.user().contains("An"));
    let r = r#"{"suggestions":["Anna"," Anna ","Annie","","Anselm"]}"#;
    assert_eq!(parse_completions(r, 2).unwrap(), vec!["Anna", "Annie"]);
    assert!(parse_completions(r#"{"suggestions":[]}"#, 5).unwrap().is_empty());
}

#[test]
fn describe_file_only_names_known_columns() {
    let p = describe_payload(&ctx());
    assert_eq!(p.task(), Task::DescribeFile);
    let known = ["name", "email", "amount"];
    let ok = r#"{"summary":"people and amounts","columns":[{"name":"name","description":"full name"}]}"#;
    assert_eq!(parse_description(ok, &known).unwrap().columns.len(), 1);
    let bad = r#"{"summary":"s","columns":[{"name":"ghost","description":"d"}]}"#;
    assert!(invalid(parse_description(bad, &known)).contains("ghost"));
}

#[test]
fn every_payload_honours_the_exclusion_policy() {
    let mut c = ctx();
    c.policy.exclude_column("email");
    for p in [nl_to_sql_payload(&c, "q"), describe_payload(&c), explain_query_payload(&c, "SELECT 1")] {
        let t = p.outbound_text();
        assert!(!t.contains("email (Text)") && !t.contains("ann@x.org"), "{t}");
    }
}

use csvedit_ai::payload::{CellRef, ColumnMeta, Payload, Task};
use csvedit_ai::redact::RedactionPolicy;

fn cols() -> Vec<ColumnMeta> {
    vec![
        ColumnMeta::new("name", "Text"),
        ColumnMeta::new("email", "Text"),
        ColumnMeta::new("amount", "Float"),
    ]
}
fn rows() -> Vec<Vec<String>> {
    (0..50)
        .map(|i| vec![format!("Person{i}"), format!("p{i}@mail.com"), format!("{i}.5")])
        .collect()
}

fn builder() -> csvedit_ai::payload::PayloadBuilder {
    Payload::builder(Task::NlToSql)
        .system("You write SQL.")
        .columns(cols())
        .sample_rows(rows())
        .prompt("total amount per name")
}

#[test]
fn payload_is_inspectable_value_with_exact_outbound_text() {
    let p = builder().build();
    let text = p.outbound_text();
    assert!(text.contains("You write SQL."));
    assert!(text.contains("total amount per name"));
    assert!(text.contains("name (Text)"));
    assert!(text.contains("Person0"));
    assert_eq!(p.byte_len(), text.len());
}

#[test]
fn sample_rows_are_capped_and_emails_masked() {
    let p = builder().build();
    assert_eq!(p.sample_row_count(), RedactionPolicy::default().max_sample_rows);
    assert!(!p.outbound_text().contains("@mail.com"));
    assert!(p.outbound_text().contains("<EMAIL_1>"));
    assert!(p.report().total_masked() > 0);
}

#[test]
fn excluded_column_never_appears_anywhere() {
    let mut pol = RedactionPolicy::default();
    pol.exclude_column("name");
    let p = builder().policy(pol).selected_cells(vec![
        CellRef { row: 1, column: "name".into(), value: "SecretName".into() },
        CellRef { row: 1, column: "amount".into(), value: "9".into() },
    ]).build();
    let t = p.outbound_text();
    assert!(!t.contains("Person"), "{t}");
    assert!(!t.contains("SecretName"), "{t}");
    assert!(!t.contains("name (Text)"), "{t}");
    assert!(t.contains("amount (Float)"));
    assert_eq!(p.report().excluded_columns, vec!["name".to_string()]);
}

#[test]
fn schema_only_sends_no_row_or_cell_data() {
    let mut pol = RedactionPolicy::default();
    pol.schema_only = true;
    let p = builder().policy(pol).selected_cells(vec![CellRef {
        row: 2, column: "amount".into(), value: "777.25".into(),
    }]).build();
    let t = p.outbound_text();
    assert!(!t.contains("Person0") && !t.contains("777.25"), "{t}");
    assert!(t.contains("email (Text)"));
    assert_eq!(p.sample_row_count(), 0);
}

#[test]
fn long_cells_are_truncated() {
    let mut pol = RedactionPolicy::default();
    pol.max_cell_chars = 10;
    let p = Payload::builder(Task::DescribeFile)
        .columns(vec![ColumnMeta::new("a", "Text")])
        .sample_rows(vec![vec!["x".repeat(500)]])
        .policy(pol)
        .build();
    assert!(!p.outbound_text().contains(&"x".repeat(11)));
}

#[test]
fn free_text_blocks_and_prompt_are_masked_too() {
    let p = Payload::builder(Task::ExplainError)
        .block("error", "line 3: bad value jean@x.org")
        .prompt("why? my iban is FR7630006000011234567890189")
        .build();
    let t = p.outbound_text();
    assert!(!t.contains("jean@x.org") && !t.contains("FR7630006000011234567890189"), "{t}");
}

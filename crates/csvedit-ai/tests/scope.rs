use csvedit_ai::payload::{ApprovalScope, CellRef, ColumnMeta, OutsideScope, Payload, Task};

fn base() -> csvedit_ai::payload::PayloadBuilder {
    Payload::builder(Task::Completion).columns(vec![ColumnMeta::new("city", "Text")]).prompt("Pa")
}
fn scope() -> ApprovalScope {
    ApprovalScope::new(Task::Completion).allow_schema().allow_block("current line").max_bytes(2_000)
}

#[test]
fn payload_within_scope_is_approved() {
    assert!(scope().approve(base().block("current line", "SELECT * FROM d WHERE").build()).is_ok());
    assert!(scope().approve(base().build()).is_ok());
}

#[test]
fn row_values_cells_or_unlisted_blocks_are_outside() {
    let rows = base().sample_rows(vec![vec!["Paris".into()]]).build();
    assert!(matches!(scope().approve(rows), Err(OutsideScope::CellValues)));
    let cells = base().selected_cells(vec![CellRef { row: 0, column: "city".into(), value: "x".into() }]).build();
    assert!(matches!(scope().approve(cells), Err(OutsideScope::CellValues)));
    let blk = base().block("existing values in the column", "Paris\nLyon").build();
    assert!(matches!(scope().approve(blk), Err(OutsideScope::Block(l)) if l == "existing values in the column"));
}

#[test]
fn other_task_schema_or_size_are_outside() {
    let other = Payload::builder(Task::NlToSql).prompt("x").build();
    assert!(matches!(scope().approve(other), Err(OutsideScope::Task)));
    let no_schema = ApprovalScope::new(Task::Completion).max_bytes(2_000);
    assert!(matches!(no_schema.approve(base().build()), Err(OutsideScope::Schema)));
    let big = base().block("current line", &"x".repeat(5_000)).build();
    assert!(matches!(scope().approve(big), Err(OutsideScope::TooLarge { .. })));
}

#[test]
fn scope_allowing_cell_values_is_explicit() {
    let s = scope().allow_cell_values();
    assert!(s.approve(base().sample_rows(vec![vec!["Paris".into()]]).build()).is_ok());
}

#[test]
fn a_revoked_scope_approves_nothing() {
    let mut s = scope();
    s.revoke();
    assert!(matches!(s.approve(base().build()), Err(OutsideScope::Revoked)));
}

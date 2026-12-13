//! Find & replace panel state machine (design/search.md R1-R11): preview, exclusions, ONE undo step, scopes, strict guard.
use csvedit_core::{OpenOptions, Table};
use csvedit_gui::panels::job::Job;
use csvedit_gui::panels::replace::*;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, RwLock};

fn tbl(s: &str) -> Table { Table::from_bytes(s.as_bytes().to_vec(), &OpenOptions { delimiter: Some(b','), ..Default::default() }).unwrap() }
fn no() -> AtomicBool { AtomicBool::new(false) }
fn emails() -> Table { tbl("id,email,note\n1,ana@old.com,x\n2,bob@old.com,y\n3,x@old.com.old.com,z\n4,none,w\n") }
fn cells(pv: &Preview) -> Vec<(usize, usize, String, String)> { pv.entries.iter().map(|e| (e.row, e.col, e.before.clone(), e.after.clone())).collect() }

#[test]
fn r1_literal_hits_listed_before_after() {
    let pv = compute_preview(&emails(), &ReplaceParams::new("@old", "@new"), 100, &no()).unwrap();
    assert_eq!(cells(&pv), vec![
        (1, 1, "ana@old.com".into(), "ana@new.com".into()),
        (2, 1, "bob@old.com".into(), "bob@new.com".into()),
        (3, 1, "x@old.com.old.com".into(), "x@new.com.old.com".into())]);
    assert!(!pv.truncated);
}

#[test]
fn r2_capture_groups_are_resolved() {
    let t = tbl("a\nana@old\nbob@new\nplain\n");
    let pv = compute_preview(&t, &ReplaceParams::new(r"(\w+)@(\w+)", "$2:$1"), 100, &no()).unwrap();
    assert_eq!(cells(&pv), vec![(1, 0, "ana@old".into(), "old:ana".into()), (2, 0, "bob@new".into(), "new:bob".into())]);
}

#[test]
fn r3_r4_excluding_entries_applies_only_the_included_in_one_undo_step() {
    let mut t = emails();
    let before = t.to_bytes();
    let mut st = ReplaceState::new(ReplaceParams::new("@old", "@new"));
    st.set_preview(compute_preview(&t, &st.params, 100, &no()).unwrap());
    st.toggle(2);
    assert_eq!(st.included_count(), 2);
    assert!(!st.entries()[2].included);
    let n = st.apply(&mut t, &no()).unwrap();
    assert_eq!(n, 2);
    assert_eq!(t.to_bytes(), b"id,email,note\n1,ana@new.com,x\n2,bob@new.com,y\n3,x@old.com.old.com,z\n4,none,w\n");
    assert!(t.undo());
    assert_eq!(t.to_bytes(), before);
    assert!(!t.can_undo(), "exactly one undo step");
}

#[test]
fn apply_without_exclusion_uses_replace_all_even_when_the_list_is_truncated() {
    let mut rows = String::from("v\n");
    for i in 0..500 { rows.push_str(&format!("a{i}\n")) }
    let mut t = tbl(&rows);
    let mut st = ReplaceState::new(ReplaceParams::new("^a", "b"));
    let pv = compute_preview(&t, &st.params, 50, &no()).unwrap();
    assert!(pv.truncated);
    assert_eq!(pv.entries.len(), 50);
    st.set_preview(pv);
    assert_eq!(st.apply(&mut t, &no()).unwrap(), 500);
    assert_eq!(t.get(500, 0), "b499");
    assert!(t.undo());
    assert_eq!(t.get(500, 0), "a499");
    assert!(!t.can_undo());
}

#[test]
fn excluding_in_a_truncated_list_is_refused_not_guessed() {
    let mut rows = String::from("v\n");
    for i in 0..100 { rows.push_str(&format!("a{i}\n")) }
    let mut t = tbl(&rows);
    let mut st = ReplaceState::new(ReplaceParams::new("^a", "b"));
    st.set_preview(compute_preview(&t, &st.params, 10, &no()).unwrap());
    st.toggle(0);
    let e = st.apply(&mut t, &no()).unwrap_err();
    assert!(e.contains("too many"), "{e}");
    assert!(!t.can_undo());
}

#[test]
fn r5_a_cell_with_three_hits_is_one_entry_with_a_badge() {
    let t = tbl("a\nxaxax\nnone\n");
    let pv = compute_preview(&t, &ReplaceParams::new("a", "b"), 100, &no()).unwrap();
    assert_eq!(pv.entries.len(), 1);
    assert_eq!(pv.entries[0].hits, 2);
    let t = tbl("a\nabaca\n");
    let pv = compute_preview(&t, &ReplaceParams::new("a", "-"), 100, &no()).unwrap();
    assert_eq!((pv.entries[0].hits, pv.entries[0].after.as_str()), (3, "-b-c-"));
}

#[test]
fn r6_result_with_delimiter_warns_will_be_quoted_and_saved_quoted() {
    let mut t = tbl("a\nx y\n");
    let pv = compute_preview(&t, &ReplaceParams::new(" ", ","), 100, &no()).unwrap();
    assert!(pv.entries[0].warns.contains(&Warn::WillBeQuoted));
    let mut st = ReplaceState::new(ReplaceParams::new(" ", ","));
    st.set_preview(pv);
    st.apply(&mut t, &no()).unwrap();
    assert_eq!(t.to_bytes(), b"a\n\"x,y\"\n");
}

#[test]
fn r6b_empty_result_is_flagged() {
    let t = tbl("a\nabc\n");
    let pv = compute_preview(&t, &ReplaceParams::new("abc", ""), 100, &no()).unwrap();
    assert!(pv.entries[0].warns.contains(&Warn::EmptiesCell));
}

#[test]
fn r7_unchanged_cells_are_never_listed() {
    let t = tbl("a\nsame\n");
    let pv = compute_preview(&t, &ReplaceParams::new("same", "same"), 100, &no()).unwrap();
    assert!(pv.entries.is_empty());
}

#[test]
fn r11_a_group_that_does_not_exist_is_an_inline_error() {
    let e = ReplaceParams::new("(a)", "$9").compile().unwrap_err();
    assert!(e.contains("group 9 does not exist"), "{e}");
    assert!(ReplaceParams::new("(a)", "$1$1").compile().is_ok());
    assert!(ReplaceParams::new("(?P<x>a)", "${x}").compile().is_ok());
    assert!(ReplaceParams::new("(?P<x>a)", "${y}").compile().unwrap_err().contains("group y does not exist"));
    assert!(ReplaceParams::new("a", "$$").compile().is_ok(), "$$ is a literal dollar");
}

#[test]
fn bad_regex_is_an_error_not_a_panic() {
    assert!(ReplaceParams::new("(", "x").compile().is_err());
    assert!(ReplaceParams::new("", "x").compile().is_err(), "an empty pattern matches everywhere: refused");
}

#[test]
fn literal_mode_escapes_the_pattern_and_the_dollar() {
    let t = tbl("a\n1.5 $\n105\n");
    let mut p = ReplaceParams::new("1.5", "$1");
    p.regex = false;
    let pv = compute_preview(&t, &p, 100, &no()).unwrap();
    assert_eq!(cells(&pv), vec![(1, 0, "1.5 $".into(), "$1 $".into())]);
}

#[test]
fn case_and_whole_cell_options() {
    let t = tbl("a\nFoo\nfoo bar\nfoo\n");
    let mut p = ReplaceParams::new("foo", "X");
    p.match_case = false;
    assert_eq!(compute_preview(&t, &p, 100, &no()).unwrap().entries.len(), 3);
    p.match_case = true;
    assert_eq!(compute_preview(&t, &p, 100, &no()).unwrap().entries.len(), 2);
    p.whole_cell = true;
    assert_eq!(cells(&compute_preview(&t, &p, 100, &no()).unwrap()), vec![(3, 0, "foo".into(), "X".into())]);
}

#[test]
fn scopes_column_selection_and_filtered_rows() {
    let t = tbl("a,b,c\nx,x,x\nx,x,x\nx,x,x\n");
    let mut p = ReplaceParams::new("x", "y");
    p.scope = Scope::Column(1);
    assert_eq!(compute_preview(&t, &p, 100, &no()).unwrap().entries.len(), 3);
    p.scope = Scope::Selection { rows: (2, 3), cols: vec![0, 2] };
    let got: Vec<_> = compute_preview(&t, &p, 100, &no()).unwrap().entries.iter().map(|e| (e.row, e.col)).collect();
    assert_eq!(got, vec![(2, 0), (2, 2), (3, 0), (3, 2)]);
    p.scope = Scope::All;
    p.rows = Some(vec![1, 3]);
    assert_eq!(compute_preview(&t, &p, 100, &no()).unwrap().entries.len(), 6);
}

#[test]
fn selection_scope_apply_is_one_undo_step_across_columns() {
    let mut t = tbl("a,b,c\nx,x,x\nx,x,x\nx,x,x\n");
    let before = t.to_bytes();
    let mut p = ReplaceParams::new("x", "y");
    p.scope = Scope::Selection { rows: (1, 2), cols: vec![0, 2] };
    let mut st = ReplaceState::new(p);
    st.set_preview(compute_preview(&t, &st.params, 100, &no()).unwrap());
    assert_eq!(st.apply(&mut t, &no()).unwrap(), 4);
    assert_eq!(t.to_bytes(), b"a,b,c\ny,x,y\ny,x,y\nx,x,x\n");
    assert!(t.undo());
    assert_eq!(t.to_bytes(), before);
    assert!(!t.can_undo());
}

#[test]
fn strict_read_only_table_refuses_with_the_reason() {
    let mut t = tbl("a,b\n1\n2,3\n");
    assert!(t.is_read_only());
    let mut st = ReplaceState::new(ReplaceParams::new("1", "9"));
    st.set_preview(Preview::default());
    let e = st.apply(&mut t, &no()).unwrap_err();
    assert!(e.contains("read-only"), "{e}");
    assert_eq!(st.block_reason(&t).as_deref().map(|s| s.contains("1")), Some(true));
}

#[test]
fn r8_stale_preview_blocks_apply_until_recomputed() {
    let mut t = emails();
    let mut st = ReplaceState::new(ReplaceParams::new("@old", "@new"));
    st.set_preview(compute_preview(&t, &st.params, 100, &no()).unwrap());
    st.mark_stale();
    assert!(st.is_stale());
    assert!(st.apply(&mut t, &no()).unwrap_err().contains("stale"));
    st.set_preview(compute_preview(&t, &st.params, 100, &no()).unwrap());
    assert!(!st.is_stale());
    assert!(st.apply(&mut t, &no()).is_ok());
}

#[test]
fn apply_needs_a_preview_first() {
    let mut t = emails();
    let mut st = ReplaceState::new(ReplaceParams::new("@old", "@new"));
    assert!(st.apply(&mut t, &no()).is_err());
}

#[test]
fn cancel_during_preview_returns_cancelled_and_changes_nothing() {
    let t = emails();
    let c = AtomicBool::new(true);
    assert_eq!(compute_preview(&t, &ReplaceParams::new("@old", "@new"), 100, &c).unwrap_err(), "cancelled");
}

#[test]
fn background_preview_and_apply_jobs_on_a_shared_table() {
    let table = Arc::new(RwLock::new(emails()));
    let mut job = spawn_preview(table.clone(), ReplaceParams::new("@old", "@new"), 100);
    let pv = loop { if let Some(r) = job.try_take() { break r.unwrap() } std::thread::sleep(std::time::Duration::from_millis(2)) };
    assert_eq!(pv.entries.len(), 3);
    let mut st = ReplaceState::new(ReplaceParams::new("@old", "@new"));
    st.set_preview(pv);
    let aj: Job<Result<usize, String>> = spawn_apply(table.clone(), st);
    assert_eq!(aj.wait().unwrap().unwrap(), 3);
    assert_eq!(table.read().unwrap().get(1, 1), "ana@new.com");
}

#[test]
fn apply_label_never_says_5000_when_the_run_replaces_everything() {
    // a truncated list with nothing excluded: Apply replaces the whole scope, the count shown is only a floor
    assert_eq!(apply_label_key(true, true), "replace.apply_all");
    assert_eq!(apply_label_key(false, true), "replace.apply");
    assert_eq!(apply_label_key(false, false), "replace.apply");
    assert_eq!(apply_label_key(true, false), "replace.apply", "an exclusion in a truncated list is refused elsewhere; the plain label stays");
}

use csvedit_gui::completion::*;
use std::sync::Arc;
use std::time::Duration;

struct Fixed(Vec<&'static str>, u64);
impl CompletionSource for Fixed {
    fn complete(&self, ctx: &CompletionCtx) -> Vec<Candidate> {
        std::thread::sleep(Duration::from_millis(self.1));
        let tok = ctx.token().to_lowercase();
        self.0.iter().filter(|w| w.to_lowercase().contains(&tok)).map(|w| Candidate::new(w, CandKind::Value)).collect()
    }
}
fn wait(c: &mut Completion) { for _ in 0..500 { if c.poll() { return } std::thread::sleep(Duration::from_millis(2)) } panic!("no completion result") }

#[test]
fn request_is_async_and_result_arrives_by_poll() {
    let mut c = Completion::new(Arc::new(Fixed(vec!["paid", "pending"], 30)));
    c.request("pa", 2, None);
    assert!(c.items().is_empty(), "request must not block or return synchronously");
    assert!(c.is_pending());
    wait(&mut c);
    assert_eq!(c.items().len(), 1);
    assert_eq!(c.items()[0].insert, "paid");
}
#[test]
fn stale_results_are_dropped() {
    let mut c = Completion::new(Arc::new(Fixed(vec!["paid", "pending", "partial"], 40)));
    c.request("pa", 2, None);
    c.request("pe", 2, None);
    wait(&mut c);
    std::thread::sleep(Duration::from_millis(100));
    c.poll();
    assert_eq!(c.items().iter().map(|i| i.insert.as_str()).collect::<Vec<_>>(), vec!["pending"]);
}
#[test]
fn ghost_text_is_the_suffix_and_only_for_prefix_matches() {
    let mut c = Completion::new(Arc::new(Fixed(vec!["xpaid", "paid"], 0)));
    c.request("pa", 2, None);
    wait(&mut c);
    // items: xpaid (contains but not prefix), paid: the ghost comes from the selected item only if it extends the prefix
    c.select_by_insert("paid");
    assert_eq!(c.ghost().as_deref(), Some("id"));
    c.select_by_insert("xpaid");
    assert_eq!(c.ghost(), None);
}
#[test]
fn accept_returns_an_edit_and_never_applies_itself() {
    let mut c = Completion::new(Arc::new(Fixed(vec!["paid"], 0)));
    let text = "status=pa";
    c.request(text, text.len(), None);
    wait(&mut c);
    let e = c.accept().unwrap();
    assert_eq!((e.start, e.end, e.text.as_str()), (7, 9, "paid"));
    assert_eq!(e.apply(text), "status=paid");
    assert!(c.items().is_empty(), "accepting closes the popup");
    assert!(c.accept().is_none());
}
#[test]
fn navigation_wraps_and_dismiss_clears() {
    let mut c = Completion::new(Arc::new(Fixed(vec!["pa1", "pa2", "pa3"], 0)));
    c.request("pa", 2, None);
    wait(&mut c);
    assert_eq!(c.selected(), 0);
    c.prev(); assert_eq!(c.selected(), 2);
    c.next(); assert_eq!(c.selected(), 0);
    c.dismiss();
    assert!(c.items().is_empty() && !c.is_pending());
}
#[test]
fn token_is_the_word_before_the_cursor() {
    let ctx = CompletionCtx { text: "select co, cou".into(), cursor: 14, column: None };
    assert_eq!(ctx.token(), "cou");
    assert_eq!(ctx.token_range(), (11, 14));
    let ctx = CompletionCtx { text: "a.b".into(), cursor: 3, column: None };
    assert_eq!(ctx.token(), "a.b");
}
#[test]
fn column_values_source_ranks_by_frequency_then_alpha_and_caps() {
    let vals: Vec<String> = ["paid", "paid", "paid", "pending", "partial", "partial", "refund", "Paused"].iter().map(|s| s.to_string()).collect();
    let src = ColumnValuesSource::new(vals);
    let out = src.complete(&CompletionCtx { text: "pa".into(), cursor: 2, column: None });
    let names: Vec<&str> = out.iter().map(|c| c.insert.as_str()).collect();
    assert_eq!(names, vec!["paid", "partial", "Paused"]);
    assert!(src.complete(&CompletionCtx { text: "".into(), cursor: 0, column: None }).len() <= 8);
    assert!(src.complete(&CompletionCtx { text: "zzz".into(), cursor: 3, column: None }).is_empty());
}

#[test]
fn doc_column_source_proposes_values_of_the_edited_column_only() {
    use csvedit_core::{Dialect, Table};
    let d = Dialect { delim: b',', quote: Some(b'"'), backslash: false, tsv_escapes: false, comment: None, header: true, always_quote: false };
    let rows: Vec<Vec<String>> = [["id", "status"], ["1", "paid"], ["2", "paid"], ["3", "pending"], ["4", "paid"]].iter().map(|r| r.iter().map(|s| s.to_string()).collect()).collect();
    let doc = csvedit_gui::model::Doc::new(Table::from_rows(rows, d), None);
    let src = doc.column_completion_source(1);
    let out = src.complete(&CompletionCtx { text: "p".into(), cursor: 1, column: Some(1) });
    assert_eq!(out.iter().map(|c| c.insert.as_str()).collect::<Vec<_>>(), vec!["paid", "pending"]);
    let ids = doc.column_completion_source(0).complete(&CompletionCtx { text: "p".into(), cursor: 1, column: Some(0) });
    assert!(ids.is_empty());
}

#[test]
fn mostly_distinct_columns_stay_silent() {
    let ids: Vec<String> = (0..40).map(|i| format!("id{i}")).collect();
    assert!(ColumnValuesSource::new(ids).complete(&CompletionCtx { text: "id".into(), cursor: 2, column: None }).is_empty());
    let few: Vec<String> = (0..40).map(|i| format!("st{}", i % 3)).collect();
    assert_eq!(ColumnValuesSource::new(few).complete(&CompletionCtx { text: "st".into(), cursor: 2, column: None }).len(), 3);
}

struct Replacing;
impl CompletionSource for Replacing {
    fn complete(&self, _: &CompletionCtx) -> Vec<Candidate> {
        // a source that knows better than the word heuristic: it replaces `"my co` (a quoted identifier with a space)
        vec![Candidate { label: "my col".into(), insert: "\"my col\"".into(), kind: CandKind::Column, detail: String::new(), replace: Some((7, 13)) }]
    }
}
#[test]
fn a_candidate_can_carry_its_own_replace_range() {
    let mut c = Completion::new(Arc::new(Replacing));
    let text = "select \"my co";
    c.request(text, text.len(), None);
    wait(&mut c);
    let e = c.accept().unwrap();
    assert_eq!((e.start, e.end), (7, 13));
    assert_eq!(e.apply(text), "select \"my col\"");
}

#[test]
fn the_cell_completion_popup_is_as_wide_as_its_longest_item_between_160_and_half_the_window() {
    use csvedit_gui::grid::popup_width;
    assert_eq!(popup_width(&[40.0, 90.0], 1200.0), 160.0, "short items: the minimum");
    assert_eq!(popup_width(&[40.0, 300.0, 120.0], 1200.0), 300.0, "the longest item");
    assert_eq!(popup_width(&[900.0], 1200.0), 600.0, "never more than half the window");
    assert_eq!(popup_width(&[], 1200.0), 160.0);
    assert_eq!(popup_width(&[50.0], 200.0), 160.0, "the minimum wins on a tiny window");
}

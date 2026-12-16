//! Replace, compare and group-by on a file still being indexed: the results only cover the rows indexed so far, and it must be said.
use quoin_gui::panels::job::{indexing_block_reason, indexing_note};

#[test]
fn the_note_names_the_percentage_and_only_exists_while_indexing() {
    quoin_core::lang::set_thread_lang(Some(quoin_core::lang::Lang::Fr));
    assert_eq!(indexing_note(false, 0.5), None);
    let n = indexing_note(true, 0.057).unwrap();
    assert!(n.contains("5 %") && n.contains("déjà indexées"), "{n}");
}

#[test]
fn destructive_or_exact_actions_are_refused_while_indexing() {
    assert!(indexing_block_reason(false).is_none());
    let r = indexing_block_reason(true).unwrap();
    assert!(r.contains("indexation"), "{r}");
}

//! A panel's results go stale when the DATA changes (edit, sort, dialect), never when the background index only appends rows
//! (`Doc::version` moves with both, `Doc::data_version` only with the first).
use csvedit_core::OpenOptions;
use csvedit_gui::{keymap::Theme, model::Doc, panels::{replace::ReplacePanel, stats::{Phase, StatsPanel}, Panel}, theme::Palette};
use std::{cell::RefCell, rc::Rc};

fn doc(tag: &str) -> Doc {
    let dir = std::path::PathBuf::from(format!("/tmp/quoin_panels_stale_{tag}"));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("t.csv");
    let mut s = String::from("id,email\n");
    for i in 0..300 { s.push_str(&format!("{i},user{i}@old.com\n")) }
    std::fs::write(&p, s).unwrap();
    let mut d = Doc::open(&p, &OpenOptions::default()).unwrap();
    d.goto(0, 1, false);
    d
}
fn frames<P: Panel + 'static>(p: &Rc<RefCell<P>>, d: &Rc<RefCell<Doc>>, n: usize) {
    let (p, d) = (p.clone(), d.clone());
    let pal = Palette::of(Theme::Dark);
    let mut h = egui_kittest::Harness::builder().with_context_setup(|c| c.set_fonts(csvedit_gui::fonts::definitions(false))).with_size(eframe::egui::vec2(500.0, 500.0)).with_accessibility_check(false).build_ui(move |ui| { p.borrow_mut().ui(ui, &pal, Some(&mut d.borrow_mut())); });
    for _ in 0..n { h.run_steps(3); std::thread::sleep(std::time::Duration::from_millis(15)) }
}

#[test]
fn replace_preview_survives_index_growth_and_goes_stale_on_an_edit() {
    let d = Rc::new(RefCell::new(doc("replace")));
    let p = Rc::new(RefCell::new(ReplacePanel::new()));
    p.borrow_mut().prefill("@old", "@new");
    p.borrow_mut().start_preview(&d.borrow());
    frames(&p, &d, 12);
    assert!(p.borrow().state().has_preview());
    assert!(!p.borrow().state().is_stale());
    d.borrow_mut().version += 1; // what the background index does when it appends rows
    frames(&p, &d, 3);
    assert!(!p.borrow().state().is_stale(), "index growth is not a change of the data");
    d.borrow_mut().version += 1; d.borrow_mut().data_version += 1; // what an edit does
    frames(&p, &d, 3);
    assert!(p.borrow().state().is_stale());
}

#[test]
fn stats_are_not_marked_stale_by_index_growth_only() {
    let d = Rc::new(RefCell::new(doc("stats")));
    let p = Rc::new(RefCell::new(StatsPanel::new()));
    frames(&p, &d, 25);
    assert_eq!(p.borrow().phase_of(1), Phase::Done);
    d.borrow_mut().version += 1;
    frames(&p, &d, 4);
    assert_eq!(p.borrow().phase_of(1), Phase::Done, "no false stale while the file is still indexing");
    d.borrow_mut().version += 1; d.borrow_mut().data_version += 1;
    frames(&p, &d, 4);
    assert_eq!(p.borrow().phase_of(1), Phase::Stale);
}

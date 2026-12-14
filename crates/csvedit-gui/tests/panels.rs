use csvedit_gui::panels::*;
use eframe::egui;
use csvedit_gui::{model::Doc, theme::Palette};

struct Fake { closed: bool, busy: bool }
impl Panel for Fake {
    fn id(&self) -> &'static str { "fake" }
    fn title(&self) -> String { "Faux".into() }
    fn ui(&mut self, _ui: &mut egui::Ui, _p: &Palette, _d: Option<&mut Doc>) -> Vec<PanelEvent> { if self.closed { vec![PanelEvent::Close] } else { vec![PanelEvent::Status("x".into())] } }
    fn busy(&self) -> bool { self.busy }
    fn cancel(&mut self) { self.busy = false }
}

#[test]
fn registry_opens_closes_toggles_and_routes_events() {
    let mut r = Registry::default();
    r.add(Box::new(Fake { closed: false, busy: true }));
    assert_eq!(r.ids(), vec!["fake"]);
    assert!(!r.is_open("fake") && r.open_ids().is_empty());
    assert!(r.open("fake") && r.is_open("fake"));
    assert!(!r.open("nope"));
    assert_eq!(r.title("fake").as_deref(), Some("Faux"));
    assert!(r.busy("fake"));
    r.toggle("fake");
    assert!(!r.is_open("fake") && !r.busy("fake")); // closing cancels the job
    r.open("fake");
    let ctx = egui::Context::default();
    let p = Palette::of(csvedit_gui::keymap::Theme::Dark);
    let mut ev = vec![];
    let mut out = ctx.run_ui(Default::default(), |ui| { ev = r.show("fake", ui, &p, None) });
    out.textures_delta.clear();
    assert_eq!(ev, vec![PanelEvent::Status("x".into())]);
}

#[test]
fn numeric_result_columns_are_found_by_the_shared_helper() {
    use csvedit_gui::panels::column_is_numeric;
    let rows = vec![vec![Some("a".to_string()), Some("12".to_string())], vec![None, Some("3.5".to_string())]];
    assert!(!column_is_numeric(&rows, 0));
    assert!(column_is_numeric(&rows, 1));
}

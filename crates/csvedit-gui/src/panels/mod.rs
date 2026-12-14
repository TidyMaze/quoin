//! Side/bottom panels (replace, typing, stats, group-by, diff, export, settings). Each lives in its own file owned by `gui2`;
//! `app.rs` (owned by `gui`) hosts them through the `Panel` trait and the registry below.
pub mod diff;
pub mod export;
pub mod groupby;
pub mod i18n_panels;
pub mod job;
pub mod replace;
pub mod settings;
pub mod stats;
pub mod typing;

use crate::model::Doc;
use eframe::egui;
use crate::theme::Palette;

/// What a panel asks the app to do after a frame. The app never lets a panel touch `Tab`/`App` state directly.
#[derive(Debug, Clone, PartialEq)]
pub enum PanelEvent {
    /// The panel applied an edit to the document's table (count of cells/rows changed): the app refreshes the grid (`external_touch`).
    Edited(usize),
    /// A message for the status bar.
    Status(String),
    /// Jump the grid cursor to (view row, view column).
    Goto(usize, usize),
    /// Replace the app config (theme, key bindings): the app rebuilds the key map, writes the config file and applies the theme.
    ApplyConfig(crate::keymap::Config),
    /// Open this file as a new tab (a result written by a panel to a temp file; the source is untouched).
    OpenFile(std::path::PathBuf),
    /// Close this panel.
    Close,
}

/// A dockable panel. State lives in the panel; `ui` is called every frame while it is visible and must never block
/// (long work goes to a worker thread, see `panels::job`, with progress shown by `busy`).
pub trait Panel {
    /// Stable key (registry, menu, shortcuts, saved layout): lowercase, ascii.
    fn id(&self) -> &'static str;
    /// Tab title (French, via `i18n`).
    fn title(&self) -> String;
    /// Draw into `ui`. `doc` is the active tab's document, `None` when no file is open.
    fn ui(&mut self, ui: &mut egui::Ui, p: &Palette, doc: Option<&mut Doc>) -> Vec<PanelEvent>;
    /// A background job is running (the tab shows a spinner).
    fn busy(&self) -> bool { false }
    /// The user pressed Cancel or closed the panel: stop the job.
    fn cancel(&mut self) {}
}

/// The panels of the app, by id, with their open/closed state.
#[derive(Default)]
pub struct Registry {
    panels: Vec<(Box<dyn Panel>, bool)>,
}
impl Registry {
    pub fn add(&mut self, p: Box<dyn Panel>) { self.panels.push((p, false)) }
    pub fn ids(&self) -> Vec<&'static str> { self.panels.iter().map(|(p, _)| p.id()).collect() }
    pub fn title(&self, id: &str) -> Option<String> { self.panels.iter().find(|(p, _)| p.id() == id).map(|(p, _)| p.title()) }
    pub fn is_open(&self, id: &str) -> bool { self.panels.iter().any(|(p, o)| p.id() == id && *o) }
    pub fn open(&mut self, id: &str) -> bool { self.set(id, true) }
    pub fn close(&mut self, id: &str) -> bool { if let Some((p, _)) = self.panels.iter_mut().find(|(p, _)| p.id() == id) { p.cancel() } self.set(id, false) }
    pub fn toggle(&mut self, id: &str) -> bool { if self.is_open(id) { self.close(id) } else { self.open(id) } }
    fn set(&mut self, id: &str, on: bool) -> bool {
        match self.panels.iter_mut().find(|(p, _)| p.id() == id) { Some((_, o)) => { *o = on; true } None => false }
    }
    pub fn open_ids(&self) -> Vec<&'static str> { self.panels.iter().filter(|(_, o)| *o).map(|(p, _)| p.id()).collect() }
    pub fn busy(&self, id: &str) -> bool { self.panels.iter().any(|(p, _)| p.id() == id && p.busy()) }
    /// Draw one open panel; `Close` events close it here.
    pub fn show(&mut self, id: &str, ui: &mut egui::Ui, p: &Palette, doc: Option<&mut Doc>) -> Vec<PanelEvent> {
        let Some(i) = self.panels.iter().position(|(x, _)| x.id() == id) else { return vec![] };
        let ev = self.panels[i].0.ui(ui, p, doc);
        if ev.contains(&PanelEvent::Close) { self.panels[i].0.cancel(); self.panels[i].1 = false }
        ev
    }
}

/// A result column is shown right-aligned when every non-NULL value of the loaded rows parses as a number (the text itself is never reformatted).
/// Shared by the SQL panel and the group-by / pivot preview.
pub fn column_is_numeric(rows: &[Vec<Option<String>>], j: usize) -> bool {
    let mut seen = false;
    for v in rows.iter().filter_map(|r| r.get(j)).flatten() {
        if v.trim().is_empty() || v.trim().parse::<f64>().is_err() { return false }
        seen = true;
    }
    seen
}

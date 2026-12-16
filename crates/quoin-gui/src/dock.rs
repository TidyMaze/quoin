//! Dock host (egui_dock): the grid plus errors, SQL, AI and the registry panels as dockable tabs.
//! The app keeps its open/closed flags; `sync` makes the dock follow a flag, `sync_back` makes a flag follow a tab the user closed.
use eframe::egui;
use egui_dock::{DockArea, DockState, NodeIndex, Style, TabViewer};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DockTab { Grid, Errors, Sql, Ai, Panel(&'static str) }

pub struct Dock { state: DockState<DockTab> }
impl Default for Dock { fn default() -> Self { Dock::new() } }
impl Dock {
    pub fn new() -> Dock { Dock { state: DockState::new(vec![DockTab::Grid]) } }
    pub fn tabs(&self) -> Vec<DockTab> { self.state.iter_all_tabs().map(|(_, t)| *t).collect() }
    /// The tab that has the focus in the dock (the active tab of the focused pane).
    pub fn focused_tab(&mut self) -> Option<DockTab> { self.state.find_active_focused().map(|(_, t)| *t) }
    pub fn contains(&self, t: &DockTab) -> bool { self.state.find_tab(t).is_some() }
    /// Open a tab (no duplicate). Errors, SQL and the panels go under the grid; the AI assistant goes to its right.
    pub fn open(&mut self, t: DockTab) {
        if let Some(path) = self.state.find_tab(&t) { let _ = self.state.set_active_tab(path); return }
        let tree = self.state.main_surface_mut();
        match t {
            DockTab::Grid => {}
            DockTab::Ai => { tree.split_right(NodeIndex::root(), 0.72, vec![t]); }
            _ => {
                // join an existing bottom tab group when there is one, else split below the grid
                let bottom = self.state.iter_all_tabs().find(|(_, x)| !matches!(x, DockTab::Grid | DockTab::Ai)).map(|(p, _)| p);
                match bottom {
                    Some(p) => { self.state.set_focused_node_and_surface(p.node_path()); self.state.push_to_focused_leaf(t); self.order_bottom(t) }
                    None => { self.state.main_surface_mut().split_below(NodeIndex::root(), 0.5, vec![t]); }
                }
            }
        }
    }
    /// Redesign B+C (ADR 0032): the bottom strip reads SQL, Problems, Stats, Compare, then the other panels (opening order); `t` stays active.
    fn order_bottom(&mut self, t: DockTab) {
        let rank = |x: &DockTab| match x { DockTab::Sql => 0, DockTab::Errors => 1, DockTab::Panel("stats") => 2, DockTab::Panel("diff") => 3, _ => 4 };
        for node in self.state.main_surface_mut().iter_mut() {
            let Some(tabs) = node.tabs_mut() else { continue };
            if !tabs.contains(&t) { continue }
            tabs.sort_by_key(rank);
            let i = tabs.iter().position(|x| *x == t).unwrap_or(0);
            if let egui_dock::Node::Leaf(leaf) = node { let _ = leaf.set_active_tab(i); }
        }
    }
    pub fn close(&mut self, t: &DockTab) {
        if *t == DockTab::Grid { return }
        if let Some(p) = self.state.find_tab(t) { self.state.remove_tab(p); }
    }
    pub fn toggle(&mut self, t: DockTab) { if self.contains(&t) { self.close(&t) } else { self.open(t) } }
    /// Make the dock follow the app flag; returns the flag.
    pub fn sync(&mut self, t: &DockTab, want: bool) -> bool {
        match (want, self.contains(t)) { (true, false) => self.open(*t), (false, true) => self.close(t), _ => {} }
        want
    }
    /// After the dock was shown: a flag that is on but whose tab the user closed becomes off.
    pub fn sync_back(&self, t: &DockTab, flag: bool) -> bool { flag && self.contains(t) }
    /// The dock's own tab bar only shows when something besides the grid is docked: the file name is already in the app's tab row (design/pass-1.md item 2).
    pub fn shows_tab_bar(&self) -> bool { self.state.iter_all_tabs().any(|(_, t)| *t != DockTab::Grid) }
    pub fn show<V: TabViewer<Tab = DockTab>>(&mut self, ui: &mut egui::Ui, viewer: &mut V) {
        let mut style = Style::from_egui(ui.style().as_ref());
        // redesign B+C (ADR 0032): the bottom group is a flat tab strip (36 px) on the panel background, active tab in fg and strong, others muted
        let dark = ui.visuals().dark_mode;
        let p = crate::theme::Palette::of(if dark { crate::keymap::Theme::Dark } else { crate::keymap::Theme::Light });
        style.tab_bar.height = crate::theme::layout::BOTTOM_TAB_H;
        style.tab_bar.bg_fill = p.bottom_bg; style.tab_bar.hline_color = p.border_subtle; style.tab_bar.corner_radius = egui::CornerRadius::ZERO;
        for (s, fg) in [(&mut style.tab.active, p.text), (&mut style.tab.focused, p.text), (&mut style.tab.active_with_kb_focus, p.text), (&mut style.tab.focused_with_kb_focus, p.text), (&mut style.tab.inactive, p.dim), (&mut style.tab.inactive_with_kb_focus, p.dim), (&mut style.tab.hovered, p.text)] {
            s.bg_fill = p.bottom_bg; s.outline_color = egui::Color32::TRANSPARENT; s.text_color = fg; s.corner_radius = egui::CornerRadius::ZERO;
        }
        style.tab.tab_body.bg_fill = p.bottom_bg; style.tab.tab_body.stroke = egui::Stroke::NONE;
        style.tab.hline_below_active_tab_name = true;
        style.separator.color_idle = p.border_subtle;
        if !self.shows_tab_bar() { style.tab_bar.height = 0.0; style.tab_bar.hline_color = egui::Color32::TRANSPARENT; style.tab_bar.inner_margin = egui::Margin::ZERO }
        // the grid's own leaf never shows a tab bar: the file tabs above already name it (only the bottom strip has tabs)
        for node in self.state.main_surface_mut().iter_mut() {
            if node.is_leaf() { let only_grid = node.tabs().is_some_and(|t| t.iter().all(|x| *x == DockTab::Grid)); node.set_tab_bar_hidden(only_grid) }
        }
        style.tab.tab_body.hidden_tab_bar_drag_height = Some(0.0);
        style.buttons.show_tab_bar_color = egui::Color32::TRANSPARENT; style.buttons.show_tab_bar_active_color = egui::Color32::TRANSPARENT; style.buttons.show_tab_bar_size = 0.0;
        DockArea::new(&mut self.state).style(style).show_close_buttons(true).show_leaf_collapse_buttons(false).show_leaf_close_all_buttons(false).hidable_tab_bars(true).show_inside(ui, viewer);
    }
}

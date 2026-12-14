//! Bottom SQL panel (feature `sql`): editor with shared completion popup, Run (Cmd+Enter) / Cancel, paged results.
//! Never auto-runs, never auto-applies a completion; the UI thread never waits on DuckDB.
use crate::completion::{CandKind, Candidate, Completion, CompletionCtx, CompletionSource};
use crate::model::Doc;
use crate::sql_session::{table_name, SqlSession, SqlState, SqlTable};
use crate::theme::Palette;
use csvedit_query::completion::{Catalog, Engine, Kind, Schema, TableInfo};
use csvedit_query::Db;
use eframe::egui::{self, Key, Modifiers, RichText};
use std::sync::{Arc, OnceLock};

const ROW_H: f32 = 20.0;
const PAGE: usize = 200;
/// Tables above this many rows are listed without column statistics for completion (the stats pass is O(file)).
const STATS_MAX_ROWS: usize = 2_000_000;

struct SqlSource { tables: Vec<SqlTable>, db: Db, engine: OnceLock<Option<Engine>> }
impl SqlSource {
    fn engine(&self) -> Option<&Engine> {
        self.engine.get_or_init(|| {
            let infos = self.tables.iter().map(|t| {
                let g = t.table.read().unwrap();
                if g.nrows() > STATS_MAX_ROWS { TableInfo { name: t.name.clone(), columns: vec![], invalid: Some("trop volumineux pour la complétion des colonnes".into()) } } else { TableInfo::from_table(&t.name, &g, 2000) }
            }).collect();
            let cat = Catalog::from_db(&self.db).ok()?;
            Some(Engine::new(Schema { tables: infos, version: 0 }, cat))
        }).as_ref()
    }
}
impl CompletionSource for SqlSource {
    fn complete(&self, ctx: &CompletionCtx) -> Vec<Candidate> {
        let Some(e) = self.engine() else { return vec![] };
        let c = e.complete(&ctx.text, ctx.cursor);
        c.items.into_iter().filter(|i| i.disabled.is_none()).take(50).map(|i| Candidate {
            kind: match i.kind { Kind::Table => CandKind::Table, Kind::Column => CandKind::Column, Kind::Function => CandKind::Function, Kind::Keyword | Kind::Operator | Kind::Type => CandKind::Keyword, Kind::Snippet | Kind::History => CandKind::Snippet, Kind::Value => CandKind::Value },
            label: i.label, insert: i.insert, detail: i.detail, replace: Some(c.replace),
        }).collect()
    }
}

/// A result column is shown right-aligned when every non-NULL value of the loaded page parses as a number (the text itself is never reformatted).
pub fn column_is_numeric(rows: &[Vec<Option<String>>], j: usize) -> bool {
    let mut seen = false;
    for v in rows.iter().filter_map(|r| r.get(j)).flatten() {
        if v.trim().is_empty() || v.trim().parse::<f64>().is_err() { return false }
        seen = true;
    }
    seen
}

pub struct SqlPanel {
    session: SqlSession,
    pub text: String,
    cmp: Option<Completion>,
    cmp_nav: bool,
    last_req: (String, usize),
    versions: Vec<u64>,
    page: (usize, Vec<Vec<Option<String>>>),
    note: String,
    /// Test / screenshot hook (CSVEDIT_SCRIPT `sql:` and `sqledit:`): text to put in the editor, run it or only focus the editor.
    script: Option<(String, bool)>, focus_frames: u8,
}

impl SqlPanel {
    pub fn script(&mut self, text: String, run: bool) { self.script = Some((text, run)) }
    pub fn new() -> Result<SqlPanel, String> {
        Ok(SqlPanel { session: SqlSession::new().map_err(|e| e.to_string())?, text: "SELECT * FROM ".into(), cmp: None, cmp_nav: false, last_req: (String::new(), 0), versions: vec![], page: (0, vec![]), note: String::new(), script: None, focus_frames: 0 })
    }
    fn tables(docs: &[&Doc]) -> Vec<SqlTable> {
        let mut used: Vec<String> = vec![];
        docs.iter().map(|d| {
            let stem = d.path().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let mut name = table_name(&stem);
            let base = name.clone();
            let mut k = 2;
            while used.contains(&name) { name = format!("{base}_{k}"); k += 1 }
            used.push(name.clone());
            SqlTable { name, table: d.table_arc(), path: d.path().map(|p| p.to_path_buf()), version: d.version }
        }).collect()
    }
    /// Panel content (hosted by the dock): the session poll, the editor, the completion popup and the results.
    pub fn body(&mut self, ui: &mut egui::Ui, pal: &Palette, docs: &[&Doc]) {
        let ctx = &ui.ctx().clone();
        self.session.poll();
        if self.session.is_running() { ctx.request_repaint_after(std::time::Duration::from_millis(60)) }
        let tables = Self::tables(docs);
        let vers: Vec<u64> = tables.iter().map(|t| t.version).collect();
        if vers != self.versions || self.cmp.is_none() {
            self.versions = vers;
            self.cmp = Some(Completion::new(Arc::new(SqlSource { tables: tables.clone(), db: self.session.db().clone(), engine: OnceLock::new() })));
        }
        if let Some(c) = self.cmp.as_mut() { if c.poll() { ctx.request_repaint() } else if c.is_pending() { ctx.request_repaint_after(std::time::Duration::from_millis(8)) } }
        let eid = egui::Id::new("sql_editor");
        if let Some((t, run)) = self.script.take() {
            self.text = t;
            if run { if let Err(e) = self.session.run(&self.text, tables.clone()) { self.note = e } else { self.note.clear(); self.page = (0, vec![]) } } else { self.focus_frames = 5 }
        }
        if self.focus_frames > 0 { self.focus_frames -= 1; ctx.memory_mut(|m| m.request_focus(eid)); ctx.request_repaint() }
        let popup = self.cmp.as_ref().is_some_and(|c| !c.items().is_empty());
        let (run, tab, esc, down, up) = ctx.input_mut(|i| (
            i.consume_key(Modifiers::COMMAND, Key::Enter),
            popup && i.consume_key(Modifiers::NONE, Key::Tab),
            popup && i.consume_key(Modifiers::NONE, Key::Escape),
            popup && i.consume_key(Modifiers::NONE, Key::ArrowDown),
            popup && i.consume_key(Modifiers::NONE, Key::ArrowUp),
        ));
        if let Some(c) = self.cmp.as_mut() {
            if down { c.next(); self.cmp_nav = true }
            if up { c.prev(); self.cmp_nav = true }
            if esc { c.dismiss() }
        }
        let mut accepted = false;
        if tab { if let Some(e) = self.cmp.as_mut().and_then(|c| c.accept()) { self.text = e.apply(&self.text); accepted = true; let idx = self.text[..e.start + e.text.len()].chars().count(); let mut st = egui::TextEdit::load_state(ctx, eid).unwrap_or_default(); st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(idx)))); st.store(ctx, eid) } }
        if run && !self.session.is_running() {
            if let Err(e) = self.session.run(&self.text, tables) { self.note = e } else { self.note.clear(); self.page = (0, vec![]) }
        }
        {
            ui.horizontal(|ui| {
                ui.label(RichText::new("SQL").strong().color(pal.cursor));
                if self.session.is_running() { if ui.button("Annuler").clicked() { self.session.cancel() } ui.spinner(); }
                else if ui.button("Exécuter  ⌘↵").clicked() { if let Err(e) = self.session.run(&self.text, Self::tables(docs)) { self.note = e } else { self.page = (0, vec![]) } }
                ui.label(RichText::new(docs.is_empty().then(|| "ouvrez un fichier".to_string()).unwrap_or_else(|| Self::tables(docs).iter().map(|t| t.name.clone()).collect::<Vec<_>>().join(", "))).small().color(pal.dim));
            });
            let te = egui::TextEdit::multiline(&mut self.text).id(eid).code_editor().desired_rows(4).desired_width(f32::INFINITY);
            let out = te.show(ui);
            let cur = out.cursor_range.map_or(self.text.chars().count(), |c| c.primary.index.into());
            let byte = self.text.char_indices().nth(cur).map_or(self.text.len(), |(b, _)| b);
            if !accepted && (out.response.changed() || (self.text.clone(), byte) != self.last_req) && out.response.has_focus() {
                self.last_req = (self.text.clone(), byte);
                self.cmp_nav = false;
                if let Some(c) = self.cmp.as_mut() { if self.text.trim().is_empty() { c.dismiss() } else { c.request(&self.text, byte, None) } }
            }
            if let Some(c) = self.cmp.as_ref().filter(|c| !c.items().is_empty() && out.response.has_focus()) {
                let sel = c.selected();
                let at = out.galley_pos + out.galley.pos_from_cursor(out.galley.end()).left_bottom().to_vec2();
                egui::Area::new(egui::Id::new("sql_cmp")).order(egui::Order::Tooltip).fixed_pos(at.min(ui.max_rect().right_bottom() - egui::vec2(300.0, 160.0))).show(ctx, |ui| {
                    egui::Frame::NONE.fill(pal.bg).stroke(egui::Stroke::new(1.0, pal.dim)).inner_margin(2.0).show(ui, |ui| {
                        for (i, it) in c.items().iter().take(8).enumerate() {
                            let tag = match it.kind { CandKind::Table => "tbl", CandKind::Column => "col", CandKind::Function => "fn ", CandKind::Keyword => "kw ", CandKind::Value => "val", CandKind::Snippet => "snp" };
                            ui.selectable_label(i == sel, RichText::new(format!("{tag} {}  {}", it.label, it.detail)).monospace());
                        }
                        ui.label(RichText::new("Tab accepter · Échap fermer · ↑↓").small().color(pal.dim));
                    });
                });
            }
            if !self.note.is_empty() { ui.colored_label(egui::Color32::LIGHT_RED, &self.note); }
            ui.separator();
            self.ui_results(ui, pal);
        }
    }
    fn ui_results(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        match self.session.state() {
            SqlState::Idle => { ui.label(RichText::new("Écrivez une requête SELECT puis ⌘↵. Rien ne s'exécute tout seul.").color(pal.dim)); }
            SqlState::Running => { ui.label("Requête en cours…"); }
            SqlState::Cancelled => { ui.label("Requête annulée."); }
            SqlState::Failed(m) => { ui.colored_label(egui::Color32::LIGHT_RED, m.as_str()); }
            SqlState::Done { columns, total } => {
                let (columns, total) = (columns.clone(), *total);
                ui.label(RichText::new(format!("{} lignes × {} colonnes", crate::i18n::fr_int(total as u64), columns.len())).small().color(pal.dim));
                let num: Vec<bool> = (0..columns.len()).map(|j| column_is_numeric(&self.page.1, j)).collect();
                let cell = |ui: &mut egui::Ui, right: bool, l: egui::Label| { let lay = if right { egui::Layout::right_to_left(egui::Align::Center) } else { egui::Layout::left_to_right(egui::Align::Center) }; ui.allocate_ui_with_layout(egui::vec2(120.0, ROW_H), lay, |ui| { ui.set_min_size(egui::vec2(120.0, ROW_H)); ui.add(l.truncate()) }); };
                ui.horizontal(|ui| { for (j, c) in columns.iter().enumerate() { cell(ui, num[j], egui::Label::new(RichText::new(c).strong())); } });
                egui::ScrollArea::both().auto_shrink(false).show_rows(ui, ROW_H, total, |ui, range| {
                    if range.start < self.page.0 || range.end > self.page.0 + self.page.1.len() {
                        let start = range.start.saturating_sub(PAGE / 4);
                        if let Ok(p) = self.session.page(start, PAGE) { self.page = (start, p) }
                    }
                    for i in range {
                        ui.horizontal(|ui| {
                            let row = i.checked_sub(self.page.0).and_then(|k| self.page.1.get(k));
                            for j in 0..columns.len() {
                                let v = row.and_then(|r| r.get(j));
                                let txt = match v { Some(Some(s)) => RichText::new(s.replace('\n', "↵")).monospace(), Some(None) => RichText::new("NULL").weak().italics(), None => RichText::new("…").weak() };
                                cell(ui, num[j], egui::Label::new(txt));
                            }
                        });
                    }
                });
            }
        }
    }
}

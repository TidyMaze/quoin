//! Find & replace panel (design/search.md section 3): the preview lists every change, the owner can exclude cells, Apply is ONE undo step.
//! Plain state machine over `csvedit_core::Table` (no egui in the logic); `ReplacePanel` below draws it.
use super::job::Job;
use csvedit_core::{ReplaceScope, Table};
use regex::Regex;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, RwLock};

/// Table rows (header included, as `Table::get` takes them) and table columns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope { All, Column(usize), Selection { rows: (usize, usize), cols: Vec<usize> } }

#[derive(Clone, Debug)]
pub struct ReplaceParams {
    pub find: String,
    pub repl: String,
    /// false = the pattern is literal and `$` in the replacement is a plain dollar.
    pub regex: bool,
    pub match_case: bool,
    pub whole_cell: bool,
    pub scope: Scope,
    /// Only these table rows (ascending), e.g. the rows a filter shows. None = every row.
    pub rows: Option<Vec<usize>>,
}
impl ReplaceParams {
    pub fn new(find: &str, repl: &str) -> ReplaceParams { ReplaceParams { find: find.into(), repl: repl.into(), regex: true, match_case: true, whole_cell: false, scope: Scope::All, rows: None } }

    fn template(&self) -> String { if self.regex { self.repl.clone() } else { self.repl.replace('$', "$$") } }

    /// The compiled pattern, or the inline error (bad regex, empty pattern, or a `$N` / `${name}` that names no group).
    pub fn compile(&self) -> Result<Regex, String> { self.compile_pair().map(|x| x.0) }
    fn compile_pair(&self) -> Result<(Regex, String), String> {
        if self.find.is_empty() { return Err("empty pattern".into()) }
        let mut pat = if self.regex { self.find.clone() } else { regex::escape(&self.find) };
        if self.whole_cell { pat = format!("^(?:{pat})$") }
        if !self.match_case { pat = format!("(?i){pat}") }
        let re = Regex::new(&pat).map_err(|e| e.to_string().lines().last().unwrap_or("bad regex").trim().to_string())?;
        let tpl = self.template();
        check_groups(&re, &tpl)?;
        Ok((re, tpl))
    }
}

fn check_groups(re: &Regex, tpl: &str) -> Result<(), String> {
    let b = tpl.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'$' { i += 1; continue }
        if b.get(i + 1) == Some(&b'$') { i += 2; continue }
        let (name, next) = if b.get(i + 1) == Some(&b'{') {
            match tpl[i + 2..].find('}') { Some(e) => (&tpl[i + 2..i + 2 + e], i + 3 + e), None => return Err("replacement: `${` is not closed".into()) }
        } else {
            let mut j = i + 1;
            while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_') { j += 1 }
            (&tpl[i + 1..j], j)
        };
        if !name.is_empty() {
            if let Ok(n) = name.parse::<usize>() {
                if n >= re.captures_len() { return Err(format!("group {n} does not exist")) }
            } else if !re.capture_names().flatten().any(|x| x == name) { return Err(format!("group {name} does not exist")) }
        }
        i = next.max(i + 1);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Warn { WillBeQuoted, EmptiesCell }

#[derive(Clone, Debug)]
pub struct Entry { pub row: usize, pub col: usize, pub before: String, pub after: String, pub hits: usize, pub included: bool, pub warns: Vec<Warn> }

#[derive(Clone, Debug, Default)]
pub struct Preview { pub entries: Vec<Entry>, /// More cells would change than `entries` lists.
    pub truncated: bool }

fn rows_of(p: &ReplaceParams) -> Option<Vec<usize>> {
    let restrict = p.rows.as_deref();
    match &p.scope {
        Scope::Selection { rows: (a, b), .. } => Some(match restrict { Some(r) => r.iter().copied().filter(|x| x >= a && x <= b).collect(), None => (*a..=*b).collect() }),
        _ => restrict.map(|r| r.to_vec()),
    }
}

/// The first `limit` changes in file order (lazy: stops at the limit and says `truncated`). Cancellable.
pub fn compute_preview(t: &Table, p: &ReplaceParams, limit: usize, cancel: &AtomicBool) -> Result<Preview, String> {
    let (re, tpl) = p.compile_pair()?;
    let rows = rows_of(p);
    let col = match &p.scope { Scope::Column(c) => Some(*c), _ => None };
    let keep: Option<&[usize]> = match &p.scope { Scope::Selection { cols, .. } => Some(cols), _ => None };
    let delim = t.dialect().delim as char;
    let mut out = Preview::default();
    let scope = ReplaceScope { col, rows: rows.as_deref(), from_row: 0 };
    for (n, r) in t.replace_preview(&re, &tpl, scope).enumerate() {
        if n % 256 == 0 && cancel.load(std::sync::atomic::Ordering::Relaxed) { return Err("cancelled".into()) }
        if keep.is_some_and(|k| !k.contains(&r.col)) { continue }
        if out.entries.len() >= limit { out.truncated = true; break }
        let mut warns = vec![];
        if r.after.contains(delim) || r.after.contains('\n') || r.after.contains('\r') || r.after.contains('"') { warns.push(Warn::WillBeQuoted) }
        if r.after.is_empty() { warns.push(Warn::EmptiesCell) }
        let hits = re.find_iter(&r.before).count();
        out.entries.push(Entry { row: r.row, col: r.col, before: r.before, after: r.after, hits, included: true, warns });
    }
    Ok(out)
}

pub struct ReplaceState { pub params: ReplaceParams, preview: Option<Preview>, stale: bool }
impl ReplaceState {
    pub fn new(params: ReplaceParams) -> ReplaceState { ReplaceState { params, preview: None, stale: false } }
    pub fn set_preview(&mut self, p: Preview) { self.preview = Some(p); self.stale = false }
    pub fn clear_preview(&mut self) { self.preview = None }
    pub fn has_preview(&self) -> bool { self.preview.is_some() }
    pub fn entries(&self) -> &[Entry] { self.preview.as_ref().map_or(&[], |p| &p.entries) }
    pub fn truncated(&self) -> bool { self.preview.as_ref().is_some_and(|p| p.truncated) }
    pub fn toggle(&mut self, i: usize) { if let Some(e) = self.preview.as_mut().and_then(|p| p.entries.get_mut(i)) { e.included = !e.included } }
    pub fn set_all(&mut self, on: bool) { if let Some(p) = self.preview.as_mut() { for e in &mut p.entries { e.included = on } } }
    pub fn included_count(&self) -> usize { self.entries().iter().filter(|e| e.included).count() }
    /// The table was edited after the preview: Apply stays refused until it is recomputed.
    pub fn mark_stale(&mut self) { self.stale = true }
    pub fn is_stale(&self) -> bool { self.stale }
    /// Why Apply is disabled (shown as a tooltip), if it is.
    pub fn block_reason(&self, t: &Table) -> Option<String> {
        if t.is_read_only() { return Some(format!("Fix {} errors first (Errors panel)", t.error_count())) }
        if self.stale { return Some("File changed, recompute".into()) }
        if self.preview.is_none() { return Some("Preview first".into()) }
        None
    }
    /// ONE undo step. A cancelled or failed apply keeps what was already written, also as ONE undo step (the caller says so). With nothing excluded this is `replace_all` over the scope (any size, cancellable); with exclusions only the listed
    /// included cells are written, which needs the whole list: a truncated list with an exclusion is refused.
    pub fn apply(&mut self, t: &mut Table, cancel: &AtomicBool) -> Result<usize, String> {
        if t.is_read_only() { return Err(format!("read-only: fix {} errors first", t.error_count())) }
        if self.stale { return Err("stale preview: recompute first".into()) }
        let Some(pv) = self.preview.as_ref() else { return Err("no preview: preview first".into()) };
        let (re, tpl) = self.params.compile_pair()?;
        let excluded = pv.entries.iter().any(|e| !e.included);
        if excluded {
            if pv.truncated { return Err("too many changes to exclude individually: narrow the scope".into()) }
            let list: Vec<&Entry> = pv.entries.iter().filter(|e| e.included).collect();
            let mut res = Ok(0);
            t.group(|t| {
                for (i, e) in list.iter().enumerate() {
                    if i % 256 == 0 && cancel.load(std::sync::atomic::Ordering::Relaxed) { res = Err("cancelled".to_string()); return }
                    if let Err(x) = t.set_value(e.row, e.col, &e.after) { res = Err(format!("{x:?}")); return }
                }
                res = Ok(list.len());
            });
            return res;
        }
        let rows = rows_of(&self.params);
        let cols: Vec<Option<usize>> = match &self.params.scope { Scope::Column(c) => vec![Some(*c)], Scope::Selection { cols, .. } => cols.iter().map(|c| Some(*c)).collect(), Scope::All => vec![None] };
        let mut total = 0;
        let mut res = Ok(());
        t.group(|t| {
            for col in &cols {
                match t.replace_all(&re, &tpl, ReplaceScope { col: *col, rows: rows.as_deref(), from_row: 0 }, cancel) {
                    Ok(n) => total += n,
                    Err(csvedit_core::EditError::Cancelled) => { res = Err("cancelled".into()); return }
                    Err(e) => { res = Err(format!("{e:?}")); return }
                }
            }
        });
        res.map(|_| total)
    }
}

pub fn spawn_preview(table: Arc<RwLock<Table>>, p: ReplaceParams, limit: usize) -> Job<Result<Preview, String>> {
    Job::spawn(move |cancel, _| { let g = table.read().map_err(|_| "table lock poisoned".to_string())?; compute_preview(&g, &p, limit, cancel) })
}
/// Takes the write lock for the duration of the apply; cancel through the job.
pub fn spawn_apply(table: Arc<RwLock<Table>>, mut st: ReplaceState) -> Job<Result<usize, String>> {
    Job::spawn(move |cancel, _| { let mut g = table.write().map_err(|_| "table lock poisoned".to_string())?; st.apply(&mut g, cancel) })
}

/// Which wording the Apply button takes: with a truncated list and no exclusion the run replaces the whole scope, so the listed count is only a floor.
pub fn apply_label_key(truncated: bool, nothing_excluded: bool) -> &'static str { if truncated && nothing_excluded { "replace.apply_all" } else { "replace.apply" } }

// ---------- the panel ----------
use super::{Panel, PanelEvent};
use crate::panels::i18n_panels::tf;
use crate::model::Doc;
use crate::panels::i18n_panels::tp;
use crate::theme::Palette;
use eframe::egui::{self, RichText};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopePick { File, Column, Selection }

/// The scope and the visible rows the document's state maps to (view coordinates -> table rows and columns).
pub fn scope_of(doc: &Doc, pick: ScopePick, include_hidden: bool) -> (Scope, Option<Vec<usize>>) {
    let rows = (doc.filter_active().is_some() && !include_hidden).then(|| (0..doc.nrows()).map(|i| doc.trow(i)).collect::<Vec<_>>());
    let scope = match pick {
        ScopePick::File => Scope::All,
        ScopePick::Column => Scope::Column(doc.tcol(doc.cursor().1)),
        ScopePick::Selection => {
            let ((r0, c0), (r1, c1)) = doc.selection();
            Scope::Selection { rows: (doc.trow(r0), doc.trow(r1)), cols: (c0..=c1).map(|j| doc.tcol(j)).collect() }
        }
    };
    (scope, rows)
}

pub struct ReplacePanel {
    st: ReplaceState, pick: ScopePick, include_hidden: bool,
    pv: Option<Job<Result<Preview, String>>>, ap: Option<Job<Result<usize, String>>>,
    err: Option<String>, note: Option<String>, names: Vec<String>, version: Option<u64>,
}
impl Default for ReplacePanel { fn default() -> Self { ReplacePanel::new() } }
impl ReplacePanel {
    pub fn new() -> ReplacePanel { ReplacePanel { st: ReplaceState::new(ReplaceParams::new("", "")), pick: ScopePick::File, include_hidden: false, pv: None, ap: None, err: None, note: None, names: vec![], version: None } }
    pub fn state(&self) -> &ReplaceState { &self.st }
    /// Fill the two inputs (shortcuts, tests).
    pub fn prefill(&mut self, find: &str, repl: &str) { self.st.params.find = find.into(); self.st.params.repl = repl.into(); self.st.clear_preview() }
    /// What the "Aperçu" button does: compute the preview of the current inputs on a worker.
    pub fn start_preview(&mut self, doc: &Doc) {
        let (scope, rows) = scope_of(doc, self.pick, self.include_hidden);
        self.st.params.scope = scope;
        self.st.params.rows = rows;
        self.names = doc.table().header_names();
        self.version = Some(doc.data_version);
        self.note = None;
        self.pv = Some(spawn_preview(doc.table_arc(), self.st.params.clone(), 5000));
    }
    fn poll(&mut self, ev: &mut Vec<PanelEvent>) {
        if let Some(r) = self.pv.as_mut().and_then(|j| j.try_take()) {
            self.pv = None;
            match r { Ok(p) => { self.st.set_preview(p); self.err = None } Err(e) => if e != "cancelled" { self.err = Some(e) } }
        }
        if let Some(r) = self.ap.as_mut().and_then(|j| j.try_take()) {
            self.ap = None;
            self.st.clear_preview();
            match r {
                Ok(n) => { self.note = Some(tf("replace.done", &[("n", crate::i18n::fr_int(n as u64))])); ev.push(PanelEvent::Edited(n)) }
                Err(e) if e == "cancelled" => { self.note = Some(tp("replace.cancelled").to_string()); ev.push(PanelEvent::Edited(1)) }
                Err(e) => self.err = Some(e),
            }
        }
    }
}
impl Panel for ReplacePanel {
    fn id(&self) -> &'static str { "replace" }
    fn title(&self) -> String { tp("replace.title").to_string() }
    fn busy(&self) -> bool { self.pv.is_some() || self.ap.is_some() }
    fn cancel(&mut self) { if let Some(j) = &self.pv { j.cancel() } if let Some(j) = &self.ap { j.cancel() } }
    fn ui(&mut self, ui: &mut egui::Ui, p: &Palette, doc: Option<&mut Doc>) -> Vec<PanelEvent> {
        let mut ev = vec![];
        let Some(doc) = doc else { ui.label(RichText::new(tp("panel.no_file")).color(p.dim)); return ev };
        self.poll(&mut ev);
        if self.busy() { ui.ctx().request_repaint_after(std::time::Duration::from_millis(60)) }
        if self.version.is_some_and(|v| v != doc.data_version) && self.st.has_preview() && self.ap.is_none() { self.st.mark_stale() }
        let mut changed = false;
        egui::Grid::new("replace_inputs").num_columns(2).show(ui, |ui| {
            let l = ui.label(tp("replace.find"));
            changed |= ui.add(egui::TextEdit::singleline(&mut self.st.params.find).desired_width(260.0).font(egui::TextStyle::Monospace)).labelled_by(l.id).changed();
            ui.end_row();
            let l = ui.label(tp("replace.with"));
            changed |= ui.add(egui::TextEdit::singleline(&mut self.st.params.repl).desired_width(260.0).font(egui::TextStyle::Monospace).hint_text("$1, ${nom}")).labelled_by(l.id).changed();
            ui.end_row();
        });
        ui.horizontal_wrapped(|ui| {
            changed |= crate::theme::check(ui, &mut self.st.params.regex, tp("replace.regex")).changed();
            changed |= crate::theme::check(ui, &mut self.st.params.match_case, tp("replace.case")).changed();
            changed |= crate::theme::check(ui, &mut self.st.params.whole_cell, tp("replace.whole")).changed();
        });
        ui.horizontal(|ui| {
            ui.label(tp("replace.scope"));
            for (k, key) in [(ScopePick::File, "replace.scope.file"), (ScopePick::Column, "replace.scope.column"), (ScopePick::Selection, "replace.scope.selection")] {
                changed |= ui.selectable_value(&mut self.pick, k, tp(key)).changed();
            }
        });
        if doc.filter_active().is_some() { changed |= crate::theme::check(ui, &mut self.include_hidden, tp("replace.hidden")).changed() }
        if changed { self.st.clear_preview() }
        let compiled = self.st.params.compile();
        if let Err(e) = &compiled { if !self.st.params.find.is_empty() { ui.colored_label(p.error, format!("! {e}")); } }
        let block = doc.is_read_only().then(|| tf("replace.readonly", &[("n", crate::i18n::fr_int(doc.error_count() as u64))]));
        let indexing = doc.is_indexing();
        if let Some(n) = super::job::indexing_note(indexing, super::job::index_pct(doc)) { ui.colored_label(p.warn, n); }
        let block = block.or_else(|| super::job::indexing_block_reason(indexing));
        ui.horizontal(|ui| {
            let can = compiled.is_ok() && self.pv.is_none() && self.ap.is_none() && (block.is_none() || indexing && !doc.is_read_only());
            let mut b = ui.add_enabled(can, crate::theme::button_if(!self.st.has_preview(), tp("replace.preview"), p));
            if let Some(r) = block.as_ref().filter(|_| !indexing) { b = b.on_disabled_hover_text(r.as_str()) }
            if b.clicked() { self.start_preview(doc) }
            if self.st.has_preview() && self.pv.is_none() {
                // Apply sits next to Preview, never below a long list
                let reason = block.clone().or_else(|| self.st.block_reason(&doc.table()));
                let nothing_excluded = self.st.included_count() == self.st.entries().len();
                let label = tf(apply_label_key(self.st.truncated(), nothing_excluded), &[("n", crate::i18n::fr_int(self.st.included_count() as u64))]);
                let mut b = ui.add_enabled(reason.is_none() && self.ap.is_none() && self.st.included_count() > 0, crate::theme::primary(label, p));
                if let Some(r) = &reason { b = b.on_disabled_hover_text(r.as_str()) }
                if b.clicked() { let params = self.st.params.clone(); let st = std::mem::replace(&mut self.st, ReplaceState::new(params)); self.ap = Some(spawn_apply(doc.table_arc(), st)) }
                if ui.button(tp("replace.cancel")).clicked() { self.st.clear_preview() }
            }
            if self.pv.is_some() || self.ap.is_some() {
                ui.spinner();
                let pct = self.ap.as_ref().or(None).map_or(0.0, |j| j.pct());
                if pct > 0.0 { ui.label(format!("{:.0} %", pct * 100.0)); }
                if ui.button(tp("job.cancel")).clicked() { self.cancel() }
            }
        });
        if let Some(e) = &self.err { ui.colored_label(p.error, e); }
        if let Some(n) = &self.note { ui.label(RichText::new(n).color(p.ok)); }
        if !self.st.has_preview() { return ev }
        ui.separator();
        if self.st.is_stale() { ui.colored_label(p.warn, format!("! {}", tp("replace.stale"))); }
        let total = self.st.entries().len();
        ui.label(RichText::new(tf("replace.summary", &[("n", crate::i18n::fr_int(self.st.included_count() as u64)), ("t", format!("{}{}", crate::i18n::fr_int(total as u64), if self.st.truncated() { "+" } else { "" }))])).strong());
        if self.st.truncated() { ui.label(RichText::new(tp("replace.truncated")).small().color(p.dim)); }
        let mut toggle = None;
        egui::ScrollArea::vertical().max_height(240.0).auto_shrink([false, true]).show_rows(ui, 22.0, total, |ui, range| {
            for i in range {
                let e = &self.st.entries()[i];
                ui.horizontal(|ui| {
                    let mut inc = e.included;
                    if crate::theme::check(ui, &mut inc, format!("{} · {}", e.row, self.names.get(e.col).map_or("?", |s| s.as_str()))).changed() { toggle = Some(i) }
                    ui.label(RichText::new(&e.before).monospace().strikethrough().color(p.error));
                    ui.label("->");
                    ui.label(RichText::new(&e.after).monospace().color(p.ok));
                    if e.hits > 1 { ui.label(RichText::new(tf("replace.hits", &[("n", crate::i18n::fr_int(e.hits as u64))])).small().color(p.dim)); }
                    for w in &e.warns { ui.label(RichText::new(match w { Warn::WillBeQuoted => tp("replace.warn.quote"), Warn::EmptiesCell => tp("replace.warn.empty") }).small().color(p.warn)); }
                });
            }
        });
        if let Some(i) = toggle { self.st.toggle(i) }
        ev
    }
}

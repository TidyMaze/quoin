//! Column typing (design/types-stats.md sections 3-4): the override draft, the per-file type store (sidecar), the type-error list
//! with jump, and the unique-key declaration. Types never change a cell and never make the table read-only.
use super::job::Job;
use quoin_core::{ColType, DateFmt, EditError, NumLocale, Sidecar, SidecarError, Stop, Table, TypeError, TypeSpec};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, RwLock};

// ---------- override draft ----------
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice { Auto, Text, Int, Float, Date, Datetime, Bool, Enum }
impl Choice {
    pub const ALL: [Choice; 8] = [Choice::Auto, Choice::Text, Choice::Int, Choice::Float, Choice::Date, Choice::Datetime, Choice::Bool, Choice::Enum];
    pub fn ty(self) -> Option<ColType> {
        Some(match self { Choice::Auto => return None, Choice::Text => ColType::Text, Choice::Int => ColType::Int, Choice::Float => ColType::Float, Choice::Date => ColType::Date, Choice::Datetime => ColType::Datetime, Choice::Bool => ColType::Bool, Choice::Enum => ColType::Enum })
    }
    pub fn of(t: ColType) -> Choice { match t { ColType::Empty | ColType::Text => Choice::Text, ColType::Int => Choice::Int, ColType::Float => Choice::Float, ColType::Date => Choice::Date, ColType::Datetime => Choice::Datetime, ColType::Bool => Choice::Bool, ColType::Enum => Choice::Enum } }
    pub fn word(t: ColType) -> String { crate::panels::i18n_panels::tp(Choice::of(t).key()).to_lowercase() }
    pub fn key(self) -> &'static str { match self { Choice::Auto => "type.auto", Choice::Text => "type.text", Choice::Int => "type.int", Choice::Float => "type.float", Choice::Date => "type.date", Choice::Datetime => "type.datetime", Choice::Bool => "type.bool", Choice::Enum => "type.enum" } }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LocalePick { Plain, En, Fr, De, Custom { decimal: char, thousands: Option<char> } }
impl LocalePick {
    pub fn locale(&self) -> Result<NumLocale, String> {
        Ok(match self { LocalePick::Plain => NumLocale::PLAIN, LocalePick::En => NumLocale::EN, LocalePick::Fr => NumLocale::FR, LocalePick::De => NumLocale::DE, LocalePick::Custom { decimal, thousands } => NumLocale::new(*decimal, *thousands).map_err(|_| "decimal and thousands separators must differ".to_string())? })
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DatePick { Auto, Iso, Dmy, Mdy, Custom(String) }
impl DatePick {
    pub fn fmt(&self) -> Result<DateFmt, String> {
        Ok(match self { DatePick::Auto => DateFmt::Auto, DatePick::Iso => DateFmt::Iso, DatePick::Dmy => DateFmt::Dmy, DatePick::Mdy => DateFmt::Mdy,
            DatePick::Custom(p) if p.contains('%') => DateFmt::Custom(p.clone()), DatePick::Custom(_) => return Err("custom date format needs % fields (%Y %m %d %H %M %S)".into()) })
    }
}

/// What the owner is choosing in the popover; nothing is applied before `Apply`, Esc drops the draft.
#[derive(Clone, Debug)]
pub struct TypeDraft { pub column: String, pub choice: Choice, pub locale: LocalePick, pub date: DatePick, pub remember: bool,
    /// Detection found a date column whose day/month order is unknown: Apply needs a format.
    pub date_unresolved: bool }
impl TypeDraft {
    pub fn new(column: &str, choice: Choice) -> TypeDraft { TypeDraft { column: column.into(), choice, locale: LocalePick::Plain, date: DatePick::Auto, remember: true, date_unresolved: false } }
    /// From an existing override (or the detected type).
    pub fn from_spec(column: &str, s: &TypeSpec) -> TypeDraft {
        let locale = if s.locale == NumLocale::PLAIN { LocalePick::Plain } else if s.locale == NumLocale::EN { LocalePick::En } else if s.locale == NumLocale::FR { LocalePick::Fr } else if s.locale == NumLocale::DE { LocalePick::De } else { LocalePick::Custom { decimal: s.locale.decimal, thousands: s.locale.thousands } };
        let date = match &s.date { DateFmt::Auto => DatePick::Auto, DateFmt::Iso => DatePick::Iso, DateFmt::Dmy => DatePick::Dmy, DateFmt::Mdy => DatePick::Mdy, DateFmt::Custom(p) => DatePick::Custom(p.clone()) };
        TypeDraft { column: column.into(), choice: Choice::of(s.ty), locale, date, remember: true, date_unresolved: false }
    }
    /// The spec to apply, or why Apply is disabled. `Auto` has no spec (see `to_override`).
    pub fn validate(&self) -> Result<TypeSpec, String> {
        let ty = self.choice.ty().ok_or_else(|| "auto: no override".to_string())?;
        let locale = if matches!(ty, ColType::Int | ColType::Float) { self.locale.locale()? } else { NumLocale::PLAIN };
        let date = if matches!(ty, ColType::Date | ColType::Datetime) {
            let f = self.date.fmt()?;
            if f == DateFmt::Auto && self.date_unresolved { return Err("this date column needs a format (day/month order is ambiguous)".into()) }
            f
        } else { DateFmt::Auto };
        Ok(TypeSpec { ty, locale, date })
    }
    /// `Ok(None)` = Auto (clear the override).
    pub fn to_override(&self) -> Result<Option<TypeSpec>, String> { if self.choice == Choice::Auto { Ok(None) } else { self.validate().map(Some) } }
    /// "1 234,50" -> "1234.5" under the draft locale, for the popover preview line. None = does not parse.
    pub fn preview(&self, sample: &str) -> Option<String> {
        let l = self.locale.locale().ok()?;
        l.parse(sample).map(|f| format!("{f}"))
    }
}

/// Non-empty cells that do not parse under `spec` (exact, scans the whole column; progress + cancel).
pub fn count_type_errors(t: &Table, col: usize, spec: &TypeSpec, cancel: &AtomicBool, progress: &mut dyn FnMut(u64, u64)) -> Result<usize, Stop> {
    Ok(t.type_errors(col, spec, 0, cancel, progress)?.total)
}
pub fn spawn_count_type_errors(table: Arc<RwLock<Table>>, col: usize, spec: TypeSpec) -> Job<Result<usize, String>> {
    Job::spawn(move |cancel, prog| {
        let g = table.read().map_err(|_| "table lock poisoned".to_string())?;
        count_type_errors(&g, col, &spec, cancel, &mut |d, n| prog.set(d, n)).map_err(|e| e.to_string())
    })
}

// ---------- the per-file type store ----------
/// The last undo / redo of the store: which column, from which state to which (type, remembered).
#[derive(Clone, Debug)]
pub struct TypeMove { pub name: String, pub from: (Option<TypeSpec>, bool), pub to: (Option<TypeSpec>, bool), pub redo: bool }
#[derive(Clone, Debug, Default)]
pub struct TypeStore { pub last: Option<TypeMove>, specs: BTreeMap<String, TypeSpec>, remembered: BTreeMap<String, bool>, undo: Vec<(String, Option<TypeSpec>, bool, usize)>, redo: Vec<(String, Option<TypeSpec>, bool, usize)> }
impl TypeStore {
    pub fn get(&self, name: &str) -> Option<&TypeSpec> { self.specs.get(name) }
    /// The owner's type wins over any later detection.
    pub fn effective(&self, name: &str, detected: ColType) -> TypeSpec { self.specs.get(name).cloned().unwrap_or_else(|| TypeSpec::auto(detected)) }
    /// Set (`Some`) or clear (`None`) the override of a column: ONE undo step. `remember` = also written to the sidecar by `save_sidecar`.
    pub fn apply(&mut self, name: &str, spec: Option<TypeSpec>, remember: bool) { self.apply_at(name, spec, remember, 0) }
    /// Same, stamped with the depth of the table's undo history at that moment (see `Doc::undo`).
    pub fn apply_at(&mut self, name: &str, spec: Option<TypeSpec>, remember: bool, stamp: usize) {
        self.redo.clear();
        let prev = (name.to_string(), self.specs.get(name).cloned(), self.remembered.get(name).copied().unwrap_or(false), stamp);
        self.undo.push(prev);
        self.set(name, spec, remember);
    }
    fn set(&mut self, name: &str, spec: Option<TypeSpec>, remember: bool) {
        match spec { Some(s) => { self.specs.insert(name.into(), s); self.remembered.insert(name.into(), remember); } None => { self.specs.remove(name); self.remembered.insert(name.into(), remember); } }
    }
    /// Table-history depth the next undo / redo step was made at.
    pub fn undo_stamp(&self) -> Option<usize> { self.undo.last().map(|e| e.3) }
    pub fn redo_stamp(&self) -> Option<usize> { self.redo.last().map(|e| e.3) }
    pub fn undo(&mut self) -> bool {
        let Some((n, spec, rem, st)) = self.undo.pop() else { return false };
        let from = (self.specs.get(&n).cloned(), self.remembered.get(&n).copied().unwrap_or(false));
        self.redo.push((n.clone(), from.0.clone(), from.1, st));
        self.set(&n, spec.clone(), rem);
        self.last = Some(TypeMove { name: n, from, to: (spec, rem), redo: false });
        true
    }
    pub fn redo(&mut self) -> bool {
        let Some((n, spec, rem, st)) = self.redo.pop() else { return false };
        let from = (self.specs.get(&n).cloned(), self.remembered.get(&n).copied().unwrap_or(false));
        self.undo.push((n.clone(), from.0.clone(), from.1, st));
        self.set(&n, spec.clone(), rem);
        self.last = Some(TypeMove { name: n, from, to: (spec, rem), redo: true });
        true
    }
    pub fn can_undo(&self) -> bool { !self.undo.is_empty() }
    pub fn can_redo(&self) -> bool { !self.redo.is_empty() }
    /// Make the sidecar follow the last undo / redo: the entry of that column is written when the new state is remembered, and removed
    /// when the state left was remembered and the new one is not.
    pub fn sync_sidecar(&self, csv: &Path) -> Result<(), SidecarError> {
        let Some(m) = &self.last else { return Ok(()) };
        if !m.to.1 && !m.from.1 { return Ok(()) }
        let mut sc = Sidecar::load(csv)?.unwrap_or_default();
        match (&m.to.0, m.to.1) { (Some(s), true) => sc.set_type(&m.name, s), _ => sc.clear_type(&m.name) }
        sc.save(csv)
    }
    pub fn load_sidecar(csv: &Path) -> Result<TypeStore, SidecarError> {
        let mut st = TypeStore::default();
        if let Some(sc) = Sidecar::load(csv)? {
            for c in &sc.columns { if let Some(Ok(s)) = sc.type_of(&c.name) { st.specs.insert(c.name.clone(), s); st.remembered.insert(c.name.clone(), true); } }
        }
        Ok(st)
    }
    /// Writes the remembered overrides next to the CSV (atomic; the CSV is never opened for writing). Other sidecar fields are kept.
    /// A column set without `remember` is not written, and a remembered entry of the file that this session did not touch stays.
    pub fn save_sidecar(&self, csv: &Path) -> Result<(), SidecarError> {
        let mut sc = Sidecar::load(csv)?.unwrap_or_default();
        for (name, rem) in &self.remembered {
            if !rem { continue }
            match self.specs.get(name) { Some(s) => sc.set_type(name, s), None => sc.clear_type(name) }
        }
        sc.save(csv)
    }
}

// ---------- type errors ----------
#[derive(Clone, Debug)]
pub struct TypeErrorList { col: usize, expected: ColType, total: usize, items: Vec<TypeError>, pub selected: usize }
impl TypeErrorList {
    pub fn compute(t: &Table, col: usize, spec: &TypeSpec, limit: usize, cancel: &AtomicBool, progress: &mut dyn FnMut(u64, u64)) -> Result<TypeErrorList, Stop> {
        let e = t.type_errors(col, spec, limit, cancel, progress)?;
        Ok(TypeErrorList { col, expected: e.expected, total: e.total, items: e.first, selected: 0 })
    }
    pub fn col(&self) -> usize { self.col }
    pub fn total(&self) -> usize { self.total }
    pub fn items(&self) -> &[TypeError] { &self.items }
    pub fn complete(&self) -> bool { self.items.len() == self.total }
    /// Row of the next error strictly after `row` (wraps to the first). Table rows, as the jump target.
    pub fn next_after(&self, row: usize) -> Option<usize> { self.items.iter().find(|e| e.row > row).or(self.items.first()).map(|e| e.row) }
    pub fn prev_before(&self, row: usize) -> Option<usize> { self.items.iter().rev().find(|e| e.row < row).or(self.items.last()).map(|e| e.row) }
    pub fn copy_text(&self) -> String { self.items.iter().map(|e| format!("{}\t{}\texpected {}\n", e.row, e.value, self.expected.name())).collect() }
    /// A find/replace pattern when every error shares a non-numeric suffix (or prefix), e.g. `€$`. Never applied, only offered.
    pub fn suggest_pattern(&self) -> Option<String> {
        if self.items.is_empty() || !self.complete() { return None }
        let vals: Vec<&str> = self.items.iter().map(|e| e.value.trim()).collect();
        let mut suf = common_suffix(&vals);
        while suf.chars().next().is_some_and(|c| c.is_ascii_digit() || c == ',' || c == '.') { suf.remove(0); }
        if !suf.is_empty() { return Some(format!("{}$", regex::escape(&suf))) }
        let mut pre = common_prefix(&vals);
        while pre.chars().last().is_some_and(|c| c.is_ascii_digit() || c == ',' || c == '.') { pre.pop(); }
        if !pre.is_empty() { return Some(format!("^{}", regex::escape(&pre))) }
        None
    }
}
fn common_prefix(v: &[&str]) -> String {
    let mut p: String = v[0].to_string();
    for s in &v[1..] { while !s.starts_with(&p) { p.pop(); } }
    p
}
fn common_suffix(v: &[&str]) -> String {
    let mut p: String = v[0].to_string();
    for s in &v[1..] { while !s.ends_with(&p) { p.remove(0); } }
    p
}

// ---------- unique key ----------
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyProblem { Conflict { row: usize, other: usize }, UnknownColumn, NotReady, Other(String) }
impl KeyProblem {
    pub fn text(&self) -> String {
        match self {
            KeyProblem::Conflict { row, other } => crate::i18n::tf("err.kp_conflict", &[("row", row.to_string()), ("other", other.to_string())]),
            KeyProblem::UnknownColumn => crate::i18n::t("err.kp_unknown").into(),
            KeyProblem::NotReady => crate::i18n::t("err.kp_notready").into(),
            KeyProblem::Other(s) => s.clone(),
        }
    }
}
/// Declare (or with an empty list clear) the unique key. A refused declare changes nothing (core) and names the first duplicate.
pub fn declare_key(t: &mut Table, names: &[String]) -> Result<(), KeyProblem> {
    match t.set_unique_key_names(names) {
        Ok(()) => Ok(()),
        Err(e) => {
            Err(match e { EditError::KeyConflict { row, other } => KeyProblem::Conflict { row, other }, EditError::OutOfRange => KeyProblem::UnknownColumn, EditError::ReadOnly(_) => KeyProblem::NotReady, o => KeyProblem::Other(o.to_string()) })
        }
    }
}
/// The French message of an edit refused by the key, for the cell editor; None for other errors.
pub fn key_edit_message(e: &EditError) -> Option<String> {
    match e { EditError::KeyConflict { row, other } => Some(crate::i18n::tf("err.key_edit", &[("row", row.to_string()), ("other", other.to_string())])), _ => None }
}
pub fn save_key_to_sidecar(csv: &Path, names: &[String]) -> Result<(), SidecarError> {
    let mut sc = Sidecar::load(csv)?.unwrap_or_default();
    sc.unique_key = names.to_vec();
    sc.save(csv)
}
/// A declare scans the file (26 s on 10 GB): run it on a worker under the write lock.
pub fn spawn_declare_key(table: Arc<RwLock<Table>>, names: Vec<String>) -> Job<Result<(), KeyProblem>> {
    Job::spawn(move |_, _| { let mut g = table.write().map_err(|_| KeyProblem::Other("table lock poisoned".into()))?; declare_key(&mut g, &names) })
}

// ---------- the panel ----------
use super::{Panel, PanelEvent};
use crate::panels::i18n_panels::tf;
use crate::model::Doc;
use crate::panels::i18n_panels::tp;
use crate::theme::Palette;
use eframe::egui::{self, RichText};

/// View row / column of a table row / column, for the jump (None when a filter hides the row).
pub fn view_pos(doc: &Doc, trow: usize, tcol: usize) -> Option<(usize, usize)> {
    let j = (0..doc.ncols()).find(|&j| doc.tcol(j) == tcol)?;
    if doc.filter_active().is_none() { return trow.checked_sub(doc.trow(0)).filter(|&i| i < doc.nrows()).map(|i| (i, j)) }
    (0..doc.nrows().min(5_000_000)).find(|&i| doc.trow(i) == trow).map(|i| (i, j))
}

pub struct TypesPanel {
    seen_type: String, col: Option<usize>, draft: Option<TypeDraft>, detected: Option<(ColType, bool)>,
    count: Option<Job<Result<usize, String>>>, count_result: Option<usize>,
    list: Option<Job<Result<TypeErrorList, String>>>, errors: Option<TypeErrorList>,
    key_pick: Vec<bool>, key_job: Option<Job<Result<(), KeyProblem>>>, key_msg: Option<(bool, String)>, note: Option<String>,
}
impl Default for TypesPanel { fn default() -> Self { TypesPanel::new() } }
impl TypesPanel {
    pub fn new() -> TypesPanel { TypesPanel { seen_type: String::new(), col: None, draft: None, detected: None, count: None, count_result: None, list: None, errors: None, key_pick: vec![], key_job: None, key_msg: None, note: None } }
    fn select(&mut self, doc: &Doc, tcol: usize) {
        self.col = Some(tcol);
        self.errors = None; self.count_result = None; self.note = None;
        if let Some(j) = &self.count { j.cancel() }
        self.count = None;
        let t = doc.table();
        let name = t.header_names().get(tcol).cloned().unwrap_or_default();
        let mut st = t.stats_state(tcol, None);
        t.stats_step(&mut st, 50_000);
        let s = st.snapshot();
        self.detected = Some((s.ty, s.date_unresolved));
        let mut d = match doc.types.get(&name) { Some(spec) => TypeDraft::from_spec(&name, spec), None => TypeDraft::new(&name, Choice::Auto) };
        d.date_unresolved = s.date_unresolved;
        self.draft = Some(d);
    }
    fn recount(&mut self, doc: &Doc) {
        if let Some(j) = &self.count { j.cancel() }
        self.count = None; self.count_result = None;
        if let (Some(c), Some(spec)) = (self.col, self.draft.as_ref().and_then(|d| d.validate().ok())) { self.count = Some(spawn_count_type_errors(doc.table_arc(), c, spec)) }
    }
}
impl Panel for TypesPanel {
    fn id(&self) -> &'static str { "types" }
    fn title(&self) -> String { tp("types.title").to_string() }
    fn busy(&self) -> bool { self.count.is_some() || self.list.is_some() || self.key_job.is_some() }
    fn cancel(&mut self) { if let Some(j) = &self.count { j.cancel() } if let Some(j) = &self.list { j.cancel() } }
    fn ui(&mut self, ui: &mut egui::Ui, p: &Palette, doc: Option<&mut Doc>) -> Vec<PanelEvent> {
        let mut ev = vec![];
        let Some(doc) = doc else { ui.label(RichText::new(tp("panel.no_file")).color(p.dim)); return ev };
        let cur = doc.tcol(doc.cursor().1);
        if self.col != Some(cur) && cur != usize::MAX { self.select(doc, cur); self.key_pick = vec![false; doc.table().ncols()] }
        if let Some(r) = self.count.as_mut().and_then(|j| j.try_take()) { self.count = None; self.count_result = r.ok() }
        if let Some(r) = self.list.as_mut().and_then(|j| j.try_take()) { self.list = None; match r { Ok(l) => self.errors = Some(l), Err(e) => self.note = Some(e) } }
        if let Some(r) = self.key_job.as_mut().and_then(|j| j.try_take()) {
            self.key_job = None;
            match r {
                Ok(()) => {
                    let names = doc.table().unique_key_names();
                    if let Some(path) = doc.path() { if let Err(e) = save_key_to_sidecar(path, &names) { self.key_msg = Some((false, e.to_string())); } else { self.key_msg = Some((true, tp("types.key.ok").to_string())) } } else { self.key_msg = Some((true, tp("types.key.ok").to_string())) }
                }
                Err(e) => self.key_msg = Some((false, e.text())),
            }
        }
        if self.busy() { ui.ctx().request_repaint_after(std::time::Duration::from_millis(80)) }
        let Some(col) = self.col else { return ev };
        let name = doc.table().header_names().get(col).cloned().unwrap_or_default();
        // an undo or redo of a type change (made from the Edit menu) must show in the draft too
        let now = format!("{:?}", doc.types.get(&name));
        if now != self.seen_type { self.seen_type = now; self.select(doc, col); }
        ui.heading(tf("types.column", &[("name", name.clone())]));
        if let Some((t, unresolved)) = self.detected {
            let own = doc.types.get(&name).map(|s| s.ty);
            ui.label(RichText::new(match own { Some(o) => tf("types.owner", &[("ty", o.name().to_string())]), None => tf("types.detected", &[("ty", format!("{}{}", t.name(), if unresolved { " ?" } else { "" }))]) }).color(p.dim));
        }
        let mut changed = false;
        let mut do_apply: Option<(Option<TypeSpec>, bool)> = None;
        let mut do_revert = false;
        if let Some(d) = self.draft.as_mut() {
            ui.horizontal_wrapped(|ui| { for c in Choice::ALL { changed |= ui.selectable_value(&mut d.choice, c, tp(c.key())).changed() } });
            if matches!(d.choice, Choice::Int | Choice::Float) {
                let label = |l: &LocalePick| match l { LocalePick::Plain => tp("types.loc.plain"), LocalePick::En => tp("types.loc.en"), LocalePick::Fr => tp("types.loc.fr"), LocalePick::De => tp("types.loc.de"), LocalePick::Custom { .. } => tp("types.loc.custom") };
                egui::ComboBox::from_label(tp("types.locale")).selected_text(label(&d.locale)).show_ui(ui, |ui| {
                    for l in [LocalePick::Plain, LocalePick::En, LocalePick::Fr, LocalePick::De] { let t = label(&l); changed |= ui.selectable_value(&mut d.locale, l, t).changed() }
                });
                if let Some(msg) = d.locale.locale().err() { ui.colored_label(p.error, format!("! {msg}")); }
            }
            if matches!(d.choice, Choice::Date | Choice::Datetime) {
                let label = |l: &DatePick| match l { DatePick::Auto => tp("types.date.auto"), DatePick::Iso => "YYYY-MM-DD", DatePick::Dmy => "DD/MM/YYYY", DatePick::Mdy => "MM/DD/YYYY", DatePick::Custom(_) => tp("types.date.custom") };
                egui::ComboBox::from_label(tp("types.date")).selected_text(label(&d.date)).show_ui(ui, |ui| {
                    for l in [DatePick::Auto, DatePick::Iso, DatePick::Dmy, DatePick::Mdy, DatePick::Custom("%d.%m.%Y".into())] { let t = label(&l); changed |= ui.selectable_value(&mut d.date, l, t).changed() }
                });
                if let DatePick::Custom(s) = &mut d.date { changed |= ui.text_edit_singleline(s).changed() }
            }
            crate::theme::check(ui, &mut d.remember, tp("types.remember"));
            match d.to_override() {
                Ok(_) => {}
                Err(e) => { ui.colored_label(p.warn, format!("! {e}")); }
            }
            if self.count.is_some() { ui.horizontal(|ui| { ui.spinner(); ui.label(tp("types.counting")) }); }
            else if let Some(n) = self.count_result { ui.label(RichText::new(tf("types.errors_if", &[("n", crate::i18n::int(n as u64))])).color(if n > 0 { p.warn } else { p.ok })); }
            let ok = d.to_override().is_ok();
            let (mut apply, mut revert) = (false, false);
            ui.horizontal(|ui| {
                apply = ui.add_enabled(ok, crate::theme::primary(tp("types.apply"), p)).clicked();
                revert = ui.button(tp("types.revert")).clicked();
            });
            if apply { do_apply = Some((d.to_override().ok().flatten(), d.remember)) }
            if revert { do_revert = true }
        }
        if let Some((spec, remember)) = do_apply {
            if let Err(e) = doc.apply_type(&name, spec, remember) { self.note = Some(e) }
            self.seen_type = format!("{:?}", doc.types.get(&name));
            self.note = self.note.take().or(Some(tp("types.applied").to_string()));
            ev.push(PanelEvent::Status(tp("types.applied").to_string()));
        }
        if do_revert { self.select(doc, col); }
        if changed { self.recount(doc) }
        if let Some(n) = &self.note { ui.label(RichText::new(n).small().color(p.dim)); }
        ui.separator();
        // ---- the type-error list
        ui.horizontal(|ui| {
            let spec = doc.types.effective(&name, self.detected.map_or(ColType::Text, |d| d.0));
            if ui.add_enabled(self.list.is_none(), egui::Button::new(tp("types.list_errors"))).clicked() {
                let table = doc.table_arc();
                self.list = Some(Job::spawn(move |cancel, prog| { let g = table.read().map_err(|_| "lock".to_string())?; TypeErrorList::compute(&g, col, &spec, 2000, cancel, &mut |d, n| prog.set(d, n)).map_err(|e| e.to_string()) }));
            }
            if self.list.is_some() { ui.spinner(); }
        });
        let mut jump = None;
        if let Some(l) = &self.errors {
            ui.label(RichText::new(tf("types.errors_total", &[("n", crate::i18n::int(l.total() as u64))])).strong());
            if l.total() == 0 { ui.label(RichText::new(tp("types.no_errors")).color(p.ok)); }
            egui::ScrollArea::vertical().max_height(160.0).id_salt("type_errors").show_rows(ui, 20.0, l.items().len(), |ui, range| {
                for i in range { let e = &l.items()[i]; if ui.selectable_label(false, RichText::new(format!("{:>8}  {}", e.row, e.value)).monospace()).clicked() { jump = Some(e.row) } }
            });
            ui.horizontal(|ui| {
                if ui.button(tp("types.copy")).clicked() { ui.ctx().copy_text(l.copy_text()) }
                if let Some(pat) = l.suggest_pattern() { ui.label(RichText::new(tf("types.suggest", &[("p", pat)])).small().color(p.dim)); }
            });
        }
        if let Some(row) = jump { match view_pos(doc, row, col) { Some((i, j)) => ev.push(PanelEvent::Goto(i, j)), None => ev.push(PanelEvent::Status(tp("types.hidden").to_string())) } }
        ui.separator();
        // ---- unique key
        ui.label(RichText::new(tp("types.key")).strong());
        let names = doc.table().header_names();
        if self.key_pick.len() != names.len() { self.key_pick = vec![false; names.len()] }
        let cur_key = doc.table().unique_key_names();
        if !cur_key.is_empty() { ui.label(RichText::new(tf("types.key.current", &[("k", cur_key.join(", "))])).color(p.ok)); }
        ui.horizontal_wrapped(|ui| { for (i, n) in names.iter().enumerate() {
            // a nameless column (ragged extra field) is labelled like in the grid, never an empty checkbox (T53)
            let l = if n.is_empty() { crate::i18n::tf("hdr.no_name", &[("n", crate::i18n::int((i + 1) as u64))]) } else { n.clone() };
            crate::theme::check(ui, &mut self.key_pick[i], l);
        } });
        ui.horizontal(|ui| {
            let pick: Vec<String> = names.iter().enumerate().filter(|(i, _)| self.key_pick[*i]).map(|(_, n)| n.clone()).collect();
            if ui.add_enabled(!pick.is_empty() && self.key_job.is_none(), egui::Button::new(tp("types.key.declare"))).clicked() { self.key_msg = None; self.key_job = Some(spawn_declare_key(doc.table_arc(), pick)) }
            if ui.add_enabled(!cur_key.is_empty() && self.key_job.is_none(), egui::Button::new(tp("types.key.clear"))).clicked() { self.key_job = Some(spawn_declare_key(doc.table_arc(), vec![])) }
            if self.key_job.is_some() { ui.spinner(); }
        });
        if let Some((ok, m)) = &self.key_msg { ui.colored_label(if *ok { p.ok } else { p.error }, m); }
        ev
    }
}

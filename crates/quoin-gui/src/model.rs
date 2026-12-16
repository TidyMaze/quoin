//! Headless GUI state machine: cursor, selection, edit, view (filter, columns), tabs. No rendering here.
use quoin_core::{ErrorKind, Dialect, EditError, Encoding, Eol, OpenError, OpenOptions, ParseError, Repair, SaveError, SortKind, Table};
use regex::Regex;
use crate::rowset::RowSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::SystemTime;

pub const MIN_COL_W: f32 = 30.0;
pub const DEFAULT_COL_W: f32 = 140.0;
/// Width of a column from the width of its name, of its type line and the number of characters of its widest visible cell.
pub fn fit_width(name_w: f32, type_w: f32, max_chars: usize, char_w: f32) -> f32 {
    (name_w.max(type_w + 8.0).max(max_chars as f32 * char_w) + 2.0 * crate::grid::CELL_PAD).clamp(64.0, 320.0).ceil() // ceil: rounding down would cut the widest value to "…"
}

#[derive(Debug)]
pub enum GuiError {
    NeedPath,
    Edit(EditError),
    Save(SaveError),
    Open(OpenError),
    Regex(String),
    Sort(String),
    Io(std::io::Error),
    Filtered,
    Busy,
    KeyBuilding,
}
impl std::fmt::Display for GuiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GuiError::NeedPath => write!(f, "no file name: use Save As"),
            GuiError::Edit(EditError::ReadOnly(0)) => write!(f, "read-only: the index is still being built"),
            GuiError::Edit(EditError::ReadOnly(n)) => write!(f, "read-only: {n} error{} to repair first", if *n == 1 { "" } else { "s" }),
            GuiError::Edit(EditError::KeyConflict { row, other }) => write!(f, "unique key: row {row} would duplicate the key of row {other}"),
            GuiError::Edit(EditError::KeyColumn(_)) => write!(f, "this column is part of the unique key: remove the key first"),
            GuiError::Edit(EditError::DiskChanged) => write!(f, "the file changed on disk: close and re-open it"),
            GuiError::Edit(e) => write!(f, "edit refused: {e:?}"),
            GuiError::Save(e) => write!(f, "save refused: {e:?}"),
            GuiError::Open(e) => write!(f, "{e}"),
            GuiError::Regex(e) => write!(f, "bad regex: {e}"),
            GuiError::Sort(e) => write!(f, "{e}"),
            GuiError::Io(e) => write!(f, "{e}"),
            GuiError::Filtered => write!(f, "not available while a filter is active"),
            GuiError::Busy => write!(f, "a background job is running"),
            GuiError::KeyBuilding => write!(f, "unique key is being checked: edit refused for now"),
        }
    }
}
impl GuiError {
    /// The text for the status bar, in the current language (`Display` stays English for the control/MCP side).
    pub fn text(&self) -> String {
        use crate::i18n::{t, tf};
        match self {
            GuiError::NeedPath => t("err.need_path").into(),
            GuiError::Edit(EditError::ReadOnly(0)) => t("err.index_building").into(),
            GuiError::Edit(EditError::ReadOnly(n)) => crate::i18n::tn("err.readonly_n", *n),
            GuiError::Edit(EditError::KeyConflict { row, other }) => tf("err.key_conflict", &[("row", row.to_string()), ("other", other.to_string())]),
            GuiError::Edit(EditError::KeyColumn(_)) => t("err.key_column").into(),
            GuiError::Edit(EditError::DiskChanged) => t("err.disk_changed").into(),
            GuiError::Edit(e) => tf("err.edit_refused", &[("e", format!("{e:?}"))]),
            GuiError::Save(e) => tf("err.save_refused", &[("e", format!("{e:?}"))]),
            GuiError::Regex(e) => tf("err.regex", &[("e", e.to_string())]),
            GuiError::Filtered => t("err.filtered").into(),
            GuiError::Busy => t("err.busy").into(),
            GuiError::KeyBuilding => t("err.key_building").into(),
            other => other.to_string(),
        }
    }
}
impl From<EditError> for GuiError { fn from(e: EditError) -> Self { GuiError::Edit(e) } }
impl From<quoin_core::SortError> for GuiError { fn from(e: quoin_core::SortError) -> Self { GuiError::Sort(e.to_string()) } }
impl From<SaveError> for GuiError { fn from(e: SaveError) -> Self { GuiError::Save(e) } }
impl From<OpenError> for GuiError { fn from(e: OpenError) -> Self { GuiError::Open(e) } }
impl From<std::io::Error> for GuiError { fn from(e: std::io::Error) -> Self { GuiError::Io(e) } }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskState { Same, Changed, Missing }

/// Column view: order (table column indices, hidden ones absent), widths per table column, frozen count.
#[derive(Clone, Debug)]
pub struct ColView { order: Vec<usize>, widths: Vec<f32>, frozen: usize, ntable: usize, groups: Vec<Group>, /// table columns shown as labels (pills), T52
    labels: Vec<usize> }
/// A named set of table columns shown under one band over the headers; collapsed it keeps only a narrow stub per column.
#[derive(Clone, Debug, PartialEq)]
pub struct Group { pub name: String, pub cols: Vec<usize>, pub collapsed: bool }
/// One contiguous run of a group's columns in display order (a group split by moved columns has several).
#[derive(Clone, Debug, PartialEq)]
pub struct GroupSpan { pub group: usize, pub name: String, pub j0: usize, pub j1: usize, pub collapsed: bool }
/// What agents and the sidecar see: names, not indices.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewInfo { pub frozen: usize, pub hidden: Vec<String>, pub order: Vec<String>, pub groups: Vec<(String, Vec<String>)> }
pub const COLLAPSED_W: f32 = 22.0;
impl ColView {
    pub fn new(n: usize) -> Self { ColView { order: (0..n).collect(), widths: vec![DEFAULT_COL_W; n], frozen: 0, ntable: n, groups: vec![], labels: vec![] } }
    fn insert_table_col(&mut self, at: usize, after_table: Option<usize>) {
        for o in self.order.iter_mut() { if *o >= at { *o += 1 } }
        for g in self.groups.iter_mut() { for c in g.cols.iter_mut() { if *c >= at { *c += 1 } } }
        for c in self.labels.iter_mut() { if *c >= at { *c += 1 } }
        let pos = after_table.and_then(|t| self.order.iter().position(|&o| o == t)).map_or(self.order.len(), |p| p + 1);
        self.order.insert(pos, at);
        self.widths.insert(at, DEFAULT_COL_W);
        self.ntable += 1;
    }
    fn remove_table_col(&mut self, at: usize) {
        self.order.retain(|&o| o != at);
        for o in self.order.iter_mut() { if *o > at { *o -= 1 } }
        self.widths.remove(at);
        for g in self.groups.iter_mut() { g.cols.retain(|&c| c != at); for c in g.cols.iter_mut() { if *c > at { *c -= 1 } } }
        self.groups.retain(|g| !g.cols.is_empty());
        self.labels.retain(|&c| c != at); for c in self.labels.iter_mut() { if *c > at { *c -= 1 } }
        self.ntable -= 1;
        self.frozen = self.frozen.min(self.order.len());
    }
}

struct Edit { header: bool, row: usize, col: usize, text: String }
struct Filter { pattern: String, col: Option<usize> }

pub struct Doc {
    table: Arc<RwLock<Table>>,
    /// Owner's column types of this file (undo / redo in step with the table's history).
    pub types: crate::panels::typing::TypeStore,
    /// Type of each column detected on the first rows (cached; see `type_label`).
    col_types: Option<Vec<quoin_core::ColType>>,
    /// Column widths set by `fit_columns` (0 = none): a width the user changed since is never overwritten.
    fit_w: Vec<f32>,
    fitted: bool,
    job: Option<Job>,
    pending_key: Option<Vec<String>>,
    view_dirty: bool,
    view_cache: (),
    path: Option<PathBuf>,
    opts: OpenOptions,
    cur: (usize, usize),
    anchor: (usize, usize),
    edit: Option<Edit>,
    filter: Option<Filter>,
    view: Option<Arc<RowSet>>,
    cols: ColView,
    status: String,
    stamp: Option<(SystemTime, u64)>,
    last_search: Option<(String, bool)>,
    /// Bumped by every change (edits, and rows appended by the background index): caches key on it.
    pub version: u64,
    /// Bumped only when the data itself changes (edits, sort, dialect), not when the index appends rows: stale-result checks key on it.
    pub data_version: u64,
    pub scroll_y: f64,
    pub scroll_x: f32,
    pub reveal: bool,
    /// Cell-editor completion (shared popup state machine); None outside an edit.
    pub cmp: Option<crate::completion::Completion>,
    /// True once the user moved the highlight with the arrows: Enter then accepts the item.
    pub cmp_nav: bool,
    /// Text of the last completion request (typing that opened the editor has no `changed` event).
    pub cmp_last: String,
    /// The user's per-tab switch "Autoriser l'agent à modifier" (never reachable through the control protocol).
    pub agent_write: bool,
    /// An agent command is scanning this table on a worker: user edits and jobs are refused (Busy) until it ends.
    agent_busy: bool,
}

fn stamp_of(p: &Path) -> Option<(SystemTime, u64)> {
    let m = std::fs::metadata(p).ok()?;
    Some((m.modified().ok()?, m.len()))
}

impl Doc {
    pub fn new(table: Table, path: Option<PathBuf>) -> Doc {
        let n = table.ncols();
        let stamp = path.as_deref().and_then(stamp_of);
        let types = path.as_deref().and_then(|x| crate::panels::typing::TypeStore::load_sidecar(x).ok()).unwrap_or_default();
        let mut d = Doc { table: Arc::new(RwLock::new(table)), types, col_types: None, fit_w: vec![], fitted: false, job: None, pending_key: None, view_dirty: false, view_cache: (), path, opts: OpenOptions::default(), cur: (0, 0), anchor: (0, 0), edit: None, filter: None, view: None,
            cols: ColView::new(n), status: String::new(), stamp, last_search: None, version: 0, data_version: 0, scroll_y: 0.0, scroll_x: 0.0, reveal: false, cmp: None, cmp_nav: false, cmp_last: String::new(), agent_write: false, agent_busy: false };
        d.apply_sidecar();
        d
    }
    pub fn open(path: &Path, opts: &OpenOptions) -> Result<Doc, GuiError> {
        let t = Table::open(path, opts)?;
        let mut d = Doc::new(t, Some(path.to_path_buf()));
        d.opts = opts.clone();
        Ok(d)
    }
    pub fn table(&self) -> RwLockReadGuard<'_, Table> { self.tr() }
    fn reset_cols(&mut self) { let n = self.tr().ncols(); self.cols = ColView::new(n); self.apply_sidecar() }
    fn tr(&self) -> RwLockReadGuard<'_, Table> { self.table.read().unwrap() }
    fn tw(&self) -> RwLockWriteGuard<'_, Table> { self.table.write().unwrap() }
    /// Completion source for editing a cell of view column `j`: distinct values of the first `SAMPLE_ROWS` data rows,
    /// built lazily on the worker thread of the first request (never on the UI thread), values capped at 200 bytes.
    pub fn column_completion_source(&self, j: usize) -> std::sync::Arc<dyn crate::completion::CompletionSource> {
        std::sync::Arc::new(LazyColumnSource { table: self.table.clone(), col: self.tcol(j), built: std::sync::OnceLock::new() })
    }
    /// Shared handle on the table (SQL panel, control server): same data and same undo history as the grid.
    pub fn table_arc(&self) -> Arc<RwLock<Table>> { self.table.clone() }
    pub fn opts(&self) -> &OpenOptions { &self.opts }
    pub fn path(&self) -> Option<&Path> { self.path.as_deref() }
    pub fn title(&self) -> String {
        let n = self.path.as_deref().and_then(|p| p.file_name()).map_or("untitled".to_string(), |s| s.to_string_lossy().into_owned());
        if self.is_sorting() { return format!("{n} ...") }
        if self.is_dirty() { format!("{n} *") } else { n }
    }
    pub fn status(&self) -> &str { &self.status }
    pub fn set_status(&mut self, s: impl Into<String>) { self.status = s.into() }
    pub fn mode_label(&self) -> String { self.tr().mode_label() }
    pub fn is_dirty(&self) -> bool { self.table.try_read().map_or(true, |t| t.is_dirty()) }
    pub fn is_read_only(&self) -> bool { self.tr().is_read_only() }
    pub fn errors(&self) -> Vec<ParseError> { self.tr().errors().to_vec() }
    pub fn error_count(&self) -> usize { self.tr().error_count() }
    fn h(&self) -> usize { self.tr().header_rows() }

    // ---- geometry ----
    pub fn nrows(&self) -> usize { match &self.view { Some(v) => v.len(), None => self.tr().nrows().saturating_sub(self.h()) } }
    pub fn ncols(&self) -> usize { self.cols.order.len() }
    pub fn trow(&self, i: usize) -> usize { match &self.view { Some(v) => v.get(i).unwrap_or(usize::MAX), None => self.h() + i } }
    pub fn tcol(&self, j: usize) -> usize { self.cols.order.get(j).copied().unwrap_or(usize::MAX) }
    pub fn value(&self, i: usize, j: usize) -> String { self.tr().get(self.trow(i), self.tcol(j)).into_owned() }
    /// Type shown under a column name: the user's override, else the type detected on the first 2000 rows, in French lower case.
    pub fn type_label(&mut self, j: usize) -> String {
        let ty = self.col_type(j);
        crate::panels::typing::Choice::word(ty)
    }
    /// The effective type of view column `j` (side bar icon and type word).
    pub fn col_kind(&mut self, j: usize) -> quoin_core::ColType { self.col_type(j) }
    /// Error marks of view rows `first..last` (grid: bad row number, underlined field): (view row, view column of the bad field).
    pub fn error_marks(&self, first: usize, last: usize) -> Vec<(usize, Option<usize>)> {
        let t = self.tr();
        let errs = t.errors();
        if errs.is_empty() { return vec![] }
        let mut out = vec![];
        for i in first..last.min(self.nrows()) {
            let tr = self.trow(i);
            for e in errs.iter().filter(|e| e.row == Some(tr)) {
                // a ragged row names no field: underline its last one (first extra field, or last present field)
                let field = e.field.or(match e.kind { ErrorKind::Ragged { found, .. } if found > 0 => Some(found - 1), _ => None });
                out.push((i, field.and_then(|f| self.cols.order.iter().position(|&o| o == f))));
            }
        }
        out
    }
    pub fn is_numeric_col(&mut self, j: usize) -> bool { matches!(self.col_type(j), quoin_core::ColType::Int | quoin_core::ColType::Float) }
    fn col_type(&mut self, j: usize) -> quoin_core::ColType {
        let c = self.tcol(j);
        if self.col_types.as_ref().is_none_or(|v| v.len() != self.tr().ncols()) {
            let (stats, _) = self.tr().column_stats_limit(2000);
            self.col_types = Some(stats.into_iter().map(|s| s.ty).collect());
        }
        let det = self.col_types.as_ref().and_then(|v| v.get(c)).copied().unwrap_or(quoin_core::ColType::Text);
        let name = self.header(j);
        self.types.effective(&name, det).ty
    }
    /// Fit the width of every column that still has its default (or its last fitted) width to its content (design/pass-1.md item 6):
    /// the header name, the type line + 8, and the widest of the cells in `rows` (monospace: chars x `char_w`), plus 2 x 8, within 64..=320.
    /// Runs once per open and per type change (`fitted`), never while scrolling. `text_w(text, size)` measures proportional text.
    pub fn fit_columns(&mut self, rows: std::ops::Range<usize>, char_w: f32, text_w: &dyn Fn(&str, f32) -> f32) {
        if self.fitted && self.fit_w.len() == self.cols.widths.len() { return }
        if self.fit_w.len() != self.cols.widths.len() { self.fit_w = vec![0.0; self.cols.widths.len()] }
        for j in 0..self.ncols() {
            let c = self.tcol(j);
            let cur = self.cols.widths.get(c).copied().unwrap_or(DEFAULT_COL_W);
            if !(cur == DEFAULT_COL_W || cur == self.fit_w[c]) { continue }
            let (name, ty) = (self.header_label(j), self.type_label(j));
            let chars = rows.clone().map(|i| self.cell_preview(i, j, 60).chars().count()).max().unwrap_or(0);
            let w = fit_width(text_w(&name, 13.0), text_w(&ty, 11.0), chars, char_w);
            self.cols.widths[c] = w; self.fit_w[c] = w;
        }
        self.fitted = true;
    }
    pub fn header(&self, j: usize) -> String {
        let c = self.tcol(j);
        if self.h() == 1 { self.tr().get(0, c).into_owned() } else { format!("col{}", c + 1) }
    }
    /// What the grid and the side bar show for column `j`: its name, or "(field N, no name)" when the header cell is empty or missing
    /// (an empty name, or the extra field of a ragged row). The cell itself is not changed (T44).
    pub fn header_label(&self, j: usize) -> String {
        let h = self.header(j);
        if !h.is_empty() { return h }
        crate::i18n::tf("hdr.no_name", &[("n", (self.tcol(j) + 1).to_string())])
    }
    pub fn col_width(&self, j: usize) -> f32 {
        let c = self.tcol(j);
        if self.cols.groups.iter().any(|g| g.collapsed && g.cols.contains(&c)) { return COLLAPSED_W }
        self.cols.widths.get(c).copied().unwrap_or(DEFAULT_COL_W)
    }
    pub fn set_col_width(&mut self, j: usize, w: f32) { let c = self.tcol(j); if let Some(x) = self.cols.widths.get_mut(c) { *x = w.max(MIN_COL_W) } }
    pub fn frozen(&self) -> usize { self.cols.frozen }
    pub fn set_frozen(&mut self, n: usize) { self.cols.frozen = n.min(self.ncols()); self.view_dirty = true }
    pub fn hidden_count(&self) -> usize { self.cols.ntable - self.cols.order.len() }
    pub fn hide_col(&mut self, j: usize) {
        if self.ncols() <= 1 || j >= self.ncols() { return }
        self.cols.order.remove(j);
        self.view_dirty = true;
        self.cols.frozen = self.cols.frozen.min(self.ncols());
        self.clamp();
    }
    pub fn show_all_cols(&mut self) { let w = self.cols.widths.clone(); let (f, g) = (self.cols.frozen, std::mem::take(&mut self.cols.groups)); self.cols = ColView::new(self.cols.ntable); self.cols.widths = w; self.cols.groups = g; self.cols.frozen = f.min(self.cols.ntable); self.view_dirty = true }
    pub fn move_col_view(&mut self, from: usize, to: usize) {
        if from >= self.ncols() || to >= self.ncols() { return }
        let c = self.cols.order.remove(from);
        self.cols.order.insert(to, c);
        self.view_dirty = true;
    }


    // ---- view state: names in, names out (agents, sidecar); column groups ----
    fn col_names(&self) -> Vec<String> { self.tr().header_names() }
    pub fn view_info(&self) -> ViewInfo {
        let names = self.col_names();
        let name = |c: usize| names.get(c).cloned().unwrap_or_default();
        ViewInfo {
            frozen: self.cols.frozen,
            hidden: (0..self.cols.ntable).filter(|c| !self.cols.order.contains(c)).map(name).collect(),
            order: self.cols.order.iter().map(|&c| name(c)).collect(),
            groups: self.cols.groups.iter().map(|g| (g.name.clone(), g.cols.iter().map(|&c| name(c)).collect())).collect(),
        }
    }
    /// Set the view by column name; refuses (changing nothing) an unknown name or a view with no visible column.
    pub fn apply_view(&mut self, frozen: Option<usize>, hidden: Option<Vec<String>>, order: Option<Vec<String>>, groups: Option<Vec<(String, Vec<String>)>>) -> Result<(), String> {
        let names = self.col_names();
        let idx = |what: &str, n: &String| names.iter().position(|x| x == n).ok_or_else(|| format!("{what}: unknown column '{n}'. Columns: {}", names.join(", ")));
        let cur = self.view_info();
        let hidden_set: Vec<usize> = match &hidden { Some(h) => h.iter().map(|n| idx("hidden", n)).collect::<Result<_, _>>()?, None => cur.hidden.iter().filter_map(|n| names.iter().position(|x| x == n)).collect() };
        if hidden_set.len() >= names.len() && !names.is_empty() { return Err("hidden: at least one column must stay visible".into()) }
        let listed: Vec<usize> = match &order { Some(o) => o.iter().map(|n| idx("order", n)).collect::<Result<_, _>>()?, None => self.cols.order.clone() };
        let mut new_groups = vec![];
        if let Some(gs) = &groups {
            for (n, cs) in gs {
                if n.is_empty() { return Err("groups: a group needs a name".into()) }
                let cols: Vec<usize> = cs.iter().map(|c| idx("groups", c)).collect::<Result<_, _>>()?;
                let collapsed = self.cols.groups.iter().any(|g| g.name == *n && g.collapsed);
                new_groups.push(Group { name: n.clone(), cols, collapsed });
            }
        }
        let mut ord: Vec<usize> = vec![];
        for c in listed.into_iter().chain(self.cols.order.iter().copied()).chain(0..names.len()) { if !hidden_set.contains(&c) && !ord.contains(&c) { ord.push(c) } }
        self.cols.order = ord;
        if let Some(f) = frozen { self.cols.frozen = f }
        self.cols.frozen = self.cols.frozen.min(self.cols.order.len());
        if groups.is_some() { self.cols.groups = new_groups }
        self.clamp();
        self.view_dirty = true;
        Ok(())
    }
    pub fn group_spans(&self) -> Vec<GroupSpan> {
        let mut out: Vec<GroupSpan> = vec![];
        for j in 0..self.ncols() {
            let c = self.tcol(j);
            let Some(gi) = self.cols.groups.iter().position(|g| g.cols.contains(&c)) else { continue };
            match out.last_mut() { Some(s) if s.group == gi && s.j1 + 1 == j => s.j1 = j, _ => out.push(GroupSpan { group: gi, name: self.cols.groups[gi].name.clone(), j0: j, j1: j, collapsed: self.cols.groups[gi].collapsed }) }
        }
        out
    }
    pub fn has_groups(&self) -> bool { !self.cols.groups.is_empty() }
    pub fn toggle_group(&mut self, g: usize) { if let Some(x) = self.cols.groups.get_mut(g) { x.collapsed = !x.collapsed } }
    pub fn ungroup(&mut self, g: usize) { if g < self.cols.groups.len() { self.cols.groups.remove(g); self.view_dirty = true } }
    /// Group the selected columns under `name` (a column belongs to one group: it leaves the others; same name replaces).
    pub fn group_selection(&mut self, name: &str) {
        let (a, b) = self.selection();
        let cols: Vec<usize> = (a.1..=b.1.min(self.ncols().saturating_sub(1))).map(|j| self.tcol(j)).collect();
        if cols.is_empty() || name.is_empty() { return }
        for g in self.cols.groups.iter_mut() { g.cols.retain(|c| !cols.contains(c)) }
        self.cols.groups.retain(|g| !g.cols.is_empty() && g.name != name);
        self.cols.groups.push(Group { name: name.to_string(), cols, collapsed: false });
        self.view_dirty = true;
    }
    /// T52: display column `j` is drawn as labels (pills) because the user marked it; never by default.
    pub fn is_label_col(&self, j: usize) -> bool { j < self.ncols() && self.cols.labels.contains(&self.tcol(j)) }
    pub fn toggle_label_col(&mut self, j: usize) {
        if j >= self.ncols() { return }
        let c = self.tcol(j);
        if let Some(i) = self.cols.labels.iter().position(|&x| x == c) { self.cols.labels.remove(i); } else { self.cols.labels.push(c) }
        self.view_dirty = true;
    }
    /// The group (index) display column `j` belongs to.
    pub fn group_at(&self, j: usize) -> Option<usize> { let c = self.tcol(j); self.cols.groups.iter().position(|g| g.cols.contains(&c)) }

    // ---- sidecar (`<file>.quoin.json`, core): the view survives a reopen ----
    fn apply_sidecar(&mut self) {
        let Some(p) = self.path.clone() else { return };
        let Ok(Some(sc)) = quoin_core::Sidecar::load(&p) else { return };
        if self.cols.ntable == 0 { return }
        let n = self.col_names();
        let known = |v: &[String]| v.iter().filter(|x| n.contains(x)).cloned().collect::<Vec<String>>();
        let (hidden, order) = (known(&sc.hidden), known(&sc.order));
        let groups: Vec<(String, Vec<String>)> = sc.groups.iter().map(|g| (g.name.clone(), known(&g.columns))).filter(|(_, c)| !c.is_empty()).collect();
        if !sc.unique_key.is_empty() && self.tr().unique_key().is_none() {
            // small and already indexed: build now (instant); otherwise a cancellable job once the index is complete (`tick_key`)
            if !self.tr().is_indexing() && self.tr().nrows() <= quoin_core::UNIQUE_KEY_MEM_ROWS && std::env::var_os("QUOIN_SLOW_KEY_MS").is_none() {
                let r = { let r = self.tw().set_unique_key_names(&sc.unique_key); r };
                if let Err(e) = r { self.status = match e { EditError::KeyConflict { row, other } => crate::i18n::tf("st.sk_conflict", &[("row", row.to_string()), ("other", other.to_string())]), e => crate::i18n::tf("st.sk_other", &[("e", format!("{e:?}"))]) } }
            } else { self.pending_key = Some(sc.unique_key.clone()) }
        }
        let _ = self.apply_view(Some(sc.frozen_cols), Some(hidden), Some(order), Some(groups));
        self.cols.labels = sc.labels.iter().filter_map(|l| n.iter().position(|x| x == l)).collect();
        self.view_dirty = false;
    }
    /// True once after a view change that should be written to the sidecar.
    pub fn take_view_dirty(&mut self) -> bool { std::mem::take(&mut self.view_dirty) }
    /// Write frozen/hidden/order/groups into the sidecar (other sidecar settings are kept); the default view removes the file again.
    pub fn persist_view(&mut self) -> Result<(), String> {
        let Some(p) = self.path.clone() else { return Ok(()) };
        let mut sc = quoin_core::Sidecar::load(&p).map_err(|e| e.to_string())?.unwrap_or_default();
        let v = self.view_info();
        let identity = v.order.iter().zip(self.col_names().iter()).all(|(a, b)| a == b);
        sc.frozen_cols = v.frozen;
        sc.hidden = v.hidden;
        sc.order = if identity { vec![] } else { v.order };
        sc.groups = v.groups.into_iter().map(|(name, columns)| quoin_core::ColGroup { name, columns }).collect();
        let names = self.col_names();
        sc.labels = self.cols.labels.iter().filter_map(|&c| names.get(c).cloned()).collect();
        sc.save(&p).map_err(|e| e.to_string())
    }

    // ---- cursor / selection ----
    pub fn cursor(&self) -> (usize, usize) { self.cur }
    pub fn selection(&self) -> ((usize, usize), (usize, usize)) {
        ((self.cur.0.min(self.anchor.0), self.cur.1.min(self.anchor.1)), (self.cur.0.max(self.anchor.0), self.cur.1.max(self.anchor.1)))
    }
    pub fn in_selection(&self, i: usize, j: usize) -> bool { let (a, b) = self.selection(); i >= a.0 && i <= b.0 && j >= a.1 && j <= b.1 }
    fn clamp(&mut self) {
        let (nr, nc) = (self.nrows(), self.ncols());
        let cl = |p: (usize, usize)| (p.0.min(nr.saturating_sub(1)), p.1.min(nc.saturating_sub(1)));
        self.cur = cl(self.cur); self.anchor = cl(self.anchor);
    }
    pub fn move_cursor(&mut self, dr: i64, dc: i64, extend: bool) {
        let (nr, nc) = (self.nrows() as i64, self.ncols() as i64);
        let r = (self.cur.0 as i64 + dr).clamp(0, (nr - 1).max(0)) as usize;
        let c = (self.cur.1 as i64 + dc).clamp(0, (nc - 1).max(0)) as usize;
        self.cur = (r, c);
        if !extend { self.anchor = self.cur }
    }
    pub fn goto(&mut self, r: usize, c: usize, extend: bool) {
        self.cur = (r.min(self.nrows().saturating_sub(1)), c.min(self.ncols().saturating_sub(1)));
        if !extend { self.anchor = self.cur }
    }
    pub fn select_col(&mut self, j: usize) { self.anchor = (0, j); self.cur = (self.nrows().saturating_sub(1), j); }
    pub fn select_all(&mut self) { self.anchor = (0, 0); self.cur = (self.nrows().saturating_sub(1), self.ncols().saturating_sub(1)); }

    // ---- edit ----
    pub fn is_editing(&self) -> bool { self.edit.is_some() }
    pub fn edit_text(&self) -> Option<&str> { self.edit.as_ref().map(|e| e.text.as_str()) }
    pub fn edit_target(&self) -> Option<(bool, usize, usize)> { self.edit.as_ref().map(|e| (e.header, e.row, e.col)) }
    pub fn set_edit_text(&mut self, t: String) { if let Some(e) = self.edit.as_mut() { e.text = t } }
    pub fn agent_busy(&self) -> bool { self.agent_busy }
    pub fn set_agent_busy(&mut self, b: bool) { self.agent_busy = b }
    fn check_edit(&self) -> Result<(), GuiError> {
        if self.job.as_ref().is_some_and(|j| j.kind == JobKind::Key) { return Err(GuiError::KeyBuilding) }
        if self.job.is_some() || self.agent_busy { return Err(GuiError::Busy) }
        if self.tr().is_read_only() { Err(GuiError::Edit(EditError::ReadOnly(self.tr().error_count()))) } else { Ok(()) }
    }
    pub fn begin_edit(&mut self, initial: Option<String>) -> Result<(), GuiError> {
        self.check_edit()?;
        if self.nrows() == 0 { return Ok(()) }
        let (r, c) = self.cur;
        let text = match initial { Some(s) => s, None => self.value(r, c) };
        self.cmp = None; self.cmp_nav = false; self.cmp_last.clear();
        self.edit = Some(Edit { header: false, row: r, col: c, text });
        Ok(())
    }
    pub fn begin_edit_header(&mut self, j: usize) -> Result<(), GuiError> {
        self.check_edit()?;
        if self.h() == 0 { return Ok(()) }
        self.edit = Some(Edit { header: true, row: 0, col: j, text: self.header(j) });
        Ok(())
    }
    pub fn cancel_edit(&mut self) { self.edit = None; self.cmp = None }
    pub fn commit_edit(&mut self) -> Result<(), GuiError> {
        let Some(e) = self.edit.take() else { return Ok(()) };
        self.cmp = None;
        let (tr, tc) = if e.header { (0, self.tcol(e.col)) } else { (self.trow(e.row), self.tcol(e.col)) };
        self.tw().set_value(tr, tc, &e.text)?;
        self.touch();
        Ok(())
    }
    /// Direct cell set (used by paste, tests, scripts).
    pub fn set_cell(&mut self, i: usize, j: usize, v: &str) {
        let (tr, tc) = (self.trow(i), self.tcol(j));
        let _ = self.tw().set_value(tr, tc, v);
        self.touch();
    }
    fn touch(&mut self) { self.version += 1; self.data_version += 1 }
    /// The table was changed behind the grid's back (an agent edit or save): refresh views, clamp the cursor, drop a stale edit, accept the disk state.
    pub fn external_touch(&mut self) { self.edit = None; self.cmp = None; self.after_rows(); self.acknowledge_disk() }

    /// Apply a block at display (r0,c0): one undo step when columns are table-contiguous and no filter, else one per cell.
    fn apply_block(&mut self, r0: usize, c0: usize, block: &[Vec<String>]) -> Result<(), GuiError> {
        self.check_edit()?;
        let w = block.iter().map(|r| r.len()).max().unwrap_or(0);
        let tcols: Vec<usize> = (0..w).map(|k| self.tcol(c0 + k)).collect();
        let contiguous = tcols.windows(2).all(|p| p[1] == p[0] + 1);
        if self.view.is_none() && contiguous && !tcols.is_empty() {
            let tr = self.trow(r0);
            self.tw().set_block(tr, tcols[0], block)?;
        } else {
            for (i, line) in block.iter().enumerate() { for (k, v) in line.iter().enumerate() { let tr = self.trow(r0 + i); self.tw().set_value(tr, tcols[k], v)?; } }
        }
        self.touch();
        Ok(())
    }
    pub fn clear_selection(&mut self) -> Result<(), GuiError> { self.fill_selection("") }
    pub fn fill_selection(&mut self, v: &str) -> Result<(), GuiError> {
        self.check_edit()?;
        let (a, b) = self.selection();
        if self.nrows() == 0 { return Ok(()) }
        let tcols: Vec<usize> = (a.1..=b.1).map(|j| self.tcol(j)).collect();
        let contiguous = tcols.windows(2).all(|p| p[1] == p[0] + 1);
        if self.view.is_none() && contiguous {
            let (r0, r1) = (self.trow(a.0), self.trow(b.0));
            self.tw().fill(r0, r1, tcols[0], *tcols.last().unwrap(), v)?;
        } else {
            for i in a.0..=b.0 { for &tc in &tcols { let tr = self.trow(i); self.tw().set_value(tr, tc, v)?; } }
        }
        self.touch();
        Ok(())
    }

    // ---- clipboard ----
    pub fn copy_selection(&mut self) -> String {
        let (a, b) = self.selection();
        if self.nrows() == 0 { return String::new() }
        let mut s = String::new();
        let mut cells = 0usize;
        'o: for i in a.0..=b.0 {
            if i > a.0 { s.push('\n') }
            for j in a.1..=b.1 {
                if j > a.1 { s.push('\t') }
                cells += 1;
                if cells > 2_000_000 { self.status = crate::i18n::t("st.copy_trunc").into(); break 'o }
                let t = self.tr(); let v = t.get(self.trow(i), self.tcol(j));
                if v.contains(['\t', '\n', '\r', '"']) { s.push('"'); s.push_str(&v.replace('"', "\"\"")); s.push('"') } else { s.push_str(&v) }
            }
        }
        s
    }
    pub fn paste(&mut self, text: &str) -> Result<(), GuiError> {
        self.check_edit()?;
        let mut block = parse_tsv(text);
        if block.is_empty() || self.nrows() == 0 { return Ok(()) }
        let (a, b) = self.selection();
        if block.len() == 1 && block[0].len() == 1 && (a != b) {
            return self.fill_selection(&block[0][0].clone());
        }
        let (nr, nc) = (self.nrows(), self.ncols());
        let (pr, pc) = (block.len(), block.iter().map(|r| r.len()).max().unwrap_or(0));
        let mut truncated = false;
        if a.0 + block.len() > nr { block.truncate(nr - a.0); truncated = true }
        for r in block.iter_mut() { if a.1 + r.len() > nc { r.truncate(nc - a.1); truncated = true } }
        self.apply_block(a.0, a.1, &block)?;
        self.status = if truncated { crate::i18n::tf("st.pasted_trunc", &[("r", block.len().to_string()), ("c", block.iter().map(|r| r.len()).max().unwrap_or(0).to_string()), ("pr", pr.to_string()), ("pc", pc.to_string())]) } else { crate::i18n::tf("st.pasted", &[("r", pr.to_string()), ("c", pc.to_string())]) };
        Ok(())
    }

    // ---- row / col ops ----
    fn after_rows(&mut self) { self.touch(); self.refilter(); self.clamp(); }
    pub fn insert_row(&mut self, below: bool) -> Result<(), GuiError> {
        self.check_edit()?;
        let t = self.trow(self.cur.0);
        let at = if below && self.nrows() > 0 { t + 1 } else { t };
        let at = at.min(self.tr().nrows());
        self.tw().insert_row(at)?;
        if below && self.nrows() > 0 { self.cur.0 += 1; self.anchor = self.cur }
        self.after_rows();
        Ok(())
    }
    pub fn delete_rows(&mut self) -> Result<(), GuiError> {
        self.check_edit()?;
        let (a, b) = self.selection();
        if self.nrows() == 0 { return Ok(()) }
        let mut ts: Vec<usize> = (a.0..=b.0).map(|i| self.trow(i)).collect();
        ts.sort_unstable();
        for t in ts.into_iter().rev() { self.tw().delete_row(t)?; }
        self.cur = (a.0, self.cur.1); self.anchor = self.cur;
        self.after_rows();
        Ok(())
    }
    pub fn duplicate_row(&mut self) -> Result<(), GuiError> {
        self.check_edit()?;
        if self.nrows() == 0 { return Ok(()) }
        let tr = self.trow(self.cur.0);
        self.tw().duplicate_row(tr)?;
        self.cur.0 += 1; self.anchor = self.cur;
        self.after_rows();
        Ok(())
    }
    pub fn move_row(&mut self, delta: i64) -> Result<(), GuiError> {
        self.check_edit()?;
        if self.view.is_some() { return Err(GuiError::Filtered) }
        let to = self.cur.0 as i64 + delta;
        if to < 0 || to >= self.nrows() as i64 { return Ok(()) }
        let (f, t) = (self.trow(self.cur.0), self.trow(to as usize));
        self.tw().move_row(f, t)?;
        self.cur.0 = to as usize; self.anchor = self.cur;
        self.after_rows();
        Ok(())
    }
    pub fn insert_col(&mut self, right: bool) -> Result<(), GuiError> {
        self.check_edit()?;
        let t = self.tcol(self.cur.1);
        let at = if right { t + 1 } else { t };
        let at = at.min(self.tr().ncols());
        self.tw().insert_col(at)?;
        let after = if right { Some(t) } else { self.cols.order.iter().position(|&o| o == t).and_then(|p| p.checked_sub(1)).map(|p| self.cols.order[p]) };
        self.cols.insert_table_col(at, after);
        if right { self.cur.1 += 1 } else { self.cur.1 = self.cols.order.iter().position(|&o| o == at).unwrap_or(0) }
        self.anchor = self.cur;
        self.touch();
        Ok(())
    }
    pub fn delete_col(&mut self) -> Result<(), GuiError> {
        self.check_edit()?;
        let t = self.tcol(self.cur.1);
        self.tw().delete_col(t)?;
        self.cols.remove_table_col(t);
        self.touch(); self.clamp();
        Ok(())
    }
    pub fn duplicate_col(&mut self) -> Result<(), GuiError> {
        self.check_edit()?;
        let t = self.tcol(self.cur.1);
        self.tw().duplicate_col(t)?;
        self.cols.insert_table_col(t + 1, Some(t));
        self.cur.1 += 1; self.anchor = self.cur;
        self.touch();
        Ok(())
    }

    // ---- sort / filter / search ----
    pub fn sort(&mut self, j: usize, kind: SortKind, desc: bool) -> Result<(), GuiError> {
        self.no_job()?;
        let tc = self.tcol(j);
        self.tw().sort_by(tc, kind, desc)?;
        self.after_rows();
        Ok(())
    }
    fn no_job(&self) -> Result<(), GuiError> { if self.job.is_some() || self.agent_busy { Err(GuiError::Busy) } else { Ok(()) } }
    fn apply_filter_result(&mut self, rows: RowSet, pattern: &str, col: Option<usize>) {
        self.view = Some(Arc::new(rows));
        self.filter = Some(Filter { pattern: pattern.to_string(), col });
        self.cur = (0, self.cur.1); self.anchor = self.cur;
        self.clamp();
    }
    /// Synchronous filter (small tables, tests, scripts). The GUI uses `start_filter`.
    pub fn set_filter(&mut self, pattern: &str, col: Option<usize>) -> Result<usize, GuiError> {
        self.no_job()?;
        let re = Regex::new(pattern).map_err(|e| GuiError::Regex(e.to_string()))?;
        let tc = col.map(|j| self.tcol(j));
        let rows = scan_filter(&self.tr(), &re, tc, &AtomicBool::new(false), &AtomicUsize::new(0)).unwrap_or_else(|| RowSet::from_sorted(&[]));
        let n = rows.len();
        self.apply_filter_result(rows, pattern, tc);
        Ok(n)
    }
    pub fn clear_filter(&mut self) { self.filter = None; self.view = None; self.clamp() }
    pub fn filter_active(&self) -> Option<&str> { self.filter.as_ref().map(|f| f.pattern.as_str()) }
    /// Recompute the active filter after the rows changed: synchronously when small, in the background when large (never freezes the UI).
    fn refilter(&mut self) {
        let Some(f) = self.filter.as_ref().map(|f| (f.pattern.clone(), f.col)) else { return };
        if self.tr().nrows() < 100_000 || self.job.is_some() {
            let col = f.1;
            self.view = Regex::new(&f.0).ok().and_then(|re| scan_filter(&self.tr(), &re, col, &AtomicBool::new(false), &AtomicUsize::new(0))).map(Arc::new);
        } else { let _ = self.start_filter_tc(&f.0, f.1, true); }
    }
    /// Search forward/backward from the cursor over displayed cells (row-major, wraps). Moves the cursor on a hit.
    pub fn search(&mut self, pattern: &str, forward: bool) -> Result<bool, GuiError> {
        let re = Regex::new(pattern).map_err(|e| GuiError::Regex(e.to_string()))?;
        self.last_search = Some((pattern.to_string(), forward));
        let spec = self.find_spec(forward);
        let hit = scan_find(&self.tr(), &re, &spec, &AtomicBool::new(false), &AtomicUsize::new(0));
        Ok(self.apply_find(hit))
    }
    fn find_spec(&self, forward: bool) -> FindSpec {
        FindSpec { view: self.view.clone(), h: self.h(), nrows: self.nrows(), cols: self.cols.order.clone(), from: self.cur, forward }
    }
    fn apply_find(&mut self, hit: Option<(usize, usize)>) -> bool {
        match hit { Some(c) => { self.cur = c; self.anchor = c; self.reveal = true; true } None => false }
    }
    pub fn last_search(&self) -> Option<(String, bool)> { self.last_search.clone() }
    pub fn search_again(&mut self, reverse: bool) -> Result<bool, GuiError> {
        match self.last_search.clone() { Some((p, f)) => self.search(&p, f != reverse), None => Ok(false) }
    }

    // ---- background jobs (filter, find, sort): the UI polls, can show progress and cancel ----
    pub fn is_busy(&self) -> bool { self.job.is_some() }
    pub fn is_sorting(&self) -> bool { self.job.as_ref().is_some_and(|j| j.kind == JobKind::Sort) }
    pub fn job_kind(&self) -> Option<JobKind> { self.job.as_ref().map(|j| j.kind) }
    /// (kind, fraction 0..1) of the running job.
    pub fn job_progress(&self) -> Option<(JobKind, f32)> {
        self.job.as_ref().map(|j| (j.kind, if j.total == 0 { 0.0 } else { (j.progress.load(Ordering::Relaxed) as f32 / j.total as f32).min(1.0) }))
    }
    pub fn cancel_job(&mut self) { if let Some(j) = &self.job { j.cancel.store(true, Ordering::Relaxed) } }
    pub fn start_filter(&mut self, pattern: &str, col: Option<usize>) -> Result<(), GuiError> {
        let tc = col.map(|j| self.tcol(j));
        self.start_filter_tc(pattern, tc, false)
    }
    fn start_filter_tc(&mut self, pattern: &str, tc: Option<usize>, keep_cursor: bool) -> Result<(), GuiError> {
        self.no_job()?;
        let re = Regex::new(pattern).map_err(|e| GuiError::Regex(e.to_string()))?;
        let (cancel, progress, tx, rx) = Job::chans();
        let (t, c2, p2, pat) = (self.table.clone(), cancel.clone(), progress.clone(), pattern.to_string());
        let total = self.tr().nrows();
        std::thread::spawn(move || {
            let r = scan_filter(&t.read().unwrap(), &re, tc, &c2, &p2);
            let _ = tx.send(match r { Some(rows) => JobResult::Filter { rows, pattern: pat, col: tc, keep_cursor }, None => JobResult::Cancelled });
        });
        self.job = Some(Job { kind: JobKind::Filter, cancel, progress, total, rx });
        Ok(())
    }
    pub fn start_find(&mut self, pattern: &str, forward: bool) -> Result<(), GuiError> {
        self.no_job()?;
        let re = Regex::new(pattern).map_err(|e| GuiError::Regex(e.to_string()))?;
        self.last_search = Some((pattern.to_string(), forward));
        let spec = self.find_spec(forward);
        let (cancel, progress, tx, rx) = Job::chans();
        let (t, c2, p2) = (self.table.clone(), cancel.clone(), progress.clone());
        let total = spec.nrows.max(1);
        let direct = spec.view.is_none() && spec.cols.iter().enumerate().all(|(i, &c)| i == c); // display order == table order: core's lazy iterator applies
        std::thread::spawn(move || {
            let g = t.read().unwrap();
            let hit = if direct { find_lazy(&g, &re, &spec, &c2, &p2) } else { scan_find(&g, &re, &spec, &c2, &p2) };
            let _ = tx.send(if c2.load(Ordering::Relaxed) { JobResult::Cancelled } else { JobResult::Find(hit) });
        });
        self.job = Some(Job { kind: JobKind::Find, cancel, progress, total, rx });
        Ok(())
    }
    /// Sort in the background (the table is locked for writing meanwhile: callers must not touch the doc until `poll_jobs` reports it finished; `is_sorting`).
    pub fn start_sort(&mut self, j: usize, kind: SortKind, desc: bool) -> Result<(), GuiError> {
        self.no_job()?;
        self.check_edit()?;
        let tc = self.tcol(j);
        let (cancel, progress, tx, rx) = Job::chans();
        let t = self.table.clone();
        let (c2, p2) = (cancel.clone(), progress.clone());
        let t2 = Arc::new(AtomicUsize::new(0));
        let (ready_tx, ready_rx) = channel::<()>();
        std::thread::spawn(move || {
            let mut g = t.write().unwrap();
            let _ = ready_tx.send(());
            let r = g.sort_view(&[quoin_core::SortKey { col: tc, kind, desc }], &c2, &mut |done, total| { p2.store(done as usize, Ordering::Relaxed); t2.store(total as usize, Ordering::Relaxed) });
            let _ = tx.send(match r { Err(quoin_core::SortError::Cancelled) => JobResult::Cancelled, r => JobResult::Sorted(r.map_err(GuiError::from)) });
        });
        let _ = ready_rx.recv(); // the write lock is held before we return: no read can sneak in
        self.job = Some(Job { kind: JobKind::Sort, cancel, progress, total: 0, rx });
        Ok(())
    }
    /// Save in the background: streams under a READ lock (the grid keeps painting, progress + cancel), then a short write lock to rename.
    /// `None` saves to the document's own path. Edits are refused (Busy) until it ends.
    pub fn start_save(&mut self, to: Option<PathBuf>) -> Result<(), GuiError> {
        self.no_job()?;
        let p = to.or_else(|| self.path.clone()).ok_or(GuiError::NeedPath)?;
        let (cancel, progress, tx, rx) = Job::chans();
        let t = self.table.clone();
        let (c2, p2) = (cancel.clone(), progress.clone());
        let p3 = p.clone();
        std::thread::spawn(move || {
            let ticket = {
                let g = t.read().unwrap();
                g.save_stream(&p3, &mut |done, total| { p2.store(if total == 0 { 0 } else { (done as u128 * 1000 / total as u128) as usize }, Ordering::Relaxed); !c2.load(Ordering::Relaxed) })
            };
            let r = match ticket {
                Ok(tk) => t.write().unwrap().save_finish(tk).map(|_| p3.clone()).map_err(GuiError::from),
                Err(SaveError::Cancelled) => { let _ = tx.send(JobResult::Cancelled); return }
                Err(e) => Err(GuiError::from(e)),
            };
            let _ = tx.send(JobResult::Saved(r));
        });
        self.job = Some(Job { kind: JobKind::Save, cancel, progress, total: 1000, rx });
        Ok(())
    }
    /// Declared key from the sidecar, built by a cancellable job under a READ lock (the grid keeps painting), installed with a short write lock.
    /// Edits are refused (Busy) until it ends.
    pub fn start_unique_key(&mut self, names: Vec<String>) -> Result<(), GuiError> {
        self.no_job()?;
        let (cancel, progress, tx, rx) = Job::chans();
        let (t, c2, p2) = (self.table.clone(), cancel.clone(), progress.clone());
        let slow: u64 = std::env::var("QUOIN_SLOW_KEY_MS").ok().and_then(|s| s.parse().ok()).unwrap_or(0); // screenshot/test hook
        std::thread::spawn(move || {
            if slow > 0 { std::thread::sleep(std::time::Duration::from_millis(slow)) }
            let ticket = { let g = t.read().unwrap(); g.build_unique_key_names(&names, quoin_core::UNIQUE_KEY_MEM_ROWS, &c2, &mut |done, total| p2.store(if total == 0 { 0 } else { (done as u128 * 1000 / total as u128) as usize }, Ordering::Relaxed)) };
            let r = match ticket { Ok(tk) => t.write().unwrap().install_unique_key(tk), Err(e) => Err(e) };
            let _ = tx.send(match r { Err(EditError::Cancelled) => JobResult::Cancelled, r => JobResult::Key(r.map_err(GuiError::from)) });
        });
        self.job = Some(Job { kind: JobKind::Key, cancel, progress, total: 1000, rx });
        Ok(())
    }
    /// Start the key from the sidecar as soon as the index is complete and no other job runs.
    fn tick_key(&mut self) {
        if self.pending_key.is_none() || self.job.is_some() || self.agent_busy || self.tr().is_indexing() { return }
        let names = self.pending_key.take().unwrap();
        if let Err(e) = self.start_unique_key(names) { self.status = crate::i18n::tf("st.sk_other", &[("e", e.to_string())]) }
    }
    /// Collect a finished job. Returns true when something changed.
    pub fn poll_jobs(&mut self) -> bool {
        let Some(j) = &self.job else { return false };
        let Ok(res) = j.rx.try_recv() else { return false };
        self.job = None;
        match res {
            JobResult::Filter { rows, pattern, col, keep_cursor } => { let n = rows.len(); let cur = self.cur; self.apply_filter_result(rows, &pattern, col); if keep_cursor { self.cur = cur; self.anchor = cur; self.clamp() } self.status = format!("{n} matching rows") }
            JobResult::Find(hit) => { if !self.apply_find(hit) { self.status = crate::i18n::t("st.no_match").into() } }
            JobResult::Sorted(r) => { match r { Ok(()) => self.after_rows(), Err(e) => self.status = e.to_string() } }
            JobResult::Key(r) => if let Err(e) = r { self.status = match e { GuiError::Edit(EditError::KeyConflict { row, other }) => crate::i18n::tf("st.sk_conflict", &[("row", row.to_string()), ("other", other.to_string())]), e => crate::i18n::tf("st.sk_other", &[("e", e.to_string())]) } },
            JobResult::Saved(r) => match r {
                Ok(p) => { self.stamp = stamp_of(&p); self.status = crate::i18n::tf("st.saved", &[("path", p.display().to_string())]); self.path = Some(p); self.after_rows() }
                Err(e) => self.status = e.to_string(),
            },
            JobResult::Cancelled => self.status = if self.disk_changed().is_some() { crate::i18n::t("err.disk_changed").into() } else { crate::i18n::t("st.cancelled").into() },
        }
        true
    }
    /// Block until the running job ends (tests, scripts).
    pub fn wait_job(&mut self) { while self.job.is_some() { if !self.poll_jobs() { std::thread::sleep(std::time::Duration::from_millis(2)) } } }

    // ---- lazy open / index ----
    pub fn open_lazy(path: &Path, opts: &OpenOptions) -> Result<Doc, GuiError> {
        let t = Table::open_lazy(path, opts)?;
        let mut d = Doc::new(t, Some(path.to_path_buf()));
        d.opts = opts.clone();
        Ok(d)
    }
    pub fn is_indexing(&self) -> bool { self.job.is_none() && self.tr().is_indexing() }
    pub fn index_progress(&self) -> quoin_core::IndexProgress { self.tr().index_progress() }
    /// Pull the rows/errors found by the background index; true if the table grew or changed.
    pub fn poll_index(&mut self) -> bool {
        self.tick_key();
        if self.job.is_some() { return false }
        if !self.tr().is_indexing() { return false }
        let changed = self.tw().poll();
        if self.tr().ncols() != self.cols.ntable { self.reset_cols() }
        if changed { self.version += 1 }
        changed
    }
    /// Cell text for painting, bounded (never decodes a huge field).
    pub fn cell_preview(&self, i: usize, j: usize, max_chars: usize) -> String { preview(&self.tr(), self.trow(i), self.tcol(j), max_chars) }

    // ---- dialect / encoding ----
    fn dialect_with(&self, f: impl FnOnce(&mut Dialect)) -> Dialect { let mut d = self.tr().dialect().clone(); f(&mut d); d }
    pub fn set_delimiter(&mut self, b: u8) -> Result<(), GuiError> { let d = self.dialect_with(|d| d.delim = b); self.tw().set_dialect(d)?; self.touch(); Ok(()) }
    pub fn set_always_quote(&mut self, on: bool) -> Result<(), GuiError> { let d = self.dialect_with(|d| d.always_quote = on); self.tw().set_dialect(d)?; self.touch(); Ok(()) }
    pub fn set_encoding(&mut self, e: Encoding) -> Result<(), GuiError> { self.tw().set_encoding(e)?; self.touch(); Ok(()) }
    pub fn set_eol(&mut self, e: Eol) -> Result<(), GuiError> { self.tw().set_eol(e)?; self.touch(); Ok(()) }
    pub fn set_header(&mut self, on: bool) -> Result<(), GuiError> { self.tw().set_header(on)?; self.reset_cols(); self.after_rows(); Ok(()) }

    // ---- undo / redo ----
    fn after_history(&mut self) {
        if self.tr().ncols() != self.cols.ntable { self.reset_cols() }
        self.edit = None;
        self.after_rows();
    }
    pub fn undo(&mut self) -> bool {
        // a type change made after the last table edit is undone first
        if self.type_step_next(false) { let r = self.types.undo(); self.after_type_move(); return r }
        let r = self.tw().undo(); if r { self.after_history() } r
    }
    pub fn redo(&mut self) -> bool {
        if self.type_step_next(true) { let r = self.types.redo(); self.after_type_move(); return r }
        let r = self.tw().redo(); if r { self.after_history() } r
    }
    /// True when the next undo (or redo) step is a type change rather than a table edit.
    pub fn type_step_next(&self, redo: bool) -> bool {
        let t = self.tr();
        if redo { !t.can_redo() && self.types.redo_stamp() == Some(t.undo_depth()) } else { self.types.undo_stamp() == Some(t.undo_depth()) }
    }
    pub fn can_undo(&self) -> bool { self.tr().can_undo() || self.types.can_undo() }
    pub fn can_redo(&self) -> bool { self.tr().can_redo() || self.types.can_redo() }
    fn after_type_move(&mut self) {
        self.version += 1;
        self.fitted = false;
        let Some(m) = self.types.last.clone() else { return };
        let label = |x: &(Option<quoin_core::TypeSpec>, bool)| x.0.as_ref().map_or(crate::i18n::t("type.auto").to_string(), |s| s.ty.name().to_string());
        self.status = crate::i18n::tf("st.type_move", &[("what", crate::i18n::t(if m.redo { "st.type_redone" } else { "st.type_undone" }).to_string()), ("from", label(&m.from)), ("to", label(&m.to)), ("name", m.name.to_string())]);
        if let Some(p) = self.path.clone() { if let Err(e) = self.types.sync_sidecar(&p) { self.status = e.to_string() } }
    }
    /// Set (`Some`) or clear (`None`) the type of a column: one undo step, ordered with the cell edits.
    pub fn apply_type(&mut self, name: &str, spec: Option<quoin_core::TypeSpec>, remember: bool) -> Result<(), String> {
        let stamp = self.tr().undo_depth();
        self.types.apply_at(name, spec, remember, stamp);
        self.fitted = false;
        self.version += 1;
        if remember { if let Some(p) = self.path.clone() { return self.types.save_sidecar(&p).map_err(|e| e.to_string()) } }
        Ok(())
    }

    // ---- file ----
    pub fn save(&mut self) -> Result<(), GuiError> {
        let p = self.path.clone().ok_or(GuiError::NeedPath)?;
        self.tw().save(&p)?;
        self.stamp = stamp_of(&p);
        self.status = crate::i18n::tf("st.saved", &[("path", p.display().to_string())]);
        Ok(())
    }
    pub fn save_as(&mut self, p: &Path) -> Result<(), GuiError> {
        self.tw().save(p)?;
        self.path = Some(p.to_path_buf());
        self.stamp = stamp_of(p);
        self.status = crate::i18n::tf("st.saved", &[("path", p.display().to_string())]);
        Ok(())
    }
    /// Core's sticky verdict: the mapped file was truncated or grew under us. Reads return nothing then; show a banner and re-open.
    pub fn disk_changed(&self) -> Option<quoin_core::DiskState> { match self.tr().disk_state() { quoin_core::DiskState::Ok => None, s => Some(s) } }
    pub fn check_disk(&self) -> DiskState {
        let Some(p) = self.path.as_deref() else { return DiskState::Same };
        match (stamp_of(p), self.stamp) { (None, _) => DiskState::Missing, (Some(a), Some(b)) if a == b => DiskState::Same, _ => DiskState::Changed }
    }
    pub fn acknowledge_disk(&mut self) { if let Some(p) = self.path.as_deref() { self.stamp = stamp_of(p) } }
    pub fn reload(&mut self) -> Result<(), GuiError> {
        let p = self.path.clone().ok_or(GuiError::NeedPath)?;
        let t = Table::open(&p, &self.opts)?;
        let (cur, w, f) = (self.cur, self.cols.widths.clone(), self.cols.frozen);
        self.table = Arc::new(RwLock::new(t));
        self.reset_cols();
        if w.len() == self.cols.widths.len() { self.cols.widths = w; self.cols.frozen = f }
        self.edit = None;
        self.stamp = stamp_of(&p);
        self.cur = cur; self.anchor = cur;
        self.after_rows();
        self.status = crate::i18n::t("st.reloaded_disk").into();
        Ok(())
    }

    // ---- strict state: badge, grouped errors, repair preview ----
    pub fn badge(&self) -> Badge {
        let t = self.tr();
        let a = t.allow();
        if a != quoin_core::Allow::default() { return Badge::Lenient(a.names().join(",")) }
        if t.is_indexing() { let p = t.index_progress(); return Badge::Indexing(if p.bytes_total == 0 { 100 } else { (p.bytes_done as f64 * 100.0 / p.bytes_total as f64) as u32 }) }
        match t.error_count() { 0 => Badge::Strict, n => Badge::StrictErrors(n) }
    }
    /// Errors grouped by class, most severe first. Only classes that are present are listed (and offer a repair).
    pub fn error_groups(&self) -> Vec<ErrorGroup> {
        let t = self.tr();
        let mut gs: Vec<ErrorGroup> = vec![];
        for (i, e) in t.errors().iter().enumerate() {
            let c = e.kind.class();
            match gs.iter_mut().find(|g| g.class == c) { Some(g) => { g.count += 1; g.indices.push(i) } None => gs.push(ErrorGroup { class: c, count: 1, indices: vec![i], repair: repair_for(c, &t) }) }
        }
        gs.sort_by_key(|g| severity(g.class));
        gs
    }
    pub fn repair_preview(&self, class: &str) -> Vec<PreviewRow> {
        let t = self.tr();
        let mut out = vec![];
        let names: Vec<String> = if t.header_rows() == 1 { (0..t.ncols()).map(|c| t.get(0, c).into_owned()).collect() } else { vec![] };
        for e in t.errors().iter().filter(|e| e.kind.class() == class).take(200) {
            let loc = match (e.line, e.col) { (Some(l), Some(c)) => format!("{l}:{c}"), _ => "?".into() };
            let (before, after) = match (&e.kind, e.row, e.field) {
                (ErrorKind::Ragged { expected, found }, Some(r), _) => {
                    let b: Vec<String> = (0..t.row_len(r)).map(|c| t.get(r, c).into_owned()).collect();
                    let mut a = b.clone();
                    if found < expected { a.extend(std::iter::repeat_n(String::new(), expected - found)) }
                    (b.join(","), if found < expected { a.join(",") } else { crate::i18n::tf("rp.too_many", &[("b", b.join(","))]) })
                }
                (ErrorKind::DuplicateHeader, _, Some(f)) => {
                    let n = names.get(f).cloned().unwrap_or_default();
                    let k = names[..=f.min(names.len().saturating_sub(1))].iter().filter(|x| **x == n).count();
                    (n.clone(), format!("{n}_{k}"))
                }
                (ErrorKind::EmptyHeader, _, Some(f)) => (String::new(), crate::i18n::tf("rp.col", &[("n", (f + 1).to_string())])),
                (ErrorKind::StrayQuote | ErrorKind::TextAfterQuote | ErrorKind::UnterminatedQuote, Some(r), Some(f)) => {
                    let raw = t.raw(r, f);
                    let raw: String = raw.chars().take(80).collect();
                    (raw.clone(), format!("\"{}\"", raw.trim_matches('"').replace('"', "\"\"")))
                }
                (ErrorKind::MixedEol, _, _) => (crate::i18n::t("rp.eol_minor").to_string(), crate::i18n::t("rp.eol_major").to_string()),
                _ => (e.message.clone(), crate::i18n::t("rp.nothing").to_string()),
            };
            out.push(PreviewRow { loc, before, after });
        }
        out
    }
    /// Apply the repair of a class: one undo step (except Accept*). Returns the fixed count.
    pub fn apply_repair(&mut self, class: &str) -> usize {
        let r = { let t = self.tr(); repair_for(class, &t) };
        match r { Some(r) => self.repair(r), None => 0 }
    }

    // ---- errors ----
    pub fn repair(&mut self, r: Repair) -> usize { let n = self.tw().repair(r); self.reset_cols(); self.after_rows(); n }
    pub fn jump_to_error(&mut self, i: usize) {
        let Some((row, field)) = self.tr().errors().get(i).map(|e| (e.row, e.field)) else { return };
        self.clear_filter();
        if let Some(r) = row { self.cur.0 = r.saturating_sub(self.h()) }
        if let Some(f) = field { self.cur.1 = self.cols.order.iter().position(|&o| o == f).unwrap_or(0) }
        self.clamp();
        self.anchor = self.cur;
    }
}

/// Parse clipboard text (TSV with optional "quoted" cells, as Excel/Sheets copy).
pub fn parse_tsv(text: &str) -> Vec<Vec<String>> {
    let mut rows: Vec<Vec<String>> = vec![];
    let mut row: Vec<String> = vec![];
    let mut cell = String::new();
    let mut it = text.chars().peekable();
    let mut at_cell_start = true;
    let mut any = false;
    while let Some(ch) = it.next() {
        any = true;
        match ch {
            '"' if at_cell_start => {
                loop {
                    match it.next() {
                        Some('"') => { if it.peek() == Some(&'"') { it.next(); cell.push('"') } else { break } }
                        Some(c) => cell.push(c),
                        None => break,
                    }
                }
                at_cell_start = false;
            }
            '\t' => { row.push(std::mem::take(&mut cell)); at_cell_start = true }
            '\r' => {}
            '\n' => { row.push(std::mem::take(&mut cell)); rows.push(std::mem::take(&mut row)); at_cell_start = true; any = false }
            c => { cell.push(c); at_cell_start = false }
        }
    }
    if any || !row.is_empty() { row.push(cell); rows.push(row) }
    rows
}

#[derive(Debug, PartialEq, Eq)]
pub enum CloseOutcome { Closed, NeedsConfirm }

#[derive(Default)]
pub struct Workspace { pub docs: Vec<Doc>, pub active: usize }
impl Workspace {
    pub fn add(&mut self, d: Doc) { self.docs.push(d); self.active = self.docs.len() - 1 }
    pub fn open_path(&mut self, p: &Path, o: &OpenOptions) -> Result<(), GuiError> {
        if let Some(i) = self.docs.iter().position(|d| d.path().is_some_and(|q| same_file(q, p))) { self.active = i; return Ok(()) }
        self.add(Doc::open(p, o)?);
        Ok(())
    }
    pub fn request_close(&mut self, i: usize) -> CloseOutcome {
        if self.docs.get(i).is_some_and(|d| d.is_dirty()) { return CloseOutcome::NeedsConfirm }
        self.close_forced(i);
        CloseOutcome::Closed
    }
    pub fn close_forced(&mut self, i: usize) {
        if i < self.docs.len() { self.docs.remove(i) }
        else { return };
        if self.active >= self.docs.len() { self.active = self.docs.len().saturating_sub(1) }
    }
    pub fn dirty_titles(&self) -> Vec<String> { self.docs.iter().filter(|d| d.is_dirty()).map(|d| d.title()).collect() }
    /// The active doc, unless it is being sorted (its table is write-locked: nothing may read it).
    pub fn cur(&mut self) -> Option<&mut Doc> { self.docs.get_mut(self.active).filter(|d| !d.is_sorting()) }
}
fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) { (Ok(x), Ok(y)) => x == y, _ => a == b }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobKind { Filter, Find, Sort, Save, Key }
enum JobResult { Key(Result<(), GuiError>), Saved(Result<PathBuf, GuiError>), Filter { rows: RowSet, pattern: String, col: Option<usize>, keep_cursor: bool }, Find(Option<(usize, usize)>), Sorted(Result<(), GuiError>), Cancelled }
struct Job { kind: JobKind, cancel: Arc<AtomicBool>, progress: Arc<AtomicUsize>, total: usize, rx: Receiver<JobResult> }
impl Job {
    fn chans() -> (Arc<AtomicBool>, Arc<AtomicUsize>, std::sync::mpsc::Sender<JobResult>, Receiver<JobResult>) {
        let (tx, rx) = channel();
        (Arc::new(AtomicBool::new(false)), Arc::new(AtomicUsize::new(0)), tx, rx)
    }
}

pub struct FindSpec { view: Option<Arc<RowSet>>, h: usize, nrows: usize, cols: Vec<usize>, from: (usize, usize), forward: bool }

/// Parallel regex filter over data rows. None if cancelled. Never iterates on the UI thread when called from a job.
pub fn scan_filter(t: &Table, re: &Regex, col: Option<usize>, cancel: &AtomicBool, progress: &AtomicUsize) -> Option<RowSet> {
    let (h, n) = (t.header_rows(), t.nrows());
    if n <= h { return Some(RowSet::from_sorted(&[])) }
    // core's parallel, cancellable scan (drops the pages it has read); indices are view rows (header included), same as ours
    let t0 = std::time::Instant::now();
    let hits = t.filter_view(col, re, cancel, &mut |done, _| progress.store(done as usize, Ordering::Relaxed)).ok()?;
    let t1 = t0.elapsed();
    let mut words = vec![0u64; n.div_ceil(64)];
    for r in hits { let r = r as usize; words[r / 64] |= 1 << (r % 64) }
    let rs = RowSet::from_words(words, n);
    if std::env::var_os("QUOIN_TIMING").is_some() { eprintln!("[timing] scan_filter: filter_view {:.1} s ({} hits), bitmap+rank {:.1} s", t1.as_secs_f64(), rs.len(), (t0.elapsed() - t1).as_secs_f64()) }
    Some(rs)
}

/// Same result as `scan_find` for an unfiltered view in table column order, through core's lazy `find_iter`
/// (checkpointed row blocks, scanned pages dropped as it goes). Display coordinates in and out.
pub fn find_lazy(t: &Table, re: &Regex, s: &FindSpec, cancel: &AtomicBool, progress: &AtomicUsize) -> Option<(usize, usize)> {
    use quoin_core::{FindOpts, FindStep};
    let mut it = t.find_iter(re, FindOpts { from: (s.h + s.from.0, s.from.1), forward: s.forward, ..FindOpts::default() }).with_cancel(cancel);
    let mut seen = 0usize;
    loop {
        let r = it.step(8192);
        let done = it.progress().0;
        progress.fetch_add(done.saturating_sub(seen), Ordering::Relaxed);
        seen = done;
        match r { FindStep::Match(r, c) => return Some((r - s.h, c)), FindStep::Pending => {} FindStep::Done | FindStep::DiskChanged => return None, _ => return None }
    }
}

/// Next match from the cursor over displayed cells (row-major, wraps), display coordinates.
pub fn scan_find(t: &Table, re: &Regex, s: &FindSpec, cancel: &AtomicBool, progress: &AtomicUsize) -> Option<(usize, usize)> {
    let (nr, nc) = (s.nrows, s.cols.len());
    if nr == 0 || nc == 0 { return None }
    let total = nr * nc;
    let start = s.from.0 * nc + s.from.1;
    let trow = |i: usize| match &s.view { Some(v) => v.get(i).unwrap_or(usize::MAX), None => s.h + i };
    let mut last_row = usize::MAX;
    for k in 1..=total {
        let idx = if s.forward { (start + k) % total } else { (start + total - (k % total)) % total };
        let (i, j) = (idx / nc, idx % nc);
        if i != last_row { last_row = i; if i % 1024 == 0 { if cancel.load(Ordering::Relaxed) { return None } progress.fetch_add(1024, Ordering::Relaxed); } }
        if re.is_match(&t.get(trow(i), s.cols[j])) { return Some((i, j)) }
    }
    None
}

/// Display text of a cell, bounded: never decodes a 100 MB field.
pub fn preview(t: &Table, tr: usize, tc: usize, max_chars: usize) -> String {
    let raw_ok = t.cell_range(tr, tc).is_some();
    let mut s: String = if raw_ok {
        let raw = t.raw(tr, tc);
        if raw.len() > 1024 {
            let mut end = (max_chars * 4).min(raw.len());
            while !raw.is_char_boundary(end) { end -= 1 }
            let sl = &raw[..end];
            if t.dialect().quote.is_some_and(|q| sl.as_bytes().first() == Some(&q)) { sl[1..].replace("\"\"", "\"") } else { sl.to_string() }
        } else { t.get(tr, tc).into_owned() }
    } else { t.get(tr, tc).into_owned() };
    if s.contains(['\n', '\r', '\t']) { s = s.replace("\r\n", "\u{b6}").replace(['\n', '\r'], "\u{b6}").replace('\t', " ") }
    let mut w = 0usize; let mut end = s.len();
    for (i, ch) in s.char_indices() {
        w += if (ch as u32) >= 0x2E80 { 2 } else { 1 };
        if w > max_chars { end = i; break }
    }
    if end < s.len() {
        s.truncate(end);
        if let Some((i, _)) = s.char_indices().last() { s.truncate(i); s.push('\u{2026}') }
    }
    s
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Badge { Strict, StrictErrors(usize), Indexing(u32), Lenient(String) }
pub struct ErrorGroup { pub class: &'static str, pub count: usize, pub indices: Vec<usize>, pub repair: Option<Repair> }
#[derive(Clone, Debug)]
pub struct PreviewRow { pub loc: String, pub before: String, pub after: String }

fn severity(class: &str) -> u8 {
    match class { "utf16_bom" | "invalid_utf8" | "encoding_mismatch" => 0, "unterminated_quote" | "stray_quote" | "text_after_quote" => 1, "ragged" | "mixed_line_endings" => 2, _ => 3 }
}
fn repair_for(class: &str, t: &Table) -> Option<Repair> {
    Some(match class {
        "ragged" => Repair::PadRagged,
        "mixed_line_endings" => { let c = t.eol_counts(); let max = c.iter().enumerate().max_by_key(|(_, n)| **n).map_or(0, |(i, _)| i); Repair::NormalizeEol([Eol::Lf, Eol::CrLf, Eol::Cr][max]) }
        "stray_quote" | "text_after_quote" | "unterminated_quote" => Repair::FixQuotes,
        "duplicate_header" | "empty_header" => Repair::RenameHeaders,
        "invalid_utf8" => Repair::AcceptLossy,
        "encoding_mismatch" => Repair::AcceptEncoding,
        _ => return None,
    })
}

const SAMPLE_ROWS: usize = 20_000;
struct LazyColumnSource { table: Arc<RwLock<Table>>, col: usize, built: std::sync::OnceLock<crate::completion::ColumnValuesSource> }
impl crate::completion::CompletionSource for LazyColumnSource {
    fn complete(&self, ctx: &crate::completion::CompletionCtx) -> Vec<crate::completion::Candidate> {
        self.built.get_or_init(|| {
            let t = self.table.read().unwrap();
            let (h, n) = (t.header_rows(), t.nrows());
            let vals = (h..n.min(h + SAMPLE_ROWS)).filter(|&r| t.cell_range(r, self.col).is_none_or(|(a, b)| b - a <= 200)).map(|r| t.get(r, self.col).into_owned()).collect();
            crate::completion::ColumnValuesSource::new(vals)
        }).complete(ctx)
    }
}

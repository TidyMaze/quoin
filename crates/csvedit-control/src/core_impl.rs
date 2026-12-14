//! Reference [`Controller`] over csvedit-core. Used directly by `csvedit-mcp` in headless mode, and as the model
//! (and test oracle) for a GUI implementation.
use crate::controller::Controller;
use crate::policy::PathPolicy;
use crate::protocol::limits::*;
use crate::protocol::*;
use crate::transport::random_hex;
use csvedit_core as core;
use csvedit_core::Table;
use regex::RegexBuilder;
use std::collections::HashMap;
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::path::{Path, PathBuf};

const MAX_VIEWS: usize = 16;
const MAX_PROPOSALS: usize = 64;
/// Cell changes listed per bulk edit (set_block / fill / replace); the rest is counted in one summary change.
const MAX_EDIT_CELLS: usize = 200;
// Memory guards (the whole process must stay under 1 GB RSS on any file size): a view is a Vec<usize> (8 bytes a row).
/// Above this many cells a proposal is previewed on the real table (cell edits only) instead of on a scratch copy.
const SCRATCH_MAX_CELLS: usize = 5_000_000;
/// Soft budget on characters returned by one read_range (the page ends early and says where to continue).
const RANGE_CHAR_BUDGET: usize = 100_000;

/// Row numbers of a view (core row indexes). `Perm` = a whole-table sort from core's external sort (u32, may live in a temp file).
enum Rows { Vec(Vec<usize>), Perm(core::Perm, usize) }
impl Rows {
    fn len(&self) -> usize { match self { Rows::Vec(v) => v.len(), Rows::Perm(p, _) => p.len() } }
    fn get(&self, i: usize) -> usize { match self { Rows::Vec(v) => v[i], Rows::Perm(p, h) => p.get(i) as usize + h } }
    fn iter(&self) -> Box<dyn Iterator<Item = usize> + '_> { match self { Rows::Vec(v) => Box::new(v.iter().copied()), Rows::Perm(..) => Box::new((0..self.len()).map(|i| self.get(i))) } }
}
/// Row caps that keep the process under 1 GB (a view is 8 bytes a row). Tests lower them instead of building millions of rows.
#[derive(Clone, Copy, Debug)]
pub struct Caps { pub view: usize, pub sort_view: usize, pub diff: usize }
impl Default for Caps { fn default() -> Self { Caps { view: 10_000_000, sort_view: 4_000_000, diff: 2_000_000 } } }

struct View { rows: Rows, generation: u64 }

struct Tab {
    id: TabId,
    path: Option<PathBuf>,
    table: Arc<RwLock<Table>>,
    /// Bumped by every mutation (edit, undo, redo, repair): views and proposals made earlier are stale.
    generation: u64,
    views: Vec<(String, View)>,
    agent_write: bool,
    /// Modification time of the file when it was opened / last saved by us, and whether a change was already reported.
    stamp: Option<std::time::SystemTime>,
    notified: bool,
    /// Column settings and grid view state: the `<file>.csvedit.json` sidecar (written by the set_* tools, never touching the CSV).
    sidecar: core::Sidecar,
    sidecar_note: Option<String>,
}

impl Tab {
    fn load_sidecar(&mut self) {
        let Some(p) = self.path.as_deref() else { return };
        match core::Sidecar::load(p) { Ok(s) => { self.sidecar = s.unwrap_or_default(); self.sidecar_note = None } Err(e) => { self.sidecar = core::Sidecar::default(); self.sidecar_note = Some(e.to_string()) } }
        // the stored unique key is enforced by core from now on; one the data already breaks is reported, not applied
        if !self.sidecar.unique_key.is_empty() {
            let keys = self.sidecar.unique_key.clone();
            let r = self.tbm().set_unique_key_names(&keys);
            if let Err(e) = r { self.sidecar_note = Some(format!("unique key {keys:?} not applied: {e}")) }
        }
    }
    /// Persist the sidecar (an empty set removes the file). Nothing is written for a tab without a file.
    fn store_sidecar(&self) -> R<()> {
        match self.path.as_deref() { Some(p) => self.sidecar.save(p).map_err(|e| ControlError::Io { message: e.to_string() }), None => Ok(()) }
    }
    fn tb(&self) -> RwLockReadGuard<'_, Table> { self.table.read().unwrap_or_else(|e| e.into_inner()) }
    fn tbm(&self) -> RwLockWriteGuard<'_, Table> { self.table.write().unwrap_or_else(|e| e.into_inner()) }
}

enum Stored { Edits(Vec<Edit>), Repair(RepairClass, Option<core::Eol>) }
struct Pending { tab: TabId, generation: u64, what: Stored }

pub struct CoreController {
    tabs: Vec<Tab>,
    next_tab: usize,
    next_view: usize,
    next_approval: usize,
    policy: PathPolicy,
    default_write: bool,
    stats_budget: std::time::Duration,
    caps: Caps,
    events: Vec<Event>,
    pending: Vec<(String, Pending)>,
}

type R<T> = Result<T, ControlError>;
fn bad<T>(m: impl Into<String>) -> R<T> { Err(ControlError::BadArgument { message: m.into() }) }

impl CoreController {
    /// `default_write`: agent writes enabled on every tab opened from now on (headless `--allow-write`).
    pub fn new(policy: PathPolicy, default_write: bool) -> Self {
        CoreController { tabs: vec![], next_tab: 1, next_view: 1, next_approval: 1, policy, default_write, stats_budget: std::time::Duration::from_secs(20), caps: Caps::default(), events: vec![], pending: vec![] }
    }
    pub fn policy_mut(&mut self) -> &mut PathPolicy { &mut self.policy }
    /// The user's switch (GUI toggle). Not reachable through the protocol.
    pub fn set_agent_write(&mut self, tab: &str, on: bool) -> R<()> { self.tab_mut(tab)?.agent_write = on; Ok(()) }
    /// Wall-clock budget of one column_stats call (default 20 s): the scan stops there and the reply says `approx`.
    pub fn set_caps(&mut self, caps: Caps) { self.caps = caps }
    pub fn set_stats_budget(&mut self, d: std::time::Duration) { self.stats_budget = d }
    pub fn table(&self, tab: &str) -> Option<RwLockReadGuard<'_, Table>> { self.tabs.iter().find(|t| t.id == tab).map(|t| t.tb()) }
    /// Host API (the GUI): share a table the user already has open. Same Arc twice = same tab id. The path joins the sandbox.
    pub fn attach_table(&mut self, path: Option<PathBuf>, table: Arc<RwLock<Table>>) -> TabInfo {
        if let Some(t) = self.tabs.iter().find(|t| Arc::ptr_eq(&t.table, &table)) { return Self::info(t) }
        if let Some(p) = &path { let _ = self.policy.allow_file(p); }
        let id = format!("t{}", self.next_tab);
        self.next_tab += 1;
        self.tabs.push(Tab { id: id.clone(), path: path.and_then(|p| p.canonicalize().ok().or(Some(p))), table, generation: 0, views: vec![], agent_write: self.default_write, stamp: None, notified: false, sidecar: core::Sidecar::default(), sidecar_note: None });
        self.events.push(Event::TabOpened { tab: id });
        { let l = self.tabs.last_mut().unwrap(); l.stamp = l.path.as_deref().and_then(mtime); l.load_sidecar(); }
        Self::info(self.tabs.last().unwrap())
    }
    pub fn detach_table(&mut self, tab: &str) {
        self.tabs.retain(|t| t.id != tab);
        self.pending.retain(|(_, p)| p.tab != tab);
    }
    /// The user changed the table (edit, sort, filter...): views and proposals made earlier die with `Stale`.
    pub fn external_change(&mut self, tab: &str) { if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab) { t.generation += 1 } }
    pub fn tab_for_arc(&self, table: &Arc<RwLock<Table>>) -> Option<TabId> { self.tabs.iter().find(|t| Arc::ptr_eq(&t.table, table)).map(|t| t.id.clone()) }
    /// Open a file the user passed on the command line (also allows it in the sandbox).
    pub fn open_user_file(&mut self, path: &Path, spec: &OpenSpec) -> R<TabInfo> {
        self.policy.allow_file(path).map_err(|e| ControlError::OpenFailed { message: format!("{}: {e}", path.display()) })?;
        match self.open(&path.to_string_lossy(), spec)? { Reply::Opened { tab, .. } => Ok(tab), _ => unreachable!() }
    }

    fn tab(&self, id: &str) -> R<&Tab> { self.tabs.iter().find(|t| t.id == id).ok_or_else(|| ControlError::UnknownTab { tab: id.into() }) }
    fn tab_mut(&mut self, id: &str) -> R<&mut Tab> { self.tabs.iter_mut().find(|t| t.id == id).ok_or_else(|| ControlError::UnknownTab { tab: id.into() }) }

    fn info(t: &Tab) -> TabInfo {
        let h = t.tb().header_rows();
        TabInfo {
            id: t.id.clone(), path: t.path.as_ref().map(|p| p.display().to_string()),
            name: t.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| t.id.clone()),
            rows: t.tb().nrows().saturating_sub(h), cols: t.tb().ncols(), mode: t.tb().mode_label(), errors: t.tb().error_count(),
            read_only: t.tb().is_read_only(), dirty: t.tb().is_dirty(), agent_write: t.agent_write,
        }
    }

    // ------------------------------------------------------------ open
    fn open_options(spec: &OpenSpec) -> R<core::OpenOptions> {
        let mut o = core::OpenOptions::default();
        if let Some(d) = &spec.delimiter {
            o.delimiter = Some(match d.as_str() { "tab" | "\\t" => b'\t', s if s.len() == 1 => s.as_bytes()[0], _ => return bad("delimiter must be one ASCII character or \"tab\"") });
        }
        o.sniff = spec.sniff;
        if let Some(h) = spec.header { o.header = h }
        if let Some(e) = &spec.encoding { o.encoding = Some(core::Encoding::parse(e).ok_or_else(|| ControlError::BadArgument { message: format!("unknown encoding '{e}' (utf-16le, utf-16be)") })?) }
        for a in &spec.allow {
            match a.as_str() {
                "ragged" => o.allow.ragged = true, "stray-quotes" => o.allow.stray_quotes = true, "text-after-quote" => o.allow.text_after_quote = true,
                "unterminated" => o.allow.unterminated = true, "mixed-eol" => o.allow.mixed_eol = true, "lossy-utf8" => o.allow.lossy_utf8 = true,
                "encoding-mismatch" => o.allow.encoding_mismatch = true, "header-names" => o.allow.header_names = true,
                other => return bad(format!("unknown allow flag '{other}'")),
            }
        }
        Ok(o)
    }
    fn open_table(path: &Path, spec: &OpenSpec) -> R<Table> {
        let opts = Self::open_options(spec)?;
        Table::open(path, &opts).map_err(|e| ControlError::OpenFailed { message: match e {
            core::OpenError::DelimiterUnconfirmed { proposed } => format!("{}: delimiter not confirmed (strict mode never guesses). Sniffed {:?}: pass spec.delimiter (e.g. \"{}\") or spec.sniff=true to accept it.", path.display(), proposed as char, proposed as char),
            other => format!("{}: {other}", path.display()),
        } })
    }
    fn open(&mut self, path: &str, spec: &OpenSpec) -> R<Reply> {
        let canon = self.policy.check_read(path)?;
        if let Some(t) = self.tabs.iter().find(|t| t.path.as_deref() == Some(canon.as_path())) {
            return Ok(Reply::Opened { tab: Self::info(t), already_open: true });
        }
        let table = Self::open_table(&canon, spec)?;
        let id = format!("t{}", self.next_tab);
        self.next_tab += 1;
        self.tabs.push(Tab { id: id.clone(), path: Some(canon), table: Arc::new(RwLock::new(table)), generation: 0, views: vec![], agent_write: self.default_write, stamp: None, notified: false, sidecar: core::Sidecar::default(), sidecar_note: None });
        self.events.push(Event::TabOpened { tab: id });
        { let l = self.tabs.last_mut().unwrap(); l.stamp = l.path.as_deref().and_then(mtime); l.load_sidecar(); }
        Ok(Reply::Opened { tab: Self::info(self.tabs.last().unwrap()), already_open: false })
    }

    // ------------------------------------------------------------ helpers
    fn col(t: &Table, spec: &str) -> R<usize> {
        t.resolve_col(spec).ok_or_else(|| {
            let names = t.header_names();
            let shown: Vec<_> = names.iter().take(20).cloned().collect();
            ControlError::BadArgument { message: format!("unknown column '{spec}'. Columns: {}{} (or a 1-based number)", shown.join(", "), if names.len() > 20 { ", ..." } else { "" }) }
        })
    }
    /// Agent row number (1-based data row; 0 = header) -> core row index.
    fn core_row(t: &Table, n: usize) -> R<usize> {
        let h = t.header_rows();
        let data = t.nrows() - h;
        if n == 0 { return if h == 1 { Ok(0) } else { bad("this file has no header row: rows start at 1") } }
        if n > data { return bad(format!("row {n} out of range: the file has {data} data row(s)")) }
        Ok(n - 1 + h)
    }
    fn row_no(t: &Table, core_row: usize) -> usize { core_row + 1 - t.header_rows() }
    fn cell(t: &Table, r: usize, c: usize) -> String { if c < t.row_len(r) { t.get(r, c).into_owned() } else { String::new() } }
    fn clip(s: String, truncated: &mut usize) -> String {
        if s.chars().count() <= MAX_CELL_CHARS { return s }
        *truncated += 1;
        let mut o: String = s.chars().take(MAX_CELL_CHARS).collect();
        o.push('…');
        o
    }
    fn view_rows<'a>(t: &'a Tab, view: &Option<String>) -> R<Option<&'a View>> {
        match view {
            None => Ok(None),
            Some(v) => {
                let (_, vw) = t.views.iter().find(|(id, _)| id == v).ok_or_else(|| ControlError::UnknownView { view: v.clone() })?;
                if vw.generation != t.generation { return Err(ControlError::Stale { what: format!("view {v}") }) }
                Ok(Some(vw))
            }
        }
    }
    /// Rows of a view or of the whole table, streamed (never materialised: a 10 GB file has ~70M rows).
    fn row_iter<'a>(tb: &'a Table, v: Option<&'a View>) -> Box<dyn Iterator<Item = usize> + 'a> {
        match v { Some(v) => v.rows.iter(), None => Box::new(tb.header_rows()..tb.nrows()) }
    }
    fn regex(p: &str, ic: bool) -> R<regex::Regex> {
        RegexBuilder::new(p).case_insensitive(ic).size_limit(1 << 20).build().map_err(|e| ControlError::BadArgument { message: format!("invalid regex: {e}") })
    }
    fn need_clean(t: &Table) -> R<()> { if t.is_read_only() { Err(ControlError::ReadOnly { count: t.error_count() }) } else { Ok(()) } }

    // ------------------------------------------------------------ reads
    /// Column types from the first SAMPLE_ROWS data rows only (a full scan of a 10 GB file takes minutes). Same lattice as
    /// the core's inference: empty < int < float < text; bool and date only when every non-empty sample agrees.
    fn sample_types(tb: &Table, ncols: usize) -> Vec<&'static str> {
        const SAMPLE_ROWS: usize = 1000;
        let h = tb.header_rows();
        let end = tb.nrows().min(h + SAMPLE_ROWS);
        (0..ncols).map(|c| {
            let mut seen: Option<&'static str> = None;
            for r in h..end {
                if c >= tb.row_len(r) { continue }
                let v = tb.get(r, c);
                let t = v.trim();
                if t.is_empty() { continue }
                let l = t.to_ascii_lowercase();
                let ty = if l == "true" || l == "false" { "bool" } else if t.parse::<i64>().is_ok() { "int" }
                    else if t.parse::<f64>().is_ok() && !l.contains("inf") && !l.contains("nan") { "float" }
                    else if t.len() >= 10 && t.as_bytes()[4] == t.as_bytes()[7] && matches!(t.as_bytes()[4], b'-' | b'/') && t.as_bytes()[..4].iter().all(u8::is_ascii_digit) { "date" }
                    else { "text" };
                seen = match (seen, ty) { (None, t) => Some(t), (Some(a), b) if a == b => Some(a), (Some("int"), "float") | (Some("float"), "int") => Some("float"), _ => Some("text") };
            }
            seen.unwrap_or("empty")
        }).collect()
    }

    fn file_info(&self, id: &str) -> R<Reply> {
        let t = self.tab(id)?;
        let tbg = t.tb(); let tb = &*tbg;
        let d = tb.dialect();
        let names = tb.header_names();
        let sample = Self::sample_types(tb, names.len());
        let hint = if tb.is_read_only() { Some(format!("{} strict error(s): the table is read-only. validate lists them; repair previews fixes.", tb.error_count())) } else { None };
        let sn = tb.sniff_delimiter();
        Ok(Reply::Info(FileInfo {
            sniffed_delimiter: Some(if sn == b'\t' { "tab".to_string() } else { (sn as char).to_string() }),
            tab: Self::info(t), delimiter: if d.delim == b'\t' { "tab".into() } else { (d.delim as char).to_string() }, quote: d.quote.map(|q| (q as char).to_string()),
            encoding: tb.encoding().name().into(), eol: tb.default_eol().name().into(), header: tb.header_rows() == 1,
            columns: names.iter().enumerate().map(|(i, n)| ColumnInfo { index: i + 1, name: n.clone(), ty: sample[i].into() }).collect(),
            can_undo: tb.can_undo(), can_redo: tb.can_redo(), hint,
        }))
    }

    fn validate(&self, id: &str, offset: usize, limit: usize) -> R<Reply> {
        let t = self.tab(id)?;
        let limit = page(limit, 50, MAX_ERRORS);
        let tbg = t.tb();
        let all = tbg.errors();
        let items: Vec<ErrorItem> = all.iter().skip(offset).take(limit).map(|e| ErrorItem {
            line: e.line, col: e.col, offset: e.offset, class: e.kind.class().into(), message: e.message.clone(),
        }).collect();
        let total = t.tb().error_count();
        let end = offset + items.len();
        let note = if total > all.len() { Some(format!("the core lists the first {} of {total} errors; the repair preview covers all", all.len())) } else { None };
        Ok(Reply::Errors(ErrorPage { tab: id.into(), total, offset, items, next_offset: if end < all.len() { Some(end) } else { None }, note }))
    }

    fn read_range(&self, id: &str, view: &Option<String>, row: usize, rows: usize, col: usize, cols: usize) -> R<Reply> {
        let t = self.tab(id)?;
        let tbg = t.tb(); let tb = &*tbg;
        let h = tb.header_rows();
        let vw = Self::view_rows(t, view)?;
        let nrows = rows_n(tb, vw);
        let rows = page(rows, DEFAULT_ROWS, MAX_ROWS);
        let cols = page(cols, DEFAULT_COLS, MAX_COLS);
        let c0 = col.max(1) - 1;
        let c1 = (c0 + cols).min(tb.ncols());
        if c0 >= tb.ncols() && tb.ncols() > 0 { return bad(format!("col {col} out of range: the file has {} column(s)", tb.ncols())) }
        let names = tb.header_names();
        let mut out = vec![];
        let mut trunc = 0;
        let mut budget = RANGE_CHAR_BUDGET;
        let mut next = None;
        // positions: 0 = header (if any), 1.. = data rows (or view positions)
        let mut pos = row;
        let start_pos = if row == 0 && h == 0 { 1 } else { row };
        pos = pos.max(start_pos);
        while out.len() < rows {
            let (shown, core_r) = if pos == 0 { (0, 0) } else {
                if pos > nrows { break }
                match vw { Some(v) => (Self::row_no(tb, v.rows.get(pos - 1)), v.rows.get(pos - 1)), None => (pos, pos - 1 + h) }
            };
            let cells: Vec<String> = (c0..c1).map(|c| Self::clip(Self::cell(tb, core_r, c), &mut trunc)).collect();
            let sz: usize = cells.iter().map(|s| s.len() + 3).sum();
            if !out.is_empty() && sz > budget { next = Some(pos); break }
            budget = budget.saturating_sub(sz);
            out.push(RowOut { row: shown, cells });
            pos += 1;
        }
        if next.is_none() && pos <= nrows { next = Some(pos) }
        Ok(Reply::Range(RangePage { tab: id.into(), view: view.clone(), col: c0 + 1, columns: names[c0.min(names.len())..c1.min(names.len())].to_vec(), rows: out, total_rows: nrows, total_cols: tb.ncols(), next_row: next, truncated_cells: trunc }))
    }

    fn find(&self, id: &str, pattern: &str, column: &Option<String>, ic: bool, view: &Option<String>, offset: usize, limit: usize) -> R<Reply> {
        let t = self.tab(id)?;
        let tbg = t.tb(); let tb = &*tbg;
        let re = Self::regex(pattern, ic)?;
        let colx = match column { Some(c) => Some(Self::col(tb, c)?), None => None };
        let limit = page(limit, 50, MAX_MATCHES);
        let vw = Self::view_rows(t, view)?;
        let names = tb.header_names();
        let (mut total, mut items) = (0usize, vec![]);
        for r in Self::row_iter(tb, vw) {
            let cs: Vec<usize> = match colx { Some(c) => vec![c], None => (0..tb.row_len(r)).collect() };
            for c in cs {
                let v = Self::cell(tb, r, c);
                if re.is_match(&v) {
                    if total >= offset && items.len() < limit { let mut z = 0; items.push(Match { row: Self::row_no(tb, r), col: c + 1, column: names.get(c).cloned().unwrap_or_default(), text: Self::clip(v, &mut z) }) }
                    total += 1;
                }
            }
        }
        let end = offset + items.len();
        Ok(Reply::Matches(MatchPage { tab: id.into(), total, offset, items, next_offset: if end < total { Some(end) } else { None } }))
    }

    fn new_view(&mut self, id: &str, rows: Rows, description: String) -> R<Reply> {
        let vid = format!("v{}", self.next_view);
        self.next_view += 1;
        let t = self.tab_mut(id)?;
        let n = rows.len();
        let generation = t.generation;
        t.views.push((vid.clone(), View { rows, generation }));
        if t.views.len() > MAX_VIEWS { t.views.remove(0); }
        Ok(Reply::View(ViewInfo { tab: id.into(), view: vid, rows: n, description, note: "non-destructive: the file is untouched; pass this view to read_range/find/export. It becomes stale after any edit.".into() }))
    }

    fn filter(&mut self, id: &str, pattern: &str, column: &Option<String>, ic: bool, invert: bool, view: &Option<String>) -> R<Reply> {
        let (rows, desc) = {
            let t = self.tab(id)?;
            let tbg = t.tb(); let tb = &*tbg;
            let re = Self::regex(pattern, ic)?;
            let colx = match column { Some(c) => Some(Self::col(tb, c)?), None => None };
            let mut rows: Vec<usize> = vec![];
            for r in Self::row_iter(tb, Self::view_rows(t, view)?) {
                let m = match colx { Some(c) => re.is_match(&Self::cell(tb, r, c)), None => (0..tb.row_len(r)).any(|c| re.is_match(&tb.get(r, c))) };
                if m != invert {
                    if rows.len() >= self.caps.view { return bad(format!("more than {} matching rows: a view that large is refused (1 GB memory budget). Narrow the pattern or use find (paged, streamed)", self.caps.view)) }
                    rows.push(r);
                }
            }
            (rows, format!("filter{} /{pattern}/{} on {}", if invert { " NOT" } else { "" }, if ic { "i" } else { "" }, column.clone().unwrap_or_else(|| "any column".into())))
        };
        self.new_view(id, Rows::Vec(rows), desc)
    }

    fn sort(&mut self, id: &str, column: &str, kind: &SortKind, desc: bool, view: &Option<String>) -> R<Reply> {
        let (rows, d) = {
            let t = self.tab(id)?;
            let tbg = t.tb(); let tb = &*tbg;
            let c = Self::col(tb, column)?;
            let vw = Self::view_rows(t, view)?;
            let n = rows_n(tb, vw);
            let d = format!("sort by {column} {:?}{}", kind, if desc { " desc" } else { "" });
            if vw.is_none() {
                // whole table: core's external sort (bounded memory, temp-file permutation above 16M rows)
                let key = core::SortKey { col: c, kind: match kind { SortKind::Text => core::SortKind::Text, SortKind::Numeric => core::SortKind::Numeric, SortKind::Natural => core::SortKind::Natural }, desc };
                let cancel = std::sync::atomic::AtomicBool::new(false);
                let perm = tb.sort_perm(&[key], &cancel, &mut |_, _| {}).map_err(|e| match e { core::SortError::ReadOnly(n) => ControlError::ReadOnly { count: n }, e => ControlError::Io { message: e.to_string() } })?;
                return { let h = tb.header_rows(); drop(tbg); self.new_view(id, Rows::Perm(perm, h), d) };
            }
            if n > self.caps.sort_view { return bad(format!("sort refused: {n} rows (limit {}, 1 GB memory budget). This limit applies to sorting an existing view (a filter result): sort the whole table instead (no view), or filter further", self.caps.sort_view)) }
            let mut rows: Vec<usize> = Self::row_iter(tb, vw).collect();
            let key = |r: usize| Self::cell(tb, r, c);
            match kind {
                SortKind::Text => rows.sort_by(|&a, &b| { let o = key(a).cmp(&key(b)); if desc { o.reverse() } else { o } }),
                SortKind::Natural => rows.sort_by(|&a, &b| { let o = natural_cmp(&key(a), &key(b)); if desc { o.reverse() } else { o } }),
                SortKind::Numeric => {
                    let num = |r: usize| key(r).trim().parse::<f64>().ok().filter(|x| !x.is_nan());
                    rows.sort_by(|&a, &b| match (num(a), num(b)) {
                        (Some(x), Some(y)) => { let o = x.partial_cmp(&y).unwrap(); if desc { o.reverse() } else { o } }
                        (Some(_), None) => std::cmp::Ordering::Less, (None, Some(_)) => std::cmp::Ordering::Greater, (None, None) => std::cmp::Ordering::Equal,
                    });
                }
            }
            (Rows::Vec(rows), d)
        };
        self.new_view(id, rows, d)
    }

    fn column_stats(&self, id: &str, columns: &[String]) -> R<Reply> {
        let t = self.tab(id)?;
        Self::need_clean(&*t.tb())?;
        let tbg = t.tb();
        let tb = &*tbg;
        let want: Vec<usize> = if columns.is_empty() { (0..tb.ncols()).take(MAX_COLS).collect() } else { columns.iter().map(|c| Self::col(tb, c)).collect::<R<_>>()? };
        // Streamed scan, one thread per column, bounded memory (exact distinct up to 100k values, then HyperLogLog), stopped by the time budget.
        let opts = core::StatsOpts { exact_distinct_cap: 100_000, top_k: 0 };
        let deadline = std::time::Instant::now() + self.stats_budget;
        let snaps: Vec<core::ColumnStats> = std::thread::scope(|sc| {
            let opts = &opts;
            let ovr = &t.sidecar;
            let hs: Vec<_> = want.iter().map(|&c| sc.spawn(move || {
                let spec = tb.header_names().get(c).and_then(|n| ovr.type_of(n)).and_then(|r| r.ok());
                let mut st = tb.stats_state_with(c, spec, opts);
                loop {
                    if tb.stats_step(&mut st, 1 << 14) || std::time::Instant::now() >= deadline { break }
                }
                st.snapshot()
            })).collect();
            hs.into_iter().map(|h| h.join().expect("stats thread")).collect()
        });
        let cols: Vec<ColStat> = want.iter().zip(snaps).map(|(&i, s)| {
            let mut z = 0;
            ColStat { index: i + 1, name: s.name, ty: s.ty.name().into(), count: s.count, empty: s.empty, distinct: s.distinct, distinct_capped: s.distinct_capped, min: s.min.map(|v| Self::clip(v, &mut z)), max: s.max.map(|v| Self::clip(v, &mut z)), mean: s.mean, median: s.median, stddev: s.stddev, approx: s.approx, scanned_pct: (s.pct as f64 * 1000.0).round() / 10.0 }
        }).collect();
        Ok(Reply::Stats { tab: id.into(), columns: cols })
    }

    #[cfg(feature = "sql")]
    fn sql(&self, sql: &str, offset: usize, limit: usize) -> R<Reply> {
        let first = sql.trim_start().split_whitespace().next().unwrap_or("").to_ascii_lowercase();
        if !matches!(first.as_str(), "select" | "with" | "from" | "values") { return bad("sql_query is read-only: start with SELECT / WITH") }
        let db = csvedit_query::Db::new().map_err(|e| ControlError::Io { message: e.to_string() })?;
        for t in &self.tabs {
            if t.tb().is_read_only() { continue }
            let _ = db.register(&t.id, &*t.tb(), t.path.as_deref());
            if let Some(stem) = t.path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().into_owned()) { if stem != t.id { let _ = db.register(&stem, &*t.tb(), t.path.as_deref()); } }
        }
        let res = db.query(sql).map_err(|e| ControlError::BadArgument { message: format!("sql: {e}. Tables: {}", self.tabs.iter().filter(|t| !t.tb().is_read_only()).map(|t| t.id.as_str()).collect::<Vec<_>>().join(", ")) })?;
        let limit = page(limit, 50, MAX_SQL_ROWS);
        let rows = res.page(offset, limit).map_err(|e| ControlError::Io { message: e.to_string() })?;
        let rows: Vec<Vec<Option<String>>> = rows.into_iter().map(|r| r.into_iter().map(|c| c.map(|s| { let mut z = 0; Self::clip(s, &mut z) })).collect()).collect();
        let end = offset + rows.len();
        Ok(Reply::Sql(SqlPage { columns: res.columns().to_vec(), total: res.total_rows(), offset, next_offset: if end < res.total_rows() { Some(end) } else { None }, rows }))
    }
    #[cfg(not(feature = "sql"))]
    fn sql(&self, _sql: &str, _offset: usize, _limit: usize) -> R<Reply> {
        Err(ControlError::Unsupported { message: "sql_query is not available: csvedit-mcp was built without the `sql` feature (cargo build --features sql)".into() })
    }

    // ------------------------------------------------------------ diff
    /// Large-file diff: DuckDB full outer join on one key column (csvedit-query `Db::diff`, columns must match, keys unique).
    /// Row numbers are not known to SQL: items carry the key in `a`/`b` text instead of row_a/row_b.
    #[cfg(feature = "sql")]
    fn diff_sql(ta: &Table, tb: &Table, pa: Option<&Path>, pb: Option<&Path>, key: &str, offset: usize, limit: usize) -> R<Reply> {
        let io = |e: csvedit_query::QueryError| ControlError::BadArgument { message: format!("diff: {e}") };
        let kname = ta.header_names().get(Self::col(ta, key)?).cloned().unwrap_or_default();
        let db = csvedit_query::Db::new().map_err(io)?;
        db.register("a", ta, pa).map_err(io)?;
        db.register("b", tb, pb).map_err(io)?;
        let res = db.diff("a", "b", &[kname.as_str()]).map_err(io)?;
        let cols = res.columns().to_vec();
        let limit = page(limit, 50, MAX_DIFF);
        let (mut total, mut items, mut changed, mut only_a, mut only_b) = (0usize, vec![], 0usize, 0usize, 0usize);
        let side = |row: &[Option<String>], suffix: &str| -> String {
            std::iter::once(row[1].clone().unwrap_or_default()).chain(cols.iter().enumerate().filter(|(_, c)| c.ends_with(suffix)).map(|(i, _)| row[i].clone().unwrap_or_default())).collect::<Vec<_>>().join(" | ")
        };
        let clipc = |s: String| { let mut z = 0; Self::clip(s, &mut z) };
        let mut at = 0;
        while at < res.total_rows() {
            let rows = res.page(at, 10_000).map_err(|e| ControlError::Io { message: e.to_string() })?;
            if rows.is_empty() { break }
            at += rows.len();
            for row in rows {
                let status = row[0].clone().unwrap_or_default();
                let mut push = |it: DiffItem| { if total >= offset && items.len() < limit { items.push(it) } total += 1; };
                match status.as_str() {
                    "removed" => { only_a += 1; push(DiffItem { kind: "only_a".into(), row_a: None, row_b: None, column: None, a: Some(clipc(side(&row, " (a)"))), b: None }) }
                    "added" => { only_b += 1; push(DiffItem { kind: "only_b".into(), row_a: None, row_b: None, column: None, a: None, b: Some(clipc(side(&row, " (b)"))) }) }
                    _ => for n in row[2].clone().unwrap_or_default().split(',').filter(|n| !n.is_empty()) {
                        let get = |suffix: &str| cols.iter().position(|c| *c == format!("{n}{suffix}")).and_then(|i| row[i].clone()).map(&clipc);
                        changed += 1;
                        push(DiffItem { kind: "changed".into(), row_a: None, row_b: None, column: Some(n.to_string()), a: get(" (a)"), b: get(" (b)") });
                    },
                }
            }
        }
        let end = offset + items.len();
        let (na, nb) = (ta.header_names(), tb.header_names());
        Ok(Reply::Diff(DiffPage { rows_a: ta.nrows() - ta.header_rows(), rows_b: tb.nrows() - tb.header_rows(), columns_only_a: na.iter().filter(|n| !nb.contains(n)).cloned().collect(), columns_only_b: nb.iter().filter(|n| !na.contains(n)).cloned().collect(),
            changed_cells: changed, rows_only_a: only_a, rows_only_b: only_b, identical: total == 0, total_items: total, offset, items, next_offset: if end < total { Some(end) } else { None }, matched_by: format!("key column '{key}' (DuckDB)") }))
    }

    fn diff(&self, a: &Source, b: &Source, key: &Option<String>, offset: usize, limit: usize) -> R<Reply> {
        let mut owned: Vec<Table> = vec![];
        let mut which = [None::<usize>; 2];
        let mut tabs: [Option<usize>; 2] = [None, None];
        for (i, s) in [a, b].into_iter().enumerate() {
            match s {
                Source::Tab(id) => { tabs[i] = Some(self.tabs.iter().position(|t| t.id == *id).ok_or_else(|| ControlError::UnknownTab { tab: id.clone() })?) }
                Source::Path(p) => { let c = self.policy.check_read(p)?; owned.push(Self::open_table(&c, &OpenSpec::default())?); which[i] = Some(owned.len() - 1); }
            }
        }
        let (g0, g1) = (tabs[0].map(|k| self.tabs[k].tb()), tabs[1].map(|k| self.tabs[k].tb()));
        let ta: &Table = match &g0 { Some(g) => g, None => &owned[which[0].unwrap()] };
        let tb: &Table = match &g1 { Some(g) => g, None => &owned[which[1].unwrap()] };
        Self::need_clean(ta)?;
        Self::need_clean(tb)?;
        let big = ta.nrows().max(tb.nrows()) > self.caps.diff;
        if big {
            #[cfg(feature = "sql")]
            {
                let key = key.as_deref().ok_or_else(|| ControlError::BadArgument { message: format!("diff of {} rows needs `key` (a column that identifies a row): the large-file diff is a DuckDB join on that key", ta.nrows().max(tb.nrows())) })?;
                let paths: Vec<Option<PathBuf>> = [0usize, 1].iter().map(|&i| match tabs[i] { Some(k) => self.tabs[k].path.clone(), None => None }).collect();
                return Self::diff_sql(ta, tb, paths[0].as_deref(), paths[1].as_deref(), key, offset, limit);
            }
            #[cfg(not(feature = "sql"))]
            return bad(format!("diff refused: {} rows (limit {}, 1 GB memory budget). This build has no DuckDB: rebuild csvedit-mcp with --features sql (diff then joins on `key`), or filter both sides first", ta.nrows().max(tb.nrows()), self.caps.diff));
        }
        let (na, nb) = (ta.header_names(), tb.header_names());
        let common: Vec<(usize, usize, String)> = na.iter().enumerate().filter_map(|(i, n)| nb.iter().position(|m| m == n).map(|j| (i, j, n.clone()))).collect();
        let only_a: Vec<String> = na.iter().filter(|n| !nb.contains(n)).cloned().collect();
        let only_b: Vec<String> = nb.iter().filter(|n| !na.contains(n)).cloned().collect();
        let (ha, hb) = (ta.header_rows(), tb.header_rows());
        let limit = page(limit, 50, MAX_DIFF);
        let (mut total, mut items) = (0usize, vec![]);
        let (mut changed, mut only_ra, mut only_rb) = (0usize, 0usize, 0usize);
        let emit = |it: DiffItem, total: &mut usize, items: &mut Vec<DiffItem>| { if *total >= offset && items.len() < limit { items.push(it) } *total += 1; };
        let clipc = |s: String| { let mut z = 0; Self::clip(s, &mut z) };
        let mut pairs: Vec<(Option<usize>, Option<usize>)> = vec![];
        let matched_by;
        if let Some(k) = key {
            let ka = Self::col(ta, k)?;
            let kb = Self::col(tb, k)?;
            matched_by = format!("key column '{k}'");
            let mut mb: HashMap<String, usize> = HashMap::new();
            for r in hb..tb.nrows() { let v = Self::cell(tb, r, kb); if mb.insert(v.clone(), r).is_some() { return bad(format!("key '{k}' is not unique in b (value '{v}')")) } }
            let mut seen = std::collections::HashSet::new();
            for r in ha..ta.nrows() {
                let v = Self::cell(ta, r, ka);
                if !seen.insert(v.clone()) { return bad(format!("key '{k}' is not unique in a (value '{v}')")) }
                pairs.push((Some(r), mb.remove(&v)));
            }
            let mut rest: Vec<usize> = mb.into_values().collect();
            rest.sort();
            pairs.extend(rest.into_iter().map(|r| (None, Some(r))));
        } else {
            matched_by = "row position".into();
            let (da, db) = (ta.nrows() - ha, tb.nrows() - hb);
            for i in 0..da.max(db) { pairs.push((if i < da { Some(i + ha) } else { None }, if i < db { Some(i + hb) } else { None })) }
        }
        for (ra, rb) in pairs {
            match (ra, rb) {
                (Some(x), Some(y)) => for (ca, cb, n) in &common {
                    let (va, vb) = (Self::cell(ta, x, *ca), Self::cell(tb, y, *cb));
                    if va != vb { changed += 1; emit(DiffItem { kind: "changed".into(), row_a: Some(Self::row_no(ta, x)), row_b: Some(Self::row_no(tb, y)), column: Some(n.clone()), a: Some(clipc(va)), b: Some(clipc(vb)) }, &mut total, &mut items) }
                },
                (Some(x), None) => { only_ra += 1; emit(DiffItem { kind: "only_a".into(), row_a: Some(Self::row_no(ta, x)), row_b: None, column: None, a: Some(clipc((0..ta.row_len(x)).map(|c| Self::cell(ta, x, c)).collect::<Vec<_>>().join(" | "))), b: None }, &mut total, &mut items) }
                (None, Some(y)) => { only_rb += 1; emit(DiffItem { kind: "only_b".into(), row_a: None, row_b: Some(Self::row_no(tb, y)), column: None, a: None, b: Some(clipc((0..tb.row_len(y)).map(|c| Self::cell(tb, y, c)).collect::<Vec<_>>().join(" | "))) }, &mut total, &mut items) }
                (None, None) => {}
            }
        }
        let end = offset + items.len();
        let (rows_a, rows_b) = (ta.nrows() - ha, tb.nrows() - hb);
        let identical = total == 0 && only_a.is_empty() && only_b.is_empty();
        Ok(Reply::Diff(DiffPage { rows_a, rows_b, columns_only_a: only_a, columns_only_b: only_b, changed_cells: changed, rows_only_a: only_ra, rows_only_b: only_rb, identical, total_items: total, offset, items, next_offset: if end < total { Some(end) } else { None }, matched_by }))
    }

    // ------------------------------------------------------------ edits (scratch preview + grouped apply)
    /// A byte-exact copy of the table for previews (O(file) memory: previews of very large files cost a second copy).
    fn is_large(t: &Table) -> bool { t.nrows().saturating_mul(t.ncols().max(1)) > SCRATCH_MAX_CELLS }
    fn scratch(t: &Table) -> R<Table> {
        if Self::is_large(t) { return Err(ControlError::Unsupported { message: format!("preview by copy refused: the table is large ({} rows; a copy would exceed the 1 GB memory budget). On tables this size only set_cell edits can be proposed; repairs are unavailable (use the GUI).", t.nrows()) }) }
        let d = t.dialect();
        let mut o = core::OpenOptions { delimiter: Some(d.delim), quote: d.quote, backslash: d.backslash, tsv_escapes: d.tsv_escapes, comment: d.comment, header: d.header, allow: t.allow(), ..Default::default() };
        if matches!(t.encoding(), core::Encoding::Utf16Le | core::Encoding::Utf16Be) { o.encoding = Some(t.encoding()) }
        Table::from_bytes(t.to_bytes(), &o).map_err(|e| ControlError::Io { message: format!("preview copy failed: {e}") })
    }

    fn cell_change(op: &str, t: &Table, r: usize, c: usize, before: String, after: String) -> Change {
        Change { op: op.into(), row: Self::row_no(t, r), column: t.header_names().get(c).cloned(), before: Some(before), after: Some(after) }
    }
    fn edit_err(e: core::EditError) -> ControlError { match e { core::EditError::ReadOnly(n) => ControlError::ReadOnly { count: n }, other => ControlError::BadArgument { message: other.to_string() } } }

    /// Apply one edit; push its change record. Used on the scratch copy (preview) and on the real table (apply).
    fn apply_edit(t: &mut Table, e: &Edit, out: &mut Vec<Change>) -> R<()> {
        match e {
            Edit::SetCell { row, column, value } => {
                let r = Self::core_row(t, *row)?;
                let c = Self::col(t, column)?;
                let before = Self::cell(t, r, c);
                t.set_value(r, c, value).map_err(Self::edit_err)?;
                if before != *value { out.push(Change { op: "set_cell".into(), row: *row, column: Some(column.clone()), before: Some(before), after: Some(value.clone()) }) }
            }
            Edit::InsertRow { at, values } => {
                let data = t.nrows() - t.header_rows();
                if *at == 0 || *at > data + 1 { return bad(format!("insert_row at {at}: must be 1..={}", data + 1)) }
                let core_at = *at - 1 + t.header_rows();
                t.insert_row(core_at).map_err(Self::edit_err)?;
                for (c, v) in values.iter().enumerate() { if c >= t.ncols() { return bad(format!("insert_row: {} values but {} column(s)", values.len(), t.ncols())) } t.set_value(core_at, c, v).map_err(Self::edit_err)?; }
                out.push(Change { op: "insert_row".into(), row: *at, column: None, before: None, after: Some(values.join(" | ")) });
            }
            Edit::DeleteRow { row } => {
                let r = Self::core_row(t, *row)?;
                if *row == 0 { return bad("the header row cannot be deleted; use set_cell on row 0 to rename a column") }
                let before = (0..t.row_len(r)).map(|c| Self::cell(t, r, c)).collect::<Vec<_>>().join(" | ");
                t.delete_row(r).map_err(Self::edit_err)?;
                out.push(Change { op: "delete_row".into(), row: *row, column: None, before: Some(before), after: None });
            }
            Edit::InsertColumn { at, name } => {
                if *at == 0 || *at > t.ncols() + 1 { return bad(format!("insert_column at {at}: must be 1..={}", t.ncols() + 1)) }
                t.insert_col(*at - 1).map_err(Self::edit_err)?;
                if let (Some(n), true) = (name, t.header_rows() == 1) { t.set_value(0, *at - 1, n).map_err(Self::edit_err)?; }
                out.push(Change { op: "insert_column".into(), row: 0, column: Some(name.clone().unwrap_or_else(|| format!("col{at}"))), before: None, after: Some(format!("at column {at}")) });
            }
            Edit::DeleteColumn { column } => {
                let c = Self::col(t, column)?;
                let name = t.header_names().get(c).cloned().unwrap_or_default();
                t.delete_col(c).map_err(Self::edit_err)?;
                out.push(Change { op: "delete_column".into(), row: 0, column: Some(name), before: Some(format!("column {}", c + 1)), after: None });
            }
            Edit::SetBlock { row, column, values } => {
                let r0 = Self::core_row(t, *row)?;
                let c0 = Self::col(t, column)?;
                if values.is_empty() { return bad("set_block: values is empty") }
                if r0 + values.len() > t.nrows() { return bad(format!("set_block: {} row(s) from row {row} run past the last row ({} data rows)", values.len(), t.nrows() - t.header_rows())) }
                let mut n = 0;
                for (i, line) in values.iter().enumerate() {
                    if c0 + line.len() > t.ncols() { return bad(format!("set_block: row {} of the block has {} cell(s) from column {}: the table has {} column(s)", i + 1, line.len(), c0 + 1, t.ncols())) }
                    for (j, v) in line.iter().enumerate() {
                        let before = Self::cell(t, r0 + i, c0 + j);
                        if before != *v { n += 1; if n <= MAX_EDIT_CELLS { out.push(Self::cell_change("set_cell", t, r0 + i, c0 + j, before, v.clone())) } }
                    }
                }
                t.set_block(r0, c0, values).map_err(Self::edit_err)?;
                if n > MAX_EDIT_CELLS { out.push(Change { op: "set_block".into(), row: *row, column: Some(column.clone()), before: None, after: Some(format!("{n} cells changed in total, first {MAX_EDIT_CELLS} listed")) }) }
            }
            Edit::Fill { row, row_end, column, column_end, value } => {
                let r0 = Self::core_row(t, *row)?;
                let r1 = Self::core_row(t, row_end.unwrap_or(*row))?;
                let c0 = Self::col(t, column)?;
                let c1 = match column_end { Some(c) => Self::col(t, c)?, None => c0 };
                if r0 > r1 || c0 > c1 { return bad("fill: row_end / column_end must not come before row / column") }
                if c1 >= t.ncols() { return bad("fill: column range past the last column") }
                let mut n = 0;
                for r in r0..=r1 { for c in c0..=c1 {
                    let before = Self::cell(t, r, c);
                    if before != *value { n += 1; if n <= MAX_EDIT_CELLS { out.push(Self::cell_change("set_cell", t, r, c, before, value.clone())) } }
                } }
                t.fill(r0, r1, c0, c1, value).map_err(Self::edit_err)?;
                if n > MAX_EDIT_CELLS { out.push(Change { op: "fill".into(), row: *row, column: Some(column.clone()), before: None, after: Some(format!("{n} cells changed in total, first {MAX_EDIT_CELLS} listed")) }) }
            }
            Edit::DuplicateRow { row } => {
                if *row == 0 { return bad("the header row cannot be duplicated") }
                let r = Self::core_row(t, *row)?;
                t.duplicate_row(r).map_err(Self::edit_err)?;
                out.push(Change { op: "duplicate_row".into(), row: *row, column: None, before: None, after: Some(format!("copy inserted as row {}", row + 1)) });
            }
            Edit::MoveRow { row, to } => {
                if *row == 0 || *to == 0 { return bad("the header row cannot be moved: rows are 1..=data rows") }
                let (a, b) = (Self::core_row(t, *row)?, Self::core_row(t, *to)?);
                t.move_row(a, b).map_err(Self::edit_err)?;
                out.push(Change { op: "move_row".into(), row: *row, column: None, before: Some(format!("row {row}")), after: Some(format!("row {to}")) });
            }
            Edit::DuplicateColumn { column } => {
                let c = Self::col(t, column)?;
                t.duplicate_col(c).map_err(Self::edit_err)?;
                out.push(Change { op: "duplicate_column".into(), row: 0, column: Some(column.clone()), before: None, after: Some(format!("copy inserted as column {}", c + 2)) });
            }
            Edit::MoveColumn { column, to } => {
                let c = Self::col(t, column)?;
                if *to == 0 || *to > t.ncols() { return bad(format!("move_column to {to}: must be 1..={}", t.ncols())) }
                t.move_col(c, *to - 1).map_err(Self::edit_err)?;
                out.push(Change { op: "move_column".into(), row: 0, column: Some(column.clone()), before: Some(format!("column {}", c + 1)), after: Some(format!("column {to}")) });
            }
            Edit::SetHeader { on } => {
                let was = t.dialect().header;
                t.set_header(*on).map_err(Self::edit_err)?;
                if was != *on { out.push(Change { op: "set_header".into(), row: 0, column: None, before: Some(was.to_string()), after: Some(on.to_string()) }) }
            }
            Edit::SetDialect { delimiter, quote, always_quote } => {
                let mut d = t.dialect().clone();
                let before = format!("delimiter {:?}, quote {:?}, always_quote {}", d.delim as char, d.quote.map(|q| q as char), d.always_quote);
                if let Some(x) = delimiter { d.delim = match x.as_str() { "tab" => b'\t', s if s.len() == 1 && s.is_ascii() => s.as_bytes()[0], _ => return bad("delimiter: one ASCII character or \"tab\"") } }
                if let Some(x) = quote { d.quote = match x.as_str() { "none" => None, s if s.len() == 1 && s.is_ascii() => Some(s.as_bytes()[0]), _ => return bad("quote: one ASCII character or \"none\"") } }
                if let Some(a) = always_quote { d.always_quote = *a }
                let after = format!("delimiter {:?}, quote {:?}, always_quote {}", d.delim as char, d.quote.map(|q| q as char), d.always_quote);
                t.set_dialect(d).map_err(Self::edit_err)?;
                if before != after { out.push(Change { op: "set_dialect".into(), row: 0, column: None, before: Some(before), after: Some(after) }) }
            }
            Edit::SetEncoding { encoding } => {
                let e = core::Encoding::parse(encoding).ok_or_else(|| ControlError::BadArgument { message: format!("unknown encoding '{encoding}': utf-8, utf-8-bom, utf-16le, utf-16be") })?;
                let before = t.encoding().name();
                t.set_encoding(e).map_err(Self::edit_err)?;
                if before != e.name() { out.push(Change { op: "set_encoding".into(), row: 0, column: None, before: Some(before.into()), after: Some(e.name().into()) }) }
            }
            Edit::SetEol { eol } => {
                let e = match eol.as_str() { "lf" => core::Eol::Lf, "crlf" => core::Eol::CrLf, "cr" => core::Eol::Cr, o => return bad(format!("unknown eol '{o}': lf, crlf or cr")) };
                let before = t.default_eol().name();
                t.set_eol(e).map_err(Self::edit_err)?;
                out.push(Change { op: "set_eol".into(), row: 0, column: None, before: Some(before.into()), after: Some(e.name().into()) });
            }
            Edit::Replace { pattern, replacement, column, ignore_case } => {
                let re = Self::regex(pattern, *ignore_case)?;
                let col = match column { Some(c) => Some(Self::col(t, c)?), None => None };
                let scope = core::ReplaceScope { col, ..Default::default() };
                let names = t.header_names();
                let mut n = 0;
                let mut listed = vec![];
                for x in t.replace_preview(&re, replacement, scope) {
                    n += 1;
                    if n <= MAX_EDIT_CELLS { listed.push(Change { op: "replace".into(), row: Self::row_no(t, x.row), column: names.get(x.col).cloned(), before: Some(x.before), after: Some(x.after) }) }
                }
                if n > 0 { t.replace_all(&re, replacement, scope, &std::sync::atomic::AtomicBool::new(false)).map_err(Self::edit_err)?; }
                out.extend(listed);
                if n > MAX_EDIT_CELLS { out.push(Change { op: "replace".into(), row: 0, column: None, before: Some(format!("/{pattern}/")), after: Some(format!("{n} cells changed in total, first {MAX_EDIT_CELLS} listed")) }) }
            }
        }
        Ok(())
    }

    fn new_approval(&mut self, tab: &str, what: Stored) -> String {
        let id = format!("ap-{}-{}", self.next_approval, random_hex(4));
        self.next_approval += 1;
        let generation = self.tab(tab).map(|t| t.generation).unwrap_or(0);
        self.pending.push((id.clone(), Pending { tab: tab.into(), generation, what }));
        if self.pending.len() > MAX_PROPOSALS { self.pending.remove(0); }
        id
    }
    fn take_pending(&mut self, tab: &str, id: &str) -> R<Stored> {
        let i = self.pending.iter().position(|(k, _)| k == id).ok_or_else(|| ControlError::UnknownApproval { approval_id: id.into() })?;
        let (_, p) = self.pending.remove(i);
        let t = self.tab(tab)?;
        if p.tab != tab || p.generation != t.generation { return Err(ControlError::Stale { what: format!("approval {id}") }) }
        Ok(p.what)
    }
    fn proposal(&self, id: String, tab: &str, kind: &str, summary: String, mut changes: Vec<Change>) -> Reply {
        let total = changes.len();
        let truncated = total > MAX_CHANGES;
        changes.truncate(MAX_CHANGES);
        Reply::Proposal(Proposal { approval_id: id, tab: tab.into(), kind: kind.into(), summary, total_changes: total, changes, truncated,
            note: "NOTHING has changed yet. Call apply (apply_edits / repair with approval_id) to apply it as one undo step; the id is single-use and dies if the table changes first.".into() })
    }

    fn propose_edits(&mut self, id: &str, edits: &[Edit]) -> R<Reply> {
        if edits.is_empty() { return bad("no edits given") }
        if edits.len() > MAX_EDITS { return bad(format!("too many edits ({}): at most {MAX_EDITS} per proposal", edits.len())) }
        let changes = {
            let t = self.tab(id)?;
            Self::need_clean(&*t.tb())?;
            let mut ch = vec![];
            if Self::is_large(&*t.tb()) {
                // no copy: validate and describe each set_cell against the real table (edits are independent cell writes)
                for (i, e) in edits.iter().enumerate() {
                    match e {
                        Edit::SetCell { row, column, value } => {
                            let r = Self::core_row(&t.tb(), *row).map_err(|e| ControlError::BadArgument { message: format!("edit #{}: {}", i + 1, e.message()) })?;
                            let tbg = t.tb();
                            let c = Self::col(&tbg, column)?;
                            let before = Self::cell(&tbg, r, c);
                            if before != *value { ch.push(Change { op: "set_cell".into(), row: *row, column: Some(column.clone()), before: Some(before), after: Some(value.clone()) }) }
                        }
                        Edit::Replace { pattern, replacement, column, ignore_case } => {
                            // streamed preview on the real table: lists the first MAX_EDIT_CELLS cells, the scan stops there
                            let tbg = t.tb();
                            let re = Self::regex(pattern, *ignore_case)?;
                            let col = match column { Some(c) => Some(Self::col(&tbg, c)?), None => None };
                            let names = tbg.header_names();
                            let mut n = 0;
                            for x in tbg.replace_preview(&re, replacement, core::ReplaceScope { col, ..Default::default() }) {
                                n += 1;
                                if n > MAX_EDIT_CELLS { break }
                                ch.push(Change { op: "replace".into(), row: Self::row_no(&tbg, x.row), column: names.get(x.col).cloned(), before: Some(x.before), after: Some(x.after) });
                            }
                            if n > MAX_EDIT_CELLS { ch.push(Change { op: "replace".into(), row: 0, column: None, before: Some(format!("/{pattern}/")), after: Some(format!("more than {MAX_EDIT_CELLS} cells: the preview of a large table stops there, apply replaces them all")) }) }
                        }
                        _ => return bad(format!("edit #{}: on a large table ({} rows) only set_cell and replace can be proposed (a preview copy would exceed the 1 GB memory budget)", i + 1, t.tb().nrows())),
                    }
                }
                return Ok({ let ap = self.new_approval(id, Stored::Edits(edits.to_vec())); let n = ch.len(); self.proposal(ap, id, "edits", format!("{} edit(s), {n} effective change(s)", edits.len()), ch) });
            }
            let mut s = Self::scratch(&*t.tb())?;
            for (i, e) in edits.iter().enumerate() {
                Self::apply_edit(&mut s, e, &mut ch).map_err(|e| match e { ControlError::BadArgument { message } => ControlError::BadArgument { message: format!("edit #{}: {message}", i + 1) }, o => o })?;
            }
            ch
        };
        let ap = self.new_approval(id, Stored::Edits(edits.to_vec()));
        let n = changes.len();
        Ok(self.proposal(ap, id, "edits", format!("{} edit(s), {n} effective change(s)", edits.len()), changes))
    }

    fn apply_edits(&mut self, id: &str, ap: &str) -> R<Reply> {
        let Stored::Edits(edits) = self.take_pending(id, ap)? else { return bad("this approval id is a repair proposal: call repair with it") };
        let t = self.tab_mut(id)?;
        let mut ch = vec![];
        group(&mut *t.tbm(), |tb| { for e in &edits { Self::apply_edit(tb, e, &mut ch)? } Ok(()) })?;
        t.generation += 1;
        let (dirty, errs) = (t.tb().is_dirty(), t.tb().error_count());
        self.events.push(Event::AgentEdit { tab: id.into(), label: format!("agent: {} edit(s)", edits.len()), changes: ch.len() });
        Ok(Reply::Applied(Applied { tab: id.into(), changes: ch.len(), undo_steps: usize::from(!ch.is_empty()), dirty, errors_remaining: errs }))
    }

    fn repair_action(class: RepairClass, eol: &Option<String>) -> R<(core::Repair, Option<core::Eol>)> {
        Ok(match class {
            RepairClass::Ragged => (core::Repair::PadRagged, None),
            RepairClass::StrayQuote => (core::Repair::FixQuotes, None),
            RepairClass::Header => (core::Repair::RenameHeaders, None),
            RepairClass::MixedLineEndings => {
                let e = match eol.as_deref() { Some("lf") => core::Eol::Lf, Some("crlf") => core::Eol::CrLf, _ => return bad("repair mixed_line_endings needs eol: \"lf\" or \"crlf\" (a choice: nothing is guessed)") };
                (core::Repair::NormalizeEol(e), Some(e))
            }
        })
    }

    fn repair(&mut self, id: &str, class: RepairClass, eol: &Option<String>, approval: &Option<String>) -> R<Reply> {
        let (action, e) = Self::repair_action(class, eol)?;
        match approval {
            None => {
                let (summary, changes, fixed) = {
                    let t = self.tab(id)?;
                    if t.tb().error_count() == 0 { return bad("no strict errors: nothing to repair") }
                    if class == RepairClass::StrayQuote && t.tb().errors().iter().any(|e| matches!(e.kind, core::ErrorKind::UnterminatedQuote)) {
                        return bad("refused: an unterminated quote is present; closing it at the end of the file would glue the following records into one cell. Fix or review that quote by hand (read_range around its LINE:COL) before any stray_quote repair.");
                    }
                    let mut s = Self::scratch(&*t.tb())?;
                    let fixed = s.repair(action);
                    if fixed == 0 { return bad(format!("repair {class:?} found nothing to fix (use validate: it lists the classes present). Encoding and UTF-8 errors and unterminated quotes have no automatic repair.")) }
                    let mut ch = vec![];
                    let ser = |tb: &Table, r: usize, c: usize| -> String {
                        if c >= tb.row_len(r) { return String::new() }
                        let mut v = Vec::new();
                        let _ = tb.write_subset(&mut v, &[r], Some(&[c]));
                        let t = String::from_utf8_lossy(&v).into_owned();
                        t.trim_end_matches(['\r', '\n']).to_string()
                    };
                    let names = t.tb().header_names();
                    for r in 0..t.tb().nrows().max(s.nrows()) {
                        let (la, lb) = (t.tb().row_len(r), s.row_len(r));
                        for c in 0..la.max(lb) {
                            let edited = c < la && c < lb && t.tb().cell_range(r, c).is_some() != s.cell_range(r, c).is_some();
                            let (x, y) = (ser(&*t.tb(), r, c), ser(&s, r, c));
                            if x != y || edited || la != lb && c >= la.min(lb) {
                                ch.push(Change { op: "repair".into(), row: if r < t.tb().header_rows() { 0 } else { r + 1 - t.tb().header_rows() }, column: Some(names.get(c).cloned().unwrap_or_else(|| format!("col{}", c + 1))), before: Some(x), after: Some(y) });
                            }
                        }
                    }
                    if let (core::Repair::NormalizeEol(e), true) = (action, ch.is_empty()) {
                        ch.push(Change { op: "normalize_eol".into(), row: 0, column: None, before: Some(format!("{:?} (lf, crlf, cr line counts)", t.tb().eol_counts())), after: Some(e.name().into()) });
                    }
                    (format!("repair {class:?}: {fixed} item(s) fixed; errors after: {}", s.error_count()), ch, fixed)
                };
                let _ = fixed;
                let ap = self.new_approval(id, Stored::Repair(class, e));
                Ok(self.proposal(ap, id, "repair", summary, changes))
            }
            Some(ap) => {
                let Stored::Repair(c2, e2) = self.take_pending(id, ap)? else { return bad("this approval id is an edit proposal: call apply_edits with it") };
                if c2 != class || e2 != e { return bad("approval id belongs to a different repair") }
                let t = self.tab_mut(id)?;
                let mut fixed = 0;
                group(&mut *t.tbm(), |tb| { fixed = tb.repair(action); Ok(()) })?;
                t.generation += 1;
                let (dirty, errs) = (t.tb().is_dirty(), t.tb().error_count());
                self.events.push(Event::AgentEdit { tab: id.into(), label: format!("agent: repair {class:?}"), changes: fixed });
                Ok(Reply::Applied(Applied { tab: id.into(), changes: fixed, undo_steps: usize::from(fixed > 0), dirty, errors_remaining: errs }))
            }
        }
    }

    /// Record an event for a change the host made on the agent's behalf (a column type undone by the app's own history).
    pub fn note_event(&mut self, e: Event) { self.events.push(e) }
    fn history(&mut self, id: &str, redo: bool) -> R<Reply> {
        let t = self.tab_mut(id)?;
        let changed = if redo { t.tbm().redo() } else { t.tbm().undo() };
        if changed { t.generation += 1 }
        let r = Reply::History { tab: id.into(), changed, can_undo: t.tb().can_undo(), can_redo: t.tb().can_redo(), dirty: t.tb().is_dirty(), errors: t.tb().error_count() };
        if changed { self.events.push(if redo { Event::AgentRedo { tab: id.into() } } else { Event::AgentUndo { tab: id.into() } }) }
        Ok(r)
    }

    // ------------------------------------------------------------ save / export
    fn write_atomic(dest: &Path, overwrite: bool, f: impl FnOnce(&mut dyn std::io::Write) -> std::io::Result<()>) -> R<u64> {
        use std::io::Write;
        if dest.exists() && !overwrite { return bad(format!("{} exists: pass overwrite=true to replace it", dest.display())) }
        let dir = dest.parent().unwrap_or(Path::new("."));
        let io = |e: std::io::Error| ControlError::Io { message: format!("{}: {e}", dest.display()) };
        let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(io)?;
        { let mut bw = std::io::BufWriter::new(&mut tmp); f(&mut bw).map_err(io)?; bw.flush().map_err(io)?; }
        let n = tmp.as_file().metadata().map_err(io)?.len();
        tmp.persist(dest).map_err(|e| io(e.error))?;
        Ok(n)
    }

    fn save(&mut self, id: &str) -> R<Reply> {
        let path = { let t = self.tab(id)?; t.path.clone().ok_or_else(|| ControlError::BadArgument { message: "tab has no file: use save_as".into() })? };
        self.save_to(id, &path)
    }
    fn save_to(&mut self, id: &str, path: &Path) -> R<Reply> {
        let t = self.tab_mut(id)?;
        if t.path.as_deref() == Some(path) && t.stamp.is_some() && mtime(path) != t.stamp {
            return Err(ControlError::Conflict { message: format!("{} changed on disk since it was opened: saving would overwrite that change. Reopen the file (close_tab, open_file), or save_as another path / with overwrite=true if you mean to replace it.", path.display()) });
        }
        match t.tbm().save(path) {
            Ok(()) => {}
            Err(core::SaveError::Errors(n)) => return Err(ControlError::StrictErrors { count: n }),
            Err(core::SaveError::Io(e)) => return Err(ControlError::Io { message: format!("{}: {e}", path.display()) }),
            Err(e) => return Err(ControlError::Io { message: format!("{}: {e}", path.display()) }),
        }
        let bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        // core re-opens a big saved file lazily: the table is read-only until its index is rebuilt, so wait for it here
        { let mut tb = t.tbm(); if tb.is_indexing() { tb.wait_indexed(); } }
        // a key declared on the table by someone else (the GUI) is mirrored into the sidecar
        let live = t.tb().unique_key_names();
        if live != t.sidecar.unique_key { t.sidecar.unique_key = live; let _ = t.store_sidecar(); }
        t.path = Some(path.to_path_buf());
        t.stamp = mtime(path);
        t.notified = false;
        self.events.push(Event::AgentSaved { tab: id.into(), path: path.display().to_string() });
        Ok(Reply::Saved { tab: id.into(), path: path.display().to_string(), bytes })
    }

    fn column_settings(&self, id: &str) -> R<Reply> {
        let t = self.tab(id)?;
        let names = t.tb().header_names();
        let cols = names.iter().enumerate().map(|(i, n)| {
            let over = t.sidecar.columns.iter().find(|c| c.name == *n).filter(|c| c.ty.is_some()).map(|c| TypeArg { ty: c.ty.clone(), decimal: c.decimal.clone(), thousands: c.thousands.clone(), date_format: c.date.clone() });
            ColSetting { index: i + 1, name: n.clone(), type_override: over, unique_key: t.sidecar.unique_key.contains(n) }
        }).collect();
        Ok(Reply::ColumnSettings(ColumnSettingsPage { tab: id.into(), columns: cols, sidecar: t.path.as_deref().map(|p| core::Sidecar::path_for(p).display().to_string()), note: t.sidecar_note.clone() }))
    }
    fn set_column_settings(&mut self, id: &str, column: &str, spec: &TypeArg, unique_key: Option<bool>) -> R<Reply> {
        let name = { let t = self.tab(id)?; let tb = t.tb(); tb.header_names()[Self::col(&tb, column)?].clone() };
        let new_spec = Self::type_spec(spec)?;
        let t = self.tab_mut(id)?;
        let backup = t.sidecar.clone();
        match (spec.ty.as_deref(), new_spec) {
            (Some(""), _) => t.sidecar.clear_type(&name),
            (Some(_), Some(sp)) => t.sidecar.set_type(&name, &sp),
            _ => {}
        }
        match unique_key { Some(true) => { if !t.sidecar.unique_key.contains(&name) { t.sidecar.unique_key.push(name) } } Some(false) => t.sidecar.unique_key.retain(|k| *k != name), None => {} }
        if t.sidecar.unique_key != backup.unique_key {
            let keys = t.sidecar.unique_key.clone();
            let r = t.tbm().set_unique_key_names(&keys);
            if let Err(e) = r { t.sidecar = backup; return Err(Self::edit_err(e)) }
        }
        if let Err(e) = t.store_sidecar() {
            let old = backup.unique_key.clone();
            t.sidecar = backup;
            let _ = t.tbm().set_unique_key_names(&old);
            return Err(e)
        }
        t.sidecar_note = None;
        self.column_settings(id)
    }

    fn view_state(&self, id: &str) -> R<Reply> {
        let t = self.tab(id)?;
        let names = t.tb().header_names();
        let sc = &t.sidecar;
        let hidden: Vec<String> = sc.hidden.iter().filter(|h| names.contains(h)).cloned().collect();
        let mut order: Vec<String> = sc.order.iter().filter(|o| names.contains(o) && !hidden.contains(o)).cloned().collect();
        for n in &names { if !order.contains(n) && !hidden.contains(n) { order.push(n.clone()) } }
        let groups = sc.groups.iter().map(|g| GroupInfo { name: g.name.clone(), columns: g.columns.iter().filter(|c| names.contains(c)).cloned().collect() }).collect();
        Ok(Reply::ViewState(ViewStatePage { tab: id.into(), frozen: sc.frozen_cols.min(order.len()), hidden, order, groups, sidecar: t.path.as_deref().map(|p| core::Sidecar::path_for(p).display().to_string()), note: t.sidecar_note.clone() }))
    }
    fn set_view_state(&mut self, id: &str, frozen: Option<usize>, hidden: Option<Vec<String>>, order: Option<Vec<String>>, groups: Option<Vec<GroupInfo>>) -> R<Reply> {
        let names = self.tab(id)?.tb().header_names();
        let check = |what: &str, v: &[String]| -> R<()> { for n in v { if !names.contains(n) { return bad(format!("{what}: unknown column '{n}'. Columns: {}", names.join(", "))) } } Ok(()) };
        if let Some(h) = &hidden { check("hidden", h)?; if h.len() >= names.len() && !names.is_empty() { return bad("hidden: at least one column must stay visible") } }
        if let Some(o) = &order { check("order", o)? }
        if let Some(g) = &groups { for x in g { if x.name.is_empty() { return bad("groups: a group needs a name") } check("groups", &x.columns)? } }
        let t = self.tab_mut(id)?;
        let backup = t.sidecar.clone();
        if let Some(h) = hidden { t.sidecar.hidden = h }
        if let Some(o) = order { t.sidecar.order = o }
        if let Some(g) = groups { t.sidecar.groups = g.into_iter().map(|g| core::ColGroup { name: g.name, columns: g.columns }).collect() }
        let visible = names.iter().filter(|n| !t.sidecar.hidden.contains(n)).count();
        if let Some(f) = frozen { if f > visible { t.sidecar = backup; return bad(format!("frozen: {f} columns, but only {visible} are visible")) } t.sidecar.frozen_cols = f }
        if let Err(e) = t.store_sidecar() { t.sidecar = backup; return Err(e) }
        t.sidecar_note = None;
        self.view_state(id)
    }

    fn complete_cell(&self, id: &str, column: &str, prefix: &str, limit: usize) -> R<Reply> {
        const SAMPLE: usize = 50_000;
        let t = self.tab(id)?;
        let tbg = t.tb();
        let tb = &*tbg;
        let c = Self::col(tb, column)?;
        let h = tb.header_rows();
        let mut m: HashMap<String, usize> = HashMap::new();
        let mut total = 0;
        for r in h..tb.nrows().min(h + SAMPLE) {
            if c >= tb.row_len(r) { continue }
            let v = tb.get(r, c);
            if v.is_empty() { continue }
            total += 1;
            *m.entry(v.into_owned()).or_default() += 1;
        }
        if total >= 20 && m.len() * 2 > total { return Ok(Reply::Completions(CompletionPage { items: vec![], replace: None, note: Some("mostly distinct values (ids, timestamps): no suggestions, they would be noise".into()) })) }
        let mut ranked: Vec<(String, usize)> = m.into_iter().collect();
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let p = prefix.to_lowercase();
        let n = page(limit, 8, 50);
        let items = ranked.into_iter().filter(|(v, _)| v.to_lowercase().starts_with(&p) && v.to_lowercase() != p).take(n)
            .map(|(v, k)| { let mut z = 0; let v = Self::clip(v, &mut z); CompletionItem { label: v.clone(), insert: v, kind: "value".into(), detail: k.to_string() } }).collect();
        Ok(Reply::Completions(CompletionPage { items, replace: None, note: Some(format!("sampled on the first {} rows", tb.nrows().saturating_sub(h).min(SAMPLE))) }))
    }

    #[cfg(feature = "sql")]
    fn complete_sql(&self, sql: &str, cursor: Option<usize>, limit: usize) -> R<Reply> {
        use csvedit_query::completion as cc;
        let tables: Vec<cc::TableInfo> = self.tabs.iter().map(|t| cc::TableInfo::from_table(&t.id, &t.tb(), 10_000)).collect();
        let db = csvedit_query::Db::new().map_err(|e| ControlError::Io { message: e.to_string() })?;
        let catalog = cc::Catalog::from_db(&db).map_err(|e| ControlError::Io { message: e.to_string() })?;
        let engine = cc::Engine::new(cc::Schema { tables, version: 0 }, catalog);
        let at = cursor.unwrap_or(sql.len()).min(sql.len());
        let res = engine.complete(sql, at);
        let items = res.items.into_iter().take(page(limit, 20, 100)).map(|i| CompletionItem { label: i.label, insert: i.insert, kind: i.kind.tag().into(), detail: i.detail }).collect();
        Ok(Reply::Completions(CompletionPage { items, replace: Some(res.replace), note: None }))
    }
    #[cfg(not(feature = "sql"))]
    fn complete_sql(&self, _sql: &str, _c: Option<usize>, _l: usize) -> R<Reply> { Self::no_sql("complete_sql") }

    fn close_tab(&mut self, id: &str, discard: bool) -> R<Reply> {
        let t = self.tab(id)?;
        if t.tb().is_dirty() && !discard { return bad(format!("tab {id} has unsaved changes: save it first, or pass discard=true to drop them")) }
        self.detach_table(id);
        Ok(Reply::Tabs { tabs: self.tabs.iter().map(Self::info).collect() })
    }

    fn type_spec(arg: &TypeArg) -> R<Option<core::TypeSpec>> {
        let Some(name) = arg.ty.as_deref().filter(|n| !n.is_empty()) else { return Ok(None) };
        let ty = match name { "int" => core::ColType::Int, "float" => core::ColType::Float, "bool" => core::ColType::Bool, "date" => core::ColType::Date, "datetime" => core::ColType::Datetime, "text" => core::ColType::Text,
            o => return bad(format!("unknown type '{o}': int, float, bool, date, datetime or text")) };
        let ch = |s: &Option<String>, what: &str| -> R<Option<char>> { match s { None => Ok(None), Some(x) if x.chars().count() == 1 => Ok(x.chars().next()), Some(_) => bad(format!("{what}: one character")) } };
        let locale = core::NumLocale::new(ch(&arg.decimal, "decimal")?.unwrap_or('.'), ch(&arg.thousands, "thousands")?).map_err(|e| ControlError::BadArgument { message: e })?;
        let date = match arg.date_format.as_deref() { None | Some("auto") | Some("") => core::DateFmt::Auto, Some("iso") => core::DateFmt::Iso, Some("dmy") => core::DateFmt::Dmy, Some("mdy") => core::DateFmt::Mdy, Some(f) => core::DateFmt::Custom(f.into()) };
        Ok(Some(core::TypeSpec { ty, locale, date }))
    }

    fn type_errors(&self, id: &str, column: &str, arg: &TypeArg, limit: usize) -> R<Reply> {
        let t = self.tab(id)?;
        let tbg = t.tb();
        Self::need_clean(&tbg)?;
        let c = Self::col(&tbg, column)?;
        let name = tbg.header_names()[c].clone();
        let spec = Self::type_spec(arg)?.or(t.sidecar.type_of(&name).and_then(|r| r.ok()))
            .ok_or_else(|| ControlError::BadArgument { message: "type_errors needs `type` (int, float, bool, date, datetime) or a type set with set_column_settings".into() })?;
        let r = tbg.type_errors(c, &spec, page(limit, 50, MAX_ERRORS), &std::sync::atomic::AtomicBool::new(false), &mut |_, _| {}).map_err(|_| ControlError::Io { message: "cancelled".into() })?;
        let mut z = 0;
        Ok(Reply::TypeErrors(TypeErrorPage { tab: id.into(), column: column.into(), expected: r.expected.name().into(), total: r.total, items: r.first.into_iter().map(|e| TypeErrorItem { row: Self::row_no(&tbg, e.row), value: Self::clip(e.value, &mut z) }).collect() }))
    }

    fn distinct_values(&self, id: &str, column: &str, limit: usize) -> R<Reply> {
        let t = self.tab(id)?;
        let tbg = t.tb();
        Self::need_clean(&tbg)?;
        let c = Self::col(&tbg, column)?;
        let r = tbg.distinct_values(c, page(limit, 100, 1000), &std::sync::atomic::AtomicBool::new(false), &mut |_, _| {}).map_err(|_| ControlError::Io { message: "cancelled".into() })?;
        let mut z = 0;
        Ok(Reply::Distinct(DistinctPage { tab: id.into(), column: column.into(), values: r.values.into_iter().map(|(v, n)| (Self::clip(v, &mut z), n)).collect(), overflow: r.overflow, empty: r.empty }))
    }

    fn check_unique(&self, id: &str, columns: &[String], limit: usize) -> R<Reply> {
        let t = self.tab(id)?;
        let tbg = t.tb();
        Self::need_clean(&tbg)?;
        let columns: Vec<String> = if columns.is_empty() { t.sidecar.unique_key.clone() } else { columns.to_vec() };
        if columns.is_empty() { return bad("check_unique needs columns (or key columns set with set_column_settings unique_key=true)") }
        let cols: Vec<usize> = columns.iter().map(|c| Self::col(&tbg, c)).collect::<R<_>>()?;
        let r = tbg.check_unique(&cols, page(limit, 20, 200), &std::sync::atomic::AtomicBool::new(false), &mut |_, _| {}).map_err(|_| ControlError::Io { message: "cancelled".into() })?;
        Ok(Reply::Unique(UniquePage { tab: id.into(), columns: columns.clone(), unique: r.duplicate_rows == 0, checked: r.checked, duplicate_rows: r.duplicate_rows, empty_keys: r.empty_keys,
            examples: r.examples.into_iter().map(|(a, b)| (Self::row_no(&tbg, a), Self::row_no(&tbg, b))).collect() }))
    }

    // ---- analytics (DuckDB, feature `sql`)
    #[cfg(feature = "sql")]
    fn sql_db(&self, ids: &[&str]) -> R<csvedit_query::Db> {
        let db = csvedit_query::Db::new().map_err(|e| ControlError::Io { message: e.to_string() })?;
        for id in ids {
            let t = self.tab(id)?;
            Self::need_clean(&t.tb())?;
            db.register(id, &t.tb(), t.path.as_deref()).map_err(|e| ControlError::Io { message: e.to_string() })?;
        }
        Ok(db)
    }
    #[cfg(feature = "sql")]
    fn sql_reply(res: csvedit_query::ResultTable, offset: usize, limit: usize) -> R<Reply> {
        let limit = page(limit, 50, MAX_SQL_ROWS);
        let rows = res.page(offset, limit).map_err(|e| ControlError::Io { message: e.to_string() })?;
        let rows: Vec<Vec<Option<String>>> = rows.into_iter().map(|r| r.into_iter().map(|c| c.map(|s| { let mut z = 0; Self::clip(s, &mut z) })).collect()).collect();
        let end = offset + rows.len();
        Ok(Reply::Sql(SqlPage { columns: res.columns().to_vec(), total: res.total_rows(), offset, next_offset: if end < res.total_rows() { Some(end) } else { None }, rows }))
    }
    #[cfg(feature = "sql")]
    fn col_names(&self, id: &str, cols: &[String]) -> R<Vec<String>> {
        let t = self.tab(id)?;
        let tbg = t.tb();
        let names = tbg.header_names();
        cols.iter().map(|c| Ok(names[Self::col(&tbg, c)?].clone())).collect()
    }
    #[cfg(feature = "sql")]
    fn agg(f: AggFunc) -> csvedit_query::Agg { match f { AggFunc::Count => csvedit_query::Agg::Count, AggFunc::Sum => csvedit_query::Agg::Sum, AggFunc::Avg => csvedit_query::Agg::Avg, AggFunc::Min => csvedit_query::Agg::Min, AggFunc::Max => csvedit_query::Agg::Max, AggFunc::CountDistinct => csvedit_query::Agg::CountDistinct, AggFunc::Median => csvedit_query::Agg::Median, AggFunc::Stddev => csvedit_query::Agg::Stddev, AggFunc::First => csvedit_query::Agg::First, AggFunc::Last => csvedit_query::Agg::Last } }
    #[cfg(feature = "sql")]
    fn group_by(&self, id: &str, keys: &[String], aggs: &[AggSpec], offset: usize, limit: usize) -> R<Reply> {
        let db = self.sql_db(&[id])?;
        let ks = self.col_names(id, keys)?;
        let cols = self.col_names(id, &aggs.iter().map(|a| a.column.clone().unwrap_or_else(|| keys.first().cloned().unwrap_or_else(|| "1".into()))).collect::<Vec<_>>())?;
        let kr: Vec<&str> = ks.iter().map(String::as_str).collect();
        let ag: Vec<(csvedit_query::Agg, &str)> = aggs.iter().zip(&cols).map(|(a, c)| (Self::agg(a.func), c.as_str())).collect();
        Self::sql_reply(db.group_by(id, &kr, &ag).map_err(|e| ControlError::BadArgument { message: format!("group_by: {e}") })?, offset, limit)
    }
    #[cfg(feature = "sql")]
    fn pivot(&self, id: &str, rows: &[String], pivot: &str, agg: AggFunc, value: &str, offset: usize, limit: usize) -> R<Reply> {
        let db = self.sql_db(&[id])?;
        let rs = self.col_names(id, rows)?;
        let p = self.col_names(id, &[pivot.to_string()])?.remove(0);
        let v = self.col_names(id, &[value.to_string()])?.remove(0);
        let rr: Vec<&str> = rs.iter().map(String::as_str).collect();
        Self::sql_reply(db.pivot(id, &rr, &p, Self::agg(agg), &v).map_err(|e| ControlError::BadArgument { message: format!("pivot: {e}") })?, offset, limit)
    }
    #[cfg(feature = "sql")]
    fn join(&self, a: &str, b: &str, keys: &[String], kind: JoinKind, offset: usize, limit: usize) -> R<Reply> {
        let db = self.sql_db(&[a, b])?;
        let ks = self.col_names(a, keys)?;
        let kr: Vec<&str> = ks.iter().map(String::as_str).collect();
        let k = match kind { JoinKind::Inner => csvedit_query::JoinKind::Inner, JoinKind::Left => csvedit_query::JoinKind::Left, JoinKind::Full => csvedit_query::JoinKind::Full };
        Self::sql_reply(db.join(a, b, &kr, k).map_err(|e| ControlError::BadArgument { message: format!("join: {e}") })?, offset, limit)
    }
    #[cfg(feature = "sql")]
    fn table_stats(&self, id: &str, offset: usize, limit: usize) -> R<Reply> {
        let db = self.sql_db(&[id])?;
        Self::sql_reply(db.stats(id).map_err(|e| ControlError::BadArgument { message: format!("table_stats: {e}") })?, offset, limit)
    }
    #[cfg(feature = "sql")]
    fn export_query(&mut self, sql: &str, path: &str, fmt: ExportFormat, overwrite: bool) -> R<Reply> {
        let dest = self.policy.check_write(path)?;
        let first = sql.trim_start().split_whitespace().next().unwrap_or("").to_ascii_lowercase();
        if !matches!(first.as_str(), "select" | "with" | "from" | "values") { return bad("export_query is read-only: start with SELECT / WITH") }
        let ids: Vec<String> = self.tabs.iter().filter(|t| !t.tb().is_read_only()).map(|t| t.id.clone()).collect();
        let db = self.sql_db(&ids.iter().map(String::as_str).collect::<Vec<_>>())?;
        let res = db.query(sql).map_err(|e| ControlError::BadArgument { message: format!("sql: {e}") })?;
        let n = res.total_rows();
        use csvedit_export as ex;
        let ioe = |e: ex::ExportError| ControlError::Io { message: e.to_string() };
        let bytes = match fmt {
            ExportFormat::Xlsx | ExportFormat::Parquet => {
                if dest.exists() && !overwrite { return bad(format!("{} exists: pass overwrite=true to replace it", dest.display())) }
                if fmt == ExportFormat::Xlsx { ex::write_xlsx(&res, &dest, "data").map_err(ioe)? } else { ex::write_result_parquet(&res, &dest).map_err(ioe)? }
                std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0)
            }
            _ => Self::write_atomic(&dest, overwrite, |w| {
                let io = |e: ex::ExportError| std::io::Error::other(e.to_string());
                let comma = core::Dialect { delim: b',', quote: Some(b'"'), backslash: false, tsv_escapes: false, comment: None, header: true, always_quote: false };
                match fmt {
                    ExportFormat::Json => ex::write_json(&res, w, true).map_err(io),
                    ExportFormat::Jsonl => ex::write_jsonl(&res, w, true).map_err(io),
                    ExportFormat::Markdown => ex::write_markdown(&res, w).map_err(io),
                    ExportFormat::SqlInsert => ex::write_sql_insert(&res, w, &ex::SqlOptions::default()).map_err(io),
                    ExportFormat::Csv => ex::write_csv(&res, w, &comma).map_err(io),
                    _ => ex::write_csv(&res, w, &core::Dialect { delim: b'\t', quote: None, ..comma }).map_err(io),
                }
            })?,
        };
        self.events.push(Event::AgentExported { path: dest.display().to_string() });
        Ok(Reply::Exported { path: dest.display().to_string(), bytes, rows: n, format: fmt })
    }
    #[cfg(feature = "sql")]
    fn export_parquet(tb: &Table, view: bool, from: Option<&Path>, dest: &Path, overwrite: bool) -> R<u64> {
        if view { return bad("parquet export of a view is not supported: export the whole table, or use export_query with a WHERE clause") }
        if dest.exists() && !overwrite { return bad(format!("{} exists: pass overwrite=true to replace it", dest.display())) }
        csvedit_export::write_parquet(tb, from, dest).map_err(|e| ControlError::Io { message: e.to_string() })?;
        Ok(std::fs::metadata(dest).map(|m| m.len()).unwrap_or(0))
    }
    #[cfg(not(feature = "sql"))]
    fn export_parquet(_tb: &Table, _view: bool, _from: Option<&Path>, _dest: &Path, _overwrite: bool) -> R<u64> { Self::no_sql("export to parquet").map(|_| 0) }
    #[cfg(not(feature = "sql"))]
    fn group_by(&self, _id: &str, _k: &[String], _a: &[AggSpec], _o: usize, _l: usize) -> R<Reply> { Self::no_sql("group_by") }
    #[cfg(not(feature = "sql"))]
    fn pivot(&self, _id: &str, _r: &[String], _p: &str, _a: AggFunc, _v: &str, _o: usize, _l: usize) -> R<Reply> { Self::no_sql("pivot") }
    #[cfg(not(feature = "sql"))]
    fn join(&self, _a: &str, _b: &str, _k: &[String], _kind: JoinKind, _o: usize, _l: usize) -> R<Reply> { Self::no_sql("join") }
    #[cfg(not(feature = "sql"))]
    fn table_stats(&self, _id: &str, _o: usize, _l: usize) -> R<Reply> { Self::no_sql("table_stats") }
    #[cfg(not(feature = "sql"))]
    fn export_query(&mut self, _s: &str, _p: &str, _f: ExportFormat, _o: bool) -> R<Reply> { Self::no_sql("export_query") }
    #[cfg(not(feature = "sql"))]
    fn no_sql(tool: &str) -> R<Reply> { Err(ControlError::Unsupported { message: format!("{tool} is not available: csvedit-mcp was built without the `sql` feature (cargo build --release -p csvedit-mcp --features sql)") }) }

    fn export(&mut self, id: &str, path: &str, fmt: ExportFormat, overwrite: bool, view: &Option<String>) -> R<Reply> {
        let dest = self.policy.check_write(path)?;
        let t = self.tab(id)?;
        let tbg = t.tb(); let tb = &*tbg;
        if tb.is_read_only() { return Err(ControlError::StrictErrors { count: tb.error_count() }) }
        let vw = Self::view_rows(t, view)?;
        let mut rows: Vec<usize> = Vec::new();
        if tb.header_rows() == 1 { rows.push(0) }
        if let Some(v) = vw {
            if v.rows.len() > self.caps.view { return bad(format!("export of a view with {} rows is refused (limit {}, 1 GB memory budget): filter it down first, or export the whole table", v.rows.len(), self.caps.view)) }
            rows.extend(v.rows.iter())
        }
        let n_data = rows_n(tb, vw);
        // whole table: stream the row numbers (never a Vec of every row)
        let all_rows = || -> Box<dyn Iterator<Item = usize> + '_> { if vw.is_some() { Box::new(rows.iter().copied()) } else { Box::new(0..tb.nrows()) } };
        let bytes = match fmt {
            ExportFormat::Csv => {
                if vw.is_none() && tb.dialect().delim == b',' { Self::write_atomic(&dest, overwrite, |w| tb.write_to(w))? }
                else if vw.is_none() { let d = core::Dialect { delim: b',', quote: Some(b'"'), backslash: false, tsv_escapes: false, comment: None, header: tb.dialect().header, always_quote: false }; Self::write_atomic(&dest, overwrite, |w| tb.write_as(w, &d))? }
                else { if tb.dialect().delim != b',' { return bad("exporting a view as csv needs a comma-delimited table; export the whole table or use jsonl") } Self::write_atomic(&dest, overwrite, |w| tb.write_subset(w, &rows, None))? }
            }
            ExportFormat::Tsv => {
                for r in all_rows() { for c in 0..tb.row_len(r) { if tb.get(r, c).contains(['\t', '\n', '\r']) { return bad(format!("row {} column {} contains a tab or newline: not representable in IANA TSV (no quoting)", Self::row_no(tb, r), c + 1)) } } }
                let d = core::Dialect { delim: b'\t', quote: None, backslash: false, tsv_escapes: false, comment: None, header: tb.dialect().header, always_quote: false };
                if vw.is_none() { Self::write_atomic(&dest, overwrite, |w| tb.write_as(w, &d))? } else { return bad("exporting a view as tsv is not supported; use csv/jsonl or export the whole table") }
            }
            ExportFormat::Markdown | ExportFormat::SqlInsert | ExportFormat::Xlsx | ExportFormat::Parquet => {
                use csvedit_export as ex;
                let ioe = |e: ex::ExportError| ControlError::Io { message: e.to_string() };
                let src = ViewSource { t: tb, rows: if vw.is_some() { Some(&rows) } else { None } };
                match fmt {
                    ExportFormat::Markdown => Self::write_atomic(&dest, overwrite, |w| ex::write_markdown(&src, w).map_err(|e| std::io::Error::other(e.to_string())))?,
                    ExportFormat::SqlInsert => {
                        let name = dest.file_stem().map(|s| s.to_string_lossy().into_owned()).filter(|s| !s.is_empty()).unwrap_or_else(|| "data".into());
                        Self::write_atomic(&dest, overwrite, |w| ex::write_sql_insert(&src, w, &ex::SqlOptions { table: name, create_table: true, batch: 100, ..Default::default() }).map_err(|e| std::io::Error::other(e.to_string())))?
                    }
                    ExportFormat::Xlsx => {
                        if dest.exists() && !overwrite { return bad(format!("{} exists: pass overwrite=true to replace it", dest.display())) }
                        ex::write_xlsx(&src, &dest, "data").map_err(ioe)?;
                        std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0)
                    }
                    _ => Self::export_parquet(tb, vw.is_some(), t.path.as_deref(), &dest, overwrite)?,
                }
            }
            ExportFormat::Json | ExportFormat::Jsonl => {
                let names = tb.header_names();
                let mut uniq = std::collections::HashSet::new();
                if !names.iter().all(|n| uniq.insert(n)) { return bad("duplicate column names: repair the header first (repair class=header)") }
                let objs = all_rows().filter(|&r| !(tb.header_rows() == 1 && r == 0)).map(|r| {
                    let mut m = serde_json::Map::new();
                    for (c, n) in names.iter().enumerate() { m.insert(n.clone(), serde_json::Value::String(Self::cell(tb, r, c)));
                    }
                    serde_json::Value::Object(m)
                });
                Self::write_atomic(&dest, overwrite, |w| {
                    if fmt == ExportFormat::Jsonl { for o in objs { serde_json::to_writer(&mut *w, &o)?; w.write_all(b"\n")?; } }
                    else { w.write_all(b"[")?; for (i, o) in objs.enumerate() { if i > 0 { w.write_all(b",\n")? } serde_json::to_writer(&mut *w, &o)?; } w.write_all(b"]\n")?; }
                    Ok(())
                })?
            }
        };
        drop(tbg);
        self.events.push(Event::AgentExported { path: dest.display().to_string() });
        Ok(Reply::Exported { path: dest.display().to_string(), bytes, rows: n_data, format: fmt })
    }
}

/// Rows of a table (or of a view, header index first) as an export source.
struct ViewSource<'a> { t: &'a Table, rows: Option<&'a [usize]> }
impl csvedit_export::Source for ViewSource<'_> {
    fn header(&self) -> Vec<String> { self.t.header_names() }
    fn rows(&self) -> Box<dyn Iterator<Item = Result<csvedit_export::Row, csvedit_export::ExportError>> + '_> {
        let (t, n) = (self.t, self.t.ncols());
        let it: Box<dyn Iterator<Item = usize> + '_> = match self.rows { Some(r) => Box::new(r.iter().copied().filter(move |&x| !(t.header_rows() == 1 && x == 0))), None => Box::new(t.header_rows()..t.nrows()) };
        Box::new(it.map(move |r| { let l = t.row_len(r); Ok((0..n).map(|c| if c < l { Some(t.get(r, c).into_owned()) } else { None }).collect()) }))
    }
}

fn mtime(p: &Path) -> Option<std::time::SystemTime> { std::fs::metadata(p).and_then(|m| m.modified()).ok() }

fn rows_n(t: &Table, v: Option<&View>) -> usize { match v { Some(v) => v.rows.len(), None => t.nrows() - t.header_rows() } }

/// Run `f` on the table as ONE undo step (`Table::group`). The edits were validated on a scratch copy of the same state at
/// proposal time, so an error here is not expected; if it happens the partial change is still one undoable step.
fn group(t: &mut Table, f: impl FnOnce(&mut Table) -> R<()>) -> R<()> {
    let mut res = Ok(());
    t.group(|tb| res = f(tb));
    res
}

fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            let (si, sj) = (i, j);
            while i < a.len() && a[i].is_ascii_digit() { i += 1 }
            while j < b.len() && b[j].is_ascii_digit() { j += 1 }
            let (x, y) = (std::str::from_utf8(&a[si..i]).unwrap().trim_start_matches('0'), std::str::from_utf8(&b[sj..j]).unwrap().trim_start_matches('0'));
            let o = x.len().cmp(&y.len()).then_with(|| x.cmp(y));
            if o != std::cmp::Ordering::Equal { return o }
        } else {
            let o = a[i].to_ascii_lowercase().cmp(&b[j].to_ascii_lowercase());
            if o != std::cmp::Ordering::Equal { return o }
            i += 1; j += 1;
        }
    }
    (a.len() - i).cmp(&(b.len() - j))
}

fn tab_of(c: &Command) -> Option<&str> {
    match c {
        Command::FileInfo { tab } | Command::Validate { tab, .. } | Command::ReadRange { tab, .. } | Command::Find { tab, .. } | Command::Filter { tab, .. } | Command::Sort { tab, .. }
        | Command::ColumnStats { tab, .. } | Command::ProposeEdits { tab, .. } | Command::ApplyEdits { tab, .. } | Command::Undo { tab } | Command::Redo { tab }
        | Command::Repair { tab, .. } | Command::Save { tab } | Command::SaveAs { tab, .. } | Command::Export { tab, .. }
        | Command::ColumnSettings { tab } | Command::SetColumnSettings { tab, .. } | Command::ViewState { tab } | Command::SetViewState { tab, .. } | Command::CompleteCell { tab, .. }
        | Command::CloseTab { tab, .. } | Command::TypeErrors { tab, .. } | Command::DistinctValues { tab, .. } | Command::CheckUnique { tab, .. } | Command::TableStats { tab, .. }
        | Command::GroupBy { tab, .. } | Command::Pivot { tab, .. } => Some(tab),
        _ => None,
    }
}

impl Controller for CoreController {
    fn execute(&mut self, cmd: Command) -> R<Reply> {
        if let Some(tab) = tab_of(&cmd) {
            let t = self.tab(tab)?;
            if cmd.is_write() && !t.agent_write { return Err(ControlError::WriteDisabled { tab: Some(tab.into()), command: cmd.name().into() }) }
        }
        match cmd {
            Command::ListTabs => Ok(Reply::Tabs { tabs: self.tabs.iter().map(Self::info).collect() }),
            Command::OpenFile { path, spec } => self.open(&path, &spec),
            Command::FileInfo { tab } => self.file_info(&tab),
            Command::Validate { tab, offset, limit } => self.validate(&tab, offset, limit),
            Command::ReadRange { tab, view, row, rows, col, cols } => self.read_range(&tab, &view, row, rows, col, cols),
            Command::Find { tab, pattern, column, ignore_case, view, offset, limit } => self.find(&tab, &pattern, &column, ignore_case, &view, offset, limit),
            Command::Filter { tab, pattern, column, ignore_case, invert, view } => self.filter(&tab, &pattern, &column, ignore_case, invert, &view),
            Command::Sort { tab, column, kind, desc, view } => self.sort(&tab, &column, &kind, desc, &view),
            Command::ColumnStats { tab, columns } => self.column_stats(&tab, &columns),
            Command::SqlQuery { sql, offset, limit } => self.sql(&sql, offset, limit),
            Command::DiffFiles { a, b, key, offset, limit } => self.diff(&a, &b, &key, offset, limit),
            Command::ProposeEdits { tab, edits } => self.propose_edits(&tab, &edits),
            Command::ApplyEdits { tab, approval_id } => self.apply_edits(&tab, &approval_id),
            Command::Undo { tab } => self.history(&tab, false),
            Command::Redo { tab } => self.history(&tab, true),
            Command::Repair { tab, class, eol, approval_id } => self.repair(&tab, class, &eol, &approval_id),
            Command::Save { tab } => self.save(&tab),
            Command::SaveAs { tab, path, overwrite } => {
                let dest = self.policy.check_write(&path)?;
                if dest.exists() && !overwrite { return bad(format!("{} exists: pass overwrite=true to replace it", dest.display())) }
                self.save_to(&tab, &dest)
            }
            Command::Export { tab, path, format, overwrite, view } => self.export(&tab, &path, format, overwrite, &view),
            Command::PollEvents => {
                for t in self.tabs.iter_mut() {
                    if let (Some(p), Some(st)) = (t.path.as_deref(), t.stamp) {
                        if !t.notified && (mtime(p).is_some_and(|m| m != st) || t.tb().check_disk()) { t.notified = true; self.events.push(Event::ExternalChange { tab: t.id.clone() }) }
                    }
                }
                Ok(Reply::Events { events: self.drain_events() })
            }
            Command::CloseTab { tab, discard } => self.close_tab(&tab, discard),
            Command::ColumnSettings { tab } => self.column_settings(&tab),
            Command::SetColumnSettings { tab, column, spec, unique_key } => self.set_column_settings(&tab, &column, &spec, unique_key),
            Command::ViewState { tab } => self.view_state(&tab),
            Command::SetViewState { tab, frozen, hidden, order, groups } => self.set_view_state(&tab, frozen, hidden, order, groups),
            Command::CompleteCell { tab, column, prefix, limit } => self.complete_cell(&tab, &column, &prefix, limit),
            Command::CompleteSql { sql, cursor, limit } => self.complete_sql(&sql, cursor, limit),
            Command::GetSettings | Command::SetSettings { .. } => Err(ControlError::Unsupported { message: "app settings (theme, key bindings) belong to the running GUI: use csvedit-mcp --attach (the user's GUI answers; changing them asks the user)".into() }),
            Command::TypeErrors { tab, column, spec, limit } => self.type_errors(&tab, &column, &spec, limit),
            Command::DistinctValues { tab, column, limit } => self.distinct_values(&tab, &column, limit),
            Command::CheckUnique { tab, columns, limit } => self.check_unique(&tab, &columns, limit),
            Command::GroupBy { tab, keys, aggs, offset, limit } => self.group_by(&tab, &keys, &aggs, offset, limit),
            Command::Pivot { tab, rows, pivot, agg, value, offset, limit } => self.pivot(&tab, &rows, &pivot, agg, &value, offset, limit),
            Command::Join { a_tab, b_tab, keys, kind, offset, limit } => self.join(&a_tab, &b_tab, &keys, kind, offset, limit),
            Command::TableStats { tab, offset, limit } => self.table_stats(&tab, offset, limit),
            Command::ExportQuery { sql, path, format, overwrite } => self.export_query(&sql, &path, format, overwrite),
        }
    }
    fn drain_events(&mut self) -> Vec<Event> { std::mem::take(&mut self.events) }
}

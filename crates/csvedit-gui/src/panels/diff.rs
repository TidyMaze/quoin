//! Diff and join of two files (design/sql-join.md section 5). The core path compares two strict tables by key in memory (up to
//! `max_rows` rows each); above that the DuckDB path (feature `sql`) is the way, and this module says so instead of guessing.
use csvedit_core::Table;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status { Added, Removed, Changed }
impl Status { pub fn key(self) -> &'static str { match self { Status::Added => "diff.added", Status::Removed => "diff.removed", Status::Changed => "diff.changed" } } }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side { A, B }

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffError { NoKey, UnknownKey(String), ColumnsDiffer, DuplicateKey { side: Side, key: String }, ReadOnly(Side), TooLarge { rows: usize, limit: usize }, Cancelled }
impl std::fmt::Display for DiffError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DiffError::NoKey => write!(f, "{}", tp("diff.err.nokey")),
            DiffError::UnknownKey(k) => write!(f, "{}", tf("diff.err.unknown_key", &[("k", k.clone())])),
            DiffError::ColumnsDiffer => write!(f, "{}", tp("diff.err.columns")),
            DiffError::DuplicateKey { side, key } => write!(f, "{}", tf("diff.err.duplicate", &[("s", if *side == Side::A { "A" } else { "B" }.into()), ("k", key.clone())])),
            DiffError::ReadOnly(s) => write!(f, "{}", tf("diff.err.read_only", &[("s", if *s == Side::A { "A" } else { "B" }.into())])),
            DiffError::TooLarge { rows, limit } => write!(f, "{}", tf("diff.err.too_large", &[("rows", rows.to_string()), ("limit", limit.to_string())])),
            DiffError::Cancelled => write!(f, "{}", tp("diff.err.cancelled")),
        }
    }
}
impl std::error::Error for DiffError {}

#[derive(Clone, Debug)]
pub struct DiffOpts { pub max_rows: usize, /// The list shows at most this many entries; the counts stay exact.
    pub entry_cap: usize }
impl Default for DiffOpts { fn default() -> Self { DiffOpts { max_rows: 2_000_000, entry_cap: 100_000 } } }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffEntry { pub status: Status, pub key: Vec<String>, /// Table rows (header = 0) in file A / file B.
    pub a_row: Option<usize>, pub b_row: Option<usize>, /// Names of the columns that differ (Changed only).
    pub changed_cols: Vec<String> }
#[derive(Clone, Debug, Default)]
pub struct DiffResult { pub added: usize, pub removed: usize, pub changed: usize, pub same: usize, pub entries: Vec<DiffEntry>, pub truncated: bool, pub columns: Vec<String>, pub keys: Vec<String> }

fn key_of(t: &Table, r: usize, cols: &[usize]) -> Vec<String> { cols.iter().map(|&c| if c < t.row_len(r) { t.get(r, c).into_owned() } else { String::new() }).collect() }

pub fn diff_tables(a: &Table, b: &Table, keys: &[String], o: &DiffOpts, cancel: &AtomicBool, progress: &mut dyn FnMut(u64, u64)) -> Result<DiffResult, DiffError> {
    if keys.is_empty() { return Err(DiffError::NoKey) }
    if a.is_read_only() { return Err(DiffError::ReadOnly(Side::A)) }
    if b.is_read_only() { return Err(DiffError::ReadOnly(Side::B)) }
    let (na, nb) = (a.header_names(), b.header_names());
    let (mut sa, mut sb) = (na.clone(), nb.clone());
    sa.sort(); sb.sort();
    if sa != sb { return Err(DiffError::ColumnsDiffer) }
    let pos = |names: &[String], n: &str| names.iter().position(|x| x == n);
    let mut ka = vec![]; let mut kb = vec![];
    for k in keys { match (pos(&na, k), pos(&nb, k)) { (Some(x), Some(y)) => { ka.push(x); kb.push(y) } _ => return Err(DiffError::UnknownKey(k.clone())) } }
    let (ha, hb) = (a.header_rows(), b.header_rows());
    let (rows_a, rows_b) = (a.nrows().saturating_sub(ha), b.nrows().saturating_sub(hb));
    for n in [rows_a, rows_b] { if n > o.max_rows { return Err(DiffError::TooLarge { rows: n, limit: o.max_rows }) } }
    let total = (rows_a + rows_b) as u64;
    // B first: key -> row
    let mut map: HashMap<Vec<String>, usize> = HashMap::with_capacity(rows_b);
    for r in hb..b.nrows() {
        if (r - hb) % 4096 == 0 { if cancel.load(Ordering::Relaxed) { return Err(DiffError::Cancelled) } progress((r - hb) as u64, total) }
        let k = key_of(b, r, &kb);
        if map.insert(k.clone(), r).is_some() { return Err(DiffError::DuplicateKey { side: Side::B, key: k.join(",") }) }
    }
    // columns of A that are not keys, with their position in B
    let others: Vec<(usize, usize, &String)> = na.iter().enumerate().filter(|(_, n)| !keys.contains(n)).map(|(i, n)| (i, pos(&nb, n).unwrap(), n)).collect();
    let mut res = DiffResult { columns: na.clone(), keys: keys.to_vec(), ..Default::default() };
    let mut seen_a: HashSet<Vec<String>> = HashSet::with_capacity(rows_a);
    let mut matched_b: HashSet<usize> = HashSet::new();
    let mut push = |res: &mut DiffResult, e: DiffEntry| { if res.entries.len() < o.entry_cap { res.entries.push(e) } else { res.truncated = true } };
    for r in ha..a.nrows() {
        if (r - ha) % 4096 == 0 { if cancel.load(Ordering::Relaxed) { return Err(DiffError::Cancelled) } progress((rows_b + r - ha) as u64, total) }
        let k = key_of(a, r, &ka);
        if !seen_a.insert(k.clone()) { return Err(DiffError::DuplicateKey { side: Side::A, key: k.join(",") }) }
        match map.get(&k) {
            None => { res.removed += 1; push(&mut res, DiffEntry { status: Status::Removed, key: k, a_row: Some(r), b_row: None, changed_cols: vec![] }) }
            Some(&rb) => {
                matched_b.insert(rb);
                let cells = |t: &Table, r: usize, c: usize| if c < t.row_len(r) { t.get(r, c).into_owned() } else { String::new() };
                let diff: Vec<String> = others.iter().filter(|(ia, ib, _)| cells(a, r, *ia) != cells(b, rb, *ib)).map(|(_, _, n)| (*n).clone()).collect();
                if diff.is_empty() { res.same += 1 } else { res.changed += 1; push(&mut res, DiffEntry { status: Status::Changed, key: k, a_row: Some(r), b_row: Some(rb), changed_cols: diff }) }
            }
        }
    }
    for r in hb..b.nrows() {
        if !matched_b.contains(&r) { res.added += 1; push(&mut res, DiffEntry { status: Status::Added, key: key_of(b, r, &kb), a_row: None, b_row: Some(r), changed_cols: vec![] }) }
    }
    res.entries.sort_by(|x, y| x.key.cmp(&y.key));
    progress(total, total);
    Ok(res)
}

impl DiffResult {
    /// The listed differences as a strict CSV: status, the key columns, the changed column names, source rows in A and B.
    pub fn to_csv(&self) -> String {
        fn cell(s: &str) -> String { if s.contains([',', '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() } }
        let mut out = String::new();
        let mut head: Vec<String> = vec!["status".into()];
        head.extend(self.keys.iter().cloned());
        head.extend(["changed".to_string(), "row_a".to_string(), "row_b".to_string()]);
        out.push_str(&head.iter().map(|h| cell(h)).collect::<Vec<_>>().join(","));
        out.push('\n');
        for e in &self.entries {
            let st = match e.status { Status::Added => "added", Status::Removed => "removed", Status::Changed => "changed" };
            let mut r: Vec<String> = vec![st.into()];
            r.extend(e.key.iter().map(|k| cell(k)));
            r.push(cell(&e.changed_cols.join(";")));
            r.push(e.a_row.map(|x| x.to_string()).unwrap_or_default());
            r.push(e.b_row.map(|x| x.to_string()).unwrap_or_default());
            out.push_str(&r.join(","));
            out.push('\n');
        }
        out
    }
}

// ---------- the view over a result ----------
pub struct DiffView { res: DiffResult, filter: Option<Status>, idx: Vec<usize> }
impl DiffView {
    pub fn new(res: DiffResult) -> DiffView { let idx = (0..res.entries.len()).collect(); DiffView { res, filter: None, idx } }
    pub fn result(&self) -> &DiffResult { &self.res }
    pub fn set_filter(&mut self, f: Option<Status>) { self.filter = f; self.idx = self.res.entries.iter().enumerate().filter(|(_, e)| f.is_none_or(|s| e.status == s)).map(|(i, _)| i).collect() }
    pub fn filter(&self) -> Option<Status> { self.filter }
    pub fn len(&self) -> usize { self.idx.len() }
    pub fn is_empty(&self) -> bool { self.idx.is_empty() }
    pub fn page(&self, offset: usize, limit: usize) -> Vec<&DiffEntry> { self.idx.iter().skip(offset).take(limit).map(|&i| &self.res.entries[i]).collect() }
    /// `]` : next difference (wraps).
    pub fn next_after(&self, cur: Option<usize>) -> Option<usize> { if self.idx.is_empty() { None } else { Some(match cur { Some(i) if i + 1 < self.idx.len() => i + 1, _ => 0 }) } }
    /// `[` : previous difference (wraps).
    pub fn prev_before(&self, cur: Option<usize>) -> Option<usize> { if self.idx.is_empty() { None } else { Some(match cur { Some(i) if i > 0 => i - 1, _ => self.idx.len() - 1 }) } }
}

// ---------- join ----------
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinMode { Inner, Left, Full }
#[derive(Clone, Debug, PartialEq, Eq)]
/// `keep_a` / `keep_b`: the non-key columns of each side to keep (`None` = all). Above `JOIN_PICKER_BYTES` the panel asks, none ticked at first.
pub struct JoinSpec { pub a: String, pub b: String, pub keys: Vec<String>, pub kind: JoinMode, pub keep_a: Option<Vec<String>>, pub keep_b: Option<Vec<String>> }
/// From this file size the join panel asks which columns to keep (a hash join of two wide big files does not fit the memory budget).
pub const JOIN_PICKER_BYTES: u64 = 256 << 20;
pub fn join_needs_column_picker(a_bytes: Option<u64>, b_bytes: Option<u64>) -> bool {
    let limit = std::env::var("QUOIN_JOIN_PICKER_BYTES").ok().and_then(|v| v.parse().ok()).unwrap_or(JOIN_PICKER_BYTES); // tests and screenshots lower it
    [a_bytes, b_bytes].iter().any(|b| b.is_some_and(|n| n >= limit))
}
fn qi(s: &str) -> String { format!("\"{}\"", s.replace('"', "\"\"")) }
impl JoinSpec {
    pub fn validate(&self, ca: &[String], cb: &[String]) -> Result<(), String> {
        if self.keys.is_empty() { return Err("pick at least one key column".into()) }
        for k in &self.keys { if !ca.contains(k) || !cb.contains(k) { return Err(format!("key column {k} is not in both files")) } }
        for (keep, cols) in [(&self.keep_a, ca), (&self.keep_b, cb)] { for c in keep.iter().flatten() { if !cols.contains(c) { return Err(format!("column {c} is not in the file")) } } }
        Ok(())
    }
    /// The statement shown (and run by the query engine): keys, then A's other columns, then B's prefixed `b.`.
    pub fn sql(&self, ca: &[String], cb: &[String]) -> String {
        let mut sel: Vec<String> = self.keys.iter().map(|k| format!("coalesce(x.{q}, y.{q}) AS {q}", q = qi(k))).collect();
        sel.extend(ca.iter().filter(|c| !self.keys.contains(c) && self.keep_a.as_ref().is_none_or(|k| k.contains(c))).map(|c| format!("x.{} AS {}", qi(c), qi(c))));
        sel.extend(cb.iter().filter(|c| !self.keys.contains(c) && self.keep_b.as_ref().is_none_or(|k| k.contains(c))).map(|c| format!("y.{} AS {}", qi(c), qi(&format!("{}.{c}", self.b)))));
        let jk = match self.kind { JoinMode::Inner => "INNER", JoinMode::Left => "LEFT", JoinMode::Full => "FULL OUTER" };
        let on = self.keys.iter().map(|k| format!("x.{q} = y.{q}", q = qi(k))).collect::<Vec<_>>().join(" AND ");
        format!("SELECT {} FROM {} x {jk} JOIN {} y ON {on}", sel.join(", "), qi(&self.a), qi(&self.b))
    }
}

/// The text shown when a join fails: memory and disk limits in French with the way out (fewer columns, filter first).
pub fn join_error_fr(e: &str) -> String {
    if e.contains("Out of Memory") { "Mémoire insuffisante pour cette jointure : cochez moins de colonnes (la clé est toujours gardée) ou filtrez d'abord les fichiers.".into() }
    else if e.contains("max_temp_directory_size") || e.contains("No space left") { "Espace disque insuffisant pour cette jointure (elle déborde sur disque) : cochez moins de colonnes ou libérez de la place.".into() }
    else { e.to_string() }
}

/// DuckDB path for pairs above the in-memory limit (feature `sql`; not compiled by this agent: the query agent build-checks it).
#[cfg(feature = "sql")]
pub fn run_sql_diff(db: &csvedit_query::Db, a: &str, b: &str, keys: &[String]) -> Result<csvedit_query::ResultTable, String> {
    let k: Vec<&str> = keys.iter().map(|s| s.as_str()).collect();
    db.diff(a, b, &k).map_err(|e| e.to_string())
}
/// Both files registered as `a` and `b` in a private DuckDB; the result goes to a CSV for a new tab (feature `sql`).
#[cfg(feature = "sql")]
fn sql_pair(a: &Arc<RwLock<Table>>, a_path: Option<&std::path::Path>, b: &Table, b_path: Option<&std::path::Path>) -> Result<csvedit_query::Db, String> {
    let db = csvedit_query::Db::new().map_err(|e| e.to_string())?;
    let ga = a.read().map_err(|_| "lock".to_string())?;
    db.register("a", &*ga, a_path).map_err(|e| e.to_string())?;
    db.register("b", b, b_path).map_err(|e| e.to_string())?;
    Ok(db)
}
#[cfg(feature = "sql")]
fn write_csv_result(r: &csvedit_query::ResultTable, out: PathBuf) -> Result<PathBuf, String> {
    if let Some(d) = out.parent() { std::fs::create_dir_all(d).map_err(|e| e.to_string())? }
    r.copy_to(&out, "FORMAT CSV, HEADER").map_err(|e| e.to_string())?;
    Ok(out)
}
#[cfg(feature = "sql")]
pub fn sql_diff_to_csv(a: Arc<RwLock<Table>>, a_path: Option<PathBuf>, b: Arc<Table>, b_path: Option<PathBuf>, keys: &[String], out: PathBuf) -> Result<PathBuf, String> {
    let db = sql_pair(&a, a_path.as_deref(), &b, b_path.as_deref())?;
    write_csv_result(&run_sql_diff(&db, "a", "b", keys)?, out)
}
#[cfg(feature = "sql")]
pub fn sql_join_to_csv(a: Arc<RwLock<Table>>, a_path: Option<PathBuf>, b: Arc<Table>, b_path: Option<PathBuf>, j: &JoinSpec, out: PathBuf) -> Result<PathBuf, String> {
    let db = sql_pair(&a, a_path.as_deref(), &b, b_path.as_deref())?;
    let j = JoinSpec { a: "a".into(), b: "b".into(), ..j.clone() };
    if j.keep_a.is_some() || j.keep_b.is_some() {
        // big files: only the chosen columns are read and the rows go straight to the file (nothing materialised, not sorted)
        if let Some(d) = out.parent() { std::fs::create_dir_all(d).map_err(|e| e.to_string())? }
        let (ka, kb): (Option<Vec<&str>>, Option<Vec<&str>>) = (j.keep_a.as_ref().map(|v| v.iter().map(|s| s.as_str()).collect()), j.keep_b.as_ref().map(|v| v.iter().map(|s| s.as_str()).collect()));
        let k: Vec<&str> = j.keys.iter().map(|s| s.as_str()).collect();
        db.join_to_csv("a", "b", &k, join_kind(j.kind), ka.as_deref(), kb.as_deref(), &out).map_err(|e| e.to_string())?;
        return Ok(out);
    }
    write_csv_result(&run_sql_join(&db, &j)?, out)
}
#[cfg(not(feature = "sql"))]
pub fn sql_diff_to_csv(_: Arc<RwLock<Table>>, _: Option<PathBuf>, _: Arc<Table>, _: Option<PathBuf>, _: &[String], _: PathBuf) -> Result<PathBuf, String> { Err(tp("diff.nosql").to_string()) }
#[cfg(not(feature = "sql"))]
pub fn sql_join_to_csv(_: Arc<RwLock<Table>>, _: Option<PathBuf>, _: Arc<Table>, _: Option<PathBuf>, _: &JoinSpec, _: PathBuf) -> Result<PathBuf, String> { Err(tp("diff.nosql").to_string()) }
#[cfg(feature = "sql")]
fn join_kind(m: JoinMode) -> csvedit_query::JoinKind { use csvedit_query::JoinKind; match m { JoinMode::Inner => JoinKind::Inner, JoinMode::Left => JoinKind::Left, JoinMode::Full => JoinKind::Full } }
#[cfg(feature = "sql")]
pub fn run_sql_join(db: &csvedit_query::Db, j: &JoinSpec) -> Result<csvedit_query::ResultTable, String> {
    let k: Vec<&str> = j.keys.iter().map(|s| s.as_str()).collect();
    let (ka, kb): (Option<Vec<&str>>, Option<Vec<&str>>) = (j.keep_a.as_ref().map(|v| v.iter().map(|s| s.as_str()).collect()), j.keep_b.as_ref().map(|v| v.iter().map(|s| s.as_str()).collect()));
    db.join_columns(&j.a, &j.b, &k, join_kind(j.kind), ka.as_deref(), kb.as_deref()).map_err(|e| e.to_string())
}

// ---------- the panel ----------
use super::job::Job;
use super::{Panel, PanelEvent};
use crate::panels::i18n_panels::tf;
use crate::model::Doc;
use crate::panels::i18n_panels::tp;
use crate::theme::Palette;
use eframe::egui::{self, RichText};
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

pub struct DiffPanel {
    second: Option<(PathBuf, Arc<Table>)>, opening: Option<Job<Result<(PathBuf, Table), String>>>,
    key_pick: Vec<bool>, key_for: Vec<String>, run: Option<Job<Result<DiffResult, DiffError>>>, view: Option<DiffView>, err: Option<String>,
    cur: Option<usize>, join: JoinMode, show_join: bool, version: Option<u64>, stale: bool,
    sql_job: Option<Job<Result<PathBuf, String>>>,
    /// Join column picker (big files): the ticked non-key columns of A and of B, by name.
    keep_a: Vec<String>, keep_b: Vec<String>,
}
impl Default for DiffPanel { fn default() -> Self { DiffPanel::new() } }
impl DiffPanel {
    /// Test / screenshot hook: the second file already open, the join section shown, these columns ticked as keys.
    #[doc(hidden)]
    pub fn open_join_for_test(&mut self, path: PathBuf, keys: &[&str]) {
        let t = Table::open_lazy(&path, &csvedit_core::OpenOptions { sniff: true, ..Default::default() }).expect("open");
        let names = t.header_names();
        self.key_pick = names.iter().map(|n| keys.contains(&n.as_str())).collect();
        self.key_for = names;
        self.second = Some((path, Arc::new(t)));
        self.show_join = true;
    }
    pub fn new() -> DiffPanel { DiffPanel { second: None, opening: None, key_pick: vec![], key_for: vec![], run: None, view: None, err: None, cur: None, join: JoinMode::Inner, show_join: false, version: None, stale: false, keep_a: vec![], keep_b: vec![], sql_job: None } }
}
/// Which of the `new` columns are picked as keys, carrying over the picks of the `old` list by column name.
pub fn carry_keys(old: &[String], picked: &[bool], new: &[String]) -> Vec<bool> {
    new.iter().map(|n| old.iter().position(|o| o == n).is_some_and(|i| picked.get(i).copied().unwrap_or(false))).collect()
}
fn status_label(s: Status) -> (&'static str, &'static str) { match s { Status::Added => ("+", "diff.added"), Status::Removed => ("−", "diff.removed"), Status::Changed => ("~", "diff.changed") } }
impl Panel for DiffPanel {
    fn id(&self) -> &'static str { "diff" }
    fn title(&self) -> String { tp("diff.title").to_string() }
    fn busy(&self) -> bool { self.run.is_some() || self.opening.is_some() || self.sql_job.is_some() }
    fn cancel(&mut self) { if let Some(j) = &self.run { j.cancel() } }
    fn ui(&mut self, ui: &mut egui::Ui, p: &Palette, doc: Option<&mut Doc>) -> Vec<PanelEvent> {
        let mut ev = vec![];
        let Some(doc) = doc else { ui.label(RichText::new(tp("panel.no_file")).color(p.dim)); return ev };
        if self.busy() { ui.ctx().request_repaint_after(std::time::Duration::from_millis(80)) }
        let indexing = doc.is_indexing();
        if let Some(n) = super::job::indexing_note(indexing, super::job::index_pct(doc)) { ui.colored_label(p.warn, n); }
        if let Some(r) = self.opening.as_mut().and_then(|j| j.try_take()) {
            self.opening = None;
            match r { Ok((path, t)) => { self.second = Some((path, Arc::new(t))); self.err = None; self.view = None } Err(e) => self.err = Some(e) }
        }
        if let Some(r) = self.run.as_mut().and_then(|j| j.try_take()) {
            self.run = None;
            match r { Ok(res) => { self.view = Some(DiffView::new(res)); self.err = None; self.stale = false } Err(DiffError::Cancelled) => {} Err(e) => self.err = Some(e.to_string()) }
        }
        if let Some(r) = self.sql_job.as_mut().and_then(|j| j.try_take()) { self.sql_job = None; match r { Ok(f) => ev.push(PanelEvent::OpenFile(f)), Err(e) => self.err = Some(e) } }
        if self.view.is_some() && self.version.is_some_and(|v| v != doc.data_version) { self.stale = true }
        ui.horizontal(|ui| {
            ui.label(tp("diff.second"));
            let name = self.second.as_ref().map_or(tp("diff.none").to_string(), |(p, _)| p.file_name().map_or(p.display().to_string(), |n| n.to_string_lossy().into_owned()));
            let r = ui.label(RichText::new(name).monospace());
            if let Some((p, _)) = &self.second { r.on_hover_text(p.display().to_string()); }
            if ui.add_enabled(self.opening.is_none(), egui::Button::new(tp("diff.pick"))).clicked() {
                // CSVEDIT_PICK_FILE: test / screenshot hook that stands in for the native picker (scripted runs cannot click it)
                if let Some(path) = std::env::var_os("CSVEDIT_PICK_FILE").map(std::path::PathBuf::from).or_else(|| rfd::FileDialog::new().pick_file()) {
                    self.opening = Some(Job::spawn(move |_, _| {
                        let mut t = Table::open_lazy(&path, &csvedit_core::OpenOptions { sniff: true, ..Default::default() }).map_err(|e| e.to_string())?;
                        t.wait_indexed();
                        if t.is_read_only() { return Err(tf("diff.second_errors", &[("n", crate::i18n::fr_int(t.error_count() as u64))])) }
                        Ok((path, t))
                    }));
                }
            }
            if self.opening.is_some() { ui.spinner(); }
        });
        let Some((_, b)) = self.second.clone() else { if let Some(e) = &self.err { ui.colored_label(p.error, e); } return ev };
        let a_names = doc.table().header_names();
        let b_names = b.header_names();
        let common: Vec<String> = a_names.iter().filter(|n| b_names.contains(n)).cloned().collect();
        if self.key_for != common { self.key_pick = carry_keys(&self.key_for, &self.key_pick, &common); self.key_for = common.clone() }
        ui.label(tp("diff.keys"));
        ui.horizontal_wrapped(|ui| { for (i, n) in common.iter().enumerate() { crate::theme::check(ui, &mut self.key_pick[i], n); } });
        let keys: Vec<String> = common.iter().enumerate().filter(|(i, _)| self.key_pick[*i]).map(|(_, n)| n.clone()).collect();
        ui.horizontal(|ui| {
            let ok = !keys.is_empty() && self.run.is_none() && !doc.is_read_only() && !indexing;
            if ui.add_enabled(ok, crate::theme::button_if(!self.show_join, tp("diff.run"), p)).clicked() {
                let (a, b2, k) = (doc.table_arc(), b.clone(), keys.clone());
                self.version = Some(doc.data_version);
                self.view = None;
                self.run = Some(Job::spawn(move |cancel, prog| { let g = a.read().map_err(|_| DiffError::Cancelled)?; diff_tables(&g, &b2, &k, &DiffOpts::default(), cancel, &mut |d, n| prog.set(d, n)) }));
            }
            if let Some(j) = &self.run { ui.spinner(); ui.label(format!("{:.0} %", j.pct() * 100.0)); if ui.button(tp("job.cancel")).clicked() { j.cancel() } }
            let sql_ok = !keys.is_empty() && self.sql_job.is_none() && !doc.is_read_only() && !indexing;
            if ui.add_enabled(sql_ok, egui::Button::new(tp("diff.sql_diff"))).clicked() {
                let (a, ap, b2, bp, k) = (doc.table_arc(), doc.path().map(|x| x.to_path_buf()), b.clone(), self.second.as_ref().map(|s| s.0.clone()), keys.clone());
                let out = std::env::temp_dir().join(format!("quoin-{}", std::process::id())).join("differences_sql.csv");
                self.sql_job = Some(Job::spawn(move |_, _| sql_diff_to_csv(a, ap, b2, bp, &k, out)));
            }
            if self.sql_job.is_some() { ui.spinner(); }
            crate::theme::check(ui, &mut self.show_join, tp("diff.join"));
        });
        if let Some(e) = &self.err { ui.colored_label(p.error, super::groupby::friendly_error(e)); }
        if self.show_join {
            ui.horizontal(|ui| { for (m, k) in [(JoinMode::Inner, "diff.join.inner"), (JoinMode::Left, "diff.join.left"), (JoinMode::Full, "diff.join.full")] { ui.selectable_value(&mut self.join, m, tp(k)); } });
            let size_of = |p: Option<&std::path::Path>| p.and_then(|p| std::fs::metadata(p).ok()).map(|m| m.len());
            let picker = join_needs_column_picker(size_of(doc.path()), size_of(self.second.as_ref().map(|s| s.0.as_path())));
            if picker {
                ui.label(RichText::new(tp("diff.join.pick")).small().color(p.warn));
                ui.horizontal_top(|ui| {
                    for (title, names, picked) in [(tp("diff.join.pick_a"), &a_names, &mut self.keep_a), (tp("diff.join.pick_b"), &b_names, &mut self.keep_b)] {
                        ui.vertical(|ui| {
                            ui.label(RichText::new(title).strong());
                            egui::ScrollArea::vertical().id_salt(title).max_height(110.0).show(ui, |ui| {
                                for n in names.iter().filter(|n| !keys.contains(n)) {
                                    let mut on = picked.contains(n);
                                    if ui.checkbox(&mut on, n).changed() { if on { picked.push(n.clone()) } else { picked.retain(|x| x != n) } }
                                }
                            });
                        });
                        ui.add_space(24.0);
                    }
                });
            }
            let (keep_a, keep_b) = if picker { (Some(self.keep_a.iter().filter(|n| a_names.contains(n)).cloned().collect()), Some(self.keep_b.iter().filter(|n| b_names.contains(n)).cloned().collect())) } else { (None, None) };
            let j = JoinSpec { a: "A".into(), b: "B".into(), keys: keys.clone(), kind: self.join, keep_a, keep_b };
            match j.validate(&a_names, &b_names) {
                Ok(()) => { let sql = j.sql(&a_names, &b_names); ui.label(RichText::new(sql.clone()).monospace().small()); ui.horizontal(|ui| {
                    if ui.button(tp("diff.copy_sql")).clicked() { ui.ctx().copy_text(sql) }
                    if ui.add_enabled(self.sql_job.is_none() && !doc.is_read_only() && !indexing, crate::theme::primary(tp("diff.join.run"), p)).clicked() {
                        let (a, ap, b2, bp, spec) = (doc.table_arc(), doc.path().map(|x| x.to_path_buf()), b.clone(), self.second.as_ref().map(|s| s.0.clone()), j.clone());
                        let out = std::env::temp_dir().join(format!("quoin-{}", std::process::id())).join("join.csv");
                        self.sql_job = Some(Job::spawn(move |_, _| sql_join_to_csv(a, ap, b2, bp, &spec, out).map_err(|e| join_error_fr(&e))));
                    }
                }); ui.label(RichText::new(tp("diff.join.note")).small().color(p.dim)); }
                Err(e) => { ui.colored_label(p.warn, e); }
            }
        }
        let Some(view) = self.view.as_mut() else { return ev };
        ui.separator();
        if self.stale { ui.colored_label(p.warn, format!("! {}", tp("diff.stale"))); }
        let mut open: Option<PathBuf> = None;
        let (n_add, n_rem, n_chg, n_same) = { let r = view.result(); (r.added, r.removed, r.changed, r.same) };
        ui.horizontal(|ui| {
            for (s, n) in [(Status::Added, n_add), (Status::Removed, n_rem), (Status::Changed, n_chg)] {
                let (sym, key) = status_label(s);
                if ui.selectable_label(view.filter() == Some(s), format!("{sym} {} {n}", tp(key))).clicked() { let f = if view.filter() == Some(s) { None } else { Some(s) }; view.set_filter(f); self.cur = None }
            }
            ui.label(RichText::new(tf("diff.same", &[("n", crate::i18n::fr_int(n_same as u64))])).color(p.dim));
            if ui.button(tp("diff.open")).clicked() {
                let dir = std::env::temp_dir().join(format!("quoin-{}", std::process::id()));
                let file = dir.join("differences.csv");
                match std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&file, view.result().to_csv())) { Ok(()) => open = Some(file), Err(e) => self.err = Some(e.to_string()) }
            }
        });
        if view.result().truncated { ui.label(RichText::new(tf("diff.truncated", &[("n", crate::i18n::fr_int(view.result().entries.len() as u64))])).small().color(p.warn)); }
        let (prev, next) = ui.input(|i| (i.key_pressed(egui::Key::OpenBracket), i.key_pressed(egui::Key::CloseBracket)));
        let hover = ui.rect_contains_pointer(ui.max_rect());
        ui.horizontal(|ui| {
            if ui.button("< [").clicked() || (prev && hover) { self.cur = view.prev_before(self.cur) }
            if ui.button("] >").clicked() || (next && hover) { self.cur = view.next_after(self.cur) }
        });
        let n = view.len();
        let mut jump = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(300.0).show_rows(ui, 22.0, n, |ui, range| {
            for (k, e) in range.clone().zip(view.page(range.start, range.len())) {
                let (sym, key) = status_label(e.status);
                let txt = format!("{sym} {}  {}{}", tp(key), e.key.join(", "), if e.changed_cols.is_empty() { String::new() } else { format!("  ({})", e.changed_cols.join(", ")) });
                let col = match e.status { Status::Added => p.ok, Status::Removed => p.error, Status::Changed => p.warn };
                if ui.selectable_label(self.cur == Some(k), RichText::new(txt).monospace().color(col)).clicked() { self.cur = Some(k); jump = Some(e.a_row) }
            }
        });
        if let Some(i) = self.cur && let Some(e) = view.page(i, 1).first() { if jump.is_none() && (prev || next) { jump = Some(e.a_row) } }
        if let Some(f) = open { ev.push(PanelEvent::OpenFile(f)) }
        if let Some(Some(row)) = jump { if let Some((i, j)) = super::typing::view_pos(doc, row, 0) { ev.push(PanelEvent::Goto(i, j)) } }
        ev
    }
}

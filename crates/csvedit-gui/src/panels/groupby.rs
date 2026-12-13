//! Group-by and pivot builders (design/types-stats.md sections 7-8): the builder state, the SQL it generates (read-only, always in sync),
//! the 250 ms debounced preview, and the "edit as SQL" detach. The state machine needs no DuckDB; running it needs feature `sql`.
use csvedit_core::ColType;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AggKind { CountRows, Count, Sum, Avg, Min, Max }
impl AggKind {
    pub fn name(self) -> &'static str { match self { AggKind::CountRows | AggKind::Count => "count", AggKind::Sum => "sum", AggKind::Avg => "avg", AggKind::Min => "min", AggKind::Max => "max" } }
    pub fn key(self) -> &'static str { match self { AggKind::CountRows => "agg.count_rows", AggKind::Count => "agg.count", AggKind::Sum => "agg.sum", AggKind::Avg => "agg.avg", AggKind::Min => "agg.min", AggKind::Max => "agg.max" } }
}
fn numeric(t: ColType) -> bool { matches!(t, ColType::Int | ColType::Float) }
/// The aggregates a column of this type can take: an invalid pair is not in the menu, so there is no error to make.
/// (count distinct, median, stddev, first/last need the query engine to learn them: not offered yet.)
pub fn offered(t: ColType) -> Vec<AggKind> {
    let mut v = vec![AggKind::Count];
    if numeric(t) { v.extend([AggKind::Sum, AggKind::Avg]) }
    if !matches!(t, ColType::Bool | ColType::Empty) { v.extend([AggKind::Min, AggKind::Max]) }
    v
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Measure { pub kind: AggKind, /// None only for `CountRows`.
    pub col: Option<String> }
impl Measure {
    pub fn alias(&self) -> String { match (&self.kind, &self.col) { (AggKind::CountRows, _) => "count".into(), (k, Some(c)) => format!("{}_{c}", k.name()), (k, None) => k.name().into() } }
    fn expr(&self, types: &[(String, ColType)]) -> String {
        let q = |c: &str| qi(c);
        match (&self.kind, &self.col) {
            (AggKind::CountRows, _) | (AggKind::Count, None) => "count(*)".into(),
            (AggKind::Count, Some(c)) => format!("count(NULLIF({}, ''))", q(c)),
            (k @ (AggKind::Sum | AggKind::Avg), Some(c)) => format!("{}(TRY_CAST({} AS DOUBLE))", k.name(), q(c)),
            (k @ (AggKind::Min | AggKind::Max), Some(c)) => {
                if types.iter().find(|t| &t.0 == c).is_some_and(|t| numeric(t.1)) { format!("{}(TRY_CAST({} AS DOUBLE))", k.name(), q(c)) } else { format!("{}(NULLIF({}, ''))", k.name(), q(c)) }
            }
            (k, None) => format!("{}(*)", k.name()),
        }
    }
}
pub fn qi(s: &str) -> String { format!("\"{}\"", s.replace('"', "\"\"")) }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupBySpec { pub table: String, pub keys: Vec<String>, pub measures: Vec<Measure>, /// (output column index, descending)
    pub sort: Option<(usize, bool)>, /// 0 = no limit
    pub limit: usize }
impl GroupBySpec {
    pub fn sql(&self) -> String { self.sql_with_types(&[]) }
    pub fn sql_with_types(&self, types: &[(String, ColType)]) -> String {
        let mut sel: Vec<String> = self.keys.iter().map(|k| qi(k)).collect();
        if self.measures.is_empty() { sel.push("count(*) AS \"count\"".into()) }
        for m in &self.measures { sel.push(format!("{} AS {}", m.expr(types), qi(&m.alias()))) }
        let mut s = format!("SELECT {} FROM {}", sel.join(", "), qi(&self.table));
        if !self.keys.is_empty() {
            let k = self.keys.iter().map(|k| qi(k)).collect::<Vec<_>>().join(", ");
            s.push_str(&format!(" GROUP BY {k}"));
            match self.sort { Some((i, desc)) => s.push_str(&format!(" ORDER BY {}{}", i + 1, if desc { " DESC" } else { "" })), None => s.push_str(&format!(" ORDER BY {k}")) }
        }
        if self.limit > 0 { s.push_str(&format!(" LIMIT {}", self.limit)) }
        s
    }
    pub fn validate(&self, cols: &[(String, ColType)]) -> Result<(), String> {
        let ty = |n: &str| cols.iter().find(|c| c.0 == n).map(|c| c.1);
        for k in &self.keys { if ty(k).is_none() { return Err(format!("unknown column {k}")) } }
        for m in &self.measures {
            match (&m.kind, &m.col) {
                (AggKind::CountRows, _) => {}
                (k, Some(c)) => { let t = ty(c).ok_or_else(|| format!("unknown column {c}"))?; if !offered(t).contains(k) { return Err(format!("{} is not available on {c} ({})", k.name(), t.name())) } }
                (k, None) => return Err(format!("{} needs a column", k.name())),
            }
        }
        Ok(())
    }
}

/// "41 valeurs non typées exclues": cells that do not parse as the column type are NULL in an aggregate.
pub fn excluded_banner(n: usize) -> Option<String> {
    match n { 0 => None, 1 => Some("1 valeur non typée exclue".into()), n => Some(format!("{n} valeurs non typées exclues")) }
}

// ---------- pivot ----------
pub const PIVOT_COLS: usize = 50;
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PivotChoice { /// The column key has more distinct values than fit: the owner must narrow it, nothing is cut silently.
    TooMany { found: usize, limit: usize } }
pub fn check_pivot_width(distinct: usize) -> Result<(), PivotChoice> { if distinct > PIVOT_COLS { Err(PivotChoice::TooMany { found: distinct, limit: PIVOT_COLS }) } else { Ok(()) } }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PivotSpec { pub table: String, pub rows: Vec<String>, pub column: String, pub value: Measure }
impl PivotSpec {
    pub fn validate(&self, cols: &[(String, ColType)]) -> Result<(), String> {
        if self.rows.is_empty() || self.rows.len() > 2 { return Err("a pivot needs 1 or 2 row keys".into()) }
        let ty = |n: &str| cols.iter().find(|c| c.0 == n).map(|c| c.1);
        for c in self.rows.iter().chain([&self.column]) { if ty(c).is_none() { return Err(format!("unknown column {c}")) } }
        if self.rows.contains(&self.column) { return Err("the column key cannot also be a row key".into()) }
        match (&self.value.kind, &self.value.col) {
            (AggKind::CountRows, _) => Ok(()),
            (k, Some(c)) => { let t = ty(c).ok_or_else(|| format!("unknown column {c}"))?; if offered(t).contains(k) { Ok(()) } else { Err(format!("{} is not available on {c} ({})", k.name(), t.name())) } }
            (k, None) => Err(format!("{} needs a column", k.name())),
        }
    }
    /// The equivalent DuckDB statement, for display. (The run itself goes through the query crate's pivot.)
    pub fn sql(&self) -> String {
        let rows = self.rows.iter().map(|r| qi(r)).collect::<Vec<_>>().join(", ");
        format!("PIVOT {} ON {} USING {} GROUP BY {rows}", qi(&self.table), qi(&self.column), self.value.expr(&[]))
    }
}

/// Single-quoted SQL string.
fn lit(s: &str) -> String { format!("'{}'", s.replace('\'', "''")) }

/// What to do when the column key has more than `PIVOT_COLS` distinct values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TooManyChoice { /// Keep the 50 most frequent values, everything else summed into "Autres".
    TopAndOthers, /// Refuse: the owner narrows the data.
    Refuse }
/// Which values become columns, decided from the distinct count (never a silent cut: "Autres" is a visible column).
/// Ok(true) = the remainder goes into "Autres"; Ok(false) = every value has its column.
pub fn plan_width(distinct: usize, choice: TooManyChoice) -> Result<bool, PivotChoice> {
    match check_pivot_width(distinct) { Ok(()) => Ok(false), Err(e) => match choice { TooManyChoice::TopAndOthers => Ok(true), TooManyChoice::Refuse => Err(e) } }
}
pub const TOTAL_LABEL: &str = "Total";
pub const OTHERS_LABEL: &str = "Autres";
pub const EMPTY_LABEL: &str = "(vide)";

/// A pivot with its column values known: conditional aggregation, optional "Autres" column, "Total" column and "Total" row.
/// Empty combinations are NULL, not 0. Plain SQL (also shown to the owner, copied, edited).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PivotPlan { pub spec: PivotSpec, /// Pivot values that get a column, "" = the empty value.
    pub values: Vec<String>, pub others: bool, pub total_col: bool, pub total_row: bool }
impl PivotPlan {
    fn cond(&self, v: &str) -> String { format!("coalesce({}, '') = {}", qi(&self.spec.column), lit(v)) }
    /// Output column names in order: row keys, one per value, Autres, Total (made unique when a value is called "Total" or like a key).
    pub fn column_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.spec.rows.clone();
        let mut add = |base: String| { let mut n = base.clone(); let mut k = 2; while names.iter().any(|x| x.eq_ignore_ascii_case(&n)) { n = format!("{base}_{k}"); k += 1 } names.push(n); };
        for v in &self.values { add(if v.is_empty() { EMPTY_LABEL.to_string() } else { v.clone() }) }
        if self.others { add(OTHERS_LABEL.into()) }
        if self.total_col { add(TOTAL_LABEL.into()) }
        names
    }
    fn cells(&self) -> Vec<String> {
        let m = &self.spec.value;
        let count_like = matches!(m.kind, AggKind::CountRows | AggKind::Count);
        let wrap = |e: String| if count_like { format!("NULLIF({e}, 0)") } else { e };
        let mut out = vec![];
        for v in &self.values { out.push(wrap(format!("{} FILTER (WHERE {})", m.expr(&[]), self.cond(v)))) }
        if self.others {
            let any = self.values.iter().map(|v| self.cond(v)).collect::<Vec<_>>();
            let cond = if any.is_empty() { "TRUE".to_string() } else { format!("NOT ({})", any.join(" OR ")) };
            out.push(wrap(format!("{} FILTER (WHERE {cond})", m.expr(&[]))));
        }
        if self.total_col { out.push(m.expr(&[])) }
        out
    }
    pub fn sql(&self) -> String {
        let names = self.column_names();
        let nk = self.spec.rows.len();
        let cells = self.cells();
        let table = qi(&self.spec.table);
        let keys = self.spec.rows.iter().map(|k| qi(k)).collect::<Vec<_>>().join(", ");
        let alias = |i: usize| qi(&names[i]);
        let body = |keysel: Vec<String>, ord: u8, group: bool| {
            let mut sel = vec![format!("{ord} AS _o")];
            sel.extend(keysel.into_iter().enumerate().map(|(i, k)| format!("{k} AS {}", alias(i))));
            sel.extend(cells.iter().enumerate().map(|(i, c)| format!("{c} AS {}", alias(nk + i))));
            format!("SELECT {} FROM {table}{}", sel.join(", "), if group { format!(" GROUP BY {keys}") } else { String::new() })
        };
        let data = body(self.spec.rows.iter().map(|k| format!("CAST({} AS VARCHAR)", qi(k))).collect(), 0, true);
        let outer: Vec<String> = (0..names.len()).map(|i| alias(i)).collect();
        let order = std::iter::once("_o".to_string()).chain((0..nk).map(|i| alias(i))).collect::<Vec<_>>().join(", ");
        if self.total_row {
            let tot = body((0..nk).map(|i| if i == 0 { lit(TOTAL_LABEL) } else { "''".to_string() }).collect(), 1, false);
            format!("SELECT {} FROM ({data} UNION ALL {tot}) ORDER BY {order}", outer.join(", "))
        } else {
            format!("SELECT {} FROM ({data}) ORDER BY {order}", outer.join(", "))
        }
    }
}
/// The statements that choose the column values: the distinct count, then the values (all sorted, or the `n` most frequent).
pub fn distinct_sql(table: &str, col: &str) -> String { format!("SELECT count(DISTINCT coalesce({}, '')) FROM {}", qi(col), qi(table)) }
pub fn values_sql(table: &str, col: &str, top: Option<usize>) -> String {
    let c = format!("coalesce({}, '')", qi(col));
    match top {
        None => format!("SELECT DISTINCT {c} AS v FROM {} ORDER BY 1", qi(table)),
        Some(n) => format!("SELECT {c} AS v, count(*) AS n FROM {} GROUP BY 1 ORDER BY n DESC, v LIMIT {n}", qi(table)),
    }
}

/// Run a pivot with totals / Top 50 on the query engine and write the result as a CSV for a new tab (feature `sql`).
#[cfg(feature = "sql")]
pub fn run_pivot_plan(db: &csvedit_query::Db, spec: &PivotSpec, total_col: bool, total_row: bool, choice: TooManyChoice, out: &std::path::Path) -> Result<std::path::PathBuf, String> {
    let one = |sql: &str| -> Result<csvedit_query::ResultTable, String> { db.query(sql).map_err(|e| e.to_string()) };
    let d = one(&distinct_sql(&spec.table, &spec.column))?;
    let distinct: usize = d.page(0, 1).ok().and_then(|r| r.first().and_then(|row| row.first().cloned().flatten())).and_then(|s| s.parse().ok()).ok_or("could not count the column values")?;
    let others = plan_width(distinct, choice).map_err(|PivotChoice::TooMany { found, limit }| format!("{found} columns, limit {limit}"))?;
    let vals = one(&values_sql(&spec.table, &spec.column, others.then_some(PIVOT_COLS)))?;
    let rows = vals.page(0, PIVOT_COLS + 1).map_err(|e| e.to_string())?;
    let values: Vec<String> = rows.iter().map(|r| r.first().cloned().flatten().unwrap_or_default()).collect();
    let plan = PivotPlan { spec: spec.clone(), values, others, total_col, total_row };
    let r = one(&plan.sql())?;
    if let Some(d) = out.parent() { std::fs::create_dir_all(d).map_err(|e| e.to_string())? }
    r.copy_to(out, "FORMAT CSV, HEADER").map_err(|e| e.to_string())?;
    Ok(out.to_path_buf())
}

// ---------- debounced preview ----------
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Start { pub id: u64, /// The previous run to cancel.
    pub cancel: Option<u64> }
/// A change starts a countdown; the preview runs when `delay_ms` pass without another change. Times are injected (tests use a fake clock).
pub struct Debounce { delay: u64, dirty_at: Option<u64>, next: u64, running: Option<u64> }
impl Debounce {
    pub fn new(delay_ms: u64) -> Debounce { Debounce { delay: delay_ms, dirty_at: None, next: 1, running: None } }
    pub fn changed(&mut self, now_ms: u64) { self.dirty_at = Some(now_ms) }
    pub fn poll(&mut self, now_ms: u64) -> Option<Start> {
        match self.dirty_at { Some(t) if now_ms >= t + self.delay => {} _ => return None }
        self.dirty_at = None;
        let id = self.next;
        self.next += 1;
        Some(Start { id, cancel: self.running.replace(id) })
    }
    /// true when `id` is still the current run (its result is shown), false = stale, dropped.
    pub fn finish(&mut self, id: u64) -> bool { if self.running == Some(id) { self.running = None; true } else { false } }
    pub fn pending(&self) -> bool { self.dirty_at.is_some() }
}

// ---------- the builder ----------
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuilderState { Editing, SqlDetached }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RebuildAnswer { NeedsConfirm, Done }

pub struct Builder { spec: GroupBySpec, cols: Vec<(String, ColType)>, state: BuilderState, hand_sql: Option<String>, pub debounce: Debounce }
impl Builder {
    pub fn new(table: &str, cols: Vec<(String, ColType)>) -> Builder {
        Builder { spec: GroupBySpec { table: table.into(), keys: vec![], measures: vec![], sort: None, limit: 0 }, cols, state: BuilderState::Editing, hand_sql: None, debounce: Debounce::new(250) }
    }
    pub fn state(&self) -> BuilderState { self.state }
    pub fn spec(&self) -> &GroupBySpec { &self.spec }
    pub fn columns(&self) -> &[(String, ColType)] { &self.cols }
    pub fn sql(&self) -> String { self.spec.sql_with_types(&self.cols) }
    pub fn hand_sql(&self) -> Option<&str> { self.hand_sql.as_deref() }
    fn editable(&self) -> bool { self.state == BuilderState::Editing }
    pub fn add_key(&mut self, c: &str) -> bool {
        if !self.editable() || self.spec.keys.iter().any(|k| k == c) || !self.cols.iter().any(|x| x.0 == c) { return false }
        self.spec.keys.push(c.into());
        true
    }
    pub fn remove_key(&mut self, c: &str) -> bool { if !self.editable() { return false } let n = self.spec.keys.len(); self.spec.keys.retain(|k| k != c); n != self.spec.keys.len() }
    pub fn move_key(&mut self, i: usize, delta: i64) -> bool {
        let j = i as i64 + delta;
        if !self.editable() || i >= self.spec.keys.len() || j < 0 || j as usize >= self.spec.keys.len() { return false }
        self.spec.keys.swap(i, j as usize);
        true
    }
    pub fn add_measure(&mut self, m: Measure) -> bool {
        if !self.editable() { return false }
        let mut t = self.spec.clone();
        t.measures.push(m);
        if t.validate(&self.cols).is_err() { return false }
        self.spec = t;
        true
    }
    pub fn remove_measure(&mut self, i: usize) -> bool { if self.editable() && i < self.spec.measures.len() { self.spec.measures.remove(i); true } else { false } }
    /// Copy the SQL out and detach: the builder is frozen and the SQL is never parsed back.
    pub fn edit_as_sql(&mut self) -> String { let s = self.sql(); self.hand_sql = Some(s.clone()); self.state = BuilderState::SqlDetached; s }
    /// Back to the builder, discarding hand edits: asks for confirmation first.
    pub fn rebuild(&mut self, confirmed: bool) -> RebuildAnswer {
        if self.state == BuilderState::Editing { return RebuildAnswer::Done }
        if !confirmed { return RebuildAnswer::NeedsConfirm }
        self.state = BuilderState::Editing;
        self.hand_sql = None;
        RebuildAnswer::Done
    }
    pub fn result_tab_name(&self) -> String { format!("group_{}.csv", self.spec.table) }
}

/// Run on the query engine (feature `sql`): the exact SQL shown, on a registered (typed) view.
#[cfg(feature = "sql")]
pub fn run_group_by(db: &csvedit_query::Db, b: &Builder) -> Result<csvedit_query::ResultTable, String> {
    b.spec().validate(b.columns())?;
    db.query(&b.sql()).map_err(|e| e.to_string())
}
#[cfg(feature = "sql")]
pub fn run_pivot(db: &csvedit_query::Db, p: &PivotSpec) -> Result<csvedit_query::ResultTable, String> {
    use csvedit_query::Agg;
    let agg = match p.value.kind { AggKind::CountRows | AggKind::Count => Agg::Count, AggKind::Sum => Agg::Sum, AggKind::Avg => Agg::Avg, AggKind::Min => Agg::Min, AggKind::Max => Agg::Max };
    let rows: Vec<&str> = p.rows.iter().map(|s| s.as_str()).collect();
    let value = p.value.col.as_deref().unwrap_or(p.rows[0].as_str());
    db.pivot(&p.table, &rows, &p.column, agg, value).map_err(|e| e.to_string())
}

// ---------- the panel ----------
use super::job::Job;
use super::{Panel, PanelEvent};
use crate::panels::i18n_panels::tf;
use crate::model::Doc;
use crate::panels::i18n_panels::tp;
use crate::theme::Palette;
use eframe::egui::{self, RichText};

/// First rows of a preview: columns and text cells (None = NULL).
#[derive(Clone, Debug, Default)]
pub struct PreviewRows { pub columns: Vec<String>, pub rows: Vec<Vec<Option<String>>>, pub total: usize, pub ms: u128 }

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab { Group, Pivot }

pub struct GroupByPanel {
    b: Option<Builder>, built_for: Vec<String>, tab: Tab, now0: std::time::Instant,
    add_key: usize, add_kind: usize, add_col: usize, confirm_rebuild: bool,
    pivot_rows: Vec<String>, pivot_col: usize, pivot_val: usize, pivot_kind: usize,
    job: Option<(u64, Job<Result<PreviewRows, String>>)>, preview: Option<Result<PreviewRows, String>>, version: Option<u64>, excluded: usize, open_job: Option<Job<Result<std::path::PathBuf, String>>>,
}
impl Default for GroupByPanel { fn default() -> Self { GroupByPanel::new() } }
impl GroupByPanel {
    pub fn new() -> GroupByPanel {
        GroupByPanel { b: None, built_for: vec![], tab: Tab::Group, now0: std::time::Instant::now(), add_key: 0, add_kind: 0, add_col: 0, confirm_rebuild: false, pivot_rows: vec![], pivot_col: 0, pivot_val: 0, pivot_kind: 0, job: None, preview: None, version: None, excluded: 0, open_job: None }
    }
    pub fn builder(&self) -> Option<&Builder> { self.b.as_ref() }
}

/// Run the statement (feature `sql`): the table is registered under its name in a private DuckDB and the first 100 rows come back.
#[cfg(feature = "sql")]
fn run_preview(table: std::sync::Arc<std::sync::RwLock<csvedit_core::Table>>, path: Option<std::path::PathBuf>, name: String, sql: String) -> Result<PreviewRows, String> {
    let t0 = std::time::Instant::now();
    let g = table.read().map_err(|_| "lock".to_string())?;
    let db = csvedit_query::Db::new().map_err(|e| e.to_string())?;
    db.register(&name, &g, path.as_deref()).map_err(|e| e.to_string())?;
    let r = db.query_limit(&sql, 100).map_err(|e| e.to_string())?;
    let rows = r.page(0, 100).map_err(|e| e.to_string())?;
    Ok(PreviewRows { columns: r.columns().to_vec(), total: r.total_rows(), rows, ms: t0.elapsed().as_millis() })
}
/// The whole result as a CSV file for a new tab (feature `sql`; DuckDB writes it, streamed).
#[cfg(feature = "sql")]
fn write_result(table: std::sync::Arc<std::sync::RwLock<csvedit_core::Table>>, path: Option<std::path::PathBuf>, name: String, sql: String, out: std::path::PathBuf) -> Result<std::path::PathBuf, String> {
    let g = table.read().map_err(|_| "lock".to_string())?;
    let db = csvedit_query::Db::new().map_err(|e| e.to_string())?;
    db.register(&name, &g, path.as_deref()).map_err(|e| e.to_string())?;
    let r = db.query(&sql).map_err(|e| e.to_string())?;
    if let Some(d) = out.parent() { std::fs::create_dir_all(d).map_err(|e| e.to_string())? }
    r.copy_to(&out, "FORMAT CSV, HEADER").map_err(|e| e.to_string())?;
    Ok(out)
}
#[cfg(not(feature = "sql"))]
fn write_result(_: std::sync::Arc<std::sync::RwLock<csvedit_core::Table>>, _: Option<std::path::PathBuf>, _: String, _: String, _: std::path::PathBuf) -> Result<std::path::PathBuf, String> { Err(tp("groupby.nosql").to_string()) }
#[cfg(not(feature = "sql"))]
fn run_preview(_: std::sync::Arc<std::sync::RwLock<csvedit_core::Table>>, _: Option<std::path::PathBuf>, _: String, _: String) -> Result<PreviewRows, String> { Err(tp("groupby.nosql").to_string()) }

impl Panel for GroupByPanel {
    fn id(&self) -> &'static str { "groupby" }
    fn title(&self) -> String { tp("groupby.title").to_string() }
    fn busy(&self) -> bool { self.job.is_some() }
    fn cancel(&mut self) { if let Some((_, j)) = &self.job { j.cancel() } }
    fn ui(&mut self, ui: &mut egui::Ui, p: &Palette, doc: Option<&mut Doc>) -> Vec<PanelEvent> {
        let Some(doc) = doc else { ui.label(RichText::new(tp("panel.no_file")).color(p.dim)); return vec![] };
        if self.job.is_some() || self.b.as_ref().is_some_and(|b| b.debounce.pending()) { ui.ctx().request_repaint_after(std::time::Duration::from_millis(60)) }
        let names = doc.table().header_names();
        if self.built_for != names || self.version.is_some_and(|v| v != doc.version) {
            let stem = doc.path().and_then(|x| x.file_stem()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "t".into());
            let stats = doc.table().column_stats_limit(20_000).0;
            self.excluded = stats.iter().map(|s| s.type_errors).sum();
            let types: Vec<(String, ColType)> = stats.into_iter().map(|s| (s.name, s.ty)).collect();
            if self.built_for != names { self.b = Some(Builder::new(&stem, types)); self.pivot_rows.clear(); } else if let Some(b) = self.b.as_mut() { b.debounce.changed(self.now0.elapsed().as_millis() as u64) }
            self.built_for = names.clone();
            self.version = Some(doc.version);
        }
        let mut ev = vec![];
        if let Some(r) = self.open_job.as_mut().and_then(|j| j.try_take()) { self.open_job = None; match r { Ok(path) => ev.push(PanelEvent::OpenFile(path)), Err(e) => self.preview = Some(Err(e)) } }
        let Some(b) = self.b.as_mut() else { return vec![] };
        if let Some((id, r)) = self.job.as_mut().and_then(|(id, j)| j.try_take().map(|r| (*id, r))) { if b.debounce.finish(id) { self.preview = Some(r) } self.job = None }
        ui.horizontal(|ui| { ui.selectable_value(&mut self.tab, Tab::Group, tp("groupby.tab.group")); ui.selectable_value(&mut self.tab, Tab::Pivot, tp("groupby.tab.pivot")); });
        let mut changed = false;
        let cols: Vec<(String, ColType)> = b.columns().to_vec();
        if self.tab == Tab::Group {
            let frozen = b.state() == BuilderState::SqlDetached;
            ui.add_enabled_ui(!frozen, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(tp("groupby.keys"));
                    for k in b.spec().keys.clone() { if ui.small_button(format!("{k} x")).clicked() { changed |= b.remove_key(&k) } }
                    egui::ComboBox::from_id_salt("gb_addkey").selected_text("+").show_ui(ui, |ui| { for (i, (n, _)) in cols.iter().enumerate() { if ui.selectable_label(false, n).clicked() { self.add_key = i; changed |= b.add_key(n) } } });
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label(tp("groupby.measures"));
                    for (i, m) in b.spec().measures.clone().iter().enumerate() { if ui.small_button(format!("{} x", m.alias())).clicked() { changed |= b.remove_measure(i) } }
                    egui::ComboBox::from_id_salt("gb_addm").selected_text("+").show_ui(ui, |ui| {
                        if ui.selectable_label(false, tp("agg.count_rows")).clicked() { changed |= b.add_measure(Measure { kind: AggKind::CountRows, col: None }) }
                        for (n, t) in &cols { for k in offered(*t) { if ui.selectable_label(false, format!("{} {n}", tp(k.key()))).clicked() { changed |= b.add_measure(Measure { kind: k, col: Some(n.clone()) }) } } }
                    });
                });
            });
            ui.separator();
            let sql = if frozen { b.hand_sql().unwrap_or("").to_string() } else { b.sql() };
            ui.label(RichText::new(tp(if frozen { "groupby.hand" } else { "groupby.sql" })).small().color(p.dim));
            ui.label(RichText::new(&sql).monospace().small());
            ui.horizontal(|ui| {
                if ui.button(tp("groupby.copy_sql")).clicked() { ui.ctx().copy_text(sql.clone()) }
                if !frozen { if ui.button(tp("groupby.edit_sql")).clicked() { let s = b.edit_as_sql(); ui.ctx().copy_text(s) } }
                else if ui.button(tp("groupby.rebuild")).clicked() { self.confirm_rebuild = true }
            });
            if self.confirm_rebuild { ui.horizontal(|ui| { ui.colored_label(p.warn, tp("groupby.confirm")); if ui.button(tp("groupby.confirm.yes")).clicked() { b.rebuild(true); self.confirm_rebuild = false; changed = true } if ui.button(tp("job.cancel")).clicked() { self.confirm_rebuild = false } }); }
        } else {
            ui.label(RichText::new(tp("groupby.pivot.note")).small().color(p.dim));
            ui.horizontal_wrapped(|ui| {
                ui.label(tp("groupby.pivot.rows"));
                for (n, _) in &cols { let on = self.pivot_rows.contains(n); if ui.selectable_label(on, n).clicked() { if on { self.pivot_rows.retain(|x| x != n) } else if self.pivot_rows.len() < 2 { self.pivot_rows.push(n.clone()) } } }
            });
            egui::ComboBox::from_label(tp("groupby.pivot.col")).selected_text(cols.get(self.pivot_col).map_or("", |c| c.0.as_str())).show_ui(ui, |ui| { for (i, (n, _)) in cols.iter().enumerate() { ui.selectable_value(&mut self.pivot_col, i, n); } });
            egui::ComboBox::from_label(tp("groupby.pivot.val")).selected_text(cols.get(self.pivot_val).map_or("", |c| c.0.as_str())).show_ui(ui, |ui| { for (i, (n, _)) in cols.iter().enumerate() { ui.selectable_value(&mut self.pivot_val, i, n); } });
            let kinds = cols.get(self.pivot_val).map_or(vec![], |c| offered(c.1));
            if self.pivot_kind >= kinds.len() { self.pivot_kind = 0 }
            ui.horizontal(|ui| { for (i, k) in kinds.iter().enumerate() { ui.selectable_value(&mut self.pivot_kind, i, tp(k.key())); } });
            if let (Some(k), Some(v), Some(c)) = (kinds.get(self.pivot_kind), cols.get(self.pivot_val), cols.get(self.pivot_col)) {
                let spec = PivotSpec { table: b.spec().table.clone(), rows: self.pivot_rows.clone(), column: c.0.clone(), value: Measure { kind: *k, col: Some(v.0.clone()) } };
                match spec.validate(&cols) { Ok(()) => { let s = spec.sql(); ui.label(RichText::new(&s).monospace().small()); if ui.button(tp("groupby.copy_sql")).clicked() { ui.ctx().copy_text(s) } } Err(e) => { ui.colored_label(p.warn, e); } }
            }
        }
        // ---- debounced preview (group-by tab)
        let now = self.now0.elapsed().as_millis() as u64;
        if changed { b.debounce.changed(now) }
        if self.tab == Tab::Group && b.state() == BuilderState::Editing {
            if let Some(start) = b.debounce.poll(now) {
                if let Some((_, j)) = &self.job { j.cancel() }
                let (table, path, name, sql) = (doc.table_arc(), doc.path().map(|x| x.to_path_buf()), b.spec().table.clone(), b.sql());
                match b.spec().validate(b.columns()) { Ok(()) => self.job = Some((start.id, Job::spawn(move |_, _| run_preview(table, path, name, sql)))), Err(e) => self.preview = Some(Err(e)) }
            }
        }
        ui.separator();
        if self.job.is_some() { ui.horizontal(|ui| { ui.spinner(); ui.label(tp("groupby.running")) }); }
        if let Some(bn) = excluded_banner(self.excluded) { ui.label(RichText::new(format!("(i) {bn}")).small().color(p.dim)); }
        if self.tab == Tab::Group && matches!(self.preview, Some(Ok(_))) && b.state() == BuilderState::Editing {
            if ui.add_enabled(self.open_job.is_none(), egui::Button::new(tp("groupby.open"))).clicked() {
                let out = std::env::temp_dir().join(format!("quoin-{}", std::process::id())).join(b.result_tab_name());
                let (table, path, name, sql) = (doc.table_arc(), doc.path().map(|x| x.to_path_buf()), b.spec().table.clone(), b.sql());
                self.open_job = Some(Job::spawn(move |_, _| write_result(table, path, name, sql, out)));
            }
        }
        match &self.preview {
            Some(Ok(r)) => {
                ui.label(RichText::new(tf("groupby.preview", &[("n", r.total.to_string()), ("ms", r.ms.to_string())])).small().color(p.dim));
                egui::ScrollArea::both().max_height(200.0).id_salt("gb_prev").show(ui, |ui| {
                    egui::Grid::new("gb_grid").striped(true).show(ui, |ui| {
                        for c in &r.columns { ui.label(RichText::new(c).strong()); } ui.end_row();
                        for row in &r.rows { for c in row { match c { Some(s) => ui.label(RichText::new(s).monospace()), None => ui.label(RichText::new("NULL").italics().color(p.dim)) }; } ui.end_row(); }
                    });
                });
            }
            Some(Err(e)) => { ui.colored_label(p.error, e); }
            None => { ui.label(RichText::new(tp("groupby.empty")).color(p.dim)); }
        }
        ev
    }
}

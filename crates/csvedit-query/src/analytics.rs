//! group-by, pivot, stats, join, diff: SQL is generated here with every identifier quoted and every value literal-escaped.
use crate::{lit, qi, Db, QueryError, ResultTable, Result};

/// Memory limit (MB) of the spilling plans (exact median by sort, diff by key+hash): the window and sort operators hold memory
/// outside the buffer manager, measured RSS ~ limit + 250 MB.
const SPILL_PLAN_MB: usize = 300;
/// Hash buckets of the key-and-hash join of the diff on big tables (the full join does not fit 300 MB at 142 M rows).
const GRACE_PARTS: u32 = 64;

pub const MAX_PIVOT: usize = 1000;

/// Numeric aggregates parse the text (`TRY_CAST` to DOUBLE): empty and non-numeric cells are ignored, never an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Agg { Count, Sum, Avg, Min, Max, CountDistinct, Median, Stddev, First, Last }
impl Agg {
    fn name(self) -> &'static str {
        match self { Agg::Count => "count", Agg::Sum => "sum", Agg::Avg => "avg", Agg::Min => "min", Agg::Max => "max", Agg::CountDistinct => "count_distinct", Agg::Median => "median", Agg::Stddev => "stddev", Agg::First => "first", Agg::Last => "last" }
    }
    /// Aggregate over a per-row expression `v` (text column or CASE-wrapped). Count/CountDistinct ignore empty cells, First/Last return
    /// the first/last non-empty text in file order, the rest parse the text.
    fn expr(self, v: &str) -> String {
        match self {
            Agg::Count => format!("count(NULLIF({v}, ''))"),
            Agg::CountDistinct => format!("count(DISTINCT NULLIF({v}, ''))"),
            Agg::First => format!("first(NULLIF({v}, '')) FILTER (WHERE NULLIF({v}, '') IS NOT NULL)"),
            Agg::Last => format!("last(NULLIF({v}, '')) FILTER (WHERE NULLIF({v}, '') IS NOT NULL)"),
            Agg::Stddev => format!("stddev_samp(TRY_CAST({v} AS DOUBLE))"),
            a => format!("{}(TRY_CAST({v} AS DOUBLE))", a.name()),
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinKind { Inner, Left, Full }

/// How many times the spilling exact-median plan ran in this process (tests check which plan a caller reaches).
pub static SPILLING_MEDIAN_RUNS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

impl Db {
    fn cols_of(&self, table: &str) -> Result<Vec<String>> { self.columns(table).ok_or_else(|| QueryError::NoColumn(format!("table {table}"))) }
    fn need(&self, cols: &[String], c: &str) -> Result<()> { if cols.iter().any(|x| x == c) { Ok(()) } else { Err(QueryError::NoColumn(c.to_string())) } }

    /// `SELECT keys, aggs FROM table GROUP BY keys ORDER BY keys`. An aggregate column `"*"` is only valid for `Count` (rows).
    pub fn group_by(&self, table: &str, keys: &[&str], aggs: &[(Agg, &str)]) -> Result<ResultTable> {
        let cols = self.cols_of(table)?;
        for k in keys { self.need(&cols, k)? }
        let mut sel: Vec<String> = keys.iter().map(|k| qi(k)).collect();
        for (a, c) in aggs {
            if *c == "*" {
                if *a != Agg::Count { return Err(QueryError::NoColumn("*".into())) }
                sel.push("count(*) AS count_star".into());
            } else {
                self.need(&cols, c)?;
                sel.push(format!("{} AS {}", a.expr(&qi(c)), qi(&format!("{}_{c}", a.name()))));
            }
        }
        if sel.is_empty() { return Err(QueryError::NoColumn("(nothing selected)".into())) }
        if aggs.iter().any(|(a, c)| *a == Agg::Median && *c != "*") && self.is_big(table) {
            return self.group_by_big_median(table, keys, aggs);
        }
        let gb = if keys.is_empty() { String::new() } else { let k = keys.iter().map(|k| qi(k)).collect::<Vec<_>>().join(", "); format!(" GROUP BY {k} ORDER BY {k}") };
        self.query_trusted(&format!("SELECT {} FROM {}{gb}", sel.join(", "), qi(table)))
    }

    /// Group-by with an EXACT median on a table too big for DuckDB's `median` (it keeps every value of a group in memory, not spillable):
    /// the median is the middle value(s) of a sorted window (external sort, spills), joined back to the other aggregates on the keys.
    fn group_by_big_median(&self, table: &str, keys: &[&str], aggs: &[(Agg, &str)]) -> Result<ResultTable> {
        SPILLING_MEDIAN_RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let kq: Vec<String> = keys.iter().map(|k| qi(k)).collect();
        let kl = kq.join(", ");
        let tag = self.next_id();
        let tbase = format!("__gb_base{tag}");
        let (mut steps, mut drops, mut cols, mut joins) = (vec![], vec![format!("DROP TABLE IF EXISTS {}", qi(&tbase))], vec![], vec![]);
        let mut base: Vec<String> = kq.clone();
        for (j, (a, c)) in aggs.iter().enumerate() {
            let out = if *c == "*" { "count_star".to_string() } else { format!("{}_{c}", a.name()) };
            if *a == Agg::Median && *c != "*" {
                let part = if keys.is_empty() { String::new() } else { format!("PARTITION BY {kl} ") };
                let (sel_k, grp) = if keys.is_empty() { (String::new(), String::new()) } else { (format!("{kl}, "), format!(" GROUP BY {kl}")) };
                let tm = format!("__gb_med{tag}_{j}");
                // every step is materialised on its own: a window sort and a join in one plan did not fit the memory budget on 10 GB
                steps.push(format!("CREATE TEMP TABLE {} AS SELECT {sel_k}avg(v) AS med FROM (SELECT {sel_k}v, row_number() OVER ({part}ORDER BY v) AS rn, count(*) OVER ({}) AS c FROM \
                    (SELECT {sel_k}TRY_CAST({} AS DOUBLE) AS v FROM {}) WHERE v IS NOT NULL) WHERE rn IN ((c + 1) // 2, c // 2 + 1){grp}",
                    qi(&tm), if keys.is_empty() { String::new() } else { format!("PARTITION BY {kl}") }, qi(c), qi(table)));
                drops.push(format!("DROP TABLE IF EXISTS {}", qi(&tm)));
                let on = if keys.is_empty() { "true".to_string() } else { kq.iter().map(|k| format!("base.{k} IS NOT DISTINCT FROM m{j}.{k}")).collect::<Vec<_>>().join(" AND ") };
                joins.push(format!("LEFT JOIN {} m{j} ON {on}", qi(&tm)));
                cols.push(format!("m{j}.med AS {}", qi(&out)));
            } else {
                let e = if *c == "*" { "count(*)".to_string() } else { a.expr(&qi(c)) };
                base.push(format!("{e} AS {}", qi(&format!("__a{j}"))));
                cols.push(format!("base.{} AS {}", qi(&format!("__a{j}")), qi(&out)));
            }
        }
        for (i, k) in kq.iter().enumerate() { cols.insert(i, format!("base.{k} AS {k}")); }
        let base_sql = if keys.is_empty() { if base.is_empty() { "SELECT 1 AS __b".to_string() } else { format!("SELECT {} FROM {}", base.join(", "), qi(table)) } }
            else { format!("SELECT {} FROM {} GROUP BY {kl}", base.join(", "), qi(table)) };
        steps.insert(0, format!("CREATE TEMP TABLE {} AS {base_sql}", qi(&tbase)));
        let ord = if keys.is_empty() { String::new() } else { format!(" ORDER BY {}", kq.iter().map(|k| format!("base.{k}")).collect::<Vec<_>>().join(", ")) };
        let r = self.exec_spilling(&steps, SPILL_PLAN_MB)
            .and_then(|_| self.query_trusted(&format!("SELECT {} FROM {} base {}{ord}", cols.join(", "), qi(&tbase), joins.join(" "))));
        let _ = self.exec_spilling(&drops, SPILL_PLAN_MB);
        r
    }

    /// One output column per distinct value of `pivot` (sorted; empty value shown as `(empty)`), cells = `agg(value)` per row group.
    pub fn pivot(&self, table: &str, rows: &[&str], pivot: &str, agg: Agg, value: &str) -> Result<ResultTable> {
        let cols = self.cols_of(table)?;
        for c in rows.iter().chain([&pivot, &value]) { self.need(&cols, c)? }
        let vals = self.run_sql_rows(&format!("SELECT DISTINCT {} FROM {} ORDER BY 1", qi(pivot), qi(table)))?;
        if vals.len() > MAX_PIVOT { return Err(QueryError::TooManyPivotValues(vals.len())) }
        let mut sel: Vec<String> = rows.iter().map(|k| qi(k)).collect();
        for v in vals.iter().map(|r| r[0].clone()) {
            let cond = match &v { Some(s) => format!("{} = {}", qi(pivot), lit(s)), None => format!("{} IS NULL", qi(pivot)) };
            let name = match v.as_deref() { None | Some("") => "(empty)".to_string(), Some(s) => s.to_string() };
            sel.push(format!("{} AS {}", agg.expr(&format!("CASE WHEN {cond} THEN {} END", qi(value))), qi(&name)));
        }
        let gb = if rows.is_empty() { String::new() } else { let k = rows.iter().map(|k| qi(k)).collect::<Vec<_>>().join(", "); format!(" GROUP BY {k} ORDER BY {k}") };
        self.query_trusted(&format!("SELECT {} FROM {}{gb}", sel.join(", "), qi(table)))
    }

    /// One row per column: count, empty, distinct, numeric (cells that parse), min, max (numeric when any cell is numeric, else text), mean, stddev, median.
    pub fn stats(&self, table: &str) -> Result<ResultTable> {
        let cols = self.cols_of(table)?;
        let parts: Vec<String> = cols.iter().map(|c| {
            let q = qi(c);
            let n = format!("TRY_CAST({q} AS DOUBLE)");
            format!("SELECT {name} AS \"column\", CAST(count(*) AS VARCHAR) AS \"count\", CAST(count(*) FILTER (WHERE {q} IS NULL OR {q} = '') AS VARCHAR) AS \"empty\", \
                CAST(count(DISTINCT NULLIF({q}, '')) AS VARCHAR) AS \"distinct\", CAST(count({n}) AS VARCHAR) AS \"numeric\", \
                CAST(CASE WHEN count({n}) > 0 THEN min({n}) ELSE NULL END AS VARCHAR) AS \"min_n\", CAST(CASE WHEN count({n}) > 0 THEN max({n}) ELSE NULL END AS VARCHAR) AS \"max_n\", \
                min(NULLIF({q}, '')) AS \"min_t\", max(NULLIF({q}, '')) AS \"max_t\", \
                CAST(avg({n}) AS VARCHAR) AS \"mean\", CAST(stddev_samp({n}) AS VARCHAR) AS \"stddev\", CAST(median({n}) AS VARCHAR) AS \"median\" FROM {t}", name = lit(c), t = qi(table))
        }).collect();
        self.query_trusted(&format!(
            "SELECT \"column\", \"count\", \"empty\", \"distinct\", \"numeric\", coalesce(min_n, min_t) AS \"min\", coalesce(max_n, max_t) AS \"max\", mean, stddev, median FROM ({}) ", parts.join("\nUNION ALL\n")))
    }

    fn key_check(&self, a: &str, b: &str, keys: &[&str]) -> Result<(Vec<String>, Vec<String>)> {
        let (ca, cb) = (self.cols_of(a)?, self.cols_of(b)?);
        for k in keys { self.need(&ca, k)?; self.need(&cb, k)? }
        if keys.is_empty() { return Err(QueryError::NoColumn("(no key)".into())) }
        Ok((ca, cb))
    }
    fn unique_key(&self, table: &str, keys: &[&str]) -> Result<()> {
        let k = keys.iter().map(|k| qi(k)).collect::<Vec<_>>().join(", ");
        let dup = self.run_sql_rows(&format!("SELECT {k} FROM {} GROUP BY {k} HAVING count(*) > 1 LIMIT 1", qi(table)))?;
        if let Some(r) = dup.first() { return Err(QueryError::DuplicateKey { side: table.to_string(), key: r.iter().map(|c| c.clone().unwrap_or_default()).collect::<Vec<_>>().join(",") }) }
        Ok(())
    }

    /// Join two registered tables on equal key columns (same names on both sides). Columns: keys, then `a`'s others, then `b`'s others prefixed `b.`.
    pub fn join(&self, a: &str, b: &str, keys: &[&str], kind: JoinKind) -> Result<ResultTable> {
        let (ca, cb) = self.key_check(a, b, keys)?;
        let mut sel: Vec<String> = keys.iter().map(|k| format!("coalesce(x.{q}, y.{q}) AS {q}", q = qi(k))).collect();
        sel.extend(ca.iter().filter(|c| !keys.contains(&c.as_str())).map(|c| format!("x.{} AS {}", qi(c), qi(c))));
        sel.extend(cb.iter().filter(|c| !keys.contains(&c.as_str())).map(|c| format!("y.{} AS {}", qi(c), qi(&format!("{b}.{c}")))));
        let jk = match kind { JoinKind::Inner => "INNER", JoinKind::Left => "LEFT", JoinKind::Full => "FULL OUTER" };
        let on = keys.iter().map(|k| format!("x.{q} = y.{q}", q = qi(k))).collect::<Vec<_>>().join(" AND ");
        let ord = keys.iter().map(|k| format!("coalesce(x.{q}, y.{q})", q = qi(k))).collect::<Vec<_>>().join(", ");
        self.query_trusted(&format!("SELECT {} FROM {} x {jk} JOIN {} y ON {on} ORDER BY {ord}", sel.join(", "), qi(a), qi(b)))
    }

    /// Row diff of two tables with the same columns, matched by key: `removed` (only in a), `added` (only in b), `changed` (lists the columns that differ). Keys must be unique on both sides.
    pub fn diff(&self, a: &str, b: &str, keys: &[&str]) -> Result<ResultTable> {
        let (ca, cb) = self.key_check(a, b, keys)?;
        let mut sa = ca.clone(); sa.sort();
        let mut sb = cb.clone(); sb.sort();
        if sa != sb { return Err(QueryError::NoColumn(format!("columns of {a} and {b} differ"))) }
        let big = self.is_big(a) || self.is_big(b);
        if !big { self.unique_key(a, keys)?; self.unique_key(b, keys)?; } // big tables: checked on the key+hash tables below
        let others: Vec<&String> = ca.iter().filter(|c| !keys.contains(&c.as_str())).collect();
        let k0 = qi(keys[0]);
        let mut sel = vec![format!("CASE WHEN y.{k0} IS NULL THEN 'removed' WHEN x.{k0} IS NULL THEN 'added' ELSE 'changed' END AS status")];
        sel.extend(keys.iter().map(|k| format!("coalesce(x.{q}, y.{q}) AS {q}", q = qi(k))));
        let flags = others.iter().map(|c| format!("CASE WHEN x.{q} IS DISTINCT FROM y.{q} THEN {n} END", q = qi(c), n = lit(c))).collect::<Vec<_>>().join(", ");
        sel.push(if others.is_empty() { "'' AS changed".into() } else { format!("CASE WHEN x.{k0} IS NOT NULL AND y.{k0} IS NOT NULL THEN concat_ws(',', {flags}) ELSE '' END AS changed") });
        for c in &others {
            sel.push(format!("x.{} AS {}", qi(c), qi(&format!("{c} ({a})"))));
            sel.push(format!("y.{} AS {}", qi(c), qi(&format!("{c} ({b})"))));
        }
        let on = keys.iter().map(|k| format!("x.{q} = y.{q}", q = qi(k))).collect::<Vec<_>>().join(" AND ");
        let (mut from_a, mut from_b) = (qi(a), qi(b));
        let mut cleanup = vec![];
        if big {
            let tag = self.next_id();
            let (ta, tb, tk) = (format!("__dk_a{tag}"), format!("__dk_b{tag}"), format!("__dk_k{tag}"));
            cleanup = vec![format!("DROP TABLE IF EXISTS {}", qi(&ta)), format!("DROP TABLE IF EXISTS {}", qi(&tb)), format!("DROP TABLE IF EXISTS {}", qi(&tk))];
            let kl = keys.iter().map(|k| qi(k)).collect::<Vec<_>>().join(", ");
            let fwd = others.iter().map(|c| qi(c)).collect::<Vec<_>>();
            let rev = fwd.iter().rev().cloned().collect::<Vec<_>>();
            // two independent 64-bit hashes of the non-key cells: a changed row is missed with probability 2^-128
            let hs = |t: &str| format!("CREATE TEMP TABLE {} AS SELECT {kl}, {} AS h1, {} AS h2, CAST(hash({kl}) % {GRACE_PARTS} AS UTINYINT) AS p FROM {}", qi(if t == a { &ta } else { &tb }),
                if fwd.is_empty() { "0::UBIGINT".to_string() } else { format!("hash({})", fwd.join(", ")) },
                if fwd.is_empty() { "0::UBIGINT".to_string() } else { format!("hash('s', {})", rev.join(", ")) }, qi(t));
            let r = (|| -> Result<()> {
                let (da, db_) = (format!("__dk_da{tag}"), format!("__dk_db{tag}"));
                cleanup.push(format!("DROP TABLE IF EXISTS {}", qi(&da))); cleanup.push(format!("DROP TABLE IF EXISTS {}", qi(&db_)));
                let dup = |t: &str, d: &str| format!("CREATE TEMP TABLE {} AS SELECT {kl} FROM {} GROUP BY {kl} HAVING count(*) > 1 LIMIT 1", qi(d), qi(t));
                self.exec_spilling(&[hs(a), hs(b), dup(&ta, &da), dup(&tb, &db_)], SPILL_PLAN_MB)?;
                for (side, d) in [(a, &da), (b, &db_)] {
                    if let Some(r) = self.run_sql_rows(&format!("SELECT * FROM {}", qi(d)))?.first() {
                        return Err(QueryError::DuplicateKey { side: side.to_string(), key: r.iter().map(|c| c.clone().unwrap_or_default()).collect::<Vec<_>>().join(",") });
                    }
                }
                let sel_k = keys.iter().map(|k| format!("coalesce(x.{q}, y.{q}) AS {q}", q = qi(k))).collect::<Vec<_>>().join(", ");
                // grace join: one pass per hash bucket of the key (equal keys share a bucket), each pass joins ~1/GRACE_PARTS of the rows
                let mut passes = vec![];
                for part in 0..GRACE_PARTS {
                    let (fa, fb) = (format!("(SELECT * FROM {} WHERE p = {part})", qi(&ta)), format!("(SELECT * FROM {} WHERE p = {part})", qi(&tb)));
                    let body = format!("SELECT {sel_k} FROM {fa} x FULL OUTER JOIN {fb} y ON {on} WHERE x.{k0} IS NULL OR y.{k0} IS NULL OR x.h1 <> y.h1 OR x.h2 <> y.h2");
                    passes.push(if part == 0 { format!("CREATE TEMP TABLE {} AS {body}", qi(&tk)) } else { format!("INSERT INTO {} {body}", qi(&tk)) });
                }
                passes.push(format!("DROP TABLE {}", qi(&ta))); passes.push(format!("DROP TABLE {}", qi(&tb)));
                self.exec_spilling(&passes, SPILL_PLAN_MB)
            })();
            if let Err(e) = r { let _ = self.exec_spilling(&cleanup, SPILL_PLAN_MB); return Err(e) }
            let only = |t: &str| format!("(SELECT * FROM {} WHERE ({kl}) IN (SELECT {kl} FROM {}))", qi(t), qi(&tk));
            from_a = only(a); from_b = only(b);
        }
        let differs = if others.is_empty() { "false".into() } else { others.iter().map(|c| format!("x.{q} IS DISTINCT FROM y.{q}", q = qi(c))).collect::<Vec<_>>().join(" OR ") };
        let q = format!("SELECT * FROM (SELECT {} FROM {from_a} x FULL OUTER JOIN {from_b} y ON {on} WHERE x.{k0} IS NULL OR y.{k0} IS NULL OR {differs}) ORDER BY {}",
            sel.join(", "), keys.iter().map(|k| format!("TRY_CAST({q} AS DOUBLE) NULLS LAST, {q}", q = qi(k))).collect::<Vec<_>>().join(", "));
        let res = if big { self.query_trusted_spilling(&q, SPILL_PLAN_MB) } else { self.query_trusted(&q) };
        if big { let _ = self.exec_spilling(&cleanup, SPILL_PLAN_MB); }
        res
    }
}

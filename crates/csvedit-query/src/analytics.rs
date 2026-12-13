//! group-by, pivot, stats, join, diff: SQL is generated here with every identifier quoted and every value literal-escaped.
use crate::{lit, qi, Db, QueryError, ResultTable, Result};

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
        let gb = if keys.is_empty() { String::new() } else { let k = keys.iter().map(|k| qi(k)).collect::<Vec<_>>().join(", "); format!(" GROUP BY {k} ORDER BY {k}") };
        self.query_trusted(&format!("SELECT {} FROM {}{gb}", sel.join(", "), qi(table)))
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
        self.unique_key(a, keys)?;
        self.unique_key(b, keys)?;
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
        let differs = if others.is_empty() { "false".into() } else { others.iter().map(|c| format!("x.{q} IS DISTINCT FROM y.{q}", q = qi(c))).collect::<Vec<_>>().join(" OR ") };
        self.query_trusted(&format!("SELECT * FROM (SELECT {} FROM {} x FULL OUTER JOIN {} y ON {on} WHERE x.{k0} IS NULL OR y.{k0} IS NULL OR {differs}) ORDER BY {}",
            sel.join(", "), qi(a), qi(b), keys.iter().map(|k| qi(k)).collect::<Vec<_>>().join(", ")))
    }
}

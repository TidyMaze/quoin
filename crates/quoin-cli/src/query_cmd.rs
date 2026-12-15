//! `query`, `join`, `diff`, `export`: DuckDB-backed SQL and exports (quoin-query / quoin-export).
//! The strict core validator runs first (`open_clean`); a file with errors is refused unless a lenient flag is given.
use crate::{open_clean, with_output, Input};
use clap::Args;
use quoin_core::Table;
use quoin_export::*;
#[cfg(feature = "sql")]
use quoin_query::{Agg, Db, JoinKind};
use std::path::{Path, PathBuf};

#[derive(Args, Clone)]
pub struct QueryArgs {
    #[command(flatten)] i: Input,
    /// A read-only SQL statement over `t` (columns are the header names, all VARCHAR) or `t_typed` (same columns cast to the inferred types: BIGINT, DOUBLE, BOOLEAN, DATE, TIMESTAMP; a cell that does not fit is NULL). Use `t_typed` for sum, avg, comparisons and date maths.
    sql: Option<String>,
    /// Per-column statistics instead of SQL.
    #[arg(long)] stats: bool,
    /// Group by these columns (comma list); use with --agg.
    #[arg(long)] group_by: Option<String>,
    /// Aggregates `count:*`, `sum:qty`, `avg:`, `min:`, `max:` (repeat or comma list).
    #[arg(long)] agg: Vec<String>,
    /// Pivot `ROWCOLS:PIVOTCOL:AGG:VALUECOL`, e.g. `region:product:sum:qty`.
    #[arg(long)] pivot: Option<String>,
    /// csv | tsv | json | jsonl | md | sql | xlsx | parquet
    #[arg(long, default_value = "csv")] format: String,
    #[arg(long)] limit: Option<usize>,
    #[arg(short, long)] output: Option<PathBuf>,
}

#[derive(Args, Clone)]
pub struct JoinArgs {
    #[command(flatten)] i: Input,
    /// Second file (opened with the same dialect flags).
    #[arg(long = "with")] with: PathBuf,
    /// Key column(s), comma list, same names in both files.
    #[arg(short, long)] key: String,
    /// inner | left | full
    #[arg(long, default_value = "inner")] kind: String,
    #[arg(long, default_value = "csv")] format: String,
    #[arg(short, long)] output: Option<PathBuf>,
}

#[derive(Args, Clone)]
pub struct DiffArgs {
    #[command(flatten)] i: Input,
    #[arg(long = "with")] with: PathBuf,
    #[arg(short, long)] key: String,
    #[arg(long, default_value = "csv")] format: String,
    #[arg(short, long)] output: Option<PathBuf>,
}

#[derive(Args, Clone)]
pub struct ExportArgs {
    #[command(flatten)] i: Input,
    /// json | jsonl | md | sql | csv | tsv | xlsx | parquet
    #[arg(long)] to: String,
    #[arg(short, long)] output: Option<PathBuf>,
    /// JSON/JSONL as arrays instead of objects keyed by header.
    #[arg(long)] arrays: bool,
    /// SQL: table name, dialect ansi|mysql, CREATE TABLE, rows per INSERT.
    #[arg(long, default_value = "data")] table: String,
    #[arg(long, default_value = "ansi")] sql_dialect: String,
    #[arg(long)] create_table: bool,
    #[arg(long, default_value_t = 1)] batch: usize,
    /// xlsx sheet name.
    #[arg(long, default_value = "Sheet1")] sheet: String,
}

fn e<T: std::fmt::Display>(x: T) -> String { x.to_string() }
#[cfg_attr(not(feature = "sql"), allow(dead_code))]
fn split(s: &str) -> Vec<&str> { s.split(',').map(str::trim).filter(|x| !x.is_empty()).collect() }
#[cfg(feature = "sql")]
fn agg_of(s: &str) -> Result<Agg, String> {
    Ok(match s { "count" => Agg::Count, "sum" => Agg::Sum, "avg" | "mean" => Agg::Avg, "min" => Agg::Min, "max" => Agg::Max, "count_distinct" | "distinct" => Agg::CountDistinct, "median" => Agg::Median, "stddev" => Agg::Stddev, "first" => Agg::First, "last" => Agg::Last, _ => return Err(format!("unknown aggregate {s:?} (count|sum|avg|min|max|count_distinct|median|stddev|first|last)")) })
}

/// Types for `t_typed`: the sidecar override (type, number locale, date format) when there is one, else the type detected over the first 50 000 rows.
#[cfg(feature = "sql")]
fn column_specs(t: &Table, file: &Path) -> Vec<quoin_core::TypeSpec> {
    let side = quoin_core::Sidecar::load(file).ok().flatten();
    let names = t.header_names();
    (0..t.ncols()).map(|c| {
        if let Some(Ok(sp)) = side.as_ref().and_then(|s| names.get(c).and_then(|n| s.type_of(n))) { return sp }
        let mut st = t.stats_state(c, None);
        t.stats_step(&mut st, 50_000);
        quoin_core::TypeSpec::auto(st.snapshot().ty)
    }).collect()
}

fn load(i: &Input) -> Result<(Table, PathBuf), String> { Ok((open_clean(i)?, i.file.clone())) }

/// Write a result in a text format, or to a file for the binary ones. `from` lets Parquet reuse the table path.
#[cfg_attr(not(feature = "sql"), allow(dead_code))]
fn emit(src: &dyn Source, fmt: &str, output: &Option<PathBuf>, parquet: impl FnOnce(&Path) -> Result<(), ExportError>) -> Result<(), String> {
    match fmt {
        "xlsx" | "parquet" => {
            let p = output.as_ref().ok_or(format!("--format {fmt} needs -o OUT"))?;
            if fmt == "xlsx" { write_xlsx(src, p, "Sheet1").map_err(e) } else { parquet(p).map_err(e) }
        }
        _ => with_output(output, |w| {
            let r = match fmt {
                "csv" | "tsv" => {
                    let d = quoin_core::Dialect { delim: if fmt == "tsv" { b'\t' } else { b',' }, quote: if fmt == "tsv" { None } else { Some(b'"') }, backslash: false, tsv_escapes: fmt == "tsv", comment: None, header: true, always_quote: false };
                    write_csv(src, w, &d)
                }
                "json" => write_json(src, w, true),
                "jsonl" => write_jsonl(src, w, true),
                "md" => write_markdown(src, w),
                "sql" => write_sql_insert(src, w, &SqlOptions { table: "result".into(), ..SqlOptions::default() }),
                other => Err(ExportError::Xlsx(format!("unknown format {other} (csv|tsv|json|jsonl|md|sql|xlsx|parquet)"))),
            };
            r.map_err(std::io::Error::other)
        }).map_err(e),
    }
}

#[cfg(feature = "sql")]
mod sql_cmds {
    use super::*;
    pub fn query(a: &QueryArgs) -> Result<u8, String> {
        let (t, path) = load(&a.i)?;
        let db = Db::open(&t, Some(&path)).map_err(e)?;
        db.typed_view_spec("t", &column_specs(&t, &path)).map_err(e)?;
        let mut r = if a.stats { db.stats("t") }
            else if let Some(g) = &a.group_by {
                let mut aggs = vec![];
                for spec in a.agg.iter().flat_map(|s| s.split(',')) {
                    let (k, c) = spec.split_once(':').ok_or(format!("bad --agg {spec:?} (want agg:column)"))?;
                    aggs.push((agg_of(k)?, c.to_string()));
                }
                let aggs: Vec<(Agg, &str)> = aggs.iter().map(|(k, c)| (*k, c.as_str())).collect();
                db.group_by("t", &split(g), &aggs)
            } else if let Some(p) = &a.pivot {
                let f: Vec<&str> = p.split(':').collect();
                if f.len() != 4 { return Err("bad --pivot (want ROWCOLS:PIVOTCOL:AGG:VALUECOL)".into()) }
                db.pivot("t", &split(f[0]), f[1], agg_of(f[2])?, f[3])
            } else {
                let sql = a.sql.as_deref().ok_or("give an SQL statement, or --stats / --group-by / --pivot")?;
                match a.limit { Some(l) => db.query_limit(sql, l), None => db.query(sql) }
            }.map_err(e)?;
        if let Some(l) = a.limit {
            if l < r.total_rows() { r = db.query(&format!("SELECT * FROM {} ORDER BY rowid LIMIT {l}", quoin_query::qi(r.table_name()))).map_err(e)? }
        }
        let out = &a.output;
        emit(&r, &a.format, out, |p| write_result_parquet(&r, p))?;
        Ok(0)
    }

    fn two(i: &Input, with: &Path) -> Result<Db, String> {
        let (ta, pa) = load(i)?;
        let mut ib = i.clone();
        ib.file = with.to_path_buf();
        let (tb, pb) = load(&ib)?;
        let db = Db::new().map_err(e)?;
        db.register("a", &ta, Some(&pa)).map_err(e)?;
        db.register("b", &tb, Some(&pb)).map_err(e)?;
        Ok(db)
    }

    pub fn join(a: &JoinArgs) -> Result<u8, String> {
        let db = two(&a.i, &a.with)?;
        let kind = match a.kind.as_str() { "inner" => JoinKind::Inner, "left" => JoinKind::Left, "full" => JoinKind::Full, k => return Err(format!("unknown --kind {k:?} (inner|left|full)")) };
        let r = db.join("a", "b", &split(&a.key), kind).map_err(e)?;
        emit(&r, &a.format, &a.output, |p| write_result_parquet(&r, p))?;
        Ok(0)
    }

    /// Exit 0 = identical, 1 = differences (like diff(1)), 2 = error.
    pub fn diff(a: &DiffArgs) -> Result<u8, String> {
        let db = two(&a.i, &a.with)?;
        let r = db.diff("a", "b", &split(&a.key)).map_err(e)?;
        emit(&r, &a.format, &a.output, |p| write_result_parquet(&r, p))?;
        Ok(if r.total_rows() > 0 { 1 } else { 0 })
    }


}
#[cfg(feature = "sql")]
pub use sql_cmds::{diff, join, query};

#[cfg(not(feature = "sql"))]
const NO_SQL: &str = "built without the `sql` feature (cargo build -p quoin-cli --features sql)";
#[cfg(not(feature = "sql"))]
pub fn query(_: &QueryArgs) -> Result<u8, String> { Err(format!("query: {NO_SQL}")) }
#[cfg(not(feature = "sql"))]
pub fn join(_: &JoinArgs) -> Result<u8, String> { Err(format!("join: {NO_SQL}")) }
#[cfg(not(feature = "sql"))]
pub fn diff(_: &DiffArgs) -> Result<u8, String> { Err(format!("diff: {NO_SQL}")) }

pub fn export(a: &ExportArgs) -> Result<u8, String> {
    let (t, path) = load(&a.i)?;
    let s = TableSource::new(&t).map_err(e)?;
    let keyed = !a.arrays;
    match a.to.as_str() {
        "xlsx" => write_xlsx(&s, a.output.as_ref().ok_or("--to xlsx needs -o OUT")?, &a.sheet).map_err(e)?,
        #[cfg(feature = "sql")]
        "parquet" => write_parquet(&t, Some(&path), a.output.as_ref().ok_or("--to parquet needs -o OUT")?).map_err(e)?,
        #[cfg(not(feature = "sql"))]
        "parquet" => { let _ = &path; return Err(format!("parquet: {NO_SQL}")) }
        to => with_output(&a.output, |w| {
            let r = match to {
                "json" => write_json(&s, w, keyed),
                "jsonl" => write_jsonl(&s, w, keyed),
                "md" => write_markdown(&s, w),
                "csv" | "tsv" => {
                    let mut d = t.dialect().clone();
                    d.delim = if to == "tsv" { b'\t' } else if d.delim == b'\t' { b',' } else { d.delim };
                    if to == "tsv" { d.quote = None; d.tsv_escapes = true } else { d.quote = Some(b'"'); d.tsv_escapes = false; d.backslash = false }
                    write_csv(&s, w, &d)
                }
                "sql" => {
                    let dialect = match a.sql_dialect.as_str() { "ansi" => SqlDialect::Ansi, "mysql" => SqlDialect::MySql, d => return Err(std::io::Error::other(format!("unknown --sql-dialect {d:?} (ansi|mysql)"))) };
                    write_sql_insert(&s, w, &SqlOptions { table: a.table.clone(), dialect, create_table: a.create_table, batch: a.batch })
                }
                o => return Err(std::io::Error::other(format!("unknown --to {o} (json|jsonl|md|sql|csv|tsv|xlsx|parquet)"))),
            };
            r.map_err(std::io::Error::other)
        }).map_err(e)?,
    }
    Ok(0)
}

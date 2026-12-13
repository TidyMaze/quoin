//! Function catalog from `duckdb_functions()`: name, parameters, return type, doc. Loaded once (off the UI thread), then read-only.
use crate::{Db, Result};
use csvedit_core::ColType;

/// Coarse type category, enough for operators, type-fit and function filtering.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cat { Num, Text, Date, Bool, Any }
impl Cat {
    pub fn of_duck(t: &str) -> Cat {
        let u = t.trim().to_uppercase();
        if u.is_empty() || u.ends_with(']') || u.starts_with("STRUCT") || u.starts_with("MAP") || u.starts_with("LIST") { return Cat::Any }
        if u.starts_with("DATE") || u.starts_with("TIMESTAMP") || u.starts_with("TIME") || u.starts_with("INTERVAL") { return Cat::Date }
        if u.starts_with("VARCHAR") || u == "TEXT" || u == "STRING" || u.starts_with("CHAR") { return Cat::Text }
        if u.starts_with("BOOL") { return Cat::Bool }
        if u.contains("INT") || u.starts_with("DOUBLE") || u.starts_with("FLOAT") || u.starts_with("DECIMAL") || u.starts_with("REAL") || u.starts_with("NUMERIC") || u.starts_with("HUGEINT") { return Cat::Num }
        Cat::Any
    }
    pub fn of_col(t: ColType) -> Cat {
        match t { ColType::Int | ColType::Float => Cat::Num, ColType::Bool => Cat::Bool, ColType::Date | ColType::Datetime => Cat::Date, ColType::Text | ColType::Enum | ColType::Empty => Cat::Text }
    }
    /// Can a value of category `self` be used where `want` is expected without a cast the user must write? Exact = 2, castable = 1, no = 0.
    pub fn fit(self, want: Cat) -> u8 {
        if want == Cat::Any || self == Cat::Any { return 1 }
        if self == want { 2 } else if want == Cat::Text { 1 } else { 0 }
    }
}

#[derive(Clone, Debug)]
pub struct FnSig {
    pub name: String,
    /// (name, DuckDB type) of the longest overload.
    pub params: Vec<(String, String)>,
    pub ret: String,
    pub doc: String,
    pub aggregate: bool,
}
impl FnSig {
    pub fn param_cat(&self, i: usize) -> Cat { self.params.get(i).map_or(Cat::Any, |p| Cat::of_duck(&p.1)) }
    pub fn ret_cat(&self) -> Cat { Cat::of_duck(&self.ret) }
    /// `round(x DOUBLE, n INTEGER) -> DOUBLE`
    pub fn signature(&self) -> String {
        let p = self.params.iter().map(|(n, t)| if n.is_empty() { t.clone() } else { format!("{n} {t}") }).collect::<Vec<_>>().join(", ");
        if self.ret.is_empty() { format!("{}({p})", self.name) } else { format!("{}({p}) -> {}", self.name, self.ret) }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Catalog { pub fns: Vec<FnSig> }

/// Split a DuckDB list literal `[a, DECIMAL(18,3), STRUCT(a INT, b INT)]` at top-level commas.
fn split_list(s: &str) -> Vec<String> {
    let s = s.trim().trim_start_matches('[').trim_end_matches(']');
    let (mut out, mut depth, mut cur) = (vec![], 0i32, String::new());
    for c in s.chars() {
        match c { '(' | '[' => { depth += 1; cur.push(c) } ')' | ']' => { depth -= 1; cur.push(c) }
            ',' if depth == 0 => { out.push(cur.trim().to_string()); cur.clear() } _ => cur.push(c) }
    }
    if !cur.trim().is_empty() { out.push(cur.trim().to_string()) }
    out
}

impl Catalog {
    pub fn from_db(db: &Db) -> Result<Catalog> {
        let rows = db.run_sql_rows(
            "SELECT function_name, CAST(parameters AS VARCHAR), CAST(parameter_types AS VARCHAR), return_type, description, function_type \
             FROM duckdb_functions() WHERE function_type IN ('scalar','aggregate') AND regexp_matches(function_name, '^[a-z][a-z0-9_]*$') ORDER BY function_name")?;
        let mut map: std::collections::BTreeMap<String, FnSig> = Default::default();
        for r in rows {
            let g = |i: usize| r[i].clone().unwrap_or_default();
            let (names, types) = (split_list(&g(1)), split_list(&g(2)));
            let params: Vec<(String, String)> = (0..types.len()).map(|i| (names.get(i).cloned().unwrap_or_default(), types[i].clone())).collect();
            let agg = g(5) == "aggregate";
            let e = map.entry(g(0)).or_insert_with(|| FnSig { name: g(0), params: vec![], ret: String::new(), doc: String::new(), aggregate: false });
            e.aggregate |= agg;
            if e.doc.is_empty() { e.doc = g(4).lines().next().unwrap_or("").to_string() }
            // keep the longest overload; among equals prefer the one on DOUBLE, then VARCHAR (the canonical signature to show)
            let pref = |p: &[(String, String)]| match p.first().map(|x| x.1.as_str()) { Some("DOUBLE") => 0, Some("VARCHAR") => 1, Some("ANY") | None => 3, _ => 2 };
            if e.ret.is_empty() || params.len() > e.params.len() || (params.len() == e.params.len() && pref(&params) < pref(&e.params)) { e.params = params; e.ret = g(3) }
        }
        Ok(Catalog { fns: map.into_values().collect() })
    }
    pub fn get(&self, name: &str) -> Option<&FnSig> {
        self.fns.binary_search_by(|f| f.name.as_str().cmp(&name.to_lowercase())).ok().map(|i| &self.fns[i])
    }
}

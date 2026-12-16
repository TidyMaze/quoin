//! Smart SQL completion, UI-agnostic: pure Rust over a cached snapshot (schema + function catalog + history).
//! No call into DuckDB or the file happens while typing; build the `Catalog` once (`Catalog::from_db`) and a `Schema` per table version.
//! Ranking (design/sql-join.md 2.4): scope > type fit > boost (pair/select list/alias) > frequency > fuzzy quality > list order > alphabetical.
mod catalog;
mod diag;
mod fuzzy;
mod lex;
mod scope;

pub use catalog::{Cat, Catalog, FnSig};
pub use diag::{Diagnostic, Severity};
pub use fuzzy::{edit_distance, fuzzy, Quality};
pub use lex::{lex, Tk, Token};

use quoin_core::{ColType, Table};
use scope::{analyze, InScope, Scope};
use std::collections::HashMap;

pub const KEYWORDS: &[&str] = &["SELECT", "FROM", "WHERE", "GROUP", "BY", "ORDER", "HAVING", "LIMIT", "OFFSET", "JOIN", "LEFT", "RIGHT", "INNER", "OUTER", "FULL", "CROSS", "ON", "USING", "AS", "AND", "OR", "NOT", "NULL", "IS", "IN", "LIKE", "ILIKE", "BETWEEN", "CASE", "WHEN", "THEN", "ELSE", "END", "DISTINCT", "ALL", "UNION", "EXCEPT", "INTERSECT", "WITH", "ASC", "DESC", "NULLS", "FIRST", "LAST", "TRUE", "FALSE", "EXISTS", "OVER", "PARTITION", "QUALIFY", "WINDOW", "FILTER", "PIVOT", "UNPIVOT", "VALUES", "CAST", "TRY_CAST", "INTERVAL", "ANY", "SOME", "ESCAPE", "SIMILAR", "TO", "FOR", "ROWS", "RANGE", "PRECEDING", "FOLLOWING", "CURRENT", "ROW", "UNBOUNDED", "SUMMARIZE", "DESCRIBE", "TABLE", "EXPLAIN", "NATURAL", "ASOF", "POSITIONAL", "SEMI", "ANTI", "LATERAL", "TABLESAMPLE", "USING"];

// ---------------- snapshot types ----------------
#[derive(Clone, Debug)]
pub struct ColInfo { pub name: String, pub ty: ColType, /// most frequent values first
    pub top_values: Vec<(String, u64)> }
#[derive(Clone, Debug)]
pub struct TableInfo { pub name: String, pub columns: Vec<ColInfo>, /// Some(reason) = invalid file: listed, disabled, never queried
    pub invalid: Option<String> }
impl TableInfo {
    /// From an open table: types from our `column_stats`, top values from the first `sample_rows` rows (columns with at most `max_distinct` values).
    pub fn from_table(name: &str, t: &Table, sample_rows: usize) -> TableInfo { Self::build(name, t, sample_rows, None) }
    /// Same, but the types come from the first `sample_rows` rows only: O(sample), safe on a 10 GB table (`from_table` scans the whole file).
    pub fn from_table_sampled(name: &str, t: &Table, sample_rows: usize) -> TableInfo { Self::build(name, t, sample_rows, Some(sample_rows)) }
    fn build(name: &str, t: &Table, sample_rows: usize, type_rows: Option<usize>) -> TableInfo {
        if t.is_read_only() {
            return TableInfo { name: name.into(), columns: vec![], invalid: Some(if quoin_core::lang::lang() == quoin_core::lang::Lang::Fr { format!("{} erreurs strictes", t.error_count()) } else { format!("{} strict errors", t.error_count()) }) };
        }
        let stats = match type_rows { Some(n) => t.column_stats_limit(n).0, None => t.column_stats() };
        let names = t.header_names();
        let h = t.header_rows();
        let end = t.nrows().min(h + sample_rows);
        let mut counts: Vec<HashMap<String, u64>> = vec![HashMap::new(); names.len()];
        for r in h..end {
            for (c, m) in counts.iter_mut().enumerate().take(t.row_len(r).min(names.len())) {
                if m.len() <= 5000 { *m.entry(t.get(r, c).into_owned()).or_default() += 1 }
            }
        }
        let columns = names.iter().enumerate().map(|(i, n)| {
            let mut v: Vec<(String, u64)> = std::mem::take(&mut counts[i]).into_iter().filter(|(k, _)| !k.is_empty()).collect();
            v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            v.truncate(200);
            ColInfo { name: n.clone(), ty: stats.get(i).map_or(ColType::Text, |s| s.ty), top_values: v }
        }).collect();
        TableInfo { name: name.into(), columns, invalid: None }
    }
    pub fn col(&self, name: &str) -> Option<usize> { self.columns.iter().position(|c| c.name.eq_ignore_ascii_case(name)) }
}
#[derive(Clone, Debug, Default)]
pub struct Schema { pub tables: Vec<TableInfo>, /// bump when the table changes
    pub version: u64 }
impl Schema {
    pub fn find(&self, name: &str) -> Option<usize> { self.tables.iter().position(|t| t.name.eq_ignore_ascii_case(name)) }
}

#[derive(Clone, Debug)]
pub struct HistoryEntry { pub text: String, pub uses: u32, pub age_days: f32 }

// ---------------- result types ----------------
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind { Table, Column, Function, Keyword, Operator, Snippet, Value, History, Type }
impl Kind { pub fn tag(self) -> &'static str { match self { Kind::Table => "tbl", Kind::Column => "col", Kind::Function => "fn", Kind::Keyword => "kw", Kind::Operator => "op", Kind::Snippet => "snp", Kind::Value => "val", Kind::History => "hst", Kind::Type => "typ" } }
    fn order(self) -> u8 { match self { Kind::Column => 0, Kind::Table => 1, Kind::Value => 2, Kind::Function => 3, Kind::Type => 4, Kind::Keyword => 5, Kind::Operator => 6, Kind::Snippet => 7, Kind::History => 8 } } }

#[derive(Clone, Debug, Default)]
pub struct ScoreParts { pub scope: u8, pub type_fit: u8, pub boost: u8, pub freq: f32, pub fuzzy: u8, pub order: u32, pub pinned: bool }

#[derive(Clone, Debug)]
pub struct Item {
    pub label: String,
    pub insert: String,
    pub kind: Kind,
    pub detail: String,
    pub doc: String,
    pub score: ScoreParts,
    /// byte ranges of `label` that matched the typed text (bold + underline in the UI)
    pub match_ranges: Vec<(usize, usize)>,
    /// caret offset inside `insert` after accepting (first snippet stop), None = end
    pub cursor_after: Option<usize>,
    pub snippet_stops: Vec<usize>,
    /// Some(reason): listed but not selectable
    pub disabled: Option<String>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct ParamHint { pub signature: String, pub function: String, pub params: Vec<String>, pub active: usize }
#[derive(Clone, Debug, Default)]
pub struct Completions { /// byte range of the text the accepted item replaces
    pub replace: (usize, usize), pub items: Vec<Item>, pub hint: Option<ParamHint> }

// ---------------- engine ----------------
const TYPES: &[&str] = &["BIGINT", "INTEGER", "SMALLINT", "TINYINT", "HUGEINT", "DOUBLE", "FLOAT", "DECIMAL", "VARCHAR", "DATE", "TIMESTAMP", "TIME", "INTERVAL", "BOOLEAN", "UUID", "BLOB", "JSON"];
const SNIPPETS: &[(&str, &str)] = &[
    ("groupby", "SELECT $1, count(*) AS n FROM $2 GROUP BY $1 ORDER BY n DESC;"),
    ("topn", "SELECT * FROM $1 ORDER BY $2 DESC LIMIT 10;"),
    ("dedupe", "SELECT DISTINCT ON ($2) * FROM $1 ORDER BY $2, $3 DESC;"),
    ("window", "SELECT *, row_number() OVER (PARTITION BY $2 ORDER BY $3) AS rn FROM $1;"),
    ("pivot", "PIVOT $1 ON $2 USING sum($3) GROUP BY $4;"),
    ("joinkey", "SELECT a.*, b.* FROM $1 a JOIN $2 b ON a.$3 = b.$3;"),
    ("count nulls", "SELECT count(*) FILTER (WHERE $1 IS NULL) AS nulls FROM $2;"),
];
const START_KW: &[&str] = &["SELECT", "WITH", "FROM", "VALUES", "TABLE", "PIVOT", "UNPIVOT", "SUMMARIZE", "DESCRIBE", "EXPLAIN"];
const AFTER_TABLE_KW: &[&str] = &["WHERE", "JOIN", "INNER JOIN", "LEFT JOIN", "RIGHT JOIN", "FULL JOIN", "CROSS JOIN", "GROUP BY", "ORDER BY", "HAVING", "LIMIT", "UNION", "ON", "USING"];
const AFTER_EXPR_KW: &[&str] = &["AS", "FROM", "ASC", "DESC", "AND", "OR", "WHERE", "GROUP BY", "ORDER BY", "LIMIT"];
/// Popularity prior of common functions (< any real use in history), keeps `count(` above `count_star(`.
const PRIOR: &[(&str, f32)] = &[("round", 0.99), ("abs", 0.98), ("count", 0.97), ("sum", 0.96), ("avg", 0.95), ("min", 0.94), ("max", 0.93), ("lower", 0.92), ("upper", 0.91), ("length", 0.90), ("coalesce", 0.85), ("trim", 0.7), ("substr", 0.6), ("strftime", 0.5), ("date_trunc", 0.5), ("regexp_matches", 0.4)];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Clause { Select, From, Where, Group, Order, Having, On, Using, Other }

enum Ctx {
    Start,
    Tables,
    Dot(String),
    Types(Option<ColType>),
    FnArg { name: String, idx: usize },
    Operators(Cat),
    AfterOp(Cat, Clause),
    AfterTable,
    AfterExpr,
    Expr(Clause),
}

pub struct Engine { pub schema: Schema, pub catalog: Catalog, freq: HashMap<String, f32>, history: Vec<HistoryEntry> }

fn needs_quote(s: &str) -> bool {
    let mut c = s.chars();
    let ok = c.next().is_some_and(|x| x.is_ascii_lowercase() || x == '_') && s.chars().all(|x| x.is_ascii_lowercase() || x.is_ascii_digit() || x == '_');
    !ok || scope::is_keyword(s)
}
pub fn quote_ident(s: &str) -> String { if needs_quote(s) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() } }

impl Engine {
    pub fn new(schema: Schema, catalog: Catalog) -> Engine { Engine { schema, catalog, freq: HashMap::new(), history: vec![] } }
    /// Word frequencies from history, weight = uses * 0.5^(age/30 days).
    pub fn set_history(&mut self, h: &[HistoryEntry]) {
        self.freq.clear();
        for e in h {
            let w = e.uses as f32 * 0.5f32.powf(e.age_days / 30.0);
            for t in lex(&e.text) { if t.kind == Tk::Word { *self.freq.entry(t.text(&e.text).to_lowercase()).or_default() += w } }
        }
        self.history = h.to_vec();
    }
}

fn op_list(c: Cat) -> &'static [&'static str] {
    match c {
        Cat::Num => &["=", "<>", "<", "<=", ">", ">=", "BETWEEN", "IN", "IS NULL", "IS NOT NULL"],
        Cat::Text => &["=", "<>", "LIKE", "ILIKE", "IN", "regexp_matches(", "~~", "||", "IS NULL", "IS NOT NULL"],
        Cat::Date => &["=", "<", ">", "BETWEEN", "date_trunc(", "strftime(", "IS NULL", "IS NOT NULL"],
        Cat::Bool => &["IS TRUE", "=", "IS NULL", "IS NOT NULL"],
        Cat::Any => &["=", "<>", "IS NULL", "IS NOT NULL"],
    }
}
/// Cast targets, best first, from a source category (and exact column type when known).
fn cast_order(from: Option<ColType>) -> Vec<&'static str> {
    let l: &[&str] = match from {
        Some(ColType::Float) => &["DOUBLE", "BIGINT", "VARCHAR", "DECIMAL", "FLOAT", "INTEGER"],
        Some(ColType::Int) => &["BIGINT", "INTEGER", "DOUBLE", "VARCHAR", "DECIMAL", "HUGEINT"],
        Some(ColType::Date) => &["DATE", "TIMESTAMP", "VARCHAR", "TIME"],
        Some(ColType::Datetime) => &["TIMESTAMP", "DATE", "VARCHAR", "TIME"],
        Some(ColType::Bool) => &["BOOLEAN", "VARCHAR", "INTEGER", "BIGINT"],
        Some(ColType::Text) | Some(ColType::Enum) | Some(ColType::Empty) => &["VARCHAR", "BIGINT", "DOUBLE", "DATE", "BOOLEAN", "TIMESTAMP", "DECIMAL"],
        None => &["BIGINT", "DOUBLE", "VARCHAR", "DATE", "BOOLEAN", "TIMESTAMP", "DECIMAL"],
    };
    let mut v: Vec<&str> = l.to_vec();
    for t in TYPES { if !v.contains(t) { v.push(t) } }
    v
}

struct Candidate { label: String, insert: String, kind: Kind, detail: String, doc: String, scope: u8, fit: u8, boost: u8, order: u32, pinned: bool, subseq: bool, disabled: Option<String>, freq: f32 }
impl Candidate {
    fn new(label: &str, kind: Kind) -> Candidate {
        Candidate { label: label.into(), insert: label.into(), kind, detail: String::new(), doc: String::new(), scope: 1, fit: 1, boost: 0, order: u32::MAX, pinned: false, subseq: matches!(kind, Kind::Column | Kind::Table | Kind::Type | Kind::Value), disabled: None, freq: 0.0 }
    }
}

impl Engine {
    fn freq_of(&self, name: &str, local: &HashMap<String, f32>) -> f32 {
        let k = name.to_lowercase();
        let prior = PRIOR.iter().find(|p| p.0 == k).map_or(0.0, |p| p.1);
        self.freq.get(&k).copied().unwrap_or(0.0) + local.get(&k).copied().unwrap_or(0.0) + prior
    }

    /// Complete at byte offset `cursor` of `text`.
    pub fn complete(&self, text: &str, cursor: usize) -> Completions {
        let cursor = cursor.min(text.len());
        let toks = lex(text);
        // statement around the caret
        let semis: Vec<usize> = (0..toks.len()).filter(|&i| toks[i].is_punct(text, ";")).collect();
        let first = semis.iter().rev().find(|&&i| toks[i].end <= cursor).map_or(0, |&i| i + 1);
        let last = semis.iter().find(|&&i| toks[i].start >= cursor).copied().unwrap_or(toks.len());
        let stmt: &[Token] = &toks[first..last.max(first)];
        let off = first;
        // comment: nothing
        for t in stmt {
            let inside = match t.kind { Tk::LineComment => cursor > t.start + 1 && (cursor <= t.end), Tk::BlockComment => cursor > t.start + 1 && (cursor < t.end || !t.closed), _ => false };
            if inside && cursor >= t.start + 2 { return Completions { replace: (cursor, cursor), ..Default::default() } }
        }
        // string literal?
        if let Some(i) = stmt.iter().position(|t| t.kind == Tk::Str && cursor > t.start && (cursor < t.end || (!t.closed && cursor <= t.end))) {
            return self.complete_string(text, stmt, i, cursor);
        }
        // token being typed
        let (mut pstart, pend) = match stmt.iter().find(|t| matches!(t.kind, Tk::Word | Tk::Quoted) && t.start < cursor && cursor <= t.end) {
            Some(t) => (t.start, t.end.max(cursor)),
            None => (cursor, cursor),
        };
        let mut prefix = text[pstart..cursor].to_string();
        if prefix.starts_with('"') { prefix.remove(0); }
        if pstart == cursor { pstart = cursor }
        let before: Vec<usize> = (0..stmt.len()).filter(|&i| stmt[i].end <= pstart && !matches!(stmt[i].kind, Tk::LineComment | Tk::BlockComment)).collect();
        let scope = analyze(text, stmt, &self.schema);
        let (ctx, hint) = self.context(text, stmt, &before, &scope);
        // local frequency: words of this statement except the one being typed
        let mut local: HashMap<String, f32> = HashMap::new();
        for t in stmt { if t.kind == Tk::Word && !(t.start == pstart) { *local.entry(t.text(text).to_lowercase()).or_default() += 1.0 } }
        let _ = off;
        let cands = self.candidates(text, stmt, &ctx, &scope, &local, &before);
        let mut items = self.rank(cands, &prefix);
        items.truncate(5000);
        Completions { replace: (pstart, pend), items, hint }
    }

    fn complete_string(&self, text: &str, stmt: &[Token], si: usize, cursor: usize) -> Completions {
        let t = stmt[si];
        let inner_end = if t.closed { t.end - 1 } else { t.end };
        let inner = (t.start + 1, inner_end.max(t.start + 1));
        let scope = analyze(text, stmt, &self.schema);
        // look back over `=`, `(`, `,`, strings for the compared column
        let mut j = si;
        let col = loop {
            if j == 0 { break None }
            j -= 1;
            let p = stmt[j];
            if matches!(p.kind, Tk::Str | Tk::Num) || matches!(p.text(text), "," | "(" | "=" | "<>" | "!=" | "==") || p.is_kw(text, "in") || p.is_kw(text, "like") || p.is_kw(text, "ilike") || p.is_kw(text, "not") { continue }
            break self.resolve_col(text, stmt, j, &scope);
        };
        let prefix = text[inner.0..cursor.min(inner.1).max(inner.0)].to_string();
        let mut cands = vec![];
        if let Some((ti, ci)) = col {
            for (rank, (v, n)) in self.schema.tables[ti].columns[ci].top_values.iter().take(50).enumerate() {
                let mut c = Candidate::new(v, Kind::Value);
                c.insert = v.replace('\'', "''");
                c.detail = format!("{n}×");
                c.scope = 2; c.freq = *n as f32; c.order = rank as u32; c.subseq = false;
                cands.push(c);
            }
        }
        let items = self.rank(cands, &prefix);
        Completions { replace: inner, items, hint: None }
    }

    /// Resolve the word/quoted token at stmt[j] (possibly `alias.col`) to (table index, column index).
    fn resolve_col(&self, text: &str, stmt: &[Token], j: usize, scope: &Scope) -> Option<(usize, usize)> {
        let name = stmt[j].ident(text)?;
        if j >= 2 && stmt[j - 1].is_punct(text, ".") {
            let q = stmt[j - 2].ident(text)?;
            let tb = self.table_of(&q, scope)?;
            return Some((tb, self.schema.tables[tb].col(&name)?));
        }
        if j >= 1 && (stmt[j - 1].is_punct(text, ".")) { return None }
        for s in &scope.tables { if let Some(t) = s.table { if let Some(c) = self.schema.tables[t].col(&name) { return Some((t, c)) } } }
        if scope.tables.is_empty() { for (t, ti) in self.schema.tables.iter().enumerate() { if let Some(c) = ti.col(&name) { return Some((t, c)) } } }
        None
    }
    fn table_of(&self, q: &str, scope: &Scope) -> Option<usize> {
        scope.tables.iter().find(|s| s.refname().eq_ignore_ascii_case(q) || s.name.eq_ignore_ascii_case(q)).and_then(|s| s.table).or_else(|| self.schema.find(q))
    }

    fn context(&self, text: &str, stmt: &[Token], before: &[usize], scope: &Scope) -> (Ctx, Option<ParamHint>) {
        struct Frame { clause: Option<Clause>, func: Option<String>, idx: usize }
        let mut stack = vec![Frame { clause: None, func: None, idx: 0 }];
        for (n, &i) in before.iter().enumerate() {
            let t = &stmt[i];
            if t.is_punct(text, "(") {
                let func = n.checked_sub(1).map(|m| &stmt[before[m]]).filter(|p| p.kind == Tk::Word).map(|p| p.text(text).to_lowercase());
                stack.push(Frame { clause: None, func, idx: 0 });
            } else if t.is_punct(text, ")") { if stack.len() > 1 { stack.pop(); } }
            else if t.is_punct(text, ",") { stack.last_mut().unwrap().idx += 1 }
            else if t.kind == Tk::Word {
                let c = match t.text(text).to_ascii_lowercase().as_str() {
                    "select" => Some(Clause::Select), "from" | "join" => Some(Clause::From), "where" | "qualify" => Some(Clause::Where), "group" => Some(Clause::Group),
                    "order" => Some(Clause::Order), "having" => Some(Clause::Having), "on" => Some(Clause::On), "using" => Some(Clause::Using),
                    "limit" | "offset" | "with" | "union" | "except" | "intersect" => Some(Clause::Other), _ => None,
                };
                if let Some(c) = c { let f = stack.last_mut().unwrap(); f.clause = Some(c); f.idx = 0 }
            }
        }
        let clause = stack.iter().rev().find_map(|f| f.clause).unwrap_or(Clause::Other);
        let top = stack.last().unwrap();
        let prev = before.last().map(|&i| i);
        let ptok = |k: usize| -> &Token { &stmt[before[before.len() - k]] };
        let mut hint = None;
        // innermost call frame: parameter hint
        if let Some(f) = top.func.as_ref().filter(|f| stack.len() > 1 && !scope::is_keyword(f)) {
            if let Some(sig) = self.catalog.get(f) {
                hint = Some(ParamHint { signature: sig.signature(), function: sig.name.clone(), params: sig.params.iter().map(|(n, t)| if n.is_empty() { t.clone() } else { format!("{n} {t}") }).collect(), active: top.idx.min(sig.params.len().saturating_sub(1)) });
            }
        }
        let Some(prev) = prev else { return (Ctx::Start, None) };
        let p = &stmt[prev];
        // `alias.` / `table.`
        if p.is_punct(text, ".") && before.len() >= 2 {
            if let Some(q) = ptok(2).ident(text) { return (Ctx::Dot(q), None) }
        }
        if p.is_punct(text, "::") {
            let from = before.len().checked_sub(2).and_then(|k| self.resolve_col(text, stmt, before[k], scope)).map(|(t, c)| self.schema.tables[t].columns[c].ty);
            return (Ctx::Types(from), None);
        }
        if p.is_kw(text, "from") || p.is_kw(text, "join") || p.is_kw(text, "into") || (p.is_punct(text, ",") && clause == Clause::From && top.func.is_none()) {
            return (Ctx::Tables, None);
        }
        // inside a function call right after `(` or `,`
        if let Some(f) = top.func.as_ref().filter(|_| stack.len() > 1) {
            if (p.is_punct(text, "(") || p.is_punct(text, ",")) && !matches!(f.as_str(), "in" | "using" | "values" | "over" | "partition" | "as" | "from" | "join" | "on" | "and" | "or" | "not" | "where") {
                if let Some(sig) = self.catalog.get(f) { return (Ctx::FnArg { name: sig.name.clone(), idx: top.idx }, hint) }
            }
        }
        // after an operator: compatible columns first
        let is_op = (p.kind == Tk::Punct && matches!(p.text(text), "=" | "<>" | "<" | "<=" | ">" | ">=" | "!=" | "==" | "+" | "-" | "/" | "%" | "||" | "~~"))
            || ["like", "ilike", "in", "between"].iter().any(|k| p.is_kw(text, k)) || (p.is_punct(text, "*") && before.len() >= 2 && !ptok(2).is_kw(text, "select") && !ptok(2).is_punct(text, ",") && !ptok(2).is_punct(text, "(") && !ptok(2).is_punct(text, "."));
        if is_op || (p.is_punct(text, "(") && top.func.as_deref() == Some("in")) {
            let left = if p.is_punct(text, "(") { before.len().checked_sub(3) } else { before.len().checked_sub(2) };
            let cat = left.and_then(|k| self.resolve_col(text, stmt, before[k], scope)).map_or(Cat::Any, |(t, c)| Cat::of_col(self.schema.tables[t].columns[c].ty));
            return (Ctx::AfterOp(cat, clause), hint);
        }
        // right after a column reference
        if matches!(p.kind, Tk::Word | Tk::Quoted) && !scope::is_keyword(p.text(text)) {
            if let Some((t, c)) = self.resolve_col(text, stmt, prev, scope) {
                let cat = Cat::of_col(self.schema.tables[t].columns[c].ty);
                let start_of_pred = before.iter().rev().skip_while(|&&i| i == prev).map(|&i| &stmt[i]).find(|t| !t.is_punct(text, ".") && !matches!(t.kind, Tk::Word | Tk::Quoted) || scope::is_keyword(t.text(text)));
                let pred_clause = matches!(clause, Clause::Where | Clause::Having | Clause::On);
                let is_start = start_of_pred.is_none_or(|t| t.is_punct(text, "(") || t.is_punct(text, ",") || ["where", "and", "or", "not", "on", "having", "when", "qualify", "select", "by"].iter().any(|k| t.is_kw(text, k)));
                if pred_clause && is_start { return (Ctx::Operators(cat), hint) }
                if !pred_clause { return (Ctx::AfterExpr, hint) }
            }
            // a table (or its alias) in a FROM clause
            if clause == Clause::From && matches!(p.kind, Tk::Word | Tk::Quoted) { return (Ctx::AfterTable, None) }
        }
        if clause == Clause::From && (p.is_punct(text, ")") || p.kind == Tk::Quoted) { return (Ctx::AfterTable, None) }
        (Ctx::Expr(clause), hint)
    }
}

impl Engine {
    fn cols_in_scope<'a>(&self, scope: &'a Scope) -> Vec<(usize, &'a InScope)> {
        let mut v: Vec<(usize, &InScope)> = vec![];
        for s in &scope.tables { if let Some(t) = s.table { if !v.iter().any(|(x, y)| *x == t && y.refname() == s.refname()) { v.push((t, s)) } } }
        if v.is_empty() && scope.tables.is_empty() {
            // nothing written yet: offer every valid table's columns, out of scope
            return vec![];
        }
        v
    }

    fn column_cands(&self, scope: &Scope, want: Cat, local: &HashMap<String, f32>, clause: Option<Clause>, select_cols: &[String]) -> Vec<Candidate> {
        let in_scope = self.cols_in_scope(scope);
        let mut out = vec![];
        let mut seen: std::collections::HashSet<String> = Default::default();
        let sources: Vec<(usize, u8)> = if in_scope.is_empty() { (0..self.schema.tables.len()).map(|t| (t, 0u8)).collect() } else { in_scope.iter().map(|(t, _)| (*t, 2u8)).collect() };
        for (ti, scope_tier) in sources {
            let tb = &self.schema.tables[ti];
            if tb.invalid.is_some() { continue }
            for col in &tb.columns {
                if !seen.insert(col.name.to_lowercase()) { continue }
                let mut c = Candidate::new(&col.name, Kind::Column);
                c.insert = quote_ident(&col.name);
                let cat = Cat::of_col(col.ty);
                c.fit = cat.fit(want);
                c.scope = if scope_tier == 2 && c.fit == 0 { 0 } else { scope_tier };
                c.detail = format!("{} · {}", col.ty.name(), tb.name);
                c.freq = self.freq_of(&col.name, local);
                // same name on both sides of a join (ON / USING), key-like names first
                if matches!(clause, Some(Clause::On) | Some(Clause::Using)) {
                    let both = in_scope.iter().filter(|(t, _)| self.schema.tables[*t].col(&col.name).is_some()).count() >= 2;
                    let keylike = col.name.eq_ignore_ascii_case("id") || col.name.to_lowercase().ends_with("_id") || col.name.eq_ignore_ascii_case("key");
                    c.boost = if both { 1 + u8::from(keylike) } else { 0 };
                }
                if clause == Some(Clause::Group) && select_cols.iter().any(|s| s.eq_ignore_ascii_case(&col.name)) { c.boost = 2 }
                out.push(c);
            }
        }
        out
    }

    fn fn_cands(&self, want: Cat, clause: Option<Clause>, local: &HashMap<String, f32>) -> Vec<Candidate> {
        let mut out = vec![];
        for f in &self.catalog.fns {
            if f.aggregate && matches!(clause, Some(Clause::Where) | Some(Clause::Group) | Some(Clause::On)) { continue }
            let mut c = Candidate::new(&f.name, Kind::Function);
            c.insert = format!("{}(", f.name);
            c.label = format!("{}(", f.name);
            c.detail = f.signature();
            c.doc = f.doc.clone();
            c.scope = 1;
            c.fit = if want == Cat::Any { 1 } else { f.ret_cat().fit(want) };
            if want != Cat::Any && c.fit == 0 { c.scope = 0 }
            c.freq = self.freq_of(&f.name, local);
            out.push(c);
        }
        out
    }

    fn kw_cands(list: &[&str], scope: u8) -> Vec<Candidate> {
        list.iter().enumerate().map(|(i, k)| { let mut c = Candidate::new(k, Kind::Keyword); c.scope = scope; c.order = i as u32; c }).collect()
    }

    fn candidates(&self, text: &str, stmt: &[Token], ctx: &Ctx, scope: &Scope, local: &HashMap<String, f32>, before: &[usize]) -> Vec<Candidate> {
        let mut out: Vec<Candidate> = vec![];
        match ctx {
            Ctx::Start => {
                out.extend(Self::kw_cands(START_KW, 1).into_iter().map(|mut c| { c.freq = self.freq_of(&c.label, local); c.order = u32::MAX; c }));
                for (i, (trig, body)) in SNIPPETS.iter().enumerate() {
                    let mut c = Candidate::new(trig, Kind::Snippet);
                    let (ins, stops) = expand_snippet(body);
                    c.insert = ins; c.detail = "snippet".into(); c.doc = body.replace('$', "").to_string(); c.order = i as u32; c.scope = 1; c.subseq = false;
                    c.doc = body.to_string();
                    out.push(c);
                    let _ = stops;
                }
                let mut seen = std::collections::HashSet::new();
                for h in self.history.iter().take(200) {
                    let t = h.text.trim();
                    if t.is_empty() || !seen.insert(t.to_string()) { continue }
                    let mut c = Candidate::new(&t.lines().next().unwrap_or("").chars().take(80).collect::<String>(), Kind::History);
                    c.insert = t.to_string(); c.scope = 0; c.freq = h.uses as f32; c.subseq = false;
                    out.push(c);
                }
            }
            Ctx::Tables => {
                for t in &self.schema.tables {
                    let mut c = Candidate::new(&t.name, Kind::Table);
                    c.insert = quote_ident(&t.name);
                    c.scope = 2;
                    c.freq = self.freq_of(&t.name, local);
                    match &t.invalid { Some(r) => { c.disabled = Some(r.clone()); c.detail = r.clone(); c.scope = 1 } None => c.detail = format!("{} col.", t.columns.len()) }
                    out.push(c);
                }
                for n in &scope.ctes { let mut c = Candidate::new(n, Kind::Table); c.scope = 2; c.detail = "CTE".into(); out.push(c) }
                let mut c = Candidate::new("read_csv(", Kind::Function); c.scope = 1; c.subseq = false; c.detail = "read_csv(path) -> TABLE".into(); out.push(c);
            }
            Ctx::Dot(q) => {
                if let Some(ti) = self.table_of(q, scope) {
                    let tb = &self.schema.tables[ti];
                    let mut star = Candidate::new("*", Kind::Column); star.pinned = true; star.scope = 2; star.subseq = false; star.detail = tb.name.clone();
                    let on = before.iter().rev().find_map(|&i| { let t = &stmt[i]; ["select", "from", "join", "where", "on", "group", "order", "having"].iter().find(|k| t.is_kw(text, k)).map(|k| *k) });
                    let clause = if on == Some("on") { Some(Clause::On) } else { None };
                    if clause != Some(Clause::On) { out.push(star) }
                    let in_scope = self.cols_in_scope(scope);
                    for col in &tb.columns {
                        let mut c = Candidate::new(&col.name, Kind::Column);
                        c.insert = quote_ident(&col.name);
                        c.scope = 2; c.detail = format!("{} · {}", col.ty.name(), tb.name);
                        c.freq = self.freq_of(&col.name, local);
                        if clause == Some(Clause::On) {
                            let both = in_scope.iter().filter(|(t, _)| self.schema.tables[*t].col(&col.name).is_some()).count() >= 2;
                            let keylike = col.name.eq_ignore_ascii_case("id") || col.name.to_lowercase().ends_with("_id") || col.name.eq_ignore_ascii_case("key");
                            c.boost = if both { 1 + u8::from(keylike) } else { 0 };
                        }
                        out.push(c);
                    }
                }
            }
            Ctx::Types(from) => {
                for (i, t) in cast_order(*from).into_iter().enumerate() { let mut c = Candidate::new(t, Kind::Type); c.scope = 2; c.order = i as u32; c.freq = 0.0; out.push(c) }
            }
            Ctx::Operators(cat) => {
                for (i, o) in op_list(*cat).iter().enumerate() {
                    let mut c = Candidate::new(o, Kind::Operator); c.scope = 2; c.order = i as u32; c.subseq = false;
                    if o.ends_with('(') { c.kind = Kind::Function }
                    out.push(c);
                }
                out.extend(Self::kw_cands(&["AS", "AND", "OR"], 1).into_iter().map(|mut c| { c.order += 100; c }));
            }
            Ctx::AfterOp(cat, clause) => {
                out.extend(self.column_cands(scope, *cat, local, Some(*clause), &[]));
                out.extend(self.fn_cands(*cat, Some(*clause), local));
                out.extend(Self::kw_cands(&["NULL", "NOT", "CASE", "TRUE", "FALSE"], 1));
            }
            Ctx::AfterTable => out.extend(Self::kw_cands(AFTER_TABLE_KW, 2)),
            Ctx::AfterExpr => out.extend(Self::kw_cands(AFTER_EXPR_KW, 2)),
            Ctx::FnArg { name, idx } => {
                let want = self.catalog.get(name).map_or(Cat::Any, |f| f.param_cat(*idx));
                out.extend(self.column_cands(scope, want, local, None, &[]));
                out.extend(self.fn_cands(want, None, local));
                out.extend(Self::kw_cands(&["NULL", "CASE", "DISTINCT", "TRUE", "FALSE"], 1));
            }
            Ctx::Expr(clause) => {
                let select_cols: Vec<String> = if *clause == Clause::Group { self.select_list_words(text, stmt) } else { vec![] };
                if matches!(clause, Clause::Select) {
                    let mut star = Candidate::new("*", Kind::Column); star.pinned = true; star.scope = 2; star.subseq = false; star.detail = if quoin_core::lang::lang() == quoin_core::lang::Lang::Fr { "toutes les colonnes" } else { "all columns" }.into();
                    out.push(star);
                }
                out.extend(self.column_cands(scope, Cat::Any, local, Some(*clause), &select_cols));
                if matches!(clause, Clause::Order | Clause::Group | Clause::Having) {
                    for a in &scope.select_aliases { let mut c = Candidate::new(a, Kind::Column); c.insert = quote_ident(a); c.scope = 2; c.boost = 3; c.detail = "alias".into(); c.freq = self.freq_of(a, local); out.push(c) }
                }
                if !matches!(clause, Clause::Using | Clause::From) { out.extend(self.fn_cands(Cat::Any, Some(*clause), local)) }
                let kws: &[&str] = match clause {
                    Clause::Select => &["DISTINCT", "CASE", "NULL", "TRUE", "FALSE", "NOT"],
                    Clause::Where | Clause::Having | Clause::On => &["NOT", "NULL", "CASE", "TRUE", "FALSE", "EXISTS"],
                    Clause::Order => &["ASC", "DESC", "NULLS FIRST", "NULLS LAST"],
                    Clause::Group => &["ALL"],
                    _ => &["SELECT", "NULL"],
                };
                out.extend(Self::kw_cands(kws, 1));
            }
        }
        out
    }

    /// Column words written in the select list of the statement (between SELECT and the next top-level FROM).
    fn select_list_words(&self, text: &str, stmt: &[Token]) -> Vec<String> {
        let mut out = vec![];
        let mut on = false;
        let mut depth = 0i32;
        for t in stmt {
            if t.is_punct(text, "(") { depth += 1 } else if t.is_punct(text, ")") { depth -= 1 }
            if depth == 0 && t.is_kw(text, "select") { on = true; continue }
            if depth == 0 && t.is_kw(text, "from") { break }
            if on { if let Some(n) = t.ident(text) { out.push(n) } }
        }
        out
    }

    fn rank(&self, cands: Vec<Candidate>, prefix: &str) -> Vec<Item> {
        let mut scored: Vec<(Candidate, Quality, Vec<(usize, usize)>)> = vec![];
        let mut rest = vec![];
        for c in cands {
            // the label of a function carries its `(`: match on the bare name
            let name = c.label.trim_end_matches('(');
            match fuzzy(prefix, name, c.subseq) {
                Some((q, _)) if c.kind == Kind::History && q != Quality::Prefix => rest.push(c),
                Some((q, r)) => scored.push((c, q, r)),
                None => rest.push(c),
            }
        }
        if scored.is_empty() && prefix.chars().count() >= 4 {
            // typo tolerance: one edit
            for c in rest { if edit_distance(prefix, c.label.trim_end_matches('(')) <= 1 { scored.push((c, Quality::Subsequence, vec![])) } }
        }
        scored.sort_by(|a, b| {
            let key = |x: &(Candidate, Quality, Vec<(usize, usize)>)| (std::cmp::Reverse(x.0.pinned), std::cmp::Reverse(x.0.scope as u32 * 2 + u32::from(x.1 == Quality::Prefix)), std::cmp::Reverse(x.0.fit), std::cmp::Reverse(x.0.boost));
            key(a).cmp(&key(b))
                .then_with(|| b.0.freq.partial_cmp(&a.0.freq).unwrap_or(std::cmp::Ordering::Equal))
                .then_with(|| b.1.cmp(&a.1))
                .then_with(|| a.0.order.cmp(&b.0.order))
                .then_with(|| a.0.label.to_lowercase().cmp(&b.0.label.to_lowercase()))
                .then_with(|| a.0.kind.order().cmp(&b.0.kind.order()))
        });
        scored.into_iter().map(|(c, q, ranges)| {
            let (insert, stops) = if c.kind == Kind::Snippet { expand_snippet(SNIPPETS.iter().find(|s| s.0 == c.label).map_or("", |s| s.1)) } else { (c.insert.clone(), vec![]) };
            Item {
                label: c.label, insert, kind: c.kind, detail: c.detail, doc: c.doc,
                score: ScoreParts { scope: c.scope, type_fit: c.fit, boost: c.boost, freq: c.freq, fuzzy: q as u8, order: c.order, pinned: c.pinned },
                match_ranges: ranges, cursor_after: stops.first().copied(), snippet_stops: stops, disabled: c.disabled,
            }
        }).collect()
    }
}

/// `$1` stops: returns the text without markers and the byte offset of the first occurrence of each stop, in order.
pub fn expand_snippet(body: &str) -> (String, Vec<usize>) {
    let mut out = String::new();
    let mut stops: Vec<(u32, usize)> = vec![];
    let mut it = body.chars().peekable();
    while let Some(c) = it.next() {
        if c == '$' && it.peek().is_some_and(|d| d.is_ascii_digit()) {
            let n = it.next().unwrap().to_digit(10).unwrap();
            if !stops.iter().any(|s| s.0 == n) { stops.push((n, out.len())) }
        } else { out.push(c) }
    }
    stops.sort();
    (out, stops.into_iter().map(|s| s.1).collect())
}

//! Statement analysis: which tables are in scope (FROM/JOIN anywhere in the statement, even below the caret), aliases, CTEs, caret context.
use super::lex::{Tk, Token};
use super::{Schema, KEYWORDS};

pub const NON_ALIAS: &[&str] = &["on", "where", "join", "left", "right", "inner", "outer", "full", "cross", "natural", "group", "order", "having", "limit", "offset", "union", "except", "intersect", "using", "window", "qualify", "select", "from", "as", "pivot", "unpivot", "tablesample", "asof", "positional", "semi", "anti", "lateral", "returning"];

#[derive(Clone, Debug)]
pub struct InScope { pub name: String, pub alias: Option<String>, /// index in `Schema::tables`, None = unknown table or CTE
    pub table: Option<usize>, pub tok: usize }
impl InScope { pub fn refname(&self) -> &str { self.alias.as_deref().unwrap_or(&self.name) } }

#[derive(Default, Debug)]
pub struct Scope {
    pub tables: Vec<InScope>,
    pub ctes: Vec<String>,
    /// `AS name` of the select list (not table aliases)
    pub select_aliases: Vec<String>,
    /// FROM/JOIN targets that are neither a schema table nor a CTE: (token index, name)
    pub unknown: Vec<(usize, String)>,
}

fn is_ref_start(t: &Token) -> bool { matches!(t.kind, Tk::Word | Tk::Quoted) }

pub fn analyze(text: &str, toks: &[Token], schema: &Schema) -> Scope {
    let mut sc = Scope::default();
    let sig: Vec<usize> = (0..toks.len()).filter(|&i| !matches!(toks[i].kind, Tk::LineComment | Tk::BlockComment)).collect();
    let kw = |k: usize, w: &str| toks[k].is_kw(text, w);
    // CTE names: `name AS (`
    for w in sig.windows(3) {
        if is_ref_start(&toks[w[0]]) && kw(w[1], "as") && toks[w[2]].is_punct(text, "(") && !kw(w[0], "as") {
            if let Some(n) = toks[w[0]].ident(text) { sc.ctes.push(n) }
        }
    }
    let mut table_alias_toks = std::collections::HashSet::new();
    let mut p = 0;
    while p < sig.len() {
        let i = sig[p];
        if kw(i, "from") || kw(i, "join") {
            let mut q = p + 1;
            loop {
                // one table reference at sig[q]
                let Some(&t) = sig.get(q) else { break };
                if !is_ref_start(&toks[t]) { break }
                let Some(name) = toks[t].ident(text) else { break };
                if toks[t].kind == Tk::Word && NON_ALIAS.contains(&name.to_lowercase().as_str()) { break }
                // schema.table / function call: skip (read_csv(...), a.b)
                if sig.get(q + 1).is_some_and(|&n| toks[n].is_punct(text, "(")) { break }
                let mut alias = None;
                let mut nq = q + 1;
                if sig.get(nq).is_some_and(|&n| kw(n, "as")) { nq += 1 }
                if let Some(&a) = sig.get(nq) {
                    if is_ref_start(&toks[a]) && !(toks[a].kind == Tk::Word && NON_ALIAS.contains(&toks[a].text(text).to_lowercase().as_str())) {
                        alias = toks[a].ident(text);
                        table_alias_toks.insert(a);
                        nq += 1;
                    }
                }
                let tidx = schema.find(&name);
                if tidx.is_none() && !sc.ctes.iter().any(|c| c.eq_ignore_ascii_case(&name)) { sc.unknown.push((t, name.clone())) }
                sc.tables.push(InScope { name, alias, table: tidx, tok: t });
                // `FROM a, b`
                if kw(i, "from") && sig.get(nq).is_some_and(|&n| toks[n].is_punct(text, ",")) { q = nq + 1; continue }
                break;
            }
        }
        p += 1;
    }
    for w in sig.windows(2) {
        if kw(w[0], "as") && is_ref_start(&toks[w[1]]) && !table_alias_toks.contains(&w[1]) {
            if let Some(n) = toks[w[1]].ident(text) { if !sc.ctes.contains(&n) && !sc.select_aliases.contains(&n) { sc.select_aliases.push(n) } }
        }
    }
    sc
}

pub fn is_keyword(w: &str) -> bool { KEYWORDS.iter().any(|k| k.eq_ignore_ascii_case(w)) }

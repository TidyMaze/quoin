//! Inline diagnostics before running (the engine stays the authority: a diagnostic never blocks Run).
//! Conservative: a statement with a sub-select, or a FROM that is not a known table, gets no column diagnostics (no false alarms).
use super::lex::{lex, Tk, Token};
use super::scope::{analyze, is_keyword};
use super::{edit_distance, fuzzy, Cat, Engine};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Severity { Error, Warning }

#[derive(Clone, Debug, PartialEq)]
pub struct Diagnostic {
    pub start: usize,
    pub end: usize,
    pub severity: Severity,
    /// stable key for the UI (i18n): unknown_table, invalid_table, unknown_column, ambiguous_column, type_mismatch, agg_type
    pub code: &'static str,
    /// French message (UI language)
    pub message: String,
    /// quick fix (Alt+Enter): replacement text for start..end
    pub fix: Option<String>,
}

/// Closest candidate: Damerau distance <= 2, else a unique-ish subsequence match (`ctry` -> `country`). Earlier candidates win ties.
pub fn did_you_mean<'a>(word: &str, cands: impl Iterator<Item = &'a str> + Clone) -> Option<String> {
    let best = cands.clone().map(|c| (edit_distance(word, c), c)).filter(|(d, _)| *d <= 2 && *d < word.chars().count().max(2)).min_by_key(|(d, _)| *d);
    if let Some((_, c)) = best { return Some(c.to_string()) }
    if word.chars().count() < 3 { return None }
    cands.filter(|c| fuzzy(word, c, true).is_some()).min_by_key(|c| c.len()).map(str::to_string)
}

impl Engine {
    pub fn diagnose(&self, text: &str) -> Vec<Diagnostic> {
        let toks = lex(text);
        let mut out = vec![];
        let mut s = 0;
        while s <= toks.len() {
            let e = (s..toks.len()).find(|&i| toks[i].is_punct(text, ";")).unwrap_or(toks.len());
            self.diagnose_stmt(text, &toks[s..e], &mut out);
            s = e + 1;
        }
        out
    }

    fn diagnose_stmt(&self, text: &str, stmt: &[Token], out: &mut Vec<Diagnostic>) {
        let sig: Vec<&Token> = stmt.iter().filter(|t| !matches!(t.kind, Tk::LineComment | Tk::BlockComment)).collect();
        if sig.is_empty() { return }
        let stmt_sig: Vec<Token> = sig.iter().map(|t| **t).collect();
        let scope = analyze(text, &stmt_sig, &self.schema);
        let toks = &stmt_sig[..];
        // tables
        for (ti, name) in &scope.unknown {
            let t = &toks[*ti];
            let fix = did_you_mean(name, self.schema.tables.iter().map(|t| t.name.as_str()));
            let message = match &fix { Some(f) => lm(format!("Unknown table \"{name}\". Did you mean \"{f}\"?"), format!("Table inconnue « {name} ». Vouliez-vous dire « {f} » ?")), None => lm(format!("Unknown table \"{name}\"."), format!("Table inconnue « {name} ».")), };
            out.push(Diagnostic { start: t.start, end: t.end, severity: Severity::Error, code: "unknown_table", message, fix });
        }
        for s in &scope.tables {
            if let Some(ti) = s.table { if let Some(r) = &self.schema.tables[ti].invalid {
                let t = &toks[s.tok];
                out.push(Diagnostic { start: t.start, end: t.end, severity: Severity::Error, code: "invalid_table", message: lm(format!("\"{}\" has {r} in strict mode · Repair", s.name), format!("« {} » a {r} en mode strict · Réparer", s.name)), fix: None });
            } }
        }
        let n_select = toks.iter().filter(|t| t.is_kw(text, "select")).count();
        let judge = n_select <= 1 && !scope.tables.is_empty() && scope.tables.iter().all(|s| s.table.is_some_and(|t| self.schema.tables[t].invalid.is_none()));
        if !judge { return }
        let in_scope: Vec<usize> = scope.tables.iter().filter_map(|s| s.table).collect();
        let mut clause = String::new();
        for (i, t) in toks.iter().enumerate() {
            if t.kind == Tk::Word {
                let w = t.text(text).to_ascii_lowercase();
                if matches!(w.as_str(), "select" | "from" | "where" | "group" | "order" | "having" | "on" | "join" | "limit" | "using" | "qualify" | "union") { clause = w; }
            }
            if !matches!(t.kind, Tk::Word | Tk::Quoted) || matches!(clause.as_str(), "from" | "join" | "limit" | "using" | "union") { continue }
            let Some(name) = t.ident(text) else { continue };
            let next = toks.get(i + 1);
            let prev = i.checked_sub(1).map(|p| &toks[p]);
            if t.kind == Tk::Word && is_keyword(&name) { continue }
            if next.is_some_and(|n| n.is_punct(text, "(")) { continue } // function call
            if next.is_some_and(|n| n.kind == Tk::Str) { continue } // typed literal: DATE '2020-01-01'
            if prev.is_some_and(|p| p.is_punct(text, "::") || p.is_kw(text, "as") || p.is_kw(text, "interval")) { continue }
            if next.is_some_and(|n| n.is_punct(text, ".")) { // qualifier
                if !scope.tables.iter().any(|s| s.refname().eq_ignore_ascii_case(&name) || s.name.eq_ignore_ascii_case(&name)) {
                    let fix = did_you_mean(&name, scope.tables.iter().map(|s| s.refname()));
                    let message = match &fix { Some(f) => lm(format!("Unknown table or alias \"{name}\". Did you mean \"{f}\"?"), format!("Table ou alias inconnu « {name} ». Vouliez-vous dire « {f} » ?")), None => lm(format!("Unknown table or alias \"{name}\"."), format!("Table ou alias inconnu « {name} ».")), };
                    out.push(Diagnostic { start: t.start, end: t.end, severity: Severity::Error, code: "unknown_table", message, fix });
                }
                continue;
            }
            if prev.is_some_and(|p| p.is_punct(text, ".")) { // qualified column
                let q = i.checked_sub(2).and_then(|k| toks[k].ident(text));
                if let Some(ti) = q.and_then(|q| scope.tables.iter().find(|s| s.refname().eq_ignore_ascii_case(&q) || s.name.eq_ignore_ascii_case(&q))).and_then(|s| s.table) {
                    let tb = &self.schema.tables[ti];
                    if tb.col(&name).is_none() {
                        let fix = did_you_mean(&name, tb.columns.iter().map(|c| c.name.as_str()));
                        let message = match &fix { Some(f) => lm(format!("Unknown column \"{name}\". Did you mean \"{f}\"?"), format!("Colonne inconnue « {name} ». Vouliez-vous dire « {f} » ?")), None => lm(format!("Unknown column \"{name}\"."), format!("Colonne inconnue « {name} ».")), };
                        out.push(Diagnostic { start: t.start, end: t.end, severity: Severity::Error, code: "unknown_column", message, fix });
                    }
                }
                continue;
            }
            if scope.tables.iter().any(|s| s.refname().eq_ignore_ascii_case(&name)) { continue }
            if scope.select_aliases.iter().any(|a| a.eq_ignore_ascii_case(&name)) { continue }
            if t.kind == Tk::Word && (self.catalog.get(&name).is_some() || matches!(name.to_ascii_lowercase().as_str(), "current_date" | "current_time" | "current_timestamp" | "localtime" | "localtimestamp" | "current_user" | "nan" | "infinity")) { continue } // current_date, now...
            let holders: Vec<&str> = scope.tables.iter().filter(|s| s.table.is_some_and(|t| self.schema.tables[t].col(&name).is_some())).map(|s| s.refname()).collect();
            if holders.len() >= 2 {
                out.push(Diagnostic { start: t.start, end: t.end, severity: Severity::Error, code: "ambiguous_column", message: { let hs: Vec<String> = holders.iter().map(|h| format!("{h}.")).collect(); lm(format!("Ambiguous column: prefix with {}", hs.join(" or ")), format!("Colonne ambiguë: préfixer par {}", hs.join(" ou "))) }, fix: None });
            } else if holders.is_empty() {
                let fix = did_you_mean(&name, in_scope.iter().flat_map(|&ti| self.schema.tables[ti].columns.iter().map(|c| c.name.as_str())));
                let message = match &fix { Some(f) => lm(format!("Unknown column \"{name}\". Did you mean \"{f}\"?"), format!("Colonne inconnue « {name} ». Vouliez-vous dire « {f} » ?")), None => lm(format!("Unknown column \"{name}\"."), format!("Colonne inconnue « {name} ».")), };
                out.push(Diagnostic { start: t.start, end: t.end, severity: Severity::Error, code: "unknown_column", message, fix });
            }
        }
        // type mismatches
        let col_of = |i: usize| -> Option<(String, quoin_core::ColType)> {
            let name = toks.get(i)?.ident(text)?;
            if i >= 1 && toks[i - 1].is_punct(text, ".") { return None }
            for s in &scope.tables { if let Some(ti) = s.table { if let Some(c) = self.schema.tables[ti].col(&name) { return Some((name, self.schema.tables[ti].columns[c].ty)) } } }
            None
        };
        for i in 0..toks.len() {
            // col OP 'text'
            if matches!(toks[i].kind, Tk::Word | Tk::Quoted) && i + 2 < toks.len() && toks[i + 1].kind == Tk::Punct && matches!(toks[i + 1].text(text), "=" | "<>" | "<" | "<=" | ">" | ">=") && toks[i + 2].kind == Tk::Str {
                if let Some((n, ty)) = col_of(i) {
                    let lit = toks[i + 2].text(text);
                    let body = lit.trim_matches('\'');
                    if Cat::of_col(ty) == Cat::Num && body.parse::<f64>().is_err() {
                        out.push(Diagnostic { start: toks[i].start, end: toks[i + 2].end, severity: Severity::Warning, code: "type_mismatch",
                            message: { let ty = match ty { quoin_core::ColType::Int => "Int", _ => "Float" }; lm(format!("{n} is numeric ({ty}); {lit} is text."), format!("{n} est numérique ({ty}); {lit} est du texte.")) }, fix: None });
                    }
                }
            }
            // sum(text column)
            if toks[i].kind == Tk::Word && i + 3 < toks.len() && toks[i + 1].is_punct(text, "(") && toks[i + 3].is_punct(text, ")") && matches!(toks[i].text(text).to_ascii_lowercase().as_str(), "sum" | "avg" | "stddev" | "median" | "var_samp" | "var_pop" | "stddev_pop" | "stddev_samp") {
                if let Some((n, ty)) = col_of(i + 2) {
                    if Cat::of_col(ty) == Cat::Text {
                        out.push(Diagnostic { start: toks[i].start, end: toks[i + 3].end, severity: Severity::Warning, code: "agg_type", message: { let f = toks[i].text(text).to_ascii_lowercase(); lm(format!("{f} expects a number, {n} is text."), format!("{f} attend un nombre, {n} est du texte.")) }, fix: None });
                    }
                }
            }
        }
    }
}

/// A diagnostic text in the current language: `en` by default, `fr` when the interface is French (ADR 0031).
fn lm(en: String, fr: String) -> String { if quoin_core::lang::lang() == quoin_core::lang::Lang::Fr { fr } else { en } }

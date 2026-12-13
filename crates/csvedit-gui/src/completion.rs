//! Shared completion popup state machine (SQL editor and cell editor). Rendering-free.
//! Rules: never auto-applied (`accept` returns an `Edit`, the caller applies it), asynchronous (typing never waits on a source),
//! stale results are dropped, ghost text is only offered when the selected item extends what was typed.
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CandKind { Value, Column, Function, Keyword, Table, Snippet }

#[derive(Clone, Debug, PartialEq)]
pub struct Candidate { pub label: String, pub insert: String, pub kind: CandKind, pub detail: String,
    /// Byte range this candidate replaces when the source knows better than the word heuristic (SQL: quoted identifiers, `a.b`).
    pub replace: Option<(usize, usize)> }
impl Candidate {
    pub fn new(s: &str, kind: CandKind) -> Candidate { Candidate { label: s.to_string(), insert: s.to_string(), kind, detail: String::new(), replace: None } }
}

#[derive(Clone, Debug)]
pub struct CompletionCtx { pub text: String, pub cursor: usize, pub column: Option<usize> }
impl CompletionCtx {
    pub fn token_range(&self) -> (usize, usize) {
        let end = self.cursor.min(self.text.len());
        let start = self.text[..end].char_indices().rev().take_while(|(_, c)| c.is_alphanumeric() || *c == '_' || *c == '.').last().map_or(end, |(i, _)| i);
        (start, end)
    }
    pub fn token(&self) -> &str { let (a, b) = self.token_range(); &self.text[a..b] }
}

/// Anything that can propose completions: the SQL engine (csvedit-query), column values (core stats), tests.
pub trait CompletionSource: Send + Sync {
    fn complete(&self, ctx: &CompletionCtx) -> Vec<Candidate>;
}

#[derive(Debug, PartialEq, Eq)]
pub struct Edit { pub start: usize, pub end: usize, pub text: String }
impl Edit { pub fn apply(&self, s: &str) -> String { format!("{}{}{}", &s[..self.start], self.text, &s[self.end..]) } }

pub struct Completion {
    source: Arc<dyn CompletionSource>,
    gen_: u64,
    rx: Option<Receiver<(u64, Vec<Candidate>)>>,
    items: Vec<Candidate>,
    sel: usize,
    ctx: Option<CompletionCtx>,
}
impl Completion {
    pub fn new(source: Arc<dyn CompletionSource>) -> Completion { Completion { source, gen_: 0, rx: None, items: vec![], sel: 0, ctx: None } }
    /// Ask for candidates at `cursor` (byte offset). Returns at once; `poll` delivers the result.
    pub fn request(&mut self, text: &str, cursor: usize, column: Option<usize>) {
        self.gen_ += 1;
        let ctx = CompletionCtx { text: text.to_string(), cursor, column };
        self.ctx = Some(ctx.clone());
        let (tx, rx) = channel();
        let (src, g) = (self.source.clone(), self.gen_);
        std::thread::spawn(move || { let r = src.complete(&ctx); let _ = tx.send((g, r)); });
        self.rx = Some(rx);
    }
    pub fn is_pending(&self) -> bool { self.rx.is_some() }
    /// Collect a finished request; results of an older request are dropped. True if the list changed.
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.rx else { return false };
        match rx.try_recv() {
            Ok((g, items)) => {
                if g == self.gen_ { self.items = items; self.sel = 0; self.rx = None; true } else { false }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => false,
            Err(_) => { self.rx = None; false }
        }
    }
    pub fn items(&self) -> &[Candidate] { &self.items }
    pub fn selected(&self) -> usize { self.sel }
    pub fn next(&mut self) { if !self.items.is_empty() { self.sel = (self.sel + 1) % self.items.len() } }
    pub fn prev(&mut self) { if !self.items.is_empty() { self.sel = (self.sel + self.items.len() - 1) % self.items.len() } }
    pub fn select_by_insert(&mut self, s: &str) { if let Some(i) = self.items.iter().position(|c| c.insert == s) { self.sel = i } }
    pub fn dismiss(&mut self) { self.gen_ += 1; self.rx = None; self.items.clear(); self.sel = 0; self.ctx = None }
    /// Grey text to show after the cursor: the rest of the selected item, only when it starts with the typed token.
    pub fn ghost(&self) -> Option<String> {
        let (c, item) = (self.ctx.as_ref()?, self.items.get(self.sel)?);
        let tok = c.token();
        if tok.is_empty() || item.insert.len() <= tok.len() { return None }
        if item.insert.to_lowercase().starts_with(&tok.to_lowercase()) && item.insert.is_char_boundary(tok.len()) { Some(item.insert[tok.len()..].to_string()) } else { None }
    }
    /// The edit that accepting the selected item means. Closes the popup; the caller applies the edit.
    pub fn accept(&mut self) -> Option<Edit> {
        let (c, item) = (self.ctx.clone()?, self.items.get(self.sel)?.clone());
        let (start, end) = item.replace.unwrap_or_else(|| c.token_range());
        self.dismiss();
        Some(Edit { start, end, text: item.insert })
    }
}

/// Cell-value completion from the values already present in a column: frequency first, then alphabetical; at most 8.
pub struct ColumnValuesSource { ranked: Vec<(String, usize)>, total: usize }
impl ColumnValuesSource {
    pub fn new(values: Vec<String>) -> ColumnValuesSource {
        let mut m: HashMap<String, usize> = HashMap::new();
        let mut total = 0;
        for v in values.into_iter().filter(|v| !v.is_empty()) { total += 1; *m.entry(v).or_default() += 1 }
        let mut ranked: Vec<(String, usize)> = m.into_iter().collect();
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        ColumnValuesSource { ranked, total }
    }
    /// Mostly-distinct columns (ids, timestamps) give noise, not help: the popup stays closed (design/grid.md §4).
    pub fn is_mostly_distinct(&self) -> bool { self.total >= 20 && self.ranked.len() * 2 > self.total }
}
impl CompletionSource for ColumnValuesSource {
    fn complete(&self, ctx: &CompletionCtx) -> Vec<Candidate> {
        if self.is_mostly_distinct() { return vec![] }
        let tok = ctx.text[..ctx.cursor.min(ctx.text.len())].to_lowercase();
        self.ranked.iter().filter(|(v, _)| v.to_lowercase().starts_with(&tok) && v.to_lowercase() != tok).take(8)
            .map(|(v, n)| Candidate { label: v.clone(), insert: v.clone(), kind: CandKind::Value, detail: format!("{n}"), replace: None }).collect()
    }
}

use crate::table::{Cell, Row, Span};
use crate::types::*;
use memchr::{memchr, memchr2, memchr3};

pub(crate) struct Parsed { pub rows: Vec<Row>, pub tail: Option<Span> }

/// Scan a quoted region whose opening quote is before `j`. Returns the index just after the closing quote, or None if unterminated.
pub(crate) fn scan_quoted(src: &[u8], mut j: usize, q: u8, bs: bool) -> Option<usize> {
    let n = src.len();
    loop {
        let found = if bs { memchr2(q, b'\\', &src[j..]) } else { memchr(q, &src[j..]) };
        let p = j + found?;
        if src[p] == q {
            if p + 1 < n && src[p + 1] == q { j = p + 2 } else { return Some(p + 1) }
        } else {
            j = p + 2;
            if j >= n { return None }
        }
    }
}

pub(crate) fn line_end(src: &[u8], i: usize) -> usize {
    match memchr2(b'\n', b'\r', &src[i..]) {
        None => src.len(),
        Some(k) => { let p = i + k; if src[p] == b'\r' && src.get(p + 1) == Some(&b'\n') { p + 2 } else { p + 1 } }
    }
}

/// Quote state of a parsed cell: not quoted, quoted and closed (index just after the closing quote), or never closed.
#[derive(Clone, Copy)]
pub(crate) enum Q { Plain, Closed(usize), Open }

/// Receives the pieces of one row. `cell` returns false to stop the scan early (the row's end is then not computed).
pub(crate) trait Sink {
    fn pre(&mut self, _s: Option<Span>) {}
    fn cell(&mut self, start: usize, end: usize, q: Q) -> bool;
}
pub(crate) struct RowEnd { pub next: usize, pub eol: Eol }
pub(crate) enum Next { Row(RowEnd), Tail(Option<Span>) }

impl Sink for Row {
    fn pre(&mut self, s: Option<Span>) { self.pre = s }
    fn cell(&mut self, start: usize, end: usize, _q: Q) -> bool { self.cells.push(Cell::span(start, end - start)); true }
}

/// Parse the row starting at `i` (comment lines before it are its `pre`). `Tail` = only comment lines (or nothing) up to EOF.
pub(crate) fn parse_row_with<S: Sink>(src: &[u8], d: &Dialect, bs: bool, mut i: usize, sink: &mut S) -> Next {
    let n = src.len();
    let mut pre: Option<Span> = None;
    loop {
        if i >= n { return Next::Tail(pre) }
        if let Some(c) = d.comment
            && src[i] == c {
                let end = line_end(src, i);
                pre = Some(match pre { Some((s, _)) => (s, end - s), None => (i, end - i) });
                i = end;
                continue;
            }
        break;
    }
    sink.pre(pre);
    loop {
        let start = i;
        let mut j = i;
        let mut q = Q::Plain;
        if let Some(qc) = d.quote
            && j < n && src[j] == qc {
                match scan_quoted(src, j + 1, qc, bs) { Some(e) => { j = e; q = Q::Closed(e) } None => { j = n; q = Q::Open } }
            }
        let (end, term) = match memchr3(d.delim, b'\n', b'\r', &src[j..]) {
            None => (n, 0u8),
            Some(k) => (j + k, src[j + k]),
        };
        if !sink.cell(start, end, q) { return Next::Row(RowEnd { next: end, eol: Eol::None }) }
        if end == n { return Next::Row(RowEnd { next: n, eol: Eol::None }) }
        if term == d.delim { i = end + 1; continue }
        return Next::Row(if term == b'\n' { RowEnd { next: end + 1, eol: Eol::Lf } }
            else if src.get(end + 1) == Some(&b'\n') { RowEnd { next: end + 2, eol: Eol::CrLf } }
            else { RowEnd { next: end + 1, eol: Eol::Cr } });
    }
}

pub(crate) fn parse(src: &[u8], d: &Dialect, max_rows: usize) -> Parsed {
    let n = src.len();
    let bs = d.backslash && d.quote.is_some();
    let mut rows: Vec<Row> = Vec::new();
    let mut i = 0;
    let mut hint = 8;
    let mut tail = None;
    while i < n && rows.len() < max_rows {
        let mut row = Row { cells: Vec::with_capacity(hint), eol: Eol::None, pre: None };
        match parse_row_with(src, d, bs, i, &mut row) {
            Next::Row(e) => { row.eol = e.eol; i = e.next; hint = row.cells.len(); rows.push(row) }
            Next::Tail(p) => { tail = p; break }
        }
    }
    Parsed { rows, tail }
}

/// Sniff the most plausible delimiter from a sample (never used silently in strict mode).
pub(crate) fn sniff(src: &[u8]) -> u8 {
    let mut end = src.len().min(64 * 1024);
    if end < src.len() && let Some(p) = src[..end].iter().rposition(|&b| b == b'\n') { end = p + 1 }
    let sample = &src[..end];
    let mut best = (0usize, 0usize, b',');
    for &c in b",\t;|" {
        let d = Dialect { delim: c, quote: Some(b'"'), backslash: false, tsv_escapes: false, comment: None, header: true, always_quote: false };
        let p = parse(sample, &d, 200);
        let mut counts = std::collections::HashMap::new();
        for r in &p.rows { *counts.entry(r.cells.len()).or_insert(0usize) += 1 }
        if let Some((&m, &f)) = counts.iter().max_by_key(|&(m, f)| (*f, *m))
            && m >= 2 && (f, m) > (best.0, best.1) { best = (f, m, c) }
    }
    best.2
}

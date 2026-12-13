//! Lazy, parallel row index. Rows are byte ranges into the text (`starts`: 4 bytes per row); cells are re-scanned on demand.
//!
//! Chunking: the text is cut at nominal offsets `e_k`. Chunk k is parsed from a *speculated* row start (hypothesis A: the first
//! line break at or after `e_k` ends a record; hypothesis B, tried only where the A chain breaks: `e_k` is inside a quoted field).
//! A sequential walk accepts a chunk only if its start equals the true end of the previous one, else it re-parses that chunk
//! from the true boundary. Every accepted chunk therefore starts at a verified record boundary: the result is identical to a
//! sequential parse whatever the quoting looks like (stray quotes, unterminated, CRLF inside quotes, backslash escapes, comments).
use crate::parse::{Next, Q, Sink, line_end, parse_row_with, scan_quoted};
use crate::table::{Row, Span, unquote};
use crate::types::*;
use crate::validate::{ErrorKind, Locator, ParseError};
use memchr::{memchr, memchr3};
use rayon::prelude::*;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

pub(crate) const CAP: usize = 1000;
pub(crate) const KCP: usize = 1024;
pub(crate) const CHUNK: usize = 1 << 20;
pub(crate) const HEAD: usize = 256 << 10;

/// Sparse row index: `cps[i]` = byte offset (in the text, 64-bit) of row `i * k` (rows include their leading comment lines).
/// Row `r` = checkpoint `r / k` + a short quote-aware scan of at most `k - 1` rows: ~8 bytes per `k` rows (1 MB for 150 M rows).
#[derive(Default)]
pub(crate) struct Index {
    pub cps: Vec<u64>,
    pub nrows: usize,
    /// Widest row of the file itself (overlay rows may be wider).
    pub ncols: usize,
    pub k: usize,
    pub rows_end: usize,
    pub eol_counts: [usize; 3],
    pub comments: usize,
    pub complete: bool,
    pub bytes_done: usize,
}

struct QErr { row: u32, field: u32, off: usize, kind: ErrorKind }

pub(crate) struct ChunkRes {
    start: usize,
    end: usize,
    rows_end: usize,
    starts: Vec<u32>,
    count_runs: Vec<(u32, u32)>,
    eol_runs: Vec<(u32, Eol)>,
    qerrs: Vec<QErr>,
    qtotal: usize,
    ncols: usize,
    comments: usize,
    tail: Option<Span>,
}

fn count_lines(src: &[u8], s: Span) -> usize {
    let sl = &src[s.0..s.0 + s.1];
    let (mut n, mut i) = (0, 0);
    while i < sl.len() { n += 1; i += line_end(&sl[i..], 0) }
    n
}

pub(crate) fn quote_msg(k: &ErrorKind) -> &'static str {
    match k {
        ErrorKind::UnterminatedQuote => "quoted field is never closed",
        ErrorKind::TextAfterQuote => "text after closing quote",
        _ => "quote inside an unquoted field",
    }
}

struct Scan<'a> { src: &'a [u8], q: Option<u8>, allow: Allow, nc: usize, row: u32, qerrs: Vec<QErr>, qtotal: usize, comments: usize }
impl Sink for Scan<'_> {
    fn pre(&mut self, s: Option<Span>) { if let Some(s) = s { self.comments += count_lines(self.src, s) } }
    #[inline]
    fn cell(&mut self, start: usize, end: usize, q: Q) -> bool {
        let ci = self.nc;
        self.nc += 1;
        let Some(qc) = self.q else { return true };
        let issue = match q {
            Q::Open => Some((ErrorKind::UnterminatedQuote, start)),
            Q::Closed(e) if e < end => Some((ErrorKind::TextAfterQuote, e)),
            Q::Closed(_) => None,
            Q::Plain => memchr(qc, &self.src[start..end]).map(|k| (ErrorKind::StrayQuote, start + k)),
        };
        if let Some((kind, off)) = issue {
            let a = &self.allow;
            let allowed = match kind { ErrorKind::UnterminatedQuote => a.unterminated, ErrorKind::TextAfterQuote => a.text_after_quote, _ => a.stray_quotes };
            if !allowed {
                self.qtotal += 1;
                if self.qerrs.len() < CAP { self.qerrs.push(QErr { row: self.row, field: ci as u32, off, kind }) }
            }
        }
        true
    }
}

/// Parse every row that starts in `[s, bound)` (a row that starts before `bound` is parsed whole).
pub(crate) fn parse_chunk(src: &[u8], d: &Dialect, allow: Allow, s: usize, bound: usize) -> ChunkRes {
    let n = src.len();
    let bs = d.backslash && d.quote.is_some();
    let mut sink = Scan { src, q: d.quote, allow, nc: 0, row: 0, qerrs: vec![], qtotal: 0, comments: 0 };
    let mut starts: Vec<u32> = Vec::with_capacity(((bound.min(n)).saturating_sub(s) / 48).min(1 << 20));
    let (mut count_runs, mut eol_runs) = (vec![], vec![]);
    let (mut last_nc, mut last_eol) = (u32::MAX, None::<Eol>);
    let (mut ncols, mut tail) = (0usize, None);
    let mut pos = s;
    let mut rows_end = s;
    while pos < bound && pos < n {
        sink.nc = 0;
        sink.row = starts.len() as u32;
        match parse_row_with(src, d, bs, pos, &mut sink) {
            Next::Row(e) => {
                let r = starts.len() as u32;
                starts.push((pos - s) as u32);
                if sink.nc as u32 != last_nc { last_nc = sink.nc as u32; count_runs.push((r, last_nc)) }
                if last_eol != Some(e.eol) { last_eol = Some(e.eol); eol_runs.push((r, e.eol)) }
                ncols = ncols.max(sink.nc);
                pos = e.next;
                rows_end = pos;
            }
            Next::Tail(p) => { tail = p; pos = n; break }
        }
    }
    ChunkRes { start: s, end: pos, rows_end, starts, count_runs, eol_runs, qerrs: sink.qerrs, qtotal: sink.qtotal, ncols, comments: sink.comments, tail }
}

/// Hypothesis A: first record start at or after `e`, assuming no quoted field spans it.
fn start_a(src: &[u8], e: usize) -> usize {
    if e == 0 { return 0 }
    if e >= src.len() { return src.len() }
    line_end(src, e - 1)
}

/// Hypothesis B: `e` lies inside a quoted field; first record start after that field's row ends.
fn start_b(src: &[u8], d: &Dialect, e: usize) -> Option<usize> {
    let qc = d.quote?;
    let n = src.len();
    if e >= n { return None }
    let bs = d.backslash;
    let mut i = match scan_quoted(src, e, qc, bs) { Some(x) => x, None => return Some(n) };
    loop {
        match memchr3(d.delim, b'\n', b'\r', &src[i..]) {
            None => return Some(n),
            Some(k) => {
                let p = i + k;
                if src[p] != d.delim { return Some(if src[p] == b'\r' && src.get(p + 1) == Some(&b'\n') { p + 2 } else { p + 1 }) }
                i = p + 1;
                if i < n && src[i] == qc { match scan_quoted(src, i + 1, qc, bs) { Some(x) => i = x, None => return Some(n) } }
            }
        }
    }
}

/// Everything a poll applies to the table.
#[derive(Default)]
pub(crate) struct Delta {
    pub cps: Vec<u64>,
    pub nrows: usize,
    pub rows_end: usize,
    pub errors: Vec<ParseError>,
    pub error_total: usize,
    pub ncols: usize,
    pub eol_counts: [usize; 3],
    pub comments: usize,
    pub end: usize,
    pub done: Option<Final>,
    pub invalid: bool,
}
pub(crate) struct Final { pub default_eol: Eol, pub final_eol: Eol, pub tail: Option<Span> }

/// Sequential state of the merge: global row numbering, expected field count, first line ending, error cap.
pub(crate) struct Agg {
    d: Dialect,
    allow: Allow,
    base: usize,
    nrows: usize,
    expected: usize,
    first_eol: Option<Eol>,
    raws_n: usize,
    counts: [usize; 3],
    last_eol: Eol,
    loc: Locator,
    k: usize,
    rows_end: usize,
    pub pos: usize,
    tail: Option<Span>,
    comments: usize,
}

struct Cand { row: usize, class: u8, off: usize, kind: ErrorKind, field: Option<usize>, msg: String }

fn first_cell_start(src: &[u8], d: &Dialect, mut i: usize) -> usize {
    while let Some(c) = d.comment && i < src.len() && src[i] == c { i = line_end(src, i) }
    i
}

impl Agg {
    pub fn new(d: &Dialect, allow: Allow, base: usize, k: usize) -> Agg {
        Agg { d: d.clone(), allow, base, nrows: 0, expected: 0, first_eol: None, raws_n: 0, counts: [0; 3], last_eol: Eol::None, loc: Locator::default(), k: k.max(1), rows_end: 0, pos: 0, tail: None, comments: 0 }
    }

    fn merge(&mut self, src: &[u8], res: ChunkRes, out: &mut Delta) {
        let (r0, nr) = (self.nrows, res.starts.len());
        let rs = |lr: usize| res.start + res.starts[lr] as usize;
        let a = self.allow;
        let cap_left = CAP.saturating_sub(self.raws_n);
        let mut cands: Vec<Cand> = vec![];
        let mut total = res.qtotal;
        for q in res.qerrs.iter().take(cap_left) {
            cands.push(Cand { row: r0 + q.row as usize, class: 0, off: q.off, kind: q.kind.clone(), field: Some(q.field as usize), msg: quote_msg(&q.kind).into() });
        }
        if nr > 0 && r0 == 0 { self.expected = res.count_runs[0].1 as usize }
        if !a.ragged {
            let mut gen_n = 0;
            for (i, &(lo, cnt)) in res.count_runs.iter().enumerate() {
                let hi = res.count_runs.get(i + 1).map_or(nr, |x| x.0 as usize);
                let cnt = cnt as usize;
                if cnt == self.expected { continue }
                let mut lo = lo as usize;
                if r0 + lo == 0 { lo = 1 }
                if lo >= hi { continue }
                total += hi - lo;
                for lr in lo..hi {
                    if gen_n >= cap_left { break }
                    gen_n += 1;
                    cands.push(Cand { row: r0 + lr, class: 1, off: first_cell_start(src, &self.d, rs(lr)), kind: ErrorKind::Ragged { expected: self.expected, found: cnt }, field: None,
                        msg: format!("row has {cnt} fields, expected {}", self.expected) });
                }
            }
        }
        if !a.mixed_eol {
            let mut gen_n = 0;
            for (i, &(lo, e)) in res.eol_runs.iter().enumerate() {
                if e == Eol::None { continue }
                if self.first_eol.is_none() { self.first_eol = Some(e) }
                let fe = self.first_eol.unwrap();
                if e == fe { continue }
                let hi = res.eol_runs.get(i + 1).map_or(nr, |x| x.0 as usize);
                let lo = lo as usize;
                total += hi - lo;
                for lr in lo..hi {
                    if gen_n >= cap_left { break }
                    gen_n += 1;
                    let row_end = if lr + 1 < nr { rs(lr + 1) } else { res.rows_end };
                    cands.push(Cand { row: r0 + lr, class: 2, off: row_end - e.as_str().len(), kind: ErrorKind::MixedEol, field: None,
                        msg: format!("line ending {} but file started with {}", e.name(), fe.name()) });
                }
            }
        }
        if r0 == 0 && nr > 0 && self.d.header && !a.header_names {
            let mut row = Row { cells: vec![], eol: Eol::None, pre: None };
            let bs = self.d.backslash && self.d.quote.is_some();
            parse_row_with(src, &self.d, bs, 0, &mut row);
            let mut seen: std::collections::HashMap<String, usize> = Default::default();
            for (ci, c) in row.cells.iter().enumerate() {
                let raw = std::str::from_utf8(&src[c.start()..c.start() + c.len()]).unwrap_or("");
                let name = unquote(raw, &self.d).into_owned();
                if name.is_empty() {
                    total += 1;
                    cands.push(Cand { row: 0, class: 3, off: c.start(), kind: ErrorKind::EmptyHeader, field: Some(ci), msg: format!("header field {} is empty", ci + 1) });
                } else if let Some(&prev) = seen.get(&name) {
                    total += 1;
                    cands.push(Cand { row: 0, class: 3, off: c.start(), kind: ErrorKind::DuplicateHeader, field: Some(ci), msg: format!("duplicate header name {name:?} (also field {})", prev + 1) });
                } else { seen.insert(name, ci); }
            }
        }
        cands.sort_by_key(|c| (c.row, c.class));
        cands.truncate(cap_left);
        self.raws_n += cands.len();
        cands.sort_by_key(|c| c.off);
        for c in cands {
            let (line, col) = self.loc.locate(src, c.off);
            out.errors.push(ParseError { kind: c.kind, line: Some(line), col: Some(col), offset: Some(c.off + self.base), row: Some(c.row), field: c.field, message: c.msg });
        }
        out.error_total += total;
        // bookkeeping
        for (i, &(lo, e)) in res.eol_runs.iter().enumerate() {
            let hi = res.eol_runs.get(i + 1).map_or(nr, |x| x.0 as usize);
            match e { Eol::Lf => self.counts[0] += hi - lo as usize, Eol::CrLf => self.counts[1] += hi - lo as usize, Eol::Cr => self.counts[2] += hi - lo as usize, Eol::None => {} }
        }
        if let Some(&(_, e)) = res.eol_runs.last() { self.last_eol = e }
        self.nrows += nr;
        self.comments += res.comments;
        if let Some(t) = res.tail { self.tail = Some(t); self.comments += count_lines(src, t) }
        let mut lr = (self.k - r0 % self.k) % self.k;
        while lr < nr { out.cps.push(rs(lr) as u64); lr += self.k }
        out.nrows += nr;
        if nr > 0 { self.rows_end = res.rows_end }
        out.rows_end = self.rows_end;
        out.ncols = out.ncols.max(res.ncols);
        out.comments = self.comments;
        out.end = res.end;
        self.pos = res.end;
    }

    fn finish(&mut self, out: &mut Delta) {
        let c = self.counts;
        let default_eol = if c[1] > c[0] && c[1] >= c[2] { Eol::CrLf } else if c[2] > c[0] { Eol::Cr } else { Eol::Lf };
        out.eol_counts = c;
        out.done = Some(Final { default_eol, final_eol: self.last_eol, tail: self.tail });
    }
}

fn utf8_ok(src: &[u8], lo: usize, hi: usize) -> bool {
    if hi <= lo { return true }
    let n = ((hi - lo) / (1 << 20)).clamp(1, 64);
    let mut cuts = vec![lo];
    for k in 1..n {
        let mut p = lo + (hi - lo) * k / n;
        while p < hi && src[p] & 0xC0 == 0x80 { p += 1 }
        if p > *cuts.last().unwrap() { cuts.push(p) }
    }
    cuts.push(hi);
    cuts.windows(2).collect::<Vec<_>>().par_iter().all(|w| std::str::from_utf8(&src[w[0]..w[1]]).is_ok())
}

/// Parse the first screen (non speculative). Returns the delta, or None if the range is not valid UTF-8.
pub(crate) fn run_head(src: &[u8], d: &Dialect, allow: Allow, agg: &mut Agg, bound: usize) -> Delta {
    let mut out = Delta::default();
    let res = parse_chunk(src, d, allow, 0, bound);
    if !utf8_ok(src, 0, res.end) { out.invalid = true; return out }
    agg.merge(src, res, &mut out);
    if agg.pos >= src.len() { agg.finish(&mut out) }
    out
}

/// Index the rest of the text in waves of speculative chunks; `emit` gets one delta per wave and returns false to stop.
pub(crate) struct Ctl<'a> { pub cancel: &'a AtomicBool, pub scanned: &'a AtomicUsize, pub release: &'a (dyn Fn(usize, usize) + Sync) }

pub(crate) fn run_rest(src: &[u8], agg: &mut Agg, chunk: usize, ctl: &Ctl, emit: &mut dyn FnMut(Delta) -> bool) {
    let (cancel, scanned) = (ctl.cancel, ctl.scanned);
    let n = src.len();
    let (d, allow) = (&agg.d.clone(), agg.allow);
    let wave = 2 * rayon::current_num_threads().max(1);
    while agg.pos < n {
        if cancel.load(Ordering::Relaxed) { return }
        let base = agg.pos;
        let k_max = (n - base).div_ceil(chunk).clamp(1, wave);
        let e = |k: usize| (base + k * chunk).min(n);
        let a: Vec<ChunkRes> = (0..k_max).into_par_iter().map(|k| {
            if k == 0 { parse_chunk(src, d, allow, base, e(1)) } else { parse_chunk(src, d, allow, start_a(src, e(k)), e(k + 1)) }
        }).collect();
        let broken: Vec<usize> = (1..k_max).filter(|&k| a[k].start != a[k - 1].end && start_b(src, d, e(k)).is_some_and(|b| b != a[k].start)).collect();
        let mut b: Vec<Option<ChunkRes>> = (0..k_max).map(|_| None).collect();
        if !broken.is_empty() {
            let done: Vec<(usize, ChunkRes)> = broken.par_iter().map(|&k| (k, parse_chunk(src, d, allow, start_b(src, d, e(k)).unwrap(), e(k + 1)))).collect();
            for (k, r) in done { b[k] = Some(r) }
        }
        let mut a: Vec<Option<ChunkRes>> = a.into_iter().map(Some).collect();
        let mut accepted: Vec<ChunkRes> = vec![];
        let mut pos = base;
        for k in 0..k_max {
            if pos >= e(k + 1) && k > 0 { continue }
            let pick = if k == 0 { a[0].take() }
                else if a[k].as_ref().is_some_and(|r| r.start == pos) { a[k].take() }
                else if b[k].as_ref().is_some_and(|r| r.start == pos) { b[k].take() }
                else { Some(parse_chunk(src, d, allow, pos, e(k + 1))) };
            let r = pick.unwrap();
            pos = r.end;
            accepted.push(r);
        }
        let mut out = Delta::default();
        if !utf8_ok(src, base, pos) { out.invalid = true; emit(out); return }
        for r in accepted { agg.merge(src, r, &mut out) }
        scanned.store(pos, Ordering::Relaxed);
        (ctl.release)(base, pos);
        if agg.pos >= n { agg.finish(&mut out) }
        if !emit(out) { return }
    }
}

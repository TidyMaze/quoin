//! Lazy, cancellable search. `Table::find_iter` yields matching cells one at a time in row-major order (data rows only), starting
//! strictly after (or before) `from`, wrapping around once, `from` itself last. Rows are scanned in blocks of 512 sequentially from
//! one checkpoint (file-backed tables never materialize anything and drop scanned pages as they go), so a hit near the start costs
//! microseconds on any file size, the caller can stop at any time (stop calling `next`, or set the cancel flag, or drive it with
//! `step(max_rows)` from a UI tick) and `progress()` says how far the scan went.
use crate::table::Table;
use regex::Regex;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug)]
pub struct FindOpts<'a> {
    /// Restrict to one column.
    pub col: Option<usize>,
    /// Start point (view coordinates); the search begins strictly after it (forward) or strictly before it (backward).
    pub from: (usize, usize),
    pub forward: bool,
    /// Wrap around the end (default true); the start cell itself is then the last candidate.
    pub wrap: bool,
    /// Search only these view rows (ascending), e.g. a filtered view. None = all data rows.
    pub rows: Option<&'a [usize]>,
}
impl Default for FindOpts<'_> { fn default() -> Self { FindOpts { col: None, from: (0, 0), forward: true, wrap: true, rows: None } } }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FindStep { Match(usize, usize), /// Scanned `max_rows` without a hit: call again.
    Pending, Done,
    /// The file changed on disk under the mapping: the scan stops (see `Table::disk_state`).
    DiskChanged }

/// One stretch of the scan: sequence positions `lo..hi`, visited ascending or descending, optionally limited to cells `c_lo..c_hi`.
#[derive(Clone, Copy, Debug)]
struct Seg { lo: usize, hi: usize, rev: bool, cells: Option<(usize, usize)> }

pub struct FindIter<'a> {
    t: &'a Table,
    re: &'a Regex,
    col: Option<usize>,
    rows: Option<&'a [usize]>,
    h: usize,
    segs: Vec<Seg>,
    seg: usize,
    next_pos: usize, // next position inside the current segment (ascending: lo.., descending: hi..)
    total: usize,
    done: usize,
    buf: VecDeque<(usize, usize)>,
    cancel: Option<&'a AtomicBool>,
    cancelled: bool,
    /// Rows per `fill` while nothing is found: starts at BLOCK (a near hit costs microseconds) and doubles up to MAX_WAVE (parallel scan).
    ramp: usize,
}

const BLOCK: usize = 512;
const PCH: usize = 4096;
const MAX_WAVE: usize = 1 << 19;

impl Table {
    pub fn find_iter<'a>(&'a self, re: &'a Regex, o: FindOpts<'a>) -> FindIter<'a> {
        let h = self.header_rows();
        let len = match o.rows { Some(r) => r.len(), None => self.nrows().saturating_sub(h) };
        let row_at = |i: usize| match o.rows { Some(r) => r[i], None => h + i };
        // index of the first sequence position whose row is >= from.0
        let (mut lo, mut hi) = (0, len);
        while lo < hi { let m = (lo + hi) / 2; if row_at(m) < o.from.0 { lo = m + 1 } else { hi = m } }
        let i0 = lo;
        let same = i0 < len && row_at(i0) == o.from.0;
        let ncell = if same { self.row_len(o.from.0) } else { 0 };
        let mut segs: Vec<Seg> = vec![];
        let mut add = |lo: usize, hi: usize, rev: bool, cells: Option<(usize, usize)>| if lo < hi { segs.push(Seg { lo, hi, rev, cells }) };
        if o.forward {
            if same { add(i0, i0 + 1, false, Some((o.from.1 + 1, ncell))); add(i0 + 1, len, false, None) } else { add(i0, len, false, None) }
            if o.wrap { add(0, i0, false, None); if same { add(i0, i0 + 1, false, Some((0, (o.from.1 + 1).min(ncell)))) } }
        } else {
            if same { add(i0, i0 + 1, true, Some((0, o.from.1.min(ncell)))); add(0, i0, true, None) } else { add(0, i0, true, None) }
            if o.wrap { add(if same { i0 + 1 } else { i0 }, len, true, None); if same { add(i0, i0 + 1, true, Some((o.from.1.min(ncell), ncell))) } }
        }
        let total = segs.iter().map(|s| s.hi - s.lo).sum();
        let mut it = FindIter { t: self, re, col: o.col, rows: o.rows, h, segs, seg: 0, next_pos: 0, total, done: 0, buf: VecDeque::new(), cancel: None, cancelled: false, ramp: BLOCK };
        it.enter();
        it
    }

    /// Next match after (r,c) in row-major order, wrapping; `rows` restricts the rows searched. See `find_iter` for the lazy form.
    pub fn find_next(&self, re: &Regex, from: (usize, usize), forward: bool, rows: Option<&[usize]>) -> Option<(usize, usize)> {
        self.find_iter(re, FindOpts { from, forward, rows, ..FindOpts::default() }).next()
    }
}

impl<'a> FindIter<'a> {
    /// Stop (and report `cancelled()`) as soon as `flag` is set; checked once per block of rows.
    pub fn with_cancel(mut self, flag: &'a AtomicBool) -> Self { self.cancel = Some(flag); self }
    pub fn cancelled(&self) -> bool { self.cancelled }
    /// (rows scanned so far, rows in the whole cycle).
    pub fn progress(&self) -> (usize, usize) { (self.done, self.total) }

    fn enter(&mut self) { if let Some(s) = self.segs.get(self.seg) { self.next_pos = if s.rev { s.hi } else { s.lo } } }

    /// Scan one block; false when the cycle is over.
    fn fill(&mut self, max_rows: usize) -> bool {
        let Some(&s) = self.segs.get(self.seg) else { return false };
        let n = self.ramp.min(max_rows.max(1));
        self.ramp = (self.ramp * 2).min(MAX_WAVE);
        let (a, b) = if s.rev { (self.next_pos.saturating_sub(n).max(s.lo), self.next_pos) } else { (self.next_pos, (self.next_pos + n).min(s.hi)) };
        let before = self.buf.len();
        let (re, col, cells) = (self.re, self.col, s.cells);
        let t = self.t;
        let mut seq: Vec<(usize, usize)> = vec![];
        let mut hit = |r: usize, cs: &[crate::table::Cell]| {
            for (c, &cell) in cs.iter().enumerate() {
                if col.is_some_and(|k| k != c) { continue }
                if let Some((lo, hi)) = cells && (c < lo || c >= hi) { continue }
                if re.is_match(&t.value_of(cell)) { seq.push((r, c)) }
            }
        };
        match self.rows {
            None if b - a >= 2 * PCH => {
                // parallel wave: chunks scanned concurrently, hits joined in scan order
                use rayon::prelude::*;
                let h = self.h;
                let chunks: Vec<(usize, usize)> = (a..b).step_by(PCH).map(|x| (x, (x + PCH).min(b))).collect();
                let flag = self.cancel;
                let parts: Vec<Vec<(usize, usize)>> = chunks.par_iter().map(|&(x, y)| {
                    let mut v = vec![];
                    if flag.is_some_and(|f| f.load(Ordering::Relaxed)) { return v }
                    t.scan_range(h + x, h + y, &mut |r, cs| {
                        for (c, &cell) in cs.iter().enumerate() {
                            if col.is_some_and(|k| k != c) { continue }
                            if let Some((lo, hi)) = cells && (c < lo || c >= hi) { continue }
                            if re.is_match(&t.value_of(cell)) { v.push((r, c)) }
                        }
                    });
                    v
                }).collect();
                if flag.is_some_and(|f| f.load(Ordering::Relaxed)) { self.cancelled = true; self.seg = self.segs.len(); return false }
                if s.rev { for p in parts.into_iter().rev() { self.buf.extend(p.into_iter().rev()) } } else { for p in parts { self.buf.extend(p) } }
            }
            None => t.scan_range(self.h + a, self.h + b, &mut |r, cs| hit(r, cs)),
            Some(rows) => for &r in &rows[a..b] { if let Some(cs) = t.cells_of(r) { hit(r, &cs) } },
        }
        if s.rev { seq.reverse() }
        self.buf.extend(seq);
        if self.buf.len() > before { self.ramp = BLOCK }
        self.done += b - a;
        if s.rev { self.next_pos = a; if a <= s.lo { self.seg += 1; self.enter() } } else { self.next_pos = b; if b >= s.hi { self.seg += 1; self.enter() } }
        true
    }

    /// Scan at most `max_rows` rows: a hit, `Pending` (nothing yet, call again), or `Done` (cycle finished or cancelled).
    pub fn step(&mut self, max_rows: usize) -> FindStep {
        if let Some((r, c)) = self.buf.pop_front() { return FindStep::Match(r, c) }
        if self.cancel.is_some_and(|f| f.load(Ordering::Relaxed)) { self.cancelled = true; return FindStep::Done }
        if self.t.check_disk() { self.buf.clear(); return FindStep::DiskChanged }
        let mut left = max_rows.max(1);
        while left > 0 {
            let before = self.done;
            if !self.fill(left) { return FindStep::Done }
            left = left.saturating_sub(self.done - before);
            if let Some((r, c)) = self.buf.pop_front() { return FindStep::Match(r, c) }
        }
        if self.seg >= self.segs.len() { FindStep::Done } else { FindStep::Pending }
    }
}

impl Iterator for FindIter<'_> {
    type Item = (usize, usize);
    fn next(&mut self) -> Option<(usize, usize)> {
        loop {
            match self.step(MAX_WAVE) { FindStep::Match(r, c) => return Some((r, c)), FindStep::Done | FindStep::DiskChanged => return None, FindStep::Pending => {} }
        }
    }
}

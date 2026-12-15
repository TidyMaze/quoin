//! Row storage of a table. Two modes:
//! * in-memory rows (`rows`, `idx == None`): every row materialized (small files, UTF-16, lossy, `from_rows`);
//! * file-backed (`idx == Some`): rows are scanned on demand from the mapped file through a sparse checkpoint index;
//!   edits live in a copy-on-write overlay (`edits`: edited rows by FILE row; `order`: view order as pieces after a
//!   structural edit). The mapping is never modified and never copied.
use crate::ops::EditError;
use crate::parse::{Next, Q, Sink, parse, parse_row_with};
use crate::table::{Cell, Row, Table};
use crate::types::*;
use std::borrow::Cow;
use std::sync::Arc;
use std::sync::atomic::Ordering;

/// Above this many rows, operations that must touch every row (column ops, sort, dialect/EOL change, repairs) refuse on a
/// file-backed table (`EditError::TooLarge`) instead of materializing it.
pub const MAT_LIMIT_ROWS: usize = 5_000_000;

#[derive(Clone)]
pub(crate) enum Piece { File { start: usize, len: usize }, New(Row) }

/// View order of a file-backed table after insert/delete/move: pieces + cumulative row counts (`cum.len() == pieces.len() + 1`).
pub(crate) struct Order { pub pieces: Vec<Piece>, pub cum: Vec<usize> }
impl Order {
    fn new(n: usize) -> Order {
        let mut o = Order { pieces: if n > 0 { vec![Piece::File { start: 0, len: n }] } else { vec![] }, cum: vec![] };
        o.rebuild();
        o
    }
    fn rebuild(&mut self) {
        self.cum.clear();
        let mut t = 0;
        self.cum.push(0);
        for p in &self.pieces { t += match p { Piece::File { len, .. } => *len, Piece::New(_) => 1 }; self.cum.push(t) }
    }
    /// Merge neighbouring file pieces that are contiguous (undo/redo of deletions would otherwise fragment the order forever).
    pub(crate) fn coalesce(&mut self) {
        let mut out: Vec<Piece> = Vec::with_capacity(self.pieces.len());
        for p in self.pieces.drain(..) {
            if let (Some(Piece::File { start: s0, len: l0 }), Piece::File { start, len }) = (out.last_mut(), &p) && *s0 + *l0 == *start { *l0 += *len; continue }
            out.push(p);
        }
        self.pieces = out;
        self.rebuild();
    }
    pub(crate) fn total(&self) -> usize { *self.cum.last().unwrap() }
    pub(crate) fn find(&self, v: usize) -> Option<(usize, usize)> {
        if v >= self.total() { return None }
        let pi = self.cum.partition_point(|&c| c <= v) - 1;
        Some((pi, v - self.cum[pi]))
    }
    /// Make `v` start a piece; returns that piece's index (`pieces.len()` when `v == total`).
    fn split_at(&mut self, v: usize) -> usize {
        match self.find(v) {
            None => self.pieces.len(),
            Some((pi, 0)) => pi,
            Some((pi, off)) => {
                let Piece::File { start, len } = self.pieces[pi] else { unreachable!("new-row pieces have length 1") };
                self.pieces[pi] = Piece::File { start, len: off };
                self.pieces.insert(pi + 1, Piece::File { start: start + off, len: len - off });
                self.rebuild();
                pi + 1
            }
        }
    }
}

/// Sorted view of a file-backed table: data position `p >= h` shows FILE row `h + perm[p - h]`; positions `< h` are untouched.
/// Overlay edits stay keyed by file row, so they follow their rows through any number of sorts.
#[derive(Clone)]
pub(crate) struct Layer { pub perm: Arc<crate::sort::Perm>, pub h: usize }

/// A removed row, kept by the undo entry. File rows keep their identity (see `row_remove`); `row` is its content, used if the table
/// is materialized meanwhile.
pub(crate) enum Held { Row(Row), File { pos: usize, edit: Option<Row>, row: Row } }
impl Held {
    pub(crate) fn width(&self) -> usize { match self { Held::Row(r) | Held::File { row: r, .. } => r.cells.len() } }
    pub(crate) fn into_row(self) -> Row { match self { Held::Row(r) | Held::File { row: r, .. } => r } }
}

pub(crate) enum Loc { File(usize), New(usize) }

struct Null;
impl Sink for Null { fn cell(&mut self, _s: usize, _e: usize, _q: Q) -> bool { true } }
struct Nth { want: usize, n: usize, got: Option<Cell> }
impl Sink for Nth {
    fn cell(&mut self, s: usize, e: usize, _q: Q) -> bool {
        if self.n == self.want { self.got = Some(Cell::span(s, e - s)); return false }
        self.n += 1;
        true
    }
}

impl Table {
    pub fn nrows(&self) -> usize {
        match &self.idx { Some(i) => self.order.as_ref().map_or(i.nrows, |o| o.total()), None => self.rows.len() }
    }

    pub(crate) fn bs(&self) -> bool { self.dialect.backslash && self.dialect.quote.is_some() }

    /// Byte offset of FILE row `fr`: checkpoint + a short scan (sequential access is O(1) through the cursor).
    pub(crate) fn row_start(&self, fr: usize) -> Option<usize> {
        let idx = self.idx.as_ref()?;
        if fr >= idx.nrows { return None }
        if self.calls.fetch_add(1, Ordering::Relaxed) & 63 == 0 { self.check_disk(); }
        if self.changed.load(Ordering::Relaxed) { return None }
        let k = idx.k;
        let cp = fr / k;
        let (mut row, mut off) = (cp * k, *idx.cps.get(cp)? as usize);
        let start0 = off;
        { let c = self.cursor.lock().unwrap(); if c.0 > row && c.0 <= fr && c.0 / k == cp { row = c.0; off = c.1 } }
        let text = self.src.text_bytes();
        let bs = self.bs();
        while row < fr {
            match parse_row_with(text, &self.dialect, bs, off, &mut Null) { Next::Row(e) => { off = e.next; row += 1 } Next::Tail(_) => return None }
        }
        *self.cursor.lock().unwrap() = (fr, off);
        self.note_read(off.saturating_sub(start0));
        Some(off)
    }

    fn scan_file_row(&self, fr: usize, row: &mut Row) -> bool {
        let Some(start) = self.row_start(fr) else { return false };
        row.cells.clear();
        row.pre = None;
        match parse_row_with(self.src.text_bytes(), &self.dialect, self.bs(), start, row) { Next::Row(e) => { row.eol = e.eol; self.note_read(e.next - start); true } Next::Tail(_) => false }
    }

    /// Position in the sorted view -> file row.
    pub(crate) fn unsort(&self, pos: usize) -> usize {
        match &self.sorted { Some(l) if pos >= l.h => l.h + l.perm.get(pos - l.h) as usize, _ => pos }
    }

    pub(crate) fn loc(&self, v: usize) -> Option<Loc> {
        let idx = self.idx.as_ref()?;
        match &self.order {
            None => (v < idx.nrows).then(|| Loc::File(self.unsort(v))),
            Some(o) => { let (pi, off) = o.find(v)?; Some(match &o.pieces[pi] { Piece::File { start, .. } => Loc::File(self.unsort(start + off)), Piece::New(_) => Loc::New(pi) }) }
        }
    }
    fn new_row(&self, pi: usize) -> &Row { match &self.order.as_ref().unwrap().pieces[pi] { Piece::New(r) => r, _ => unreachable!() } }

    /// Row `v` of the view (cloned).
    pub(crate) fn row_get(&self, v: usize) -> Option<Row> {
        if self.idx.is_none() { return self.rows.get(v).cloned() }
        match self.loc(v)? {
            Loc::File(fr) => match self.edits.get(&fr) {
                Some(r) => Some(r.clone()),
                None => { let mut row = Row { cells: vec![], eol: Eol::None, pre: None }; self.scan_file_row(fr, &mut row).then_some(row) }
            },
            Loc::New(pi) => Some(self.new_row(pi).clone()),
        }
    }

    pub(crate) fn cells_of(&self, v: usize) -> Option<Cow<'_, [Cell]>> {
        if self.idx.is_none() { return self.rows.get(v).map(|r| Cow::Borrowed(&r.cells[..])) }
        match self.loc(v)? {
            Loc::File(fr) => match self.edits.get(&fr) {
                Some(r) => Some(Cow::Borrowed(&r.cells[..])),
                None => { let mut row = Row { cells: vec![], eol: Eol::None, pre: None }; self.scan_file_row(fr, &mut row).then_some(Cow::Owned(row.cells)) }
            },
            Loc::New(pi) => Some(Cow::Borrowed(&self.new_row(pi).cells[..])),
        }
    }

    pub fn row_len(&self, v: usize) -> usize {
        if self.idx.is_none() { return self.rows.get(v).map_or(0, |r| r.cells.len()) }
        self.cells_of(v).map_or(0, |c| c.len())
    }

    pub(crate) fn cell_at(&self, v: usize, c: usize) -> Option<Cell> {
        if self.idx.is_none() { return self.rows.get(v)?.cells.get(c).copied() }
        match self.loc(v)? {
            Loc::File(fr) => match self.edits.get(&fr) {
                Some(r) => r.cells.get(c).copied(),
                None => {
                    let start = self.row_start(fr)?;
                    let mut nth = Nth { want: c, n: 0, got: None };
                    parse_row_with(self.src.text_bytes(), &self.dialect, self.bs(), start, &mut nth);
                    self.note_read(256);
                    nth.got
                }
            },
            Loc::New(pi) => self.new_row(pi).cells.get(c).copied(),
        }
    }

    /// Row `v` for writers: stored row or the scanned file row (into `scratch`), without cloning stored rows.
    pub(crate) fn row_ref<'a>(&'a self, v: usize, scratch: &'a mut Row) -> &'a Row {
        if self.idx.is_none() { return &self.rows[v] }
        match self.loc(v) {
            Some(Loc::File(fr)) => match self.edits.get(&fr) { Some(r) => r, None => { self.scan_file_row(fr, scratch); scratch } },
            Some(Loc::New(pi)) => self.new_row(pi),
            None => scratch,
        }
    }

    /// Mutate row `v` in place (file rows are copied into the overlay on first touch).
    pub(crate) fn with_row_mut<R>(&mut self, v: usize, f: impl FnOnce(&mut Row) -> R) -> R {
        if self.idx.is_none() { return f(&mut self.rows[v]) }
        match self.loc(v).expect("row in range") {
            Loc::File(fr) => {
                if !self.edits.contains_key(&fr) {
                    let mut row = Row { cells: vec![], eol: Eol::None, pre: None };
                    self.scan_file_row(fr, &mut row);
                    self.edits.insert(fr, row);
                }
                f(self.edits.get_mut(&fr).unwrap())
            }
            Loc::New(pi) => match &mut self.order.as_mut().unwrap().pieces[pi] { Piece::New(r) => f(r), _ => unreachable!() },
        }
    }

    /// Position (in the order/sorted space, before `unsort`) shown at view row `v`, when it is a file row.
    fn file_pos(&self, v: usize) -> Option<usize> {
        match &self.order {
            None => (v < self.idx.as_ref()?.nrows).then_some(v),
            Some(o) => { let (pi, off) = o.find(v)?; match &o.pieces[pi] { Piece::File { start, .. } => Some(start + off), Piece::New(_) => None } }
        }
    }

    pub(crate) fn row_insert(&mut self, at: usize, held: Held) {
        let Some(idx) = &self.idx else { self.rows.insert(at, held.into_row()); return };
        let n = idx.nrows;
        let o = self.order.get_or_insert_with(|| Order::new(n));
        let pi = o.split_at(at);
        match held {
            Held::Row(row) => { o.pieces.insert(pi, Piece::New(row)); o.rebuild(); }
            Held::File { pos, edit, .. } => {
                o.pieces.insert(pi, Piece::File { start: pos, len: 1 });
                o.coalesce();
                if let Some(e) = edit { let fr = self.unsort(pos); self.edits.insert(fr, e); }
            }
        }
    }

    /// Remove view row `at`. A file row is handed back as its identity (position + overlay edit), so that undoing the removal puts the
    /// very same file row back (it must follow the sorted layer if the sort is undone later), not a copy.
    pub(crate) fn row_remove(&mut self, at: usize) -> Held {
        if self.idx.is_none() { return Held::Row(self.rows.remove(at)) }
        let Some(row) = self.row_get(at) else { return Held::Row(Row { cells: vec![], eol: Eol::None, pre: None }) };
        let pos = self.file_pos(at);
        let edit = match (pos, self.loc(at)) { (Some(_), Some(Loc::File(fr))) => self.edits.remove(&fr), _ => None };
        let n = self.idx.as_ref().unwrap().nrows;
        let o = self.order.get_or_insert_with(|| Order::new(n));
        let pi = o.split_at(at);
        o.split_at(at + 1);
        o.pieces.remove(pi);
        o.rebuild();
        match pos { Some(pos) => Held::File { pos, edit, row }, None => Held::Row(row) }
    }

    /// Turn a file-backed table into plain rows (sequential parse when unedited, else row by row through the overlay).
    pub(crate) fn mat(&mut self) {
        if self.idx.is_none() { return }
        self.wait_indexed();
        if self.idx.is_none() { return }
        self.rows = if self.edits.is_empty() && self.order.is_none() && self.sorted.is_none() { parse(self.src.text_bytes(), &self.dialect, usize::MAX).rows }
            else { (0..self.nrows()).map(|v| self.row_get(v).unwrap_or(Row { cells: vec![], eol: Eol::None, pre: None })).collect() };
        self.idx = None;
        self.key_dirty();
        self.edits.clear();
        self.order = None;
        self.sorted = None;
        self.recompute_cols();
    }

    /// For operations that touch every row: materialize, or refuse on a huge file-backed table.
    pub(crate) fn ensure_mem(&mut self) -> Result<(), EditError> {
        if self.idx.is_none() { return Ok(()) }
        if self.is_indexing() { return Err(EditError::ReadOnly(self.error_total)) }
        if self.nrows() > MAT_LIMIT_ROWS { return Err(EditError::TooLarge) }
        self.mat();
        Ok(())
    }
}

//! Declared unique key, enforced on edit.
//!
//! Two modes, chosen at declaration (`set_unique_key_with(cols, mem_rows)`):
//! * memory (up to `UNIQUE_KEY_MEM_ROWS` rows, or any table that is already fully in memory): a map of 64-bit key hashes;
//! * disk (file-backed table above that): the ORIGINAL file rows are hashed into a sorted anonymous temp file of 12-byte
//!   records `(hash, file row)` (hash-partitioned build, one partition sorted in memory at a time) with a small in-memory fence
//!   array; a lookup is one fence search + one 12 KB `pread`. Overlay edits never touch that file: the keys of edited, inserted
//!   and deleted rows live in a small overlay state (`touched` rows hide their base records, `cur` lists their current keys),
//!   rebuilt in O(overlay) after undo/redo/structural edits and updated in place by cell edits.
//!
//! A hash hit is always confirmed by comparing the cells. Rows with an empty key cell have no key; the header is not data.
use crate::ops::EditError;
use crate::parse::{Next, parse_row_with};
use crate::store::Piece;
use crate::table::{Row, Table};
use crate::types::Eol;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::hash::Hasher;
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::FileExt;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// Above this many rows a file-backed table gets the disk-backed key index.
pub const UNIQUE_KEY_MEM_ROWS: usize = 4_000_000;
const REC: usize = 12;
const FENCE: usize = 512;
const MAX_REMOVED_SORTED: usize = 4_000_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum CurRef { File(usize), New(usize) }

#[derive(Default)]
struct Overlay { edited: HashSet<usize>, removed: HashSet<usize>, gaps: Vec<(usize, usize)>, cur: HashMap<u64, Vec<CurRef>> }
impl Overlay {
    fn is_removed(&self, fr: usize) -> bool {
        self.removed.contains(&fr) || { let i = self.gaps.partition_point(|g| g.1 <= fr); self.gaps.get(i).is_some_and(|g| g.0 <= fr) }
    }
    fn touched(&self, fr: usize) -> bool { self.edited.contains(&fr) || self.is_removed(fr) }
}

struct Disk { base: File, fences: Vec<u64>, nrec: usize, h: usize, ov: Overlay }

/// A built key index waiting for `install_unique_key`.
pub struct UKeyTicket { k: UKey, stamp: u64 }

pub(crate) struct UKey { pub cols: Vec<usize>, pub map: HashMap<u64, u32>, pub dirty: bool, disk: Option<Disk> }
pub(crate) struct KeyUpdate { old: Option<u64>, new: Option<u64>, at: Option<CurRef> }

fn hash_vals<'a>(vals: impl Iterator<Item = Cow<'a, str>>) -> Option<u64> {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for v in vals { if v.is_empty() { return None } h.write(v.as_bytes()); h.write_u8(0xff) }
    Some(h.finish())
}
fn rec_at(buf: &[u8], i: usize) -> (u64, u32) {
    let o = i * REC;
    (u64::from_le_bytes(buf[o..o + 8].try_into().unwrap()), u32::from_le_bytes(buf[o + 8..o + 12].try_into().unwrap()))
}

impl Table {
    pub fn unique_key(&self) -> Option<&[usize]> { self.ukey.as_ref().map(|k| k.cols.as_slice()) }
    pub(crate) fn key_cols(&self) -> Option<&[usize]> { self.unique_key() }
    pub fn clear_unique_key(&mut self) { self.ukey = None }
    pub(crate) fn key_dirty(&mut self) { self.edit_gen += 1; if let Some(k) = &mut self.ukey { k.dirty = true } }
    /// Column edits move the key columns with their data; the index is rebuilt on the next check.
    pub(crate) fn key_remap(&mut self, f: impl Fn(usize) -> usize) {
        if let Some(k) = &mut self.ukey { for c in &mut k.cols { *c = f(*c) } k.dirty = true }
    }
    pub(crate) fn key_is_dirty(&self) -> bool { self.ukey.as_ref().is_some_and(|k| k.dirty) }
    pub(crate) fn key_set_dirty(&mut self, d: bool) { if let Some(k) = &mut self.ukey { k.dirty = d } }
    /// Names of the key columns (for the sidecar).
    pub fn unique_key_names(&self) -> Vec<String> {
        let names = self.header_names();
        self.unique_key().map(|k| k.iter().filter_map(|&c| names.get(c).cloned()).collect()).unwrap_or_default()
    }
    /// Declare the key from column names (as stored in the sidecar). An unknown name is `OutOfRange`; an empty list clears the key.
    pub fn set_unique_key_names(&mut self, names: &[String]) -> Result<(), EditError> {
        if names.is_empty() { self.clear_unique_key(); return Ok(()) }
        let have = self.header_names();
        let cols: Option<Vec<usize>> = names.iter().map(|n| have.iter().position(|h| h == n)).collect();
        self.set_unique_key(&cols.ok_or(EditError::OutOfRange)?)
    }

    pub fn set_unique_key(&mut self, cols: &[usize]) -> Result<(), EditError> { self.set_unique_key_with(cols, UNIQUE_KEY_MEM_ROWS) }

    /// Declare (replace) the unique key. Refused with the first duplicate (`KeyConflict{row, other}`) if the data already breaks it.
    /// File-backed tables above `mem_rows` rows use the disk-backed index. Not an edit: not undoable, does not dirty the table.
    pub fn set_unique_key_with(&mut self, cols: &[usize], mem_rows: usize) -> Result<(), EditError> {
        let ticket = self.build_unique_key(cols, mem_rows, &AtomicBool::new(false), &mut |_, _| {})?;
        self.install_unique_key(ticket)
    }

    /// First half of a declaration, under a SHARED borrow so a UI can keep reading the table during the long build (about 27 s on a
    /// 10 GB file): builds the index and checks the data for duplicates (`KeyConflict{row, other}`). `progress(done, total)` is called
    /// from the calling thread between waves; setting `cancel` returns `EditError::Cancelled`. `install_unique_key` finishes.
    pub fn build_unique_key(&self, cols: &[usize], mem_rows: usize, cancel: &AtomicBool, progress: &mut dyn FnMut(u64, u64)) -> Result<UKeyTicket, EditError> {
        if cols.is_empty() || cols.iter().any(|&c| c >= self.ncols) { return Err(EditError::OutOfRange) }
        if self.is_indexing() { return Err(EditError::ReadOnly(self.error_total)) }
        if self.check_disk() { return Err(EditError::DiskChanged) }
        let k = if self.idx.is_some() && self.nrows() > mem_rows {
            let disk = self.build_disk(cols, cancel, progress)?;
            UKey { cols: cols.to_vec(), map: HashMap::new(), dirty: false, disk: Some(disk) }
        } else {
            let n = self.nrows() as u64;
            let map = self.build_key_map(cols, cancel)?;
            progress(n, n);
            UKey { cols: cols.to_vec(), map, dirty: false, disk: None }
        };
        Ok(UKeyTicket { k, stamp: self.edit_gen })
    }
    /// Same, with the columns given by name (as stored in the sidecar).
    pub fn build_unique_key_names(&self, names: &[String], mem_rows: usize, cancel: &AtomicBool, progress: &mut dyn FnMut(u64, u64)) -> Result<UKeyTicket, EditError> {
        let have = self.header_names();
        let cols: Option<Vec<usize>> = names.iter().map(|n| have.iter().position(|h| h == n)).collect();
        self.build_unique_key(&cols.ok_or(EditError::OutOfRange)?, mem_rows, cancel, progress)
    }
    /// Second half: short. `EditError::Stale` if the table was edited (or undone/redone) since `build_unique_key`.
    pub fn install_unique_key(&mut self, ticket: UKeyTicket) -> Result<(), EditError> {
        if ticket.stamp != self.edit_gen { return Err(EditError::Stale) }
        self.ukey = Some(ticket.k);
        Ok(())
    }

    // ---------- memory mode ----------
    fn build_key_map(&self, cols: &[usize], cancel: &AtomicBool) -> Result<HashMap<u64, u32>, EditError> {
        let h = self.header_rows();
        let mut map: HashMap<u64, u32> = HashMap::with_capacity(self.nrows());
        let mut first: HashMap<u64, usize> = HashMap::new();
        let mut conflict = None;
        self.scan_range(h, self.nrows(), &mut |r, cells| {
            if conflict.is_some() || cancel.load(Ordering::Relaxed) { return }
            let vals = cols.iter().map(|&c| cells.get(c).map(|&x| self.value_of(x)).unwrap_or_default());
            if let Some(k) = hash_vals(vals) {
                *map.entry(k).or_insert(0) += 1;
                match first.get(&k) {
                    Some(&o) if cols.iter().all(|&c| self.get(o, c) == self.get(r, c)) => conflict = Some((r, o)),
                    Some(_) => {}
                    None => { first.insert(k, r); }
                }
            }
        });
        if cancel.load(Ordering::Relaxed) { return Err(EditError::Cancelled) }
        match conflict { Some((row, other)) => Err(EditError::KeyConflict { row, other }), None => Ok(map) }
    }

    /// Key hash of view row `r` (None if a key cell is empty).
    pub(crate) fn key_hash_of(&self, r: usize) -> Option<u64> {
        let cols = self.key_cols()?;
        hash_vals(cols.iter().map(|&c| self.get(r, c)))
    }

    // ---------- disk mode ----------
    /// Read FILE row `fr` as stored on disk (ignores the overlay).
    fn orig_key_vals(&self, fr: usize, cols: &[usize]) -> Option<Vec<String>> {
        let start = self.row_start(fr)?;
        let mut row = Row { cells: vec![], eol: Eol::None, pre: None };
        match parse_row_with(self.src.text_bytes(), &self.dialect, self.bs(), start, &mut row) {
            Next::Row(_) => Some(cols.iter().map(|&c| row.cells.get(c).map(|&x| self.value_of(x).into_owned()).unwrap_or_default()).collect()),
            Next::Tail(_) => None,
        }
    }

    fn overlay_state(&self, cols: &[usize]) -> Result<Overlay, EditError> {
        let idx = self.idx.as_ref().unwrap();
        let (h, nfile) = (self.header_rows(), idx.nrows);
        let mut ov = Overlay::default();
        if let Some(o) = &self.order {
            let mut cov: Vec<(usize, usize)> = o.pieces.iter().filter_map(|p| match p { Piece::File { start, len } => Some((*start, *start + *len)), _ => None }).collect();
            cov.sort_unstable();
            let mut gaps = vec![];
            let mut at = 0;
            for (s, e) in cov { if s > at { gaps.push((at, s)) } at = at.max(e) }
            if at < nfile { gaps.push((at, nfile)) }
            if self.sorted.is_some() {
                for (s, e) in gaps {
                    if ov.removed.len() + (e - s) > MAX_REMOVED_SORTED { return Err(EditError::TooLarge) }
                    for pos in s..e { let fr = self.unsort(pos); if fr >= h { ov.removed.insert(fr); } }
                }
            } else {
                ov.gaps = gaps.into_iter().filter_map(|(s, e)| { let s = s.max(h); (s < e).then_some((s, e)) }).collect();
            }
        }
        for (&fr, row) in &self.edits {
            if fr < h { continue }
            ov.edited.insert(fr);
            if ov.is_removed(fr) { continue }
            if let Some(k) = hash_vals(cols.iter().map(|&c| row.cells.get(c).map(|&x| self.value_of(x)).unwrap_or_default())) { ov.cur.entry(k).or_default().push(CurRef::File(fr)) }
        }
        if let Some(o) = &self.order {
            for (pi, p) in o.pieces.iter().enumerate() {
                if let Piece::New(row) = p && let Some(k) = hash_vals(cols.iter().map(|&c| row.cells.get(c).map(|&x| self.value_of(x)).unwrap_or_default())) { ov.cur.entry(k).or_default().push(CurRef::New(pi)) }
            }
        }
        Ok(ov)
    }

    fn build_disk(&self, cols: &[usize], cancel: &AtomicBool, progress: &mut dyn FnMut(u64, u64)) -> Result<Disk, EditError> {
        use rayon::prelude::*;
        let io = |e: std::io::Error| EditError::Io(e.to_string());
        let idx = self.idx.as_ref().unwrap();
        let (h, nfile) = (self.header_rows(), idx.nrows);
        let ov = self.overlay_state(cols)?;
        let n = nfile.saturating_sub(h);
        let parts = (n / 4_000_000).next_power_of_two().clamp(1, 128);
        let bits = parts.trailing_zeros();
        let bucket_of = |hash: u64| if bits == 0 { 0 } else { (hash >> (64 - bits)) as usize };
        let mut writers = vec![];
        for _ in 0..parts { writers.push(Mutex::new(BufWriter::with_capacity(256 << 10, tempfile::tempfile().map_err(io)?))) }
        const CH: usize = 1 << 18;
        let starts: Vec<usize> = (h..nfile).step_by(CH).collect();
        let failed: Mutex<Option<std::io::Error>> = Mutex::new(None);
        let total = 2 * n as u64;
        let wave = (rayon::current_num_threads() * 4).max(1);
        for (wi, w) in starts.chunks(wave).enumerate() {
            if cancel.load(Ordering::Relaxed) { return Err(EditError::Cancelled) }
            if self.check_disk() { return Err(EditError::DiskChanged) }
            w.par_iter().for_each(|&a| {
                if failed.lock().unwrap().is_some() || cancel.load(Ordering::Relaxed) { return }
                let b = (a + CH).min(nfile);
                let mut bufs: Vec<Vec<u8>> = vec![Vec::new(); parts];
                let Some(mut off) = self.row_start(a) else { return };
                let text = self.src.text_bytes();
                let mut row = Row { cells: vec![], eol: Eol::None, pre: None };
                for fr in a..b {
                    row.cells.clear();
                    row.pre = None;
                    match parse_row_with(text, &self.dialect, self.bs(), off, &mut row) { Next::Row(e) => { self.note_read(e.next - off); off = e.next } Next::Tail(_) => return }
                    if let Some(k) = hash_vals(cols.iter().map(|&c| row.cells.get(c).map(|&x| self.value_of(x)).unwrap_or_default())) {
                        let bf = &mut bufs[bucket_of(k)];
                        bf.extend_from_slice(&k.to_le_bytes());
                        bf.extend_from_slice(&(fr as u32).to_le_bytes());
                    }
                }
                for (i, bf) in bufs.iter().enumerate() {
                    if bf.is_empty() { continue }
                    if let Err(e) = writers[i].lock().unwrap().write_all(bf) { *failed.lock().unwrap() = Some(e); return }
                }
            });
            progress(((wi + 1) * wave * CH).min(n) as u64, total);
        }
        if cancel.load(Ordering::Relaxed) { return Err(EditError::Cancelled) }
        if let Some(e) = failed.into_inner().unwrap() { return Err(io(e)) }
        if self.check_disk() { return Err(EditError::DiskChanged) }
        let mut base = BufWriter::with_capacity(1 << 20, tempfile::tempfile().map_err(io)?);
        let (mut fences, mut nrec) = (vec![], 0usize);
        let mut conflict: Option<(usize, usize)> = None;
        for w in writers {
            if cancel.load(Ordering::Relaxed) { return Err(EditError::Cancelled) }
            let mut f = w.into_inner().unwrap().into_inner().map_err(|e| io(e.into_error()))?;
            f.seek(SeekFrom::Start(0)).map_err(io)?;
            let mut raw = vec![];
            f.read_to_end(&mut raw).map_err(io)?;
            let mut recs: Vec<(u64, u32)> = (0..raw.len() / REC).map(|i| rec_at(&raw, i)).collect();
            drop(raw);
            recs.sort_unstable();
            if conflict.is_none() {
                let mut i = 0;
                while i < recs.len() && conflict.is_none() {
                    let mut j = i + 1;
                    while j < recs.len() && recs[j].0 == recs[i].0 { j += 1 }
                    if j - i > 1 {
                        let live: Vec<usize> = recs[i..j].iter().map(|r| r.1 as usize).filter(|&fr| !ov.touched(fr)).take(64).collect();
                        'o: for (a, &x) in live.iter().enumerate() {
                            let vx = self.orig_key_vals(x, cols);
                            for &y in &live[a + 1..] { if vx.is_some() && vx == self.orig_key_vals(y, cols) { conflict = Some((x, y)); break 'o } }
                        }
                    }
                    i = j;
                }
            }
            for r in &recs {
                if nrec.is_multiple_of(FENCE) { fences.push(r.0) }
                nrec += 1;
                base.write_all(&r.0.to_le_bytes()).map_err(io)?;
                base.write_all(&r.1.to_le_bytes()).map_err(io)?;
            }
            progress(n as u64 + (nrec as u64).min(n as u64), total);
        }
        progress(total, total);
        let base = base.into_inner().map_err(|e| io(e.into_error()))?;
        let d = Disk { base, fences, nrec, h, ov };
        if let Some((x, y)) = conflict {
            let (a, b) = (self.view_of_file_row(&d, x), self.view_of_file_row(&d, y));
            return Err(EditError::KeyConflict { row: a.max(b), other: a.min(b) });
        }
        // overlay rows against each other and against the base
        for (hk, refs) in &d.ov.cur {
            for (i, &r) in refs.iter().enumerate() {
                let want = self.cur_vals(&d, r, cols);
                if let Some(o) = refs[..i].iter().find(|&&p| self.cur_vals(&d, p, cols) == want) { return Err(EditError::KeyConflict { row: self.resolve(&d, r), other: self.resolve(&d, *o) }) }
                if let Some(o) = self.base_find(&d, *hk, cols, &want) { return Err(EditError::KeyConflict { row: self.resolve(&d, r), other: self.view_of_file_row(&d, o) }) }
            }
        }
        Ok(d)
    }

    fn cur_vals(&self, d: &Disk, r: CurRef, cols: &[usize]) -> Vec<String> {
        let row = match r { CurRef::File(fr) => self.edits.get(&fr), CurRef::New(pi) => self.order.as_ref().and_then(|o| match &o.pieces[pi] { Piece::New(r) => Some(r), _ => None }) };
        let _ = d;
        cols.iter().map(|&c| row.and_then(|r| r.cells.get(c)).map(|&x| self.value_of(x).into_owned()).unwrap_or_default()).collect()
    }

    /// An untouched base row whose key has hash `hk` and equals `want`.
    fn base_find(&self, d: &Disk, hk: u64, cols: &[usize], want: &[String]) -> Option<usize> {
        let i = d.fences.partition_point(|&f| f < hk);
        let mut pos = i.saturating_sub(1) * FENCE;
        let mut buf = vec![0u8; 1024 * REC];
        while pos < d.nrec {
            let n = (d.nrec - pos).min(1024);
            if d.base.read_exact_at(&mut buf[..n * REC], (pos * REC) as u64).is_err() { return None }
            for j in 0..n {
                let (hash, fr) = rec_at(&buf, j);
                if hash < hk { continue }
                if hash > hk { return None }
                let fr = fr as usize;
                if d.ov.touched(fr) { continue }
                if self.orig_key_vals(fr, cols).is_some_and(|v| v == want) { return Some(fr) }
            }
            pos += n;
        }
        None
    }

    fn resolve(&self, d: &Disk, r: CurRef) -> usize {
        match r { CurRef::New(pi) => self.order.as_ref().map_or(0, |o| o.cum[pi]), CurRef::File(fr) => self.view_of_file_row(d, fr) }
    }

    /// View row currently showing FILE row `fr` (slow path, used only to report a conflict).
    fn view_of_file_row(&self, d: &Disk, fr: usize) -> usize {
        let pos = match &self.sorted {
            Some(l) if fr >= l.h => (0..l.perm.len()).find(|&i| l.perm.get(i) as usize == fr - l.h).map_or(fr, |i| l.h + i),
            _ => fr,
        };
        let _ = d;
        match &self.order {
            None => pos,
            Some(o) => o.pieces.iter().enumerate().find_map(|(pi, p)| match p { Piece::File { start, len } if pos >= *start && pos < *start + *len => Some(o.cum[pi] + pos - *start), _ => None }).unwrap_or(usize::MAX),
        }
    }

    fn ensure_key_index(&mut self) -> Result<(), EditError> {
        if !self.key_is_dirty() { return Ok(()) }
        let cols = self.ukey.as_ref().unwrap().cols.clone();
        if self.idx.is_none() && self.ukey.as_ref().unwrap().disk.is_some() {
            // the table was materialized (a whole-table edit on a small table): it is in memory now, so use the memory index
            self.ukey.as_mut().unwrap().disk = None;
        }
        if self.ukey.as_ref().unwrap().disk.is_some() {
            if self.ukey.as_ref().unwrap().disk.as_ref().unwrap().h != self.header_rows() {
                let d = self.build_disk(&cols, &AtomicBool::new(false), &mut |_, _| {})?;
                let k = self.ukey.as_mut().unwrap();
                k.disk = Some(d);
                k.dirty = false;
            } else {
                let ov = self.overlay_state(&cols)?;
                let k = self.ukey.as_mut().unwrap();
                k.disk.as_mut().unwrap().ov = ov;
                k.dirty = false;
            }
        } else {
            let map = self.build_key_map(&cols, &AtomicBool::new(false))?;
            let k = self.ukey.as_mut().unwrap();
            k.map = map;
            k.dirty = false;
        }
        Ok(())
    }

    /// Before setting `(r, c) = v`: refuse if the new key exists elsewhere. Returns what to update after the edit.
    pub(crate) fn key_precheck(&mut self, r: usize, c: usize, v: &str) -> Result<Option<KeyUpdate>, EditError> {
        self.ensure_key_index()?;
        let cols = self.ukey.as_ref().unwrap().cols.clone();
        let old = self.key_hash_of(r);
        let new = hash_vals(cols.iter().map(|&k| if k == c { Cow::Borrowed(v) } else { self.get(r, k) }));
        if old == new { return Ok(None) }
        let want: Vec<String> = cols.iter().map(|&k| if k == c { v.to_string() } else { self.get(r, k).into_owned() }).collect();
        let at = match self.loc(r) { Some(crate::store::Loc::File(fr)) => Some(CurRef::File(fr)), Some(crate::store::Loc::New(pi)) => Some(CurRef::New(pi)), None => None };
        let uk = self.ukey.as_ref().unwrap();
        if let Some(n) = new {
            if let Some(d) = &uk.disk {
                if let Some(refs) = d.ov.cur.get(&n) && let Some(&o) = refs.iter().find(|&&x| Some(x) != at && self.cur_vals(d, x, &cols) == want) {
                    return Err(EditError::KeyConflict { row: r, other: self.resolve(d, o) });
                }
                if let Some(o) = self.base_find(d, n, &cols, &want) { return Err(EditError::KeyConflict { row: r, other: self.view_of_file_row(d, o) }) }
            } else if uk.map.contains_key(&n) {
                // confirm by comparing cells (a 64-bit collision is not a conflict); the scan only runs on a refusal
                let h = self.header_rows();
                let mut other = None;
                self.scan_range(h, self.nrows(), &mut |o, cells| {
                    if other.is_some() || o == r { return }
                    if cols.iter().enumerate().all(|(i, &k)| cells.get(k).map(|&x| self.value_of(x)).unwrap_or_default() == want[i]) { other = Some(o) }
                });
                if let Some(other) = other { return Err(EditError::KeyConflict { row: r, other }) }
            }
        }
        Ok(Some(KeyUpdate { old, new, at }))
    }

    pub(crate) fn key_commit(&mut self, u: KeyUpdate) {
        let Some(k) = &mut self.ukey else { return };
        if k.dirty { return }
        if let Some(d) = &mut k.disk {
            let Some(at) = u.at else { return };
            if let Some(o) = u.old && let Some(v) = d.ov.cur.get_mut(&o) { v.retain(|&x| x != at); if v.is_empty() { d.ov.cur.remove(&o); } }
            if let Some(n) = u.new { d.ov.cur.entry(n).or_default().push(at) }
            if let CurRef::File(fr) = at { d.ov.edited.insert(fr); }
            return;
        }
        if let Some(o) = u.old && let Some(n) = k.map.get_mut(&o) { if *n <= 1 { k.map.remove(&o); } else { *n -= 1 } }
        if let Some(n) = u.new { *k.map.entry(n).or_insert(0) += 1 }
    }

    /// Run a multi-cell edit as one step; on error undo whatever it did (nothing recorded, redo untouched).
    pub(crate) fn guarded(&mut self, f: impl FnOnce(&mut Table) -> Result<(), EditError>) -> Result<(), EditError> {
        let (u, r) = (self.undo.len(), self.redo.len());
        let was = self.key_is_dirty();
        let saved_redo = std::mem::take(&mut self.redo);
        let res = self.group(f);
        if res.is_err() {
            while self.undo.len() > u { let _ = self.undo(); }
            self.redo = saved_redo;
            self.redo.truncate(r);
            self.key_set_dirty(true);
            let _ = was;
        } else { drop(saved_redo) }
        res
    }
}


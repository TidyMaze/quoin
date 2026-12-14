use crate::table::{Cell, Row, Table};
use crate::types::*;
use crate::validate::quote_issue;

#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum EditError { ReadOnly(usize), OutOfRange, LastColumn, TooLarge, Cancelled, Io(String),
    /// The edit would duplicate the declared unique key: `row` is the edited row, `other` the row that already has that key.
    KeyConflict { row: usize, other: usize },
    /// The file was changed on disk under the mapping (see `Table::disk_state`).
    DiskChanged,
    /// The column is part of the declared unique key: clear the key (`clear_unique_key`) before deleting it.
    KeyColumn(usize),
    /// A prepared change (`install_unique_key`) was built before the table was edited: build it again.
    Stale }
impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EditError::ReadOnly(n) => write!(f, "read-only: {n} unresolved error(s); pick a repair action"),
            EditError::OutOfRange => write!(f, "index out of range"),
            EditError::Stale => write!(f, "the table changed since the key was built: build it again"),
            EditError::KeyColumn(c) => write!(f, "column {c} is part of the unique key"),
            EditError::LastColumn => write!(f, "cannot delete the last column"),
            EditError::KeyConflict { row, other } => write!(f, "row {row} would duplicate the unique key of row {other}"),
            EditError::DiskChanged => write!(f, "the file changed on disk: close and re-open it"),
            EditError::Cancelled => write!(f, "cancelled"),
            EditError::Io(e) => write!(f, "{e}"),
            EditError::TooLarge => write!(f, "file too large for this operation (it must touch every row): not supported on huge files"),
        }
    }
}
impl std::error::Error for EditError {}

/// Explicit repair actions (all undoable except AcceptLossy).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repair { PadRagged, NormalizeEol(Eol), FixQuotes, RenameHeaders, AcceptLossy, AcceptEncoding }

pub(crate) struct Snap { rows: Vec<Row>, dialect: Dialect, default_eol: Eol, final_eol: Eol }

pub(crate) enum Op {
    SetCell { r: usize, c: usize, cell: Cell },
    Grow { r: usize, len: usize },
    Truncate { r: usize, len: usize },
    InsertRow { at: usize, row: crate::store::Held },
    DeleteRow { at: usize },
    MoveRow { from: usize, to: usize },
    Permute { start: usize, perm: Vec<u32> },
    /// Sorted-view change. File-backed: swap the layer. Materialized (after `mat`): permute the rows by `delta` (or its inverse).
    Sort { before: Option<crate::store::Layer>, after: Option<crate::store::Layer>, delta: Option<std::sync::Arc<crate::sort::Perm>>, h: usize, fwd: bool },
    InsertCols { at: usize, cells: Vec<Option<Cell>> },
    DeleteCols { at: usize, mask: Vec<bool> },
    MoveCol { from: usize, to: usize },
    SetHeader(bool),
    SetEncoding(Encoding),
    Snap(Box<Snap>),
    Batch(Vec<Op>),
}

impl Table {
    /// Cell edits are allowed while the index is still being built (on rows already indexed); structural ones are not.
    fn check_edit(&mut self) -> Result<(), EditError> {
        if self.check_disk() { return Err(EditError::DiskChanged) }
        if !self.errors.is_empty() { return Err(EditError::ReadOnly(self.error_total)) }
        Ok(())
    }
    fn check_struct(&mut self) -> Result<(), EditError> {
        self.check_edit()?;
        if self.is_indexing() { return Err(EditError::ReadOnly(self.error_total)) }
        Ok(())
    }
    /// Operation touching every row: structural check + materialize (or refuse on huge files).
    fn check_all(&mut self) -> Result<(), EditError> { self.check_struct()?; self.ensure_mem() }

    pub(crate) fn apply(&mut self, op: Op) -> Op {
        match op {
            Op::SetCell { r, c, cell } => { let old = self.with_row_mut(r, |row| std::mem::replace(&mut row.cells[c], cell)); Op::SetCell { r, c, cell: old } }
            Op::Grow { r, len } => {
                let old = self.with_row_mut(r, |row| { let o = row.cells.len(); row.cells.resize(len, Cell::EMPTY); o });
                self.ncols = self.ncols.max(len);
                Op::Truncate { r, len: old }
            }
            Op::Truncate { r, len } => {
                let old = self.with_row_mut(r, |row| { let o = row.cells.len(); row.cells.truncate(len); o });
                self.recompute_cols();
                Op::Grow { r, len: old }
            }
            Op::InsertRow { at, row } => { self.ncols = self.ncols.max(row.width()); self.row_insert(at, row); Op::DeleteRow { at } }
            Op::DeleteRow { at } => { let row = self.row_remove(at); if row.width() >= self.ncols { self.recompute_cols() } Op::InsertRow { at, row } }
            Op::MoveRow { from, to } => { let r = self.row_remove(from); self.row_insert(to, r); Op::MoveRow { from: to, to: from } }
            Op::Permute { start, perm } => {
                self.mat();
                let n = perm.len();
                let mut old: Vec<Option<Row>> = self.rows.drain(start..start + n).map(Some).collect();
                let mut inv = vec![0u32; n];
                for (i, &p) in perm.iter().enumerate() { inv[p as usize] = i as u32 }
                let new: Vec<Row> = perm.iter().map(|&p| old[p as usize].take().unwrap()).collect();
                self.rows.splice(start..start, new);
                Op::Permute { start, perm: inv }
            }
            Op::Sort { before, after, delta, h, fwd } => {
                if self.idx.is_some() { self.sorted = if fwd { after.clone() } else { before.clone() } }
                else {
                    let d = delta.as_ref().expect("a materialized table keeps the delta of its sorts (only huge tables lack it, and they are never materialized)");
                    let mut p = d.to_vec();
                    if !fwd { let mut inv = vec![0u32; p.len()]; for (i, &x) in p.iter().enumerate() { inv[x as usize] = i as u32 } p = inv }
                    let inv = self.apply(Op::Permute { start: h, perm: p });
                    drop(inv);
                }
                Op::Sort { before, after, delta, h, fwd: !fwd }
            }
            Op::InsertCols { at, cells } => {
                self.mat();
                let mask = cells.iter().map(|c| c.is_some()).collect();
                for (row, c) in self.rows.iter_mut().zip(cells) { if let Some(c) = c { row.cells.insert(at, c) } }
                self.key_remap(|c| if c >= at { c + 1 } else { c });
                self.recompute_cols();
                Op::DeleteCols { at, mask }
            }
            Op::DeleteCols { at, mask } => {
                self.mat();
                let mut removed = Vec::with_capacity(mask.len());
                for (row, m) in self.rows.iter_mut().zip(mask) { removed.push(if m { Some(row.cells.remove(at)) } else { None }) }
                self.key_remap(|c| if c > at { c - 1 } else { c });
                self.recompute_cols();
                Op::InsertCols { at, cells: removed }
            }
            Op::MoveCol { from, to } => {
                self.mat();
                let m = from.max(to);
                for row in self.rows.iter_mut().filter(|r| r.cells.len() > m) { let c = row.cells.remove(from); row.cells.insert(to, c) }
                self.key_remap(|c| if c == from { to } else if from < to && c > from && c <= to { c - 1 } else if from > to && c >= to && c < from { c + 1 } else { c });
                Op::MoveCol { from: to, to: from }
            }
            Op::SetHeader(b) => { let old = std::mem::replace(&mut self.dialect.header, b); Op::SetHeader(old) }
            Op::SetEncoding(e) => { let old = std::mem::replace(&mut self.encoding, e); Op::SetEncoding(old) }
            Op::Snap(s) => {
                self.mat();
                let s = *s;
                let old = Snap { rows: std::mem::replace(&mut self.rows, s.rows), dialect: std::mem::replace(&mut self.dialect, s.dialect),
                    default_eol: std::mem::replace(&mut self.default_eol, s.default_eol), final_eol: std::mem::replace(&mut self.final_eol, s.final_eol) };
                self.recompute_cols();
                Op::Snap(Box::new(old))
            }
            Op::Batch(ops) => { let mut inv: Vec<Op> = ops.into_iter().map(|o| self.apply(o)).collect(); inv.reverse(); Op::Batch(inv) }
        }
    }

    pub(crate) fn exec(&mut self, op: Op) {
        let inv = self.apply(op);
        if self.clean_depth.is_some_and(|c| c > self.undo.len()) { self.clean_depth = None }
        self.undo.push(inv);
        self.redo.clear();
        self.key_dirty();
    }

    /// Run `f`; every undo entry it pushes becomes ONE undo step (nested groups flatten into the outer one).
    /// Nothing recorded if `f` edits nothing (redo is then kept).
    pub fn group<R>(&mut self, f: impl FnOnce(&mut Table) -> R) -> R {
        let start = self.undo.len();
        let r = f(self);
        if self.undo.len() > start + 1 {
            let mut inv: Vec<Op> = self.undo.drain(start..).collect();
            inv.reverse();
            // flatten nested batches so a group is always one flat list
            let flat: Vec<Op> = inv.into_iter().flat_map(|o| match o { Op::Batch(v) => v, o => vec![o] }).collect();
            self.undo.push(Op::Batch(flat));
        }
        r
    }

    pub fn undo(&mut self) -> bool {
        match self.undo.pop() {
            Some(op) => { let inv = self.apply(op); self.redo.push(inv); self.key_dirty(); self.after_history(); true }
            None => false,
        }
    }
    pub fn redo(&mut self) -> bool {
        match self.redo.pop() {
            Some(op) => { let inv = self.apply(op); self.undo.push(inv); self.key_dirty(); self.after_history(); true }
            None => false,
        }
    }
    fn after_history(&mut self) { if self.repaired { self.revalidate() } }
    /// Number of undoable steps (lets the GUI order its own history entries against the table's).
    pub fn undo_depth(&self) -> usize { self.undo.len() }
    pub fn can_undo(&self) -> bool { !self.undo.is_empty() }
    pub fn can_redo(&self) -> bool { !self.redo.is_empty() }

    fn set_ops(&mut self, r: usize, c: usize, v: &str, ops: &mut Vec<Op>) {
        let len = self.row_len(r);
        if c >= len {
            if v.is_empty() { return }
            ops.push(Op::Grow { r, len: c + 1 });
        } else if self.value_of(self.cell_at(r, c).expect("in range")) == v { return }
        let cell = self.owned(v);
        ops.push(Op::SetCell { r, c, cell });
    }
    fn run(&mut self, mut ops: Vec<Op>) {
        match ops.len() { 0 => {}, 1 => self.exec(ops.pop().unwrap()), _ => self.exec(Op::Batch(ops)) }
    }

    pub fn set_value(&mut self, r: usize, c: usize, v: &str) -> Result<(), EditError> {
        self.check_edit()?;
        if r >= self.nrows() { return Err(EditError::OutOfRange) }
        let keyed = self.key_cols().is_some_and(|k| k.contains(&c));
        let keyed = keyed && r >= self.header_rows();
        let upd = if keyed { self.key_precheck(r, c, v)? } else { None };
        let mut ops = vec![];
        self.set_ops(r, c, v, &mut ops);
        let was = self.key_is_dirty();
        self.run(ops);
        self.key_set_dirty(was); // a cell edit never needs a rebuild: the key state is updated in place
        if let Some(u) = upd { self.key_commit(u) }
        Ok(())
    }
    /// Block paste: one undo step.
    pub fn set_block(&mut self, r0: usize, c0: usize, block: &[Vec<String>]) -> Result<(), EditError> {
        self.check_edit()?;
        if r0 + block.len() > self.nrows() { return Err(EditError::OutOfRange) }
        if self.key_cols().is_some() {
            let w = block.iter().map(|l| l.len()).max().unwrap_or(0);
            if self.key_cols().is_some_and(|k| k.iter().any(|&c| c >= c0 && c < c0 + w)) {
                return self.guarded(|t| { for (i, line) in block.iter().enumerate() { for (j, v) in line.iter().enumerate() { t.set_value(r0 + i, c0 + j, v)? } } Ok(()) });
            }
        }
        let mut ops = vec![];
        for (i, line) in block.iter().enumerate() { for (j, v) in line.iter().enumerate() { self.set_ops(r0 + i, c0 + j, v, &mut ops) } }
        let was = self.key_is_dirty();
        self.run(ops);
        self.key_set_dirty(was);
        Ok(())
    }
    /// Fill a rectangle (inclusive) with one value: one undo step.
    pub fn fill(&mut self, r0: usize, r1: usize, c0: usize, c1: usize, v: &str) -> Result<(), EditError> {
        self.check_edit()?;
        if r1 >= self.nrows() || r0 > r1 || c0 > c1 { return Err(EditError::OutOfRange) }
        if self.key_cols().is_some_and(|k| k.iter().any(|&c| c >= c0 && c <= c1)) {
            return self.guarded(|t| { for r in r0..=r1 { for c in c0..=c1 { t.set_value(r, c, v)? } } Ok(()) });
        }
        let mut ops = vec![];
        for r in r0..=r1 { for c in c0..=c1 { self.set_ops(r, c, v, &mut ops) } }
        let was = self.key_is_dirty();
        self.run(ops);
        self.key_set_dirty(was);
        Ok(())
    }

    pub fn insert_row(&mut self, at: usize) -> Result<(), EditError> {
        self.check_struct()?;
        if at > self.nrows() { return Err(EditError::OutOfRange) }
        let row = Row { cells: vec![Cell::EMPTY; self.ncols.max(1)], eol: Eol::None, pre: None };
        self.exec(Op::InsertRow { at, row: crate::store::Held::Row(row) });
        Ok(())
    }
    pub fn delete_row(&mut self, at: usize) -> Result<(), EditError> {
        self.check_struct()?;
        if at >= self.nrows() { return Err(EditError::OutOfRange) }
        self.exec(Op::DeleteRow { at });
        Ok(())
    }
    pub fn duplicate_row(&mut self, at: usize) -> Result<(), EditError> {
        self.check_struct()?;
        let src = self.row_get(at).ok_or(EditError::OutOfRange)?;
        if self.key_cols().is_some() && self.key_hash_of(at).is_some() { return Err(EditError::KeyConflict { row: at + 1, other: at }) }
        let row = Row { cells: src.cells, eol: Eol::None, pre: None };
        self.exec(Op::InsertRow { at: at + 1, row: crate::store::Held::Row(row) });
        Ok(())
    }
    pub fn move_row(&mut self, from: usize, to: usize) -> Result<(), EditError> {
        self.check_struct()?;
        if from >= self.nrows() || to >= self.nrows() { return Err(EditError::OutOfRange) }
        if from != to { self.exec(Op::MoveRow { from, to }) }
        Ok(())
    }
    pub fn insert_col(&mut self, at: usize) -> Result<(), EditError> {
        self.check_all()?;
        if at > self.ncols { return Err(EditError::OutOfRange) }
        let name = format!("col{}", at + 1);
        let hdr = self.header_rows() == 1;
        let h = if hdr { Some(self.owned(&name)) } else { None };
        let cells = self.rows.iter().enumerate().map(|(i, r)| if r.cells.len() >= at { Some(if i == 0 { h.unwrap_or(Cell::EMPTY) } else { Cell::EMPTY }) } else { None }).collect();
        self.exec(Op::InsertCols { at, cells });
        Ok(())
    }
    pub fn delete_col(&mut self, at: usize) -> Result<(), EditError> {
        self.check_all()?;
        if at >= self.ncols { return Err(EditError::OutOfRange) }
        if self.ncols <= 1 { return Err(EditError::LastColumn) }
        if self.key_cols().is_some_and(|k| k.contains(&at)) { return Err(EditError::KeyColumn(at)) }
        let mask = self.rows.iter().map(|r| r.cells.len() > at).collect();
        self.exec(Op::DeleteCols { at, mask });
        Ok(())
    }
    pub fn duplicate_col(&mut self, at: usize) -> Result<(), EditError> {
        self.check_all()?;
        if at >= self.ncols { return Err(EditError::OutOfRange) }
        let cells = self.rows.iter().map(|r| r.cells.get(at).copied()).collect();
        self.exec(Op::InsertCols { at: at + 1, cells });
        Ok(())
    }
    pub fn move_col(&mut self, from: usize, to: usize) -> Result<(), EditError> {
        self.check_all()?;
        if from >= self.ncols || to >= self.ncols { return Err(EditError::OutOfRange) }
        if from != to { self.exec(Op::MoveCol { from, to }) }
        Ok(())
    }
    pub fn set_header(&mut self, on: bool) -> Result<(), EditError> {
        self.check_struct()?;
        if self.dialect.header != on { self.exec(Op::SetHeader(on)) }
        self.revalidate();
        Ok(())
    }
    pub fn set_encoding(&mut self, e: Encoding) -> Result<(), EditError> {
        self.check_edit()?;
        if self.encoding != e { self.exec(Op::SetEncoding(e)) }
        Ok(())
    }
    /// Change the dialect: every unedited cell is materialized (decoded under the old dialect) and re-serialized on save.
    pub fn set_dialect(&mut self, nd: Dialect) -> Result<(), EditError> {
        self.check_all()?;
        let rows = self.materialized_rows();
        let old = Snap { rows, dialect: nd, default_eol: self.default_eol, final_eol: self.final_eol };
        self.exec(Op::Snap(Box::new(old)));
        Ok(())
    }
    pub fn set_eol(&mut self, e: Eol) -> Result<(), EditError> {
        self.check_all()?;
        self.exec(self.eol_snap(e));
        Ok(())
    }
    fn eol_snap(&self, e: Eol) -> Op {
        let mut rows = self.rows.clone();
        for r in rows.iter_mut().filter(|r| r.eol != Eol::None) { r.eol = e }
        Op::Snap(Box::new(Snap { rows, dialect: self.dialect.clone(), default_eol: e, final_eol: if self.final_eol == Eol::None { Eol::None } else { e } }))
    }
    fn materialized_rows(&mut self) -> Vec<Row> {
        let mut rows = self.rows.clone();
        for row in rows.iter_mut() {
            for c in row.cells.iter_mut() { if !c.is_owned() { let v = self.value_of(*c).into_owned(); *c = self.owned(&v) } }
        }
        rows
    }

    /// Explicit repair of errors. Returns the number of items fixed. Undoable except AcceptLossy.
    pub fn repair(&mut self, action: Repair) -> usize {
        let mut fixed = 0;
        if !matches!(action, Repair::AcceptLossy | Repair::AcceptEncoding) && (self.is_indexing() || self.ensure_mem().is_err()) { return 0 }
        match action {
            Repair::AcceptLossy => { self.allow.lossy_utf8 = true; self.allow.encoding_mismatch = true; fixed = self.pre_errors.len() }
            Repair::AcceptEncoding => { self.allow.encoding_mismatch = true; fixed = self.pre_errors.iter().filter(|e| matches!(e.kind, crate::ErrorKind::EncodingMismatch | crate::ErrorKind::Utf16Bom)).count() }
            Repair::NormalizeEol(e) => { let op = self.eol_snap(e); self.exec(op); fixed = 1 }
            Repair::PadRagged => {
                let n = self.ncols;
                let ops: Vec<Op> = (0..self.rows.len()).filter(|&r| self.rows[r].cells.len() < n).map(|r| Op::Grow { r, len: n }).collect();
                fixed = ops.len();
                self.run(ops);
            }
            Repair::FixQuotes => {
                if let Some(q) = self.dialect.quote {
                    let mut hits = vec![];
                    for (ri, row) in self.rows.iter().enumerate() {
                        for (ci, &c) in row.cells.iter().enumerate() {
                            if !c.is_owned() && quote_issue(self.raw_of(c).as_bytes(), q, self.dialect.backslash).is_some() { hits.push((ri, ci)) }
                        }
                    }
                    let mut ops = vec![];
                    for (r, c) in hits { let v = self.value_of(self.rows[r].cells[c]).into_owned(); let cell = self.owned(&v); ops.push(Op::SetCell { r, c, cell }) }
                    fixed = ops.len();
                    self.run(ops);
                }
            }
            Repair::RenameHeaders => {
                if self.header_rows() == 1 {
                    let mut seen = std::collections::HashSet::new();
                    let mut ops = vec![];
                    for c in 0..self.rows[0].cells.len() {
                        let mut name = self.get(0, c).into_owned();
                        let orig = name.clone();
                        if name.is_empty() { name = format!("col{}", c + 1) }
                        let mut k = 2;
                        while !seen.insert(name.clone()) { name = format!("{}_{k}", if orig.is_empty() { format!("col{}", c + 1) } else { orig.clone() }); k += 1 }
                        if name != orig { let cell = self.owned(&name); ops.push(Op::SetCell { r: 0, c, cell }) }
                    }
                    fixed = ops.len();
                    self.run(ops);
                }
            }
        }
        self.repaired = true;
        self.revalidate();
        fixed
    }

    pub(crate) fn permute(&mut self, start: usize, perm: Vec<u32>) {
        if perm.iter().enumerate().all(|(i, &p)| i as u32 == p) { return }
        self.exec(Op::Permute { start, perm });
    }
}

//! Read-only description of the copy-on-write overlay of a file-backed table, for tools that scan the source file themselves
//! (SQL over an edited 10 GB table without copying it). Every call is O(pieces + edits), never O(file) (except `overlay_deleted`
//! on a SORTED view, which is O(deleted rows), capped at 4 M).
//!
//! Numbering: a "file row" is a row of the source file, the header included (file row 0 is the header when the dialect has one).
use crate::ops::EditError;
use crate::store::{Loc, Piece};
use crate::table::Table;
use std::ops::Range;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LayoutPiece {
    /// `len` consecutive source rows, in view order. With a sort layer (`OverlayLayout::sorted`) these are POSITIONS, not file rows.
    File { file_start: usize, len: usize },
    /// An inserted row (values as the user sees them).
    New(Vec<String>),
}

#[derive(Clone)]
pub struct OverlayLayout {
    pub header_rows: usize,
    /// The view, in order. File rows missing from every `File` piece are deleted.
    pub pieces: Vec<LayoutPiece>,
    /// When the view is sorted, position `p >= header_rows` shows file row `header_rows + perm.get(p - header_rows)`.
    pub sorted: Option<Arc<crate::sort::Perm>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileRow { File(usize), /// Index of the inserted-row piece in `overlay_layout().pieces`.
    New(usize) }

const MAX_DELETED_SORTED: usize = 4_000_000;

impl Table {
    /// None for a table that is fully in memory (no source file to scan).
    pub fn overlay_layout(&self) -> Option<OverlayLayout> {
        let idx = self.idx.as_ref()?;
        let pieces = match &self.order {
            None => if idx.nrows > 0 { vec![LayoutPiece::File { file_start: 0, len: idx.nrows }] } else { vec![] },
            Some(o) => o.pieces.iter().map(|p| match p {
                Piece::File { start, len } => LayoutPiece::File { file_start: *start, len: *len },
                Piece::New(row) => LayoutPiece::New(row.cells.iter().map(|&c| self.value_of(c).into_owned()).collect()),
            }).collect(),
        };
        Some(OverlayLayout { header_rows: self.header_rows(), pieces, sorted: self.sorted.as_ref().map(|l| l.perm.clone()) })
    }

    /// Edited rows that are still shown, ascending by FILE row (header = 0), with all their values. Size = number of edited rows.
    pub fn overlay_edits(&self) -> Option<Vec<(usize, Vec<String>)>> {
        self.idx.as_ref()?;
        let gone = self.overlay_deleted().ok()?;
        Some(self.edits.iter().filter(|(fr, _)| !gone.iter().any(|r| r.contains(fr)))
            .map(|(&fr, row)| (fr, row.cells.iter().map(|&c| self.value_of(c).into_owned()).collect())).collect())
    }

    /// File rows no longer shown, as ascending disjoint ranges. `TooLarge` if a sorted view has more than 4 M deleted rows.
    pub fn overlay_deleted(&self) -> Result<Vec<Range<usize>>, EditError> {
        let Some(idx) = self.idx.as_ref() else { return Ok(vec![]) };
        let Some(o) = &self.order else { return Ok(vec![]) };
        let mut cov: Vec<(usize, usize)> = o.pieces.iter().filter_map(|p| match p { Piece::File { start, len } => Some((*start, *start + *len)), _ => None }).collect();
        cov.sort_unstable();
        let (mut gaps, mut at) = (vec![], 0usize);
        for (s, e) in cov { if s > at { gaps.push(at..s) } at = at.max(e) }
        if at < idx.nrows { gaps.push(at..idx.nrows) }
        if self.sorted.is_none() { return Ok(gaps) }
        let h = self.header_rows();
        let mut rows: Vec<usize> = vec![];
        for g in gaps {
            if rows.len() + g.len() > MAX_DELETED_SORTED { return Err(EditError::TooLarge) }
            rows.extend(g.map(|p| if p >= h { h + self.sorted.as_ref().unwrap().perm.get(p - h) as usize } else { p }));
        }
        rows.sort_unstable();
        let mut out: Vec<Range<usize>> = vec![];
        for r in rows { match out.last_mut() { Some(l) if l.end == r => l.end += 1, _ => out.push(r..r + 1) } }
        Ok(out)
    }

    /// Which source row (or inserted-row piece) view row `v` shows. None past the end or for a table in memory.
    pub fn view_to_file_row(&self, v: usize) -> Option<FileRow> {
        self.idx.as_ref()?;
        match self.loc(v)? { Loc::File(fr) => Some(FileRow::File(fr)), Loc::New(pi) => Some(FileRow::New(pi)) }
    }

    /// Byte offset of a source row in the mapped file (checkpoint + a short scan).
    pub fn file_row_offset(&self, file_row: usize) -> Option<u64> { self.row_start(file_row).map(|o| o as u64) }
}

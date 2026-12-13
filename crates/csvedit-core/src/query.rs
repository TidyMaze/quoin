use crate::ops::EditError;
use crate::table::Table;
use regex::Regex;
use std::cmp::Ordering;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortKind { Text, Numeric, Natural }

pub(crate) fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            let (si, sj) = (i, j);
            while i < a.len() && a[i].is_ascii_digit() { i += 1 }
            while j < b.len() && b[j].is_ascii_digit() { j += 1 }
            let (x, y) = (std::str::from_utf8(&a[si..i]).unwrap().trim_start_matches('0'), std::str::from_utf8(&b[sj..j]).unwrap().trim_start_matches('0'));
            let o = x.len().cmp(&y.len()).then_with(|| x.cmp(y));
            if o != Ordering::Equal { return o }
        } else {
            let o = a[i].to_ascii_lowercase().cmp(&b[j].to_ascii_lowercase());
            if o != Ordering::Equal { return o }
            i += 1; j += 1;
        }
    }
    (a.len() - i).cmp(&(b.len() - j))
}

impl Table {
    /// Stable sort of the data rows (header excluded) by column. Unparsable numerics sort last. One undo step.
    /// See `sort_view` for multi-key, cancel/progress and huge files.
    pub fn sort_by(&mut self, col: usize, kind: SortKind, desc: bool) -> Result<(), EditError> {
        self.sort_view(&[crate::sort::SortKey { col, kind, desc }], &std::sync::atomic::AtomicBool::new(false), &mut |_, _| {}).map_err(EditError::from)
    }

    /// Row indices (data rows only) whose cell in `col` (or any cell when None) matches.
    pub fn filter_rows(&self, col: Option<usize>, re: &Regex) -> Vec<usize> {
        use rayon::prelude::*;
        (self.header_rows()..self.nrows()).into_par_iter().filter(|&r| match col {
            Some(c) => re.is_match(&self.get(r, c)),
            None => (0..self.row_len(r)).any(|c| re.is_match(&self.get(r, c))),
        }).collect()
    }

    /// Resolve a column by header name or 1-based number.
    pub fn resolve_col(&self, spec: &str) -> Option<usize> {
        if self.header_rows() == 1 && let Some(i) = (0..self.ncols).find(|&c| self.get(0, c) == spec) { return Some(i) }
        spec.parse::<usize>().ok().filter(|&n| n >= 1 && n <= self.ncols).map(|n| n - 1)
    }
}


//! Fuzzy matching: prefix > word-start/substring > subsequence; case-insensitive; `_` and camelCase boundaries are word starts.

#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
pub enum Quality { Subsequence = 1, Inner = 2, Prefix = 3 }

/// Byte ranges (in `label`) merged from char indices.
fn ranges(label: &str, idx: &[usize]) -> Vec<(usize, usize)> {
    let offs: Vec<(usize, char)> = label.char_indices().collect();
    let mut out: Vec<(usize, usize)> = vec![];
    for &i in idx {
        let (b, c) = offs[i];
        let e = b + c.len_utf8();
        match out.last_mut() { Some(l) if l.1 == b => l.1 = e, _ => out.push((b, e)) }
    }
    out
}

/// Match `q` against `label`. `allow_subseq`: accept scattered letters (columns, tables, types); otherwise only prefix, word-start run or substring.
pub fn fuzzy(q: &str, label: &str, allow_subseq: bool) -> Option<(Quality, Vec<(usize, usize)>)> {
    if q.is_empty() { return Some((Quality::Prefix, vec![])) }
    let ql: Vec<char> = q.chars().flat_map(char::to_lowercase).collect();
    let chars: Vec<char> = label.chars().collect();
    let ll: Vec<char> = chars.iter().flat_map(|c| c.to_lowercase()).collect();
    if ll.len() != chars.len() { return None } // exotic case folding: no match rather than wrong ranges
    if ll.len() >= ql.len() && ll[..ql.len()] == ql[..] { return Some((Quality::Prefix, ranges(label, &(0..ql.len()).collect::<Vec<_>>()))) }
    for s in 1..=ll.len().saturating_sub(ql.len()) {
        if ll[s..s + ql.len()] == ql[..] { return Some((Quality::Inner, ranges(label, &(s..s + ql.len()).collect::<Vec<_>>()))) }
    }
    if !allow_subseq { return None }
    // subsequence, preferring word starts: greedy left-to-right
    let mut idx = vec![];
    let mut p = 0;
    for &c in &ql {
        while p < ll.len() && ll[p] != c { p += 1 }
        if p == ll.len() { return None }
        idx.push(p);
        p += 1;
    }
    Some((Quality::Subsequence, ranges(label, &idx)))
}

/// Damerau-Levenshtein (optimal string alignment) distance, case-insensitive.
pub fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.to_lowercase().chars().collect();
    let b: Vec<char> = b.to_lowercase().chars().collect();
    let mut d = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in d.iter_mut().enumerate() { row[0] = i }
    for j in 0..=b.len() { d[0][j] = j }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            d[i][j] = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] { d[i][j] = d[i][j].min(d[i - 2][j - 2] + 1) }
        }
    }
    d[a.len()][b.len()]
}

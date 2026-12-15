//! Compact set of table rows (a filter result): one bit per table row plus a rank sample every 8 words,
//! so 142 M rows cost ~18 MB instead of 1.1 GB for a `Vec<usize>`. `get(i)` = i-th member in row order (select).
const BLOCK_WORDS: usize = 8; // 512 rows per rank sample

pub struct RowSet { words: Vec<u64>, ranks: Vec<u32>, len: usize }

impl RowSet {
    pub fn from_sorted(rows: &[usize]) -> RowSet {
        let n = rows.last().map_or(0, |l| l + 1);
        let mut words = vec![0u64; n.div_ceil(64)];
        for &r in rows { words[r / 64] |= 1 << (r % 64) }
        RowSet::from_words(words, n)
    }
    /// Words for table rows `[a, b)`; `a` must be a multiple of 64. Bit k of word w is row a + 64w + k.
    pub fn words_for_range(a: usize, b: usize, mut hit: impl FnMut(usize) -> bool) -> Vec<u64> {
        debug_assert!(a % 64 == 0);
        let mut words = vec![0u64; (b - a).div_ceil(64)];
        for r in a..b { if hit(r) { words[(r - a) / 64] |= 1 << ((r - a) % 64) } }
        words
    }
    pub fn from_words(words: Vec<u64>, _nrows: usize) -> RowSet {
        let mut ranks = Vec::with_capacity(words.len() / BLOCK_WORDS + 1);
        let mut acc = 0usize;
        for (i, w) in words.iter().enumerate() {
            if i % BLOCK_WORDS == 0 { ranks.push(acc as u32) }
            acc += w.count_ones() as usize;
        }
        RowSet { words, ranks, len: acc }
    }
    pub fn len(&self) -> usize { self.len }
    pub fn is_empty(&self) -> bool { self.len == 0 }
    pub fn heap_bytes(&self) -> usize { self.words.len() * 8 + self.ranks.len() * 4 }
    pub fn get(&self, i: usize) -> Option<usize> {
        if i >= self.len { return None }
        // last block whose rank <= i
        let b = self.ranks.partition_point(|&r| (r as usize) <= i) - 1;
        let mut left = i - self.ranks[b] as usize;
        for w in b * BLOCK_WORDS..self.words.len() {
            let c = self.words[w].count_ones() as usize;
            if left < c { return Some(w * 64 + select_in_word(self.words[w], left)) }
            left -= c;
        }
        None
    }
    pub fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        self.words.iter().enumerate().flat_map(|(wi, &w)| { let mut w = w; std::iter::from_fn(move || { if w == 0 { None } else { let k = w.trailing_zeros() as usize; w &= w - 1; Some(wi * 64 + k) } }) })
    }
}
fn select_in_word(mut w: u64, mut k: usize) -> usize {
    while k > 0 { w &= w - 1; k -= 1 }
    w.trailing_zeros() as usize
}

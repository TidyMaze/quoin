//! Column types, type errors, progressive column statistics, distinct values, unique keys, replace preview (design/types-stats.md).
//!
//! A type is a view, never a rewrite: nothing here modifies a cell. Detection rule: the first type (Bool, Int, Float, Date, Datetime)
//! that parses 100 % of the non-empty cells; else the best one if it parses >= 90 % (`confident` = >= 99 %, the rest are `type_errors`);
//! else Text; Text with <= 256 distinct values and <= 1 % distinct becomes Enum. A set of numbers is never read with a guessed
//! locale (`1,234` is Text unless the owner picks a locale) and `01/02/2026` is `Date` with `date_unresolved` until the order is known.
use crate::query::natural_cmp;
use crate::table::Table;
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::hash::Hasher;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColType { Empty, Int, Float, Bool, Date, Datetime, Enum, Text }
impl ColType {
    pub fn name(self) -> &'static str {
        match self { ColType::Empty => "empty", ColType::Int => "int", ColType::Float => "float", ColType::Bool => "bool", ColType::Date => "date", ColType::Datetime => "datetime", ColType::Enum => "enum", ColType::Text => "text" }
    }
}

/// Returned by the cancellable operations when the cancel flag was set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cancelled;
impl std::fmt::Display for Cancelled { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "cancelled") } }
impl std::error::Error for Cancelled {}

/// Why a long job stopped early: the caller set the cancel flag, or the file changed under the mapping (`Table::disk_state`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Stop { Cancelled, DiskChanged }
impl std::fmt::Display for Stop { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { match self { Stop::Cancelled => write!(f, "cancelled"), Stop::DiskChanged => write!(f, "the file changed on disk") } } }
impl std::error::Error for Stop {}
impl From<Cancelled> for Stop { fn from(_: Cancelled) -> Stop { Stop::Cancelled } }

// ---- numbers and locales ----
/// Decimal separator and optional thousands separator. Grouping is strict: `1,23,4` is not a number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NumLocale { pub decimal: char, pub thousands: Option<char> }
impl NumLocale {
    /// 1234.5 (the default: no thousands separator)
    pub const PLAIN: NumLocale = NumLocale { decimal: '.', thousands: None };
    /// 1,234.56
    pub const EN: NumLocale = NumLocale { decimal: '.', thousands: Some(',') };
    /// 1 234,56 (space, no-break space and narrow no-break space all read as the separator)
    pub const FR: NumLocale = NumLocale { decimal: ',', thousands: Some(' ') };
    /// 1.234,56
    pub const DE: NumLocale = NumLocale { decimal: ',', thousands: Some('.') };
    /// Decimal and thousands separators cannot be equal.
    pub fn new(decimal: char, thousands: Option<char>) -> Result<NumLocale, String> {
        if thousands == Some(decimal) { return Err("decimal and thousands separators must differ".into()) }
        Ok(NumLocale { decimal, thousands })
    }
    pub fn parse(&self, s: &str) -> Option<f64> { parse_num(s.trim(), self).map(|n| n.f64()) }
}

#[derive(Clone, Copy, Debug)]
enum Num { I(i64), F(f64) }
impl Num { fn f64(self) -> f64 { match self { Num::I(i) => i as f64, Num::F(f) => f } } }

fn is_thousands(c: char, want: char) -> bool { c == want || (want == ' ' && (c == '\u{a0}' || c == '\u{202f}')) }

fn parse_num(t: &str, loc: &NumLocale) -> Option<Num> {
    if t.is_empty() { return None }
    if *loc == NumLocale::PLAIN {
        if let Ok(i) = t.parse::<i64>() { return Some(Num::I(i)) }
        let first = t.as_bytes()[0];
        if (first.is_ascii_digit() || matches!(first, b'-' | b'+' | b'.')) && let Ok(f) = t.parse::<f64>() && f.is_finite() { return Some(Num::F(f)) }
        return None;
    }
    let (neg, body) = match t.as_bytes()[0] { b'-' => (true, &t[1..]), b'+' => (false, &t[1..]), _ => (false, t) };
    let (int_part, frac) = match body.split_once(loc.decimal) { Some((a, b)) => (a, Some(b)), None => (body, None) };
    let mut digits = String::with_capacity(body.len());
    match loc.thousands {
        Some(th) if int_part.chars().any(|c| is_thousands(c, th)) => {
            let groups: Vec<&str> = int_part.split(|c| is_thousands(c, th)).collect();
            if groups[0].is_empty() || groups[0].len() > 3 || groups[1..].iter().any(|g| g.len() != 3) { return None }
            for g in groups { if !g.bytes().all(|b| b.is_ascii_digit()) { return None } digits.push_str(g) }
        }
        _ => { if !int_part.bytes().all(|b| b.is_ascii_digit()) { return None } digits.push_str(int_part) }
    }
    match frac {
        None => { if digits.is_empty() { return None } digits.parse::<i64>().ok().map(|i| Num::I(if neg { -i } else { i })) }
        Some(f) => {
            if f.is_empty() || !f.bytes().all(|b| b.is_ascii_digit()) { return None }
            if digits.is_empty() { digits.push('0') }
            let x: f64 = format!("{digits}.{f}").parse().ok()?;
            Some(Num::F(if neg { -x } else { x }))
        }
    }
}

// ---- dates ----
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DateFmt { Auto, Iso, Dmy, Mdy, /// strftime subset: %Y %y %m %d %H %M %S, other characters literal.
    Custom(String) }

fn leap(y: i64) -> bool { (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 }
fn valid_ymd(y: i64, m: i64, d: i64) -> bool {
    (1..=12).contains(&m) && d >= 1 && d <= match m { 2 => if leap(y) { 29 } else { 28 }, 4 | 6 | 9 | 11 => 30, _ => 31 }
}
fn days(y: i64, m: i64, d: i64) -> i64 { // days since 1970-01-01 (civil calendar)
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468
}
/// (sort key, days since epoch)
type DKey = (i64, i64);
fn dkey(y: i64, m: i64, d: i64, t: (i64, i64, i64)) -> DKey { (((y * 100 + m) * 100 + d) * 1_000_000 + t.0 * 10_000 + t.1 * 100 + t.2, days(y, m, d)) }

fn num_at(b: &[u8], i: usize, n: usize) -> Option<i64> {
    let s = b.get(i..i + n)?;
    if !s.iter().all(u8::is_ascii_digit) { return None }
    Some(s.iter().fold(0i64, |a, &c| a * 10 + (c - b'0') as i64))
}
fn parse_iso_date(b: &[u8]) -> Option<DKey> {
    if b.len() != 10 || b[4] != b[7] || !matches!(b[4], b'-' | b'/') { return None }
    let (y, m, d) = (num_at(b, 0, 4)?, num_at(b, 5, 2)?, num_at(b, 8, 2)?);
    valid_ymd(y, m, d).then(|| dkey(y, m, d, (0, 0, 0)))
}
/// `YYYY-MM-DD[T ]HH:MM[:SS[.f+]][Z|+HH[:MM]]`
fn parse_datetime(t: &str) -> Option<DKey> {
    let b = t.as_bytes();
    if b.len() < 16 || !matches!(b[10], b'T' | b' ') { return None }
    let (y, m, d) = (num_at(b, 0, 4)?, num_at(b, 5, 2)?, num_at(b, 8, 2)?);
    if b[4] != b[7] || !matches!(b[4], b'-' | b'/') || !valid_ymd(y, m, d) || b[13] != b':' { return None }
    let (h, mi) = (num_at(b, 11, 2)?, num_at(b, 14, 2)?);
    let mut i = 16;
    let mut s = 0;
    if b.get(i) == Some(&b':') { s = num_at(b, i + 1, 2)?; i += 3; if b.get(i) == Some(&b'.') { let st = i + 1; i = st; while i < b.len() && b[i].is_ascii_digit() { i += 1 } if i == st { return None } } }
    if h > 23 || mi > 59 || s > 60 { return None }
    match &b[i..] {
        [] | [b'Z'] => {}
        [b'+' | b'-', rest @ ..] => { let ok = match rest.len() { 2 => num_at(rest, 0, 2).is_some(), 4 => num_at(rest, 0, 4).is_some(), 5 => rest[2] == b':' && num_at(rest, 0, 2).is_some() && num_at(rest, 3, 2).is_some(), _ => false }; if !ok { return None } }
        _ => return None,
    }
    Some(dkey(y, m, d, (h, mi, s)))
}
/// `NN/NN/YYYY` or `NN.NN.YYYY`: (valid as day-first, valid as month-first)
fn parse_slash_date(b: &[u8]) -> Option<(Option<DKey>, Option<DKey>)> {
    if b.len() < 8 || b.len() > 10 { return None }
    let sep = if b.contains(&b'/') { b'/' } else if b.contains(&b'.') { b'.' } else { return None };
    let parts: Vec<&[u8]> = b.split(|&c| c == sep).collect();
    if parts.len() != 3 || parts[2].len() != 4 || parts[0].is_empty() || parts[0].len() > 2 || parts[1].is_empty() || parts[1].len() > 2 { return None }
    let n = |p: &[u8]| num_at(p, 0, p.len());
    let (a, bb, y) = (n(parts[0])?, n(parts[1])?, n(parts[2])?);
    let dmy = valid_ymd(y, bb, a).then(|| dkey(y, bb, a, (0, 0, 0)));
    let mdy = valid_ymd(y, a, bb).then(|| dkey(y, a, bb, (0, 0, 0)));
    (dmy.is_some() || mdy.is_some()).then_some((dmy, mdy))
}
fn parse_custom(t: &str, fmt: &str) -> Option<DKey> {
    let (b, f) = (t.as_bytes(), fmt.as_bytes());
    let (mut i, mut j) = (0, 0);
    let (mut y, mut m, mut d, mut hh, mut mi, mut ss) = (None, None, None, 0, 0, 0);
    let take = |i: &mut usize, min: usize, max: usize| -> Option<i64> {
        let s = *i;
        while *i < b.len() && *i - s < max && b[*i].is_ascii_digit() { *i += 1 }
        if *i - s < min { return None }
        num_at(b, s, *i - s)
    };
    while j < f.len() {
        if f[j] == b'%' && j + 1 < f.len() {
            match f[j + 1] {
                b'Y' => y = Some(take(&mut i, 4, 4)?), b'y' => y = Some(2000 + take(&mut i, 2, 2)?),
                b'm' => m = Some(take(&mut i, 1, 2)?), b'd' => d = Some(take(&mut i, 1, 2)?),
                b'H' => hh = take(&mut i, 1, 2)?, b'M' => mi = take(&mut i, 1, 2)?, b'S' => ss = take(&mut i, 1, 2)?,
                _ => return None,
            }
            j += 2;
        } else { if b.get(i) != Some(&f[j]) { return None } i += 1; j += 1 }
    }
    if i != b.len() { return None }
    let (y, m, d) = (y?, m?, d?);
    (valid_ymd(y, m, d) && hh < 24 && mi < 60 && ss <= 60).then(|| dkey(y, m, d, (hh, mi, ss)))
}
fn parse_date_fmt(t: &str, f: &DateFmt) -> Option<DKey> {
    match f {
        DateFmt::Auto => parse_iso_date(t.as_bytes()).or_else(|| parse_slash_date(t.as_bytes()).and_then(|(a, b)| a.or(b))),
        DateFmt::Iso => parse_iso_date(t.as_bytes()),
        DateFmt::Dmy => parse_slash_date(t.as_bytes()).and_then(|x| x.0),
        DateFmt::Mdy => parse_slash_date(t.as_bytes()).and_then(|x| x.1),
        DateFmt::Custom(s) => parse_custom(t, s),
    }
}

// ---- classification ----
fn bool_vocab(t: &str) -> Option<usize> {
    let l = t.to_ascii_lowercase();
    match l.as_str() { "true" | "false" => Some(0), "yes" | "no" => Some(1), "oui" | "non" => Some(2), "t" | "f" => Some(3), _ => None }
}

#[derive(Clone, Copy)]
enum Kind { Empty, Bool(usize), Int(i64), Float(f64), DateIso(DKey), DateSlash(Option<DKey>, Option<DKey>), Datetime(DKey), Text, Ambiguous }

fn classify(v: &str, loc: &NumLocale) -> Kind {
    let t = v.trim();
    if t.is_empty() { return Kind::Empty }
    if let Some(b) = bool_vocab(t) { return Kind::Bool(b) }
    match parse_num(t, loc) { Some(Num::I(i)) => return Kind::Int(i), Some(Num::F(f)) => return Kind::Float(f), None => {} }
    if let Some(k) = parse_iso_date(t.as_bytes()) { return Kind::DateIso(k) }
    if let Some(k) = parse_datetime(t) { return Kind::Datetime(k) }
    if let Some((a, b)) = parse_slash_date(t.as_bytes()) { return Kind::DateSlash(a, b) }
    // d,ddd / dd,d: looks like a number in another locale; counted, never converted
    let b = t.as_bytes();
    if *loc == NumLocale::PLAIN && b.iter().filter(|&&c| c == b',').count() >= 1 && b.iter().all(|&c| c.is_ascii_digit() || c == b',' || c == b'.') && b[0].is_ascii_digit() { return Kind::Ambiguous }
    Kind::Text
}

/// A type override: parse as `ty` with this locale / date format. `ty` Text and Enum accept everything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeSpec { pub ty: ColType, pub locale: NumLocale, pub date: DateFmt }
impl TypeSpec {
    pub fn auto(ty: ColType) -> TypeSpec { TypeSpec { ty, locale: NumLocale::PLAIN, date: DateFmt::Auto } }
    fn parsed(&self, v: &str) -> Option<Parsed> {
        let t = v.trim();
        match self.ty {
            ColType::Int => match parse_num(t, &self.locale)? { Num::I(i) => Some(Parsed::Num(i as f64)), Num::F(_) => None },
            ColType::Float => parse_num(t, &self.locale).map(|n| Parsed::Num(n.f64())),
            ColType::Bool => bool_vocab(t).map(|_| Parsed::Other),
            ColType::Date => parse_date_fmt(t, &self.date).map(Parsed::Date),
            ColType::Datetime => parse_datetime(t).or_else(|| parse_date_fmt(t, &self.date)).map(Parsed::Date),
            ColType::Text | ColType::Enum | ColType::Empty => Some(Parsed::Other),
        }
    }
}
enum Parsed { Num(f64), Date(DKey), Other }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeError { pub row: usize, pub value: String }
#[derive(Clone, Debug)]
pub struct TypeErrors { pub col: usize, pub expected: ColType, pub total: usize, pub first: Vec<TypeError> }

// ---- sketches ----
fn hash64(b: &[u8]) -> u64 { let mut h = std::collections::hash_map::DefaultHasher::new(); h.write(b); h.finish() }

const HLL_P: u32 = 14;
#[derive(Clone)]
struct Hll { reg: Vec<u8> }
impl Hll {
    fn new() -> Hll { Hll { reg: vec![0; 1 << HLL_P] } }
    fn add(&mut self, h: u64) {
        let idx = (h >> (64 - HLL_P)) as usize;
        let rest = (h << HLL_P) | (1 << (HLL_P - 1));
        let r = rest.leading_zeros() as u8 + 1;
        if r > self.reg[idx] { self.reg[idx] = r }
    }
    fn estimate(&self) -> f64 {
        let m = self.reg.len() as f64;
        let (sum, zeros) = self.reg.iter().fold((0.0, 0usize), |(s, z), &r| (s + 2f64.powi(-(r as i32)), z + usize::from(r == 0)));
        let raw = 0.7213 / (1.0 + 1.079 / m) * m * m / sum;
        if raw <= 2.5 * m && zeros > 0 { m * (m / zeros as f64).ln() } else { raw }
    }
}

#[derive(Clone)]
struct Sample { v: Vec<f64>, seen: u64, rng: u64 }
const SAMPLE_CAP: usize = 65_536;
impl Sample {
    fn push(&mut self, x: f64) {
        self.seen += 1;
        if self.v.len() < SAMPLE_CAP { self.v.push(x); return }
        self.rng = self.rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let j = (self.rng >> 11) % self.seen;
        if (j as usize) < SAMPLE_CAP { self.v[j as usize] = x }
    }
}

#[derive(Clone, Debug)]
pub struct StatsOpts {
    /// Distinct values are counted exactly (64-bit hashes) up to this many, then estimated with a HyperLogLog (error ~0.8 %).
    pub exact_distinct_cap: usize,
    pub top_k: usize,
}
impl Default for StatsOpts { fn default() -> Self { StatsOpts { exact_distinct_cap: 5_000_000, top_k: 10 } } }

#[derive(Clone, Debug)]
pub struct ColumnStats {
    pub name: String,
    pub ty: ColType,
    /// Rows scanned so far (header excluded) and empty cells among them.
    pub count: usize,
    pub empty: usize,
    pub distinct: usize,
    /// True when `distinct` is a HyperLogLog estimate (same as `!distinct_exact`).
    pub distinct_capped: bool,
    pub distinct_exact: bool,
    pub min: Option<String>,
    pub max: Option<String>,
    pub mean: Option<f64>,
    pub median: Option<f64>,
    pub stddev: Option<f64>,
    pub min_len: Option<usize>,
    pub max_len: Option<usize>,
    /// Date / datetime columns: days between min and max.
    pub span_days: Option<i64>,
    /// parsed / non-empty, 0..=1.
    pub confidence: f64,
    /// Non-empty cells that do not parse as `ty` (they are excluded from the numeric statistics).
    pub type_errors: usize,
    /// confidence >= 99 %.
    pub confident: bool,
    /// Date column whose day/month order cannot be told yet (every cell is valid both ways).
    pub date_unresolved: bool,
    /// Cells like `1,234` read as text under the plain locale: possibly numbers in another locale.
    pub ambiguous_numbers: usize,
    /// Most frequent values with counts (exact while < 50 000 distinct values were seen).
    pub top: Vec<(String, usize)>,
    /// True until the whole column was scanned.
    pub approx: bool,
    pub pct: f32,
}

#[derive(Clone)]
pub struct StatsState {
    col: usize,
    name: String,
    spec: Option<TypeSpec>,
    opts: StatsOpts,
    next: usize,
    total: usize,
    disk: bool,
    h: usize,
    count: usize,
    empty: usize,
    parsed: usize,
    by_vocab: [usize; 4],
    n_int: usize, n_float: usize, n_iso: usize, n_slash: usize, n_dmy: usize, n_mdy: usize, n_dt: usize, n_amb: usize,
    nnum: usize, sum: f64, mean_w: f64, m2: f64, fmin: f64, fmax: f64, all_int: bool,
    dmin: Option<(DKey, String)>, dmax: Option<(DKey, String)>,
    smin: Option<String>, smax: Option<String>,
    lmin: usize, lmax: usize,
    hll: Hll,
    exact: Option<HashSet<u64>>,
    top: HashMap<String, usize>,
    sample: Sample,
}
const TOP_CAP: usize = 50_000;

impl StatsState {
    /// True when the job stopped because the file changed on disk (the numbers are partial; re-open the file).
    pub fn disk_changed(&self) -> bool { self.disk }
    pub fn pct(&self) -> f32 { if self.total == 0 { 1.0 } else { (self.next as f32 / self.total as f32).min(1.0) } }
    pub fn is_done(&self) -> bool { self.next >= self.total }
    pub fn col(&self) -> usize { self.col }

    fn feed(&mut self, v: &str) {
        self.count += 1;
        let t = v.trim();
        if t.is_empty() { self.empty += 1; return }
        let n = v.chars().count();
        self.lmin = self.lmin.min(n); self.lmax = self.lmax.max(n);
        // distinct + top values
        let h = hash64(v.as_bytes());
        self.hll.add(h);
        if let Some(set) = &mut self.exact { set.insert(h); if set.len() > self.opts.exact_distinct_cap { self.exact = None } }
        if let Some(c) = self.top.get_mut(v) { *c += 1 } else if self.top.len() < TOP_CAP { self.top.insert(v.to_string(), 1); }
        // text min / max
        if self.smin.as_ref().is_none_or(|m| natural_cmp(v, m) == std::cmp::Ordering::Less) { self.smin = Some(v.to_string()) }
        if self.smax.as_ref().is_none_or(|m| natural_cmp(v, m) == std::cmp::Ordering::Greater) { self.smax = Some(v.to_string()) }
        let num = |this: &mut StatsState, x: f64| {
            this.nnum += 1; this.sum += x; this.fmin = this.fmin.min(x); this.fmax = this.fmax.max(x);
            let d = x - this.mean_w; this.mean_w += d / this.nnum as f64; this.m2 += d * (x - this.mean_w);
            this.sample.push(x);
        };
        let date = |this: &mut StatsState, k: DKey| {
            if this.dmin.as_ref().is_none_or(|m| k.0 < m.0.0) { this.dmin = Some((k, v.to_string())) }
            if this.dmax.as_ref().is_none_or(|m| k.0 > m.0.0) { this.dmax = Some((k, v.to_string())) }
        };
        if let Some(spec) = self.spec.clone() {
            match spec.parsed(v) { Some(Parsed::Num(x)) => { self.parsed += 1; num(self, x) } Some(Parsed::Date(k)) => { self.parsed += 1; date(self, k) } Some(Parsed::Other) => self.parsed += 1, None => {} }
            return;
        }
        match classify(v, &NumLocale::PLAIN) {
            Kind::Bool(b) => self.by_vocab[b] += 1,
            Kind::Int(i) => { self.n_int += 1; num(self, i as f64) }
            Kind::Float(f) => { self.n_float += 1; self.all_int = false; num(self, f) }
            Kind::DateIso(k) => { self.n_iso += 1; date(self, k) }
            Kind::Datetime(k) => { self.n_dt += 1; date(self, k) }
            Kind::DateSlash(a, b) => {
                self.n_slash += 1;
                if a.is_some() { self.n_dmy += 1 }
                if b.is_some() { self.n_mdy += 1 }
                if let Some(k) = a.or(b) { date(self, k) }
            }
            Kind::Ambiguous => self.n_amb += 1,
            Kind::Empty | Kind::Text => {}
        }
    }

    /// Statistics of what was scanned so far (`approx` until the column is done).
    pub fn snapshot(&self) -> ColumnStats {
        let nn = self.count - self.empty;
        let date_cnt = self.n_iso + self.n_dmy.max(self.n_mdy);
        let (ty, parsed) = match &self.spec {
            Some(s) => (s.ty, self.parsed),
            None if nn == 0 => (ColType::Empty, 0),
            None => {
                let cand = [(ColType::Bool, *self.by_vocab.iter().max().unwrap()), (ColType::Int, self.n_int), (ColType::Float, self.n_int + self.n_float),
                    (ColType::Date, date_cnt), (ColType::Datetime, date_cnt + self.n_dt)];
                let best = cand.iter().fold(None::<&(ColType, usize)>, |b, c| if b.is_none_or(|b| c.1 > b.1) { Some(c) } else { b });
                match cand.iter().find(|c| c.1 == nn).or(best.filter(|c| c.1 * 10 >= nn * 9)) {
                    Some(&(t, p)) => (t, p),
                    None => (ColType::Text, nn),
                }
            }
        };
        let distinct_exact = self.exact.is_some();
        let distinct = match &self.exact { Some(s) => s.len(), None => self.hll.estimate().round() as usize };
        let ty = if ty == ColType::Text && self.spec.is_none() && distinct_exact && distinct <= 256 && distinct * 100 <= self.count { ColType::Enum } else { ty };
        let textual = matches!(ty, ColType::Text | ColType::Enum);
        let numeric = matches!(ty, ColType::Int | ColType::Float) && self.nnum > 0;
        let datey = matches!(ty, ColType::Date | ColType::Datetime) && self.dmin.is_some();
        let parsed = if textual || ty == ColType::Empty { nn } else { parsed };
        let fmt_num = |x: f64| if x.fract() == 0.0 && x.abs() < 1e15 { format!("{}", x as i64) } else { format!("{x}") };
        let mut sorted = self.sample.v.clone();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
        ColumnStats {
            name: self.name.clone(), ty, count: self.count, empty: self.empty, distinct, distinct_capped: !distinct_exact, distinct_exact,
            min: if numeric { Some(fmt_num(self.fmin)) } else if datey { self.dmin.as_ref().map(|d| d.1.clone()) } else { self.smin.clone() },
            max: if numeric { Some(fmt_num(self.fmax)) } else if datey { self.dmax.as_ref().map(|d| d.1.clone()) } else { self.smax.clone() },
            mean: numeric.then(|| self.sum / self.nnum as f64),
            median: (numeric && !sorted.is_empty()).then(|| sorted[sorted.len() / 2]),
            stddev: (numeric && self.nnum > 1).then(|| (self.m2 / (self.nnum - 1) as f64).sqrt()),
            min_len: (nn > 0).then_some(self.lmin), max_len: (nn > 0).then_some(self.lmax),
            span_days: if datey { Some(self.dmax.as_ref().unwrap().0.1 - self.dmin.as_ref().unwrap().0.1) } else { None },
            confidence: if nn == 0 { 1.0 } else { parsed as f64 / nn as f64 },
            type_errors: nn - parsed.min(nn),
            confident: parsed * 100 >= nn * 99,
            date_unresolved: self.spec.is_none() && ty == ColType::Date && self.n_iso == 0 && self.n_slash > 0 && self.n_dmy == self.n_slash && self.n_mdy == self.n_slash,
            ambiguous_numbers: self.n_amb,
            top: { let mut t: Vec<(String, usize)> = self.top.iter().map(|(k, v)| (k.clone(), *v)).collect(); t.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0))); t.truncate(self.opts.top_k); t },
            approx: !self.is_done(), pct: self.pct(),
        }
    }
}

const STATS_BLOCK: usize = 4096;

impl Table {
    pub fn stats_state(&self, col: usize, spec: Option<TypeSpec>) -> StatsState { self.stats_state_with(col, spec, &StatsOpts::default()) }

    pub fn stats_state_with(&self, col: usize, spec: Option<TypeSpec>, opts: &StatsOpts) -> StatsState {
        let h = self.header_rows();
        let name = if h == 1 { self.get(0, col).into_owned() } else { format!("col{}", col + 1) };
        StatsState { col, name, spec, opts: opts.clone(), next: 0, total: self.nrows().saturating_sub(h), disk: false, h, count: 0, empty: 0, parsed: 0, by_vocab: [0; 4],
            n_int: 0, n_float: 0, n_iso: 0, n_slash: 0, n_dmy: 0, n_mdy: 0, n_dt: 0, n_amb: 0, nnum: 0, sum: 0.0, mean_w: 0.0, m2: 0.0, fmin: f64::MAX, fmax: f64::MIN, all_int: true,
            dmin: None, dmax: None, smin: None, smax: None, lmin: usize::MAX, lmax: 0, hll: Hll::new(), exact: Some(HashSet::new()), top: HashMap::new(),
            sample: Sample { v: vec![], seen: 0, rng: 0x9E3779B97F4A7C15 } }
    }

    /// Scan up to `max_rows` more rows into `st`. True when the column is finished. The table must not be edited between steps
    /// (restart with a new state after an edit: the old numbers are stale).
    pub fn stats_step(&self, st: &mut StatsState, max_rows: usize) -> bool {
        if self.check_disk() { st.disk = true; return true }
        let end = (st.next + max_rows).min(st.total);
        if st.next < end {
            let (a, c) = (st.h + st.next, st.col);
            self.scan_range(a, st.h + end, &mut |_, cells| match cells.get(c) { Some(&cell) => st.feed(&self.value_of(cell)), None => st.feed("") });
            st.next = end;
        }
        st.is_done()
    }

    /// Run a whole column job: `progress` gets a snapshot about every 100 ms; setting `cancel` stops it and returns the partial
    /// snapshot plus the state to resume from (`stats_step` continues, it does not restart).
    pub fn column_stats_job(&self, col: usize, spec: Option<TypeSpec>, cancel: &AtomicBool, progress: &mut dyn FnMut(&ColumnStats)) -> (ColumnStats, Option<StatsState>) {
        self.column_stats_job_with(col, spec, cancel, progress, std::time::Duration::from_millis(100))
    }

    /// Same with the snapshot period given (`Duration::ZERO` = after every block of 4096 rows).
    pub fn column_stats_job_with(&self, col: usize, spec: Option<TypeSpec>, cancel: &AtomicBool, progress: &mut dyn FnMut(&ColumnStats), every: std::time::Duration) -> (ColumnStats, Option<StatsState>) {
        let mut st = self.stats_state(col, spec);
        let mut last = std::time::Instant::now();
        loop {
            if self.stats_step(&mut st, STATS_BLOCK) { return if st.disk { (st.snapshot(), Some(st)) } else { (st.snapshot(), None) } }
            if last.elapsed() >= every || cancel.load(Ordering::Relaxed) { last = std::time::Instant::now(); progress(&st.snapshot()) }
            if cancel.load(Ordering::Relaxed) { return (st.snapshot(), Some(st)) }
        }
    }

    /// Like `column_stats` on the first `max_rows` data rows only; the flag says the table has more rows (the numbers are a sample).
    pub fn column_stats_limit(&self, max_rows: usize) -> (Vec<ColumnStats>, bool) {
        use rayon::prelude::*;
        let sampled = self.nrows().saturating_sub(self.header_rows()) > max_rows;
        let v = (0..self.ncols).into_par_iter().map(|c| { let mut st = self.stats_state(c, None); self.stats_step(&mut st, max_rows); st.snapshot() }).collect();
        (v, sampled)
    }

    /// Statistics of every column (blocking, columns in parallel). Types are detected, never applied.
    pub fn column_stats(&self) -> Vec<ColumnStats> {
        use rayon::prelude::*;
        (0..self.ncols).into_par_iter().map(|c| { let mut st = self.stats_state(c, None); while !self.stats_step(&mut st, 1 << 16) {} st.snapshot() }).collect()
    }

    /// Non-empty cells of `col` that do not parse as `spec.ty` (view rows, header excluded), with the first `limit` listed.
    /// Type errors never make the table read-only and never change a cell.
    pub fn type_errors(&self, col: usize, spec: &TypeSpec, limit: usize, cancel: &AtomicBool, progress: &mut dyn FnMut(u64, u64)) -> Result<TypeErrors, Stop> {
        let h = self.header_rows();
        let n = self.nrows().saturating_sub(h);
        let mut out = TypeErrors { col, expected: spec.ty, total: 0, first: vec![] };
        let mut done = 0;
        while done < n {
            self.stop_check(cancel)?;
            let e = (done + 65_536).min(n);
            self.scan_range(h + done, h + e, &mut |r, cells| {
                let Some(&cell) = cells.get(col) else { return };
                let v = self.value_of(cell);
                if !v.trim().is_empty() && spec.parsed(&v).is_none() {
                    out.total += 1;
                    if out.first.len() < limit { out.first.push(TypeError { row: r, value: v.into_owned() }) }
                }
            });
            done = e;
            progress(done as u64, n as u64);
        }
        Ok(out)
    }
}

// ---- distinct values ----
#[derive(Clone, Debug)]
pub struct Distinct {
    /// (value, count), most frequent first, then by value. Empty when `overflow`.
    pub values: Vec<(String, usize)>,
    /// More than `limit` distinct values: the list is not offered.
    pub overflow: bool,
    /// Empty cells (not listed in `values`).
    pub empty: usize,
}

impl Table {
    pub fn distinct_values(&self, col: usize, limit: usize, cancel: &AtomicBool, progress: &mut dyn FnMut(u64, u64)) -> Result<Distinct, Stop> {
        let h = self.header_rows();
        let n = self.nrows().saturating_sub(h);
        let mut map: HashMap<String, usize> = HashMap::new();
        let (mut empty, mut done, mut overflow) = (0, 0, false);
        'outer: while done < n {
            self.stop_check(cancel)?;
            let e = (done + 16_384).min(n);
            let mut over = false;
            self.scan_range(h + done, h + e, &mut |_, cells| {
                if over { return }
                let v = cells.get(col).map(|&c| self.value_of(c));
                match v.as_deref() {
                    None | Some("") => empty += 1,
                    Some(s) => { if let Some(c) = map.get_mut(s) { *c += 1 } else if map.len() >= limit { over = true } else { map.insert(s.to_string(), 1); } }
                }
            });
            if over { overflow = true; break 'outer }
            done = e;
            progress(done as u64, n as u64);
        }
        let mut values: Vec<(String, usize)> = if overflow { vec![] } else { map.into_iter().collect() };
        values.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        Ok(Distinct { values, overflow, empty })
    }
}

// ---- unique key ----
#[derive(Clone, Debug)]
pub struct UniqueReport {
    pub checked: usize,
    /// Rows whose key repeats an earlier row's key.
    pub duplicate_rows: usize,
    /// Rows skipped because a key cell is empty (an empty key is not a key).
    pub empty_keys: usize,
    /// (first row with the key, repeating row), view rows, ascending by the repeating row; at most `limit`.
    pub examples: Vec<(usize, usize)>,
}
#[derive(Clone, Debug)]
pub struct UniqueOpts { /// Keys held in memory per bucket (16 bytes each); more rows than this means disk buckets.
    pub max_keys_in_memory: usize }
impl Default for UniqueOpts { fn default() -> Self { UniqueOpts { max_keys_in_memory: 4_000_000 } } }

impl Table {
    pub fn check_unique(&self, cols: &[usize], limit: usize, cancel: &AtomicBool, progress: &mut dyn FnMut(u64, u64)) -> Result<UniqueReport, Stop> {
        self.check_unique_with(cols, limit, cancel, progress, &UniqueOpts::default())
    }

    /// Exact (a hash match is confirmed by comparing the key cells). Memory is bounded: with fewer than `max_keys_in_memory` rows the keys
    /// are hashed in memory in one pass; above that, one scan writes (hash, row) pairs into up to 128 bucket files on disk (12 bytes per
    /// row: 1.7 GB for 142 M rows) and each bucket is then checked on its own (memory = the distinct keys of one bucket).
    pub fn check_unique_with(&self, cols: &[usize], limit: usize, cancel: &AtomicBool, progress: &mut dyn FnMut(u64, u64), o: &UniqueOpts) -> Result<UniqueReport, Stop> {
        use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
        let h = self.header_rows();
        let n = self.nrows().saturating_sub(h);
        let buckets = n.div_ceil(o.max_keys_in_memory.max(1)).clamp(1, 128);
        let total = 2 * n as u64;
        let mut rep = UniqueReport { checked: n, duplicate_rows: 0, empty_keys: 0, examples: vec![] };
        let mut mem: HashMap<u64, u32> = HashMap::new();
        let mut files: Vec<BufWriter<std::fs::File>> = vec![];
        if buckets > 1 { for _ in 0..buckets { files.push(BufWriter::with_capacity(1 << 18, tempfile::tempfile().map_err(|_| Stop::Cancelled)?)) } }
        let mut dups: Vec<(u32, usize)> = vec![];
        let mut done = 0;
        while done < n {
            self.stop_check(cancel)?;
            let e = (done + 32_768).min(n);
            let mut io_err = false;
            self.scan_range(h + done, h + e, &mut |r, cells| {
                let mut hs = std::collections::hash_map::DefaultHasher::new();
                for &c in cols {
                    let v = cells.get(c).map(|&x| self.value_of(x));
                    let s = v.as_deref().unwrap_or("");
                    if s.is_empty() { rep.empty_keys += 1; return }
                    hs.write(s.as_bytes());
                    hs.write_u8(0xff);
                }
                let k = hs.finish();
                if buckets == 1 {
                    match mem.get(&k) { Some(&first) => dups.push((first, r)), None => { mem.insert(k, r as u32); } }
                } else {
                    let w = &mut files[(k % buckets as u64) as usize];
                    io_err |= w.write_all(&k.to_le_bytes()).and_then(|_| w.write_all(&(r as u32).to_le_bytes())).is_err();
                }
            });
            if io_err { return Err(Stop::Cancelled) }
            done = e;
            progress(done as u64, total);
        }
        let confirm = |rep: &mut UniqueReport, dups: &mut Vec<(u32, usize)>| {
            for (first, r) in dups.drain(..) {
                // a 64-bit hash collision between different keys is not a duplicate
                if cols.iter().all(|&c| self.get(first as usize, c) == self.get(r, c)) {
                    rep.duplicate_rows += 1;
                    if rep.examples.len() < limit { rep.examples.push((first as usize, r)) }
                }
            }
        };
        if buckets == 1 { confirm(&mut rep, &mut dups) }
        else {
            for (bi, w) in files.into_iter().enumerate() {
                self.stop_check(cancel)?;
                let mut f = w.into_inner().map_err(|_| Stop::Cancelled)?;
                let recs = f.seek(SeekFrom::End(0)).map_err(|_| Stop::Cancelled)? as usize / 12;
                f.seek(SeekFrom::Start(0)).map_err(|_| Stop::Cancelled)?;
                let mut rd = BufReader::with_capacity(1 << 20, f);
                let mut seen: HashMap<u64, u32> = HashMap::with_capacity(recs.min(o.max_keys_in_memory * 2)); // no rehash growth (peak = 1x, not 3x)
                let mut rec = [0u8; 12];
                while rd.read_exact(&mut rec).is_ok() {
                    let k = u64::from_le_bytes(rec[..8].try_into().unwrap());
                    let r = u32::from_le_bytes(rec[8..].try_into().unwrap());
                    match seen.get(&k) { Some(&first) => dups.push((first, r as usize)), None => { seen.insert(k, r); } }
                    if dups.len() >= 65_536 { confirm(&mut rep, &mut dups) }
                }
                confirm(&mut rep, &mut dups);
                progress(n as u64 + (n as u64 * (bi as u64 + 1)) / buckets as u64, total);
            }
        }
        rep.examples.sort_by_key(|x| x.1);
        rep.examples.truncate(limit);
        Ok(rep)
    }
}

// ---- replace ----
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replacement { pub row: usize, pub col: usize, pub before: String, pub after: String }
#[derive(Clone, Copy, Debug, Default)]
pub struct ReplaceScope<'a> {
    pub col: Option<usize>,
    /// Only these view rows (ascending), e.g. a filtered view.
    pub rows: Option<&'a [usize]>,
    /// First view row to look at (default: the first data row).
    pub from_row: usize,
}

pub struct ReplaceIter<'a> { t: &'a Table, re: &'a Regex, repl: &'a str, scope: ReplaceScope<'a>, pos: usize, end: usize, h: usize, buf: std::collections::VecDeque<Replacement> }

impl Table {
    /// Lazily yields the cells `re` would change (row-major), with their replacement (`$1` groups as in `Regex::replace_all`).
    /// Nothing is modified; cells whose text would not change are skipped.
    pub fn replace_preview<'a>(&'a self, re: &'a Regex, repl: &'a str, scope: ReplaceScope<'a>) -> ReplaceIter<'a> {
        let h = self.header_rows();
        let (pos, end) = match scope.rows {
            Some(r) => (r.partition_point(|&x| x < scope.from_row.max(h)), r.len()),
            None => (scope.from_row.max(h), self.nrows()),
        };
        ReplaceIter { t: self, re, repl, scope, pos, end, h, buf: Default::default() }
    }

    /// Apply every replacement of `replace_preview` as ONE undo step; returns how many cells changed.
    pub fn replace_all(&mut self, re: &Regex, repl: &str, scope: ReplaceScope<'_>, cancel: &AtomicBool) -> Result<usize, crate::ops::EditError> {
        const BATCH: usize = 10_000;
        let mut total = 0;
        let mut res = Ok(());
        self.group(|t| {
            let mut from = scope.from_row;
            loop {
                if cancel.load(Ordering::Relaxed) { res = Err(crate::ops::EditError::Cancelled); return }
                let mut batch: Vec<Replacement> = vec![];
                let mut next_from = None;
                for x in t.replace_preview(re, repl, ReplaceScope { from_row: from, ..scope }) {
                    if batch.len() >= BATCH && batch.last().is_some_and(|l| l.row != x.row) { next_from = Some(x.row); break }
                    batch.push(x);
                }
                for x in &batch { if let Err(e) = t.set_value(x.row, x.col, &x.after) { res = Err(e); return } }
                total += batch.len();
                match next_from { Some(r) => from = r, None => return }
            }
        });
        res.map(|_| total)
    }
}

impl Iterator for ReplaceIter<'_> {
    type Item = Replacement;
    fn next(&mut self) -> Option<Replacement> {
        loop {
            if let Some(x) = self.buf.pop_front() { return Some(x) }
            if self.pos >= self.end { return None }
            let (a, b) = (self.pos, (self.pos + 512).min(self.end));
            self.pos = b;
            let (t, re, repl, col) = (self.t, self.re, self.repl, self.scope.col);
            let buf = &mut self.buf;
            let mut visit = |r: usize, cells: &[crate::table::Cell]| {
                for (c, &cell) in cells.iter().enumerate() {
                    if col.is_some_and(|k| k != c) { continue }
                    let v = t.value_of(cell);
                    if !re.is_match(&v) { continue }
                    let after = re.replace_all(&v, repl).into_owned();
                    if after != *v { buf.push_back(Replacement { row: r, col: c, before: v.into_owned(), after }) }
                }
            };
            match self.scope.rows {
                None => t.scan_range(a, b, &mut |r, cs| visit(r, cs)),
                Some(rows) => for &r in &rows[a..b] { if let Some(cs) = t.cells_of(r) { visit(r, &cs) } },
            }
            let _ = self.h;
        }
    }
}

// ---- cancellable filter ----
impl Table {
    pub(crate) fn stop_check(&self, cancel: &AtomicBool) -> Result<(), Stop> {
        if cancel.load(Ordering::Relaxed) { return Err(Stop::Cancelled) }
        if self.check_disk() { return Err(Stop::DiskChanged) }
        Ok(())
    }
    /// View rows (indices as `Table::get` takes them, so with a header the first data row is 1; the header row itself is never tested), as `u32`, whose cell in `col` (any cell when None) matches. Parallel, order kept; stops with
    /// `Err(Stop::Cancelled)` when the flag is set; `progress(rows_done, rows_total)` is called between waves.
    pub fn filter_view(&self, col: Option<usize>, re: &Regex, cancel: &AtomicBool, progress: &mut dyn FnMut(u64, u64)) -> Result<Vec<u32>, Stop> {
        use rayon::prelude::*;
        const CHUNK: usize = 32_768;
        let h = self.header_rows();
        let n = self.nrows().saturating_sub(h);
        let chunks: Vec<(usize, usize)> = (0..n).step_by(CHUNK).map(|s| (s, (s + CHUNK).min(n))).collect();
        let wave = (rayon::current_num_threads() * 4).max(1);
        let mut out: Vec<u32> = vec![];
        for (wi, w) in chunks.chunks(wave).enumerate() {
            self.stop_check(cancel)?;
            let parts: Vec<Vec<u32>> = w.par_iter().map(|&(s, e)| {
                let mut v = vec![];
                if cancel.load(Ordering::Relaxed) { return v }
                self.scan_range(h + s, h + e, &mut |r, cells| {
                    let hit = match col { Some(c) => cells.get(c).is_some_and(|&x| re.is_match(&self.value_of(x))), None => cells.iter().any(|&x| re.is_match(&self.value_of(x))) };
                    if hit { v.push(r as u32) }
                });
                v
            }).collect();
            self.stop_check(cancel)?;
            for p in parts { out.extend(p) }
            progress(((wi + 1) * wave * CHUNK).min(n) as u64, n as u64);
        }
        Ok(out)
    }
}

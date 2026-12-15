//! Redaction: what is removed or masked before anything can leave the machine.
use regex::Regex;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::LazyLock;

/// A kind of personal data replaced by a fixed token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub enum Mask {
    Email,
    Iban,
    Phone,
    Card,
}

impl Mask {
    pub const ALL: [Mask; 4] = [Mask::Email, Mask::Iban, Mask::Phone, Mask::Card];

    pub fn token(self) -> &'static str {
        match self {
            Mask::Email => "<EMAIL>",
            Mask::Iban => "<IBAN>",
            Mask::Phone => "<PHONE>",
            Mask::Card => "<CARD>",
        }
    }
}

fn re(p: &str) -> Regex {
    Regex::new(p).expect("static regex")
}

// Order matters: specific shapes first, the digit-heavy ones last.
static EMAIL: LazyLock<Regex> =
    LazyLock::new(|| re(r"[A-Za-z0-9._%+\-]+@[A-Za-z0-9\-]+(?:\.[A-Za-z0-9\-]+)*\.[A-Za-z]{2,}"));
static IBAN: LazyLock<Regex> =
    LazyLock::new(|| re(r"\b[A-Z]{2}[0-9]{2}(?: ?[0-9A-Z]{4}){2,7}(?: ?[0-9A-Z]{1,3})?\b"));
// 13 to 19 digits with optional single space/dash separators: strict on purpose (no Luhn).
static CARD: LazyLock<Regex> = LazyLock::new(|| re(r"\b(?:[0-9][ \-]?){12,18}[0-9]\b"));
static PHONE: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(?:\+|\b00)[0-9][0-9 .\-()]{6,}[0-9]|\b0[1-9](?:[ .\-]?[0-9]{2}){4}\b|\(?\b[0-9]{3}\)?[ .\-][0-9]{3}[ .\-][0-9]{4}\b")
});

fn regex_for(m: Mask) -> &'static Regex {
    match m {
        Mask::Email => &EMAIL,
        Mask::Iban => &IBAN,
        Mask::Card => &CARD,
        Mask::Phone => &PHONE,
    }
}

/// What a redaction pass did, shown to the user next to the payload.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RedactionReport {
    pub masked: BTreeMap<Mask, usize>,
    pub excluded_columns: Vec<String>,
    pub truncated_cells: usize,
    pub dropped_rows: usize,
    pub schema_only: bool,
}

impl RedactionReport {
    pub fn count(&self, m: Mask) -> usize {
        self.masked.get(&m).copied().unwrap_or(0)
    }
    pub fn total_masked(&self) -> usize {
        self.masked.values().sum()
    }
    pub(crate) fn merge_masks(&mut self, other: &RedactionReport) {
        for (m, n) in &other.masked {
            *self.masked.entry(*m).or_default() += n;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RedactionPolicy {
    pub masks: BTreeSet<Mask>,
    /// Columns (by name) that are removed entirely: name, sample values, selected cells.
    pub excluded: BTreeSet<String>,
    /// Send the schema only: no sample rows, no selected cells.
    pub schema_only: bool,
    pub max_sample_rows: usize,
    pub max_cell_chars: usize,
}

impl Default for RedactionPolicy {
    fn default() -> Self {
        Self {
            masks: Mask::ALL.into_iter().collect(),
            excluded: BTreeSet::new(),
            schema_only: false,
            max_sample_rows: 20,
            max_cell_chars: 200,
        }
    }
}

impl RedactionPolicy {
    pub fn exclude_column(&mut self, name: &str) {
        self.excluded.insert(name.to_string());
    }

    pub fn is_excluded(&self, name: &str) -> bool {
        self.excluded.contains(name)
    }

    /// Apply the enabled masks until nothing changes (so the result is a fixpoint: idempotent).
    pub fn mask_text(&self, s: &str) -> (String, RedactionReport) {
        let mut report = RedactionReport::default();
        let mut cur = s.to_string();
        for _ in 0..4 {
            let mut changed = false;
            for m in Mask::ALL {
                if !self.masks.contains(&m) {
                    continue;
                }
                let r = regex_for(m);
                let n = r.find_iter(&cur).count();
                if n > 0 {
                    cur = r.replace_all(&cur, m.token()).into_owned();
                    *report.masked.entry(m).or_default() += n;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        (cur, report)
    }

    /// Truncate then mask one cell value.
    pub(crate) fn clean_cell(&self, v: &str, report: &mut RedactionReport) -> String {
        let t: String = if v.chars().count() > self.max_cell_chars {
            report.truncated_cells += 1;
            let mut t: String = v.chars().take(self.max_cell_chars).collect();
            t.push('…');
            t
        } else {
            v.to_string()
        };
        let (out, r) = self.mask_text(&t);
        report.merge_masks(&r);
        out
    }
}


/// Local-only mapping between placeholders and the original values. It never leaves the machine:
/// no Debug output, no serialization, not part of any payload text.
#[derive(Default, Clone)]
pub struct PlaceholderMap {
    by_value: HashMap<(Mask, String), usize>,
    counters: BTreeMap<Mask, usize>,
    originals: HashMap<String, String>,
    /// `col_N` -> real column name (excluded columns).
    columns: HashMap<String, String>,
}

impl std::fmt::Debug for PlaceholderMap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PlaceholderMap({} values, {} columns; hidden)", self.originals.len(), self.columns.len())
    }
}

/// Result of mapping placeholders back: shown to the user flagged "(unmasked locally)" when `replaced > 0`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unmasked {
    pub text: String,
    pub replaced: usize,
}

static TOKEN: LazyLock<Regex> = LazyLock::new(|| re(r"<(?:EMAIL|IBAN|PHONE|CARD)_[0-9]+>"));
// In a JSON text a bare `"` is a delimiter: only `\"` can wrap an identifier.
static COL_TOKEN_JSON: LazyLock<Regex> = LazyLock::new(|| re(r#"(\\")?\bcol_([0-9]+)\b(\\")?"#));
static COL_TOKEN_PLAIN: LazyLock<Regex> = LazyLock::new(|| re(r#"(")?\bcol_([0-9]+)\b(")?"#));

impl PlaceholderMap {
    fn token_for(&mut self, m: Mask, value: &str) -> String {
        let n = match self.by_value.get(&(m, value.to_string())) {
            Some(n) => *n,
            None => {
                let c = self.counters.entry(m).or_default();
                *c += 1;
                self.by_value.insert((m, value.to_string()), *c);
                *c
            }
        };
        let tok = format!("<{}_{}>", &m.token()[1..m.token().len() - 1], n);
        self.originals.insert(tok.clone(), value.to_string());
        tok
    }

    pub(crate) fn add_column(&mut self, index0: usize, name: &str) -> String {
        let tok = format!("col_{}", index0 + 1);
        self.columns.insert(tok.clone(), name.to_string());
        tok
    }

    pub fn is_empty(&self) -> bool {
        self.originals.is_empty() && self.columns.is_empty()
    }

    /// Map placeholders back. With `json`, replacements are escaped so a JSON text stays valid JSON.
    pub fn unmask(&self, s: &str, json: bool) -> Unmasked {
        let esc = |v: &str| -> String {
            if json {
                let q = serde_json::to_string(v).unwrap_or_default();
                q[1..q.len() - 1].to_string()
            } else {
                v.to_string()
            }
        };
        let mut replaced = 0;
        let step1 = TOKEN.replace_all(s, |c: &regex::Captures| match self.originals.get(&c[0]) {
            Some(o) => {
                replaced += 1;
                esc(o)
            }
            None => c[0].to_string(),
        });
        let step2 = (if json { &COL_TOKEN_JSON } else { &COL_TOKEN_PLAIN }).replace_all(&step1, |c: &regex::Captures| {
            let tok = format!("col_{}", &c[2]);
            let Some(name) = self.columns.get(&tok) else { return c[0].to_string() };
            replaced += 1;
            let simple = !name.is_empty()
                && name.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
                && !name.starts_with(|ch: char| ch.is_ascii_digit());
            let wrapped = c.get(1).is_some() && c.get(3).is_some();
            if wrapped && !simple {
                // SQL-quoted identifier, as the model wrote it quoted
                let q = format!("\"{}\"", name.replace('"', "\"\""));
                esc(&q)
            } else if wrapped {
                esc(name)
            } else {
                // keep any stray quote char the regex swallowed on one side
                format!("{}{}{}", c.get(1).map_or("", |m| m.as_str()), esc(name), c.get(3).map_or("", |m| m.as_str()))
            }
        });
        Unmasked { text: step2.into_owned(), replaced }
    }
}

impl RedactionPolicy {
    /// Like `mask_text` but with numbered placeholders (`<EMAIL_1>`), recorded in `map` for local mapping back.
    pub fn mask_text_numbered(&self, s: &str, map: &mut PlaceholderMap) -> (String, RedactionReport) {
        let mut report = RedactionReport::default();
        let mut cur = s.to_string();
        for _ in 0..4 {
            let mut changed = false;
            for m in Mask::ALL {
                if !self.masks.contains(&m) {
                    continue;
                }
                let r = regex_for(m);
                let mut n = 0;
                let next = r.replace_all(&cur, |c: &regex::Captures| {
                    n += 1;
                    map.token_for(m, &c[0])
                });
                if n > 0 {
                    cur = next.into_owned();
                    *report.masked.entry(m).or_default() += n;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        (cur, report)
    }

    pub(crate) fn clean_cell_numbered(&self, v: &str, report: &mut RedactionReport, map: &mut PlaceholderMap) -> String {
        let t: String = if v.chars().count() > self.max_cell_chars {
            report.truncated_cells += 1;
            let mut t: String = v.chars().take(self.max_cell_chars).collect();
            t.push('…');
            t
        } else {
            v.to_string()
        };
        let (out, r) = self.mask_text_numbered(&t, map);
        report.merge_masks(&r);
        out
    }
}

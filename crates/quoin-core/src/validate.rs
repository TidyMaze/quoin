use crate::parse::scan_quoted;
use crate::table::{Cell, Table};
use crate::types::*;
use memchr::{memchr, memchr2};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    StrayQuote, UnterminatedQuote, TextAfterQuote, MixedEol, InvalidUtf8, EncodingMismatch, Utf16Bom,
    Ragged { expected: usize, found: usize }, DuplicateHeader, EmptyHeader,
}
impl ErrorKind {
    pub fn class(&self) -> &'static str {
        match self {
            ErrorKind::StrayQuote => "stray_quote", ErrorKind::UnterminatedQuote => "unterminated_quote", ErrorKind::TextAfterQuote => "text_after_quote",
            ErrorKind::MixedEol => "mixed_line_endings", ErrorKind::InvalidUtf8 => "invalid_utf8", ErrorKind::EncodingMismatch => "encoding_mismatch", ErrorKind::Utf16Bom => "utf16_bom",
            ErrorKind::Ragged { .. } => "ragged", ErrorKind::DuplicateHeader => "duplicate_header", ErrorKind::EmptyHeader => "empty_header",
        }
    }
}

/// A problem with 1-based line:col (physical line, character column) and the 0-based byte offset in the FILE
/// (for UTF-16 files and lossy-decoded text the offset is in the decoded text and approximate).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    pub kind: ErrorKind,
    pub line: Option<usize>,
    pub col: Option<usize>,
    pub offset: Option<usize>,
    pub row: Option<usize>,
    pub field: Option<usize>,
    pub message: String,
}
impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (self.line, self.col) { (Some(l), Some(c)) => write!(f, "{l}:{c}")?, _ => write!(f, "?:?")? }
        write!(f, ": {}: {}", self.kind.class(), self.message)?;
        if let Some(o) = self.offset { write!(f, " (byte {o})")? }
        Ok(())
    }
}

/// Line/col (1-based) for nondecreasing byte offsets. Line = physical line (LF, CRLF or lone CR end a line); col counts characters.
pub(crate) struct Locator { line: usize, ls: usize, p: usize }
impl Default for Locator { fn default() -> Self { Locator { line: 1, ls: 0, p: 0 } } }
impl Locator {
    pub(crate) fn locate(&mut self, bytes: &[u8], o: usize) -> (usize, usize) {
        while let Some(k) = memchr2(b'\n', b'\r', &bytes[self.p.min(bytes.len())..]) {
            let t = self.p + k;
            let end = if bytes[t] == b'\r' && bytes.get(t + 1) == Some(&b'\n') { t + 2 } else { t + 1 };
            if end <= o { self.line += 1; self.ls = end; self.p = end } else { break }
        }
        let o = o.min(bytes.len());
        let col = bytes[self.ls.min(o)..o].iter().filter(|&&b| b & 0xC0 != 0x80).count() + 1;
        (self.line, col)
    }
}
pub(crate) fn locate_many(bytes: &[u8], offs: &[usize]) -> Vec<(usize, usize)> {
    let mut l = Locator::default();
    offs.iter().map(|&o| l.locate(bytes, o)).collect()
}

pub(crate) struct Decoded { pub text: Option<String>, pub bom_len: usize, pub encoding: Encoding, pub lossy: bool, pub errors: Vec<ParseError> }

fn pre_error(kind: ErrorKind, offset: usize, msg: String, bytes: &[u8]) -> ParseError {
    let (l, c) = locate_many(bytes, &[offset])[0];
    ParseError { kind, line: Some(l), col: Some(c), offset: Some(offset), row: None, field: None, message: msg }
}

/// Fast path test for the lazy indexer: UTF-8 (optionally with BOM) and no decoding problem to report up front.
pub(crate) fn quick_utf8(bytes: &[u8], forced: Option<Encoding>) -> Option<(Encoding, usize)> {
    let (det, bom) = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) { (Encoding::Utf8Bom, 3) } else if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) { return None } else { (Encoding::Utf8, 0) };
    match forced {
        None => Some((det, bom)),
        Some(Encoding::Utf8 | Encoding::Utf8Bom) => Some(if det != Encoding::Utf8 { (det, bom) } else { (forced.unwrap(), 0) }),
        Some(_) => None,
    }
}

pub(crate) fn decode_bytes(bytes: &[u8], forced: Option<Encoding>) -> Decoded {
    let (det, bom_len) = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) { (Encoding::Utf8Bom, 3) }
        else if bytes.starts_with(&[0xFF, 0xFE]) { (Encoding::Utf16Le, 2) }
        else if bytes.starts_with(&[0xFE, 0xFF]) { (Encoding::Utf16Be, 2) } else { (Encoding::Utf8, 0) };
    let mut errors = vec![];
    let (enc, bom_len) = match forced {
        None => (det, bom_len),
        Some(f) => {
            let fam = |e: Encoding| match e { Encoding::Utf8 | Encoding::Utf8Bom => 0, Encoding::Utf16Le => 1, Encoding::Utf16Be => 2 };
            if det != Encoding::Utf8 && fam(det) != fam(f) {
                errors.push(pre_error(ErrorKind::EncodingMismatch, 0, format!("BOM says {} but {} was requested", det.name(), f.name()), bytes));
                (f, 0)
            } else if fam(det) == fam(f) && det != Encoding::Utf8 { (det, bom_len) } else { (f, 0) }
        }
    };
    if forced.is_none() && matches!(enc, Encoding::Utf16Le | Encoding::Utf16Be) {
        errors.push(pre_error(ErrorKind::Utf16Bom, 0, "UTF-16 BOM, encoding not UTF-8 (use --encoding utf-16 to opt in)".into(), bytes));
    }
    match enc {
        Encoding::Utf8 | Encoding::Utf8Bom => {
            let body = &bytes[bom_len..];
            let enc = if enc == Encoding::Utf8 && bom_len == 0 { Encoding::Utf8 } else { enc };
            match std::str::from_utf8(body) {
                Ok(_) => Decoded { text: None, bom_len, encoding: enc, lossy: false, errors },
                Err(_) => {
                    let mut offs = vec![];
                    let mut pos = 0;
                    while pos < body.len() && offs.len() < 1000 {
                        match std::str::from_utf8(&body[pos..]) {
                            Ok(_) => break,
                            Err(e) => {
                                let at = pos + e.valid_up_to();
                                offs.push(at + bom_len);
                                pos = at + e.error_len().unwrap_or(body.len() - at).max(1);
                            }
                        }
                    }
                    for (o, (l, c)) in offs.iter().zip(locate_many(bytes, &offs)) {
                        errors.push(ParseError { kind: ErrorKind::InvalidUtf8, line: Some(l), col: Some(c), offset: Some(*o), row: None, field: None, message: "invalid UTF-8 sequence".into() });
                    }
                    Decoded { text: Some(String::from_utf8_lossy(body).into_owned()), bom_len, encoding: enc, lossy: true, errors }
                }
            }
        }
        e => {
            let codec = if e == Encoding::Utf16Le { encoding_rs::UTF_16LE } else { encoding_rs::UTF_16BE };
            let body = &bytes[bom_len..];
            match codec.decode_without_bom_handling_and_without_replacement(body) {
                Some(s) => Decoded { text: Some(s.into_owned()), bom_len, encoding: e, lossy: false, errors },
                None => {
                    let (s, _) = codec.decode_without_bom_handling(body);
                    let off = bom_len + if body.len() % 2 == 1 { body.len() - 1 } else { first_bad_unit(body, e == Encoding::Utf16Le) };
                    errors.push(pre_error(ErrorKind::EncodingMismatch, 0, format!("invalid {} data at byte {off} (odd length or unpaired surrogate)", e.name()), &[]));
                    let l = errors.last_mut().unwrap();
                    l.offset = Some(off);
                    l.line = Some(1);
                    l.col = Some(1);
                    Decoded { text: Some(s.into_owned()), bom_len, encoding: e, lossy: true, errors }
                }
            }
        }
    }
}

fn first_bad_unit(b: &[u8], le: bool) -> usize {
    let u = |i: usize| if le { u16::from_le_bytes([b[i], b[i + 1]]) } else { u16::from_be_bytes([b[i], b[i + 1]]) };
    let mut i = 0;
    while i + 1 < b.len() {
        let x = u(i);
        if (0xD800..0xDC00).contains(&x) { if i + 3 < b.len() && (0xDC00..0xE000).contains(&u(i + 2)) { i += 4; continue } return i }
        if (0xDC00..0xE000).contains(&x) { return i }
        i += 2;
    }
    b.len() & !1
}

struct Raw { off: Option<usize>, kind: ErrorKind, row: usize, field: Option<usize>, msg: String }

impl Table {
    /// Recompute the error list from the current state (unedited cells carry byte offsets).
    pub fn revalidate(&mut self) {
        if self.is_indexing() { return }
        if self.idx.is_some() {
            if self.edits.is_empty() && self.order.is_none() { return }
            if self.ensure_mem().is_err() { return }
        }
        const CAP: usize = 1000;
        let a = self.allow;
        let mut errs: Vec<ParseError> = self.pre_errors.iter()
            .filter(|e| !(matches!(e.kind, ErrorKind::InvalidUtf8) && a.lossy_utf8) && !(matches!(e.kind, ErrorKind::EncodingMismatch | ErrorKind::Utf16Bom) && a.encoding_mismatch))
            .cloned().collect();
        let mut total = errs.len();
        let mut raws: Vec<Raw> = vec![];
        let push = |raws: &mut Vec<Raw>, total: &mut usize, r: Raw| { *total += 1; if raws.len() < CAP { raws.push(r) } };
        let d = self.dialect.clone();
        let expected = self.rows.first().map(|r| r.cells.len()).unwrap_or(0);
        let mut first_eol: Option<Eol> = None;
        let mut seen: std::collections::HashMap<String, usize> = Default::default();
        for (ri, row) in self.rows.iter().enumerate() {
            let row_off = row.cells.iter().find(|c| !c.is_owned()).map(|c| c.a_off());
            if let Some(q) = d.quote {
                for (ci, &cell) in row.cells.iter().enumerate() {
                    if cell.is_owned() { continue }
                    let raw = self.raw_of(cell).as_bytes();
                    let start = cell.a_off();
                    if let Some((kind, k, msg)) = quote_issue(raw, q, d.backslash) {
                        let allowed = match kind { ErrorKind::UnterminatedQuote => a.unterminated, ErrorKind::TextAfterQuote => a.text_after_quote, _ => a.stray_quotes };
                        if !allowed { push(&mut raws, &mut total, Raw { off: Some(start + k), kind, row: ri, field: Some(ci), msg: msg.into() }) }
                    }
                }
            }
            if !a.ragged && ri > 0 && row.cells.len() != expected {
                push(&mut raws, &mut total, Raw { off: row_off, kind: ErrorKind::Ragged { expected, found: row.cells.len() }, row: ri, field: None,
                    msg: format!("row has {} fields, expected {}", row.cells.len(), expected) });
            }
            if !a.mixed_eol && row.eol != Eol::None && true {
                match first_eol {
                    None => first_eol = Some(row.eol),
                    Some(e) if e != row.eol => {
                        let off = row.cells.last().filter(|c| !c.is_owned()).map(|c| c.a_off() + c.len_off());
                        push(&mut raws, &mut total, Raw { off, kind: ErrorKind::MixedEol, row: ri, field: None, msg: format!("line ending {} but file started with {}", row.eol.name(), e.name()) });
                    }
                    _ => {}
                }
            }
            if ri == 0 && d.header && !a.header_names {
                for (ci, &cell) in row.cells.iter().enumerate() {
                    let name = self.value_of(cell).into_owned();
                    let off = if cell.is_owned() { None } else { Some(cell.a_off()) };
                    if name.is_empty() {
                        push(&mut raws, &mut total, Raw { off, kind: ErrorKind::EmptyHeader, row: 0, field: Some(ci), msg: format!("header field {} is empty", ci + 1) });
                    } else if let Some(&prev) = seen.get(&name) {
                        push(&mut raws, &mut total, Raw { off, kind: ErrorKind::DuplicateHeader, row: 0, field: Some(ci), msg: format!("duplicate header name {name:?} (also field {})", prev + 1) });
                    } else { seen.insert(name, ci); }
                }
            }
        }
        raws.sort_by_key(|r| r.off.unwrap_or(usize::MAX));
        let offs: Vec<usize> = raws.iter().filter_map(|r| r.off).collect();
        let locs = locate_many(self.src.text_bytes(), &offs);
        let mut li = 0;
        for r in raws {
            let (line, col, offset) = match r.off {
                Some(o) => { let l = locs[li]; li += 1; (Some(l.0), Some(l.1), Some(o + self.base)) }
                None => (None, None, None),
            };
            errs.push(ParseError { kind: r.kind, line, col, offset, row: Some(r.row), field: r.field, message: r.msg });
        }
        self.errors = errs;
        self.error_total = total;
    }
}

impl Cell {
    pub(crate) fn a_off(&self) -> usize { self.start() }
    pub(crate) fn len_off(&self) -> usize { self.len() }
}

/// Quoting problem of one raw cell: (kind, byte index in the raw cell, message).
pub(crate) fn quote_issue(raw: &[u8], q: u8, bs: bool) -> Option<(ErrorKind, usize, &'static str)> {
    if raw.first() == Some(&q) {
        match scan_quoted(raw, 1, q, bs) {
            None => Some((ErrorKind::UnterminatedQuote, 0, "quoted field is never closed")),
            Some(e) if e < raw.len() => Some((ErrorKind::TextAfterQuote, e, "text after closing quote")),
            _ => None,
        }
    } else {
        memchr(q, raw).map(|k| (ErrorKind::StrayQuote, k, "quote inside an unquoted field"))
    }
}

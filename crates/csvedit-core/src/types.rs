use std::io;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Eol { Lf, CrLf, Cr, None }
impl Eol {
    pub fn as_str(self) -> &'static str {
        match self { Eol::Lf => "\n", Eol::CrLf => "\r\n", Eol::Cr => "\r", Eol::None => "" }
    }
    pub fn name(self) -> &'static str {
        match self { Eol::Lf => "LF", Eol::CrLf => "CRLF", Eol::Cr => "CR", Eol::None => "none" }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Encoding { Utf8, Utf8Bom, Utf16Le, Utf16Be }
impl Encoding {
    pub fn name(self) -> &'static str {
        match self { Encoding::Utf8 => "utf-8", Encoding::Utf8Bom => "utf-8-bom", Encoding::Utf16Le => "utf-16le", Encoding::Utf16Be => "utf-16be" }
    }
    pub fn parse(s: &str) -> Option<Encoding> {
        match s.to_ascii_lowercase().as_str() {
            "utf-8" | "utf8" => Some(Encoding::Utf8),
            "utf-8-bom" | "utf8-bom" => Some(Encoding::Utf8Bom),
            "utf-16le" | "utf16le" | "utf-16" => Some(Encoding::Utf16Le),
            "utf-16be" | "utf16be" => Some(Encoding::Utf16Be),
            _ => None,
        }
    }
    pub(crate) fn bom(self) -> &'static [u8] {
        match self { Encoding::Utf8 => b"", Encoding::Utf8Bom => &[0xEF, 0xBB, 0xBF], Encoding::Utf16Le => &[0xFF, 0xFE], Encoding::Utf16Be => &[0xFE, 0xFF] }
    }
}

/// How cells are delimited/quoted. `quote: None` = IANA TSV mode (no quoting).
#[derive(Clone, Debug, PartialEq)]
pub struct Dialect {
    pub delim: u8,
    pub quote: Option<u8>,
    pub backslash: bool,
    pub tsv_escapes: bool,
    pub comment: Option<u8>,
    pub header: bool,
    pub always_quote: bool,
}

/// Lenient features. All false = STRICT.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Allow {
    pub stray_quotes: bool,
    pub text_after_quote: bool,
    pub unterminated: bool,
    pub ragged: bool,
    pub mixed_eol: bool,
    pub lossy_utf8: bool,
    pub encoding_mismatch: bool,
    pub header_names: bool,
}
impl Allow {
    pub fn all() -> Allow {
        Allow { stray_quotes: true, text_after_quote: true, unterminated: true, ragged: true, mixed_eol: true, lossy_utf8: true, encoding_mismatch: true, header_names: true }
    }
    pub fn names(&self) -> Vec<&'static str> {
        let mut v = vec![];
        for (on, n) in [(self.stray_quotes, "stray-quotes"), (self.text_after_quote, "text-after-quote"), (self.unterminated, "unterminated"),
            (self.ragged, "ragged"), (self.mixed_eol, "mixed-eol"), (self.lossy_utf8, "lossy-utf8"),
            (self.encoding_mismatch, "encoding-mismatch"), (self.header_names, "header-names")] {
            if on { v.push(n) }
        }
        v
    }
}

#[derive(Clone, Debug)]
pub struct OpenOptions {
    /// Explicit delimiter. None + !sniff => `OpenError::DelimiterUnconfirmed` (from_bytes) / extension default (open).
    pub delimiter: Option<u8>,
    pub sniff: bool,
    pub quote: Option<u8>,
    pub backslash: bool,
    pub tsv_escapes: bool,
    pub comment: Option<u8>,
    pub header: bool,
    pub allow: Allow,
    pub encoding: Option<Encoding>,
}
impl Default for OpenOptions {
    fn default() -> Self {
        OpenOptions { delimiter: None, sniff: false, quote: Some(b'"'), backslash: false, tsv_escapes: false, comment: None, header: true, allow: Allow::default(), encoding: None }
    }
}

#[derive(Debug)]
pub enum OpenError {
    /// Strict mode never guesses: `proposed` is the sniffed delimiter, to be confirmed by the caller.
    DelimiterUnconfirmed { proposed: u8 },
    TooLarge,
    Io(io::Error),
}
impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpenError::DelimiterUnconfirmed { proposed } => write!(f, "delimiter not given; sniffed {:?}: pass --delimiter or --sniff to confirm", *proposed as char),
            OpenError::TooLarge => write!(f, "file larger than 4 GiB is not supported"),
            OpenError::Io(e) => write!(f, "{e}"),
        }
    }
}
impl std::error::Error for OpenError {}
impl From<io::Error> for OpenError { fn from(e: io::Error) -> Self { OpenError::Io(e) } }

/// Progress of the background row index (see `Table::index_progress`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IndexProgress { pub bytes_done: usize, pub bytes_total: usize, pub rows: usize, pub errors: usize, pub done: bool }

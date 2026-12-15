//! Tolerant SQL tokenizer: never fails, an unterminated string/comment runs to the end of the text.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tk { Word, Quoted, Str, Num, LineComment, BlockComment, Punct }

#[derive(Clone, Copy, Debug)]
pub struct Token { pub kind: Tk, pub start: usize, pub end: usize, /// string/comment/quoted ident closed
    pub closed: bool }
impl Token {
    pub fn text<'a>(&self, s: &'a str) -> &'a str { &s[self.start..self.end] }
    pub fn is_punct(&self, s: &str, p: &str) -> bool { self.kind == Tk::Punct && self.text(s) == p }
    pub fn is_kw(&self, s: &str, k: &str) -> bool { self.kind == Tk::Word && self.text(s).eq_ignore_ascii_case(k) }
    /// Identifier text: bare word as is, `"quoted"` unquoted.
    pub fn ident(&self, s: &str) -> Option<String> {
        match self.kind {
            Tk::Word => Some(self.text(s).to_string()),
            Tk::Quoted => { let t = self.text(s); let t = t.strip_prefix('"')?; let t = if self.closed { t.strip_suffix('"')? } else { t }; Some(t.replace("\"\"", "\"")) }
            _ => None,
        }
    }
}

pub fn lex(s: &str) -> Vec<Token> {
    let b = s.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let start = i;
        if c.is_ascii_whitespace() { i += 1; continue }
        if c == b'-' && b.get(i + 1) == Some(&b'-') {
            while i < b.len() && b[i] != b'\n' { i += 1 }
            out.push(Token { kind: Tk::LineComment, start, end: i, closed: i < b.len() });
        } else if c == b'/' && b.get(i + 1) == Some(&b'*') {
            i += 2;
            let mut closed = false;
            while i < b.len() { if b[i] == b'*' && b.get(i + 1) == Some(&b'/') { i += 2; closed = true; break } i += 1 }
            out.push(Token { kind: Tk::BlockComment, start, end: i, closed });
        } else if c == b'\'' || c == b'"' {
            i += 1;
            let mut closed = false;
            while i < b.len() {
                if b[i] == c { if b.get(i + 1) == Some(&c) { i += 2; continue } i += 1; closed = true; break }
                i += 1;
            }
            out.push(Token { kind: if c == b'\'' { Tk::Str } else { Tk::Quoted }, start, end: i, closed });
        } else if c.is_ascii_digit() {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'.' || b[i] == b'_') { i += 1 }
            out.push(Token { kind: Tk::Num, start, end: i, closed: true });
        } else if c.is_ascii_alphabetic() || c == b'_' || c >= 0x80 {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'$' || b[i] >= 0x80) { i += 1 }
            while !s.is_char_boundary(i) { i += 1 }
            out.push(Token { kind: Tk::Word, start, end: i, closed: true });
        } else {
            let two = s.get(i..i + 2).unwrap_or("");
            i += if matches!(two, "::" | "<=" | ">=" | "<>" | "!=" | "||" | "~~" | "->" | "==") { 2 } else { s[i..].chars().next().map_or(1, char::len_utf8) };
            out.push(Token { kind: Tk::Punct, start, end: i, closed: true });
        }
    }
    out
}

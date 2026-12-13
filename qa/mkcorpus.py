"""Deterministic corpus builder: python3 -I qa/mkcorpus.py  -> qa/corpus/*.csv|tsv + .expect.json

Sidecar schema (strict mode, default CLI flags unless "args"):
  verdict   "ok" | "error"
  class     error class name (informational; matched loosely against CLI output, case-insens.)
  line,col  1-based line, 1-based column of the first offending byte/char (col null = not checked)
  byte      0-based byte offset of the offending byte (informational)
  rows      records incl. header (ok files)      fields  fields per record (ok files)
  dialect   {delimiter, encoding}
  args      extra CLI flags needed to read the file (lenient opt-ins / dialect)
  ambiguous true = spec leaves the strict verdict open; run.sh reports INFO, never FAIL
  roundtrip true = byte-exact convert-to-same-dialect check applies
"""
import json, os, sys
D = os.path.join(os.path.dirname(os.path.abspath(__file__)), "corpus")
os.makedirs(D, exist_ok=True)
N = 0

def add(name, data, verdict="ok", **kw):
    global N
    if isinstance(data, str):
        data = data.encode("utf-8")
    p = os.path.join(D, name)
    with open(p, "wb") as f:
        f.write(data)
    e = {"verdict": verdict}
    e.update(kw)
    e.setdefault("dialect", {"delimiter": ",", "encoding": "utf-8"})
    if verdict == "ok":
        e.setdefault("roundtrip", True)
    with open(p + ".expect.json", "w") as f:
        json.dump(e, f, indent=1, sort_keys=True)
    N += 1

def err(name, data, cls, line, col, byte, **kw):
    add(name, data, "error", **{"class": cls, "line": line, "col": col, "byte": byte}, **kw)

# --- RFC 4180 valid edge cases
add("ok_basic.csv", "a,b,c\n1,2,3\n4,5,6\n", rows=3, fields=3)
add("ok_crlf.csv", "a,b\r\n1,2\r\n", rows=2, fields=2)
add("ok_lf_in_quotes.csv", 'a,b\n"x\ny",2\n', rows=2, fields=2)
add("ok_crlf_in_quotes.csv", 'a,b\r\n"x\r\ny",2\r\n', rows=2, fields=2)
add("ok_cr_in_quotes.csv", 'a,b\n"x\ry",2\n', rows=2, fields=2)
add("ok_doubled_quotes.csv", 'a,b\n"say ""hi""",2\n"""",3\n', rows=3, fields=2)
add("ok_empty_fields.csv", "a,b,c\n,,\n1,,3\n", rows=3, fields=3)
add("ok_empty_quoted.csv", 'a,b\n"",""\n', rows=2, fields=2)
add("ok_trailing_delim.csv", "a,b,c\n1,2,\n", rows=2, fields=3)
err("bad_trailing_delim_header.csv", "a,b,\n1,2,\n", "empty_header", 1, 5, 4, note="header with trailing delimiter has an empty 3rd name")
add("ok_no_final_newline.csv", "a,b\n1,2", rows=2, fields=2)
add("ok_no_final_newline_crlf.csv", "a,b\r\n1,2", rows=2, fields=2)
add("ok_single_column.csv", "a\n1\n2\n", rows=3, fields=1)
add("ok_single_column_empty_rec.csv", 'a\n""\n1\n', rows=3, fields=1)
add("ok_quoted_header_delim.csv", '"a,b",c\n1,2\n', rows=2, fields=2)
add("ok_header_only.csv", "a,b,c\n", rows=1, fields=3)
add("ok_quoted_final_no_nl.csv", 'a,b\n"x","y"', rows=2, fields=2)
add("ok_unicode.csv", "naïve,日本語,😀\né,ß,Ω\n", rows=2, fields=3)
add("ok_spaces_kept.csv", "a,b\n 1 , 2 \n", rows=2, fields=2)
add("ok_quote_mid_quoted.csv", 'a,b\n"he said ""x"" ok",2\n', rows=2, fields=2)
big = "x" * (1 << 20)
add("ok_1mb_field.csv", 'a,b\n"' + big + '",2\n', rows=2, fields=2)
add("ok_1mb_field_unquoted.csv", "a,b\n" + big + ",2\n", rows=2, fields=2)

# --- BOM / encodings
add("ok_utf8_bom.csv", b"\xef\xbb\xbfa,b\n1,2\n", rows=2, fields=2,
    dialect={"delimiter": ",", "encoding": "utf-8-bom"})
for enc, bom, label in (("utf-16-le", b"\xff\xfe", "le"), ("utf-16-be", b"\xfe\xff", "be")):
    data = bom + "a,b\n1,2\né,3\n".encode(enc)
    dl = {"delimiter": ",", "encoding": enc}
    err(f"utf16_{label}_bom.csv", data, "utf16_bom", 1, 1, 0, dialect=dl,
        note="strict: 'UTF-16 BOM, encoding not UTF-8'")
    add(f"utf16_{label}_explicit.csv", data, rows=3, fields=2, args=["--encoding", "utf-16"], dialect=dl)
err("bad_utf8_in_field.csv", b"a,b\n1,\xff\n", "invalid_utf8", 2, 3, 6)
err("bad_utf8_truncated_seq.csv", b"a,b\n1,\xe2\x82\n", "invalid_utf8", 2, 3, 6)
err("bad_utf8_overlong.csv", b"a,b\n1,\xc0\xaf\n", "invalid_utf8", 2, 3, 6)
err("bad_utf8_in_quotes.csv", b'a,b\n"x\xfey",2\n', "invalid_utf8", 2, 3, 6)
err("bad_utf8_in_header.csv", b"a,\xff\n1,2\n", "invalid_utf8", 1, 3, 2)

# --- quoting errors
err("bad_stray_quote.csv", 'a,b\nc,d"e,f\n', "stray_quote", 2, 4, 7)
err("bad_stray_quote_header.csv", 'a"x,b\n1,2\n', "stray_quote", 1, 2, 1)
err("bad_unterminated_quote.csv", 'a,b\n1,"abc\n2,3\n', "unterminated_quote", 2, 3, 6,
    positions=["2:3", "4:1"], note="open-quote position or EOF position both accepted")
err("bad_unterminated_at_eof.csv", 'a,b\n1,"abc', "unterminated_quote", 2, 3, 6,
    positions=["2:3", "2:7"])
err("bad_text_after_quote.csv", 'a,b\n"x"y,2\n', "text_after_quote", 2, 4, 7)
err("bad_text_after_quote_eol.csv", 'a,b\n1,"x" \n', "text_after_quote", 2, 6, 9)
err("bad_quote_after_doubled.csv", 'a,b\n"x"" ,2\n', "unterminated_quote", 2, 1, 4,
    positions=["2:1", "3:1", "2:9"])

# --- structure
err("bad_ragged_short.csv", "a,b,c\n1,2\n", "ragged", 2, None, 6)
err("bad_ragged_long.csv", "a,b\n1,2,3\n", "ragged", 2, None, 4)
err("bad_ragged_late.csv", "a,b\n1,2\n3,4\n5\n", "ragged", 4, None, 12)
err("bad_ragged_blank_line.csv", "a,b\n1,2\n\n3,4\n", "ragged", 3, 1, 8,
    note="blank line = 1 empty field; expected 2 fields, found 1")
err("bad_blank_after_final_crlf.csv", "a,b\r\n1,2\r\n\r\n", "ragged", 3, 1, 8,
    note="one final CRLF is the optional break; extra blank line = 1-field record")
add("ok_blank_line_single_col.csv", "a\n\n1\n", rows=3, fields=1, note="blank = one empty field, valid in 1 column")
add("ok_blank_after_final_single_col.csv", "a\n1\n\n", rows=3, fields=1)
add("ok_final_crlf_only.csv", "a,b\r\n1,2\r\n", rows=2, fields=2, note="final CRLF is not a blank record")
err("mixed_eol.csv", "a,b\r\n1,2\n3,4\r5,6\n", "mixed_line_endings", 2, 4, 8,
    note="strict: first terminator CRLF, LF at 2:4 is inconsistent")
err("mixed_eol_lf_crlf.csv", "a,b\n1,2\r\n3,4\n", "mixed_line_endings", 2, 4, 7,
    note="strict: first terminator LF, CRLF at 2:4 is inconsistent")
err("dup_header.csv", "a,a,b\n1,2,3\n", "duplicate_header", 1, 3, 2)
err("empty_header_name.csv", "a,,b\n1,2,3\n", "empty_header", 1, 3, 2, positions=["1:2", "1:3"])
err("comment_lines.csv", "# note\na,b\n1,2\n", "ragged", 2, None, 7,
    note="no --comment: '# note' is the 1-field header, so line 2 is ragged")
add("comment_lines_optin.csv", "# note\na,b\n# mid\n1,2\n", rows=2, fields=2,
    args=["--comment", "#"], roundtrip=False, note="comments skipped only via opt-in")

# --- other dialects
add("tsv_basic.tsv", "a\tb\n1\t2\n", rows=2, fields=2, dialect={"delimiter": "\t", "encoding": "utf-8"})
add("tsv_iana_escapes.tsv", "a\tb\nx\\ty\tz\\nw\\\\v\\r\n", rows=2, fields=2, args=["--tsv-escapes"],
    dialect={"delimiter": "\t", "encoding": "utf-8"},
    note="IANA tsv: \\t \\n \\r \\\\ escapes decode to tab/LF/CR/backslash; field count stays 2")
err("bad_tsv_ragged.tsv", "a\tb\n1\n", "ragged", 2, None, 4, dialect={"delimiter": "\t", "encoding": "utf-8"})
add("tsv_quote_literal.tsv", 'a\tb\n"x\t2\n', rows=2, fields=2, args=["--tsv-escapes"],
    dialect={"delimiter": "\t", "encoding": "utf-8"},
    note="in TSV a double quote is an ordinary char")
add("semicolon.csv", "a;b\n1,5;2\n", rows=2, fields=2, args=["--delimiter", ";"],
    dialect={"delimiter": ";", "encoding": "utf-8"})
add("semicolon_quoted.csv", 'a;b\n"x;y";2\n', rows=2, fields=2, args=["--delimiter", ";"],
    dialect={"delimiter": ";", "encoding": "utf-8"})
add("pipe.csv", "a|b\n1|2\n", rows=2, fields=2, args=["--delimiter", "|"], dialect={"delimiter": "|", "encoding": "utf-8"})
add("semicolon_read_as_comma.csv", "a;b\n1;2\n3\n", rows=3, fields=1, hint="--delimiter ;",
    note="strict never sniffs: plain comma parse is ok (1 field/line); validate prints non-fatal hint 'delimiter ; looks likelier, rerun with --delimiter ;'")
add("empty_file.csv", b"", rows=0, fields=0, note="zero bytes: valid, 0 rows")
err("only_newline.csv", "\n", "empty_header", 1, 1, 0, note="header is one empty field = empty header name (strict rule)")
add("bom_only.csv", b"\xef\xbb\xbf", rows=0, fields=0, dialect={"delimiter": ",", "encoding": "utf-8-bom"}, note="BOM only = empty file, derived")
add("nul_byte.csv", b"a,b\n1,\x002\n", rows=2, fields=2, note="NUL is valid UTF-8; must survive roundtrip")
print(N, "files in", D)

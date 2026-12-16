mod edit_cmd;
mod query_cmd;
use clap::{Args, Parser, Subcommand};
use quoin_core::*;
use regex::Regex;
use serde_json::{json, Value};
use std::io::{self, BufWriter, Write};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser)]
#[command(name = "quoin", version, about = "Strict-by-default CSV/TSV toolkit (RFC 4180 / IANA TSV).")]
struct Cli {
    /// Language of messages: `en` (default) or `fr`. Also read from the `QUOIN_LANG` environment variable.
    #[arg(long, global = true, value_name = "en|fr", value_parser = parse_lang)]
    lang: Option<quoin_core::lang::Lang>,
    #[command(subcommand)] cmd: Cmd }
fn parse_lang(s: &str) -> Result<quoin_core::lang::Lang, String> { quoin_core::lang::Lang::parse(s).ok_or_else(|| format!("unknown language {s:?} (en|fr)")) }

#[derive(Args, Clone)]
struct Input {
    file: PathBuf,
    /// Field delimiter: a char, `tab` or `\t`. Strict mode never guesses (a .csv/.tsv/.tab extension counts as declared).
    #[arg(short = 'd', long, alias = "delim")]
    delimiter: Option<String>,
    /// Confirm the sniffed delimiter (, ; TAB |).
    #[arg(long)] sniff: bool,
    #[arg(long)] no_header: bool,
    /// Comment line prefix (opt-in; comment lines are kept outside the grid).
    #[arg(long)] comment: Option<char>,
    /// Backslash escapes inside quotes (opt-in).
    #[arg(long)] backslash: bool,
    /// IANA TSV escapes \t \n \r \\ (opt-in).
    #[arg(long)] tsv_escapes: bool,
    /// IANA TSV mode: no quoting at all.
    #[arg(long)] tsv: bool,
    /// utf-8 | utf-8-bom | utf-16 | utf-16le | utf-16be (UTF-16 needs this explicit opt-in in strict mode).
    #[arg(long)] encoding: Option<String>,
    /// Enable every lenient feature.
    #[arg(long)] lenient: bool,
    #[arg(long)] allow_ragged: bool,
    #[arg(long)] allow_stray_quotes: bool,
    #[arg(long)] allow_text_after_quote: bool,
    #[arg(long)] allow_unterminated: bool,
    #[arg(long)] allow_mixed_eol: bool,
    #[arg(long)] allow_lossy: bool,
    #[arg(long)] allow_encoding: bool,
    #[arg(long)] allow_header_names: bool,
}

#[derive(Subcommand)]
enum Cmd {
    /// Print every error as FILE:LINE:COL; exit 1 if any.
    Validate { #[command(flatten)] i: Input },
    /// Dialect, size, row/field counts; --stats adds per-column types.
    Info { #[command(flatten)] i: Input, #[arg(long)] json: bool, #[arg(long)] stats: bool },
    /// Re-write; without --to the dialect is unchanged and bytes are identical.
    Convert { #[command(flatten)] i: Input, #[arg(long)] to: Option<String>, #[arg(long)] out_delim: Option<String>,
        #[arg(long)] no_escape: bool, #[arg(short, long)] output: Option<PathBuf> },
    /// Sort rows by one column (-c; --numeric, --natural, --desc).
    Sort { #[command(flatten)] i: Input, #[arg(short, long)] column: String, #[arg(long)] numeric: bool, #[arg(long)] natural: bool,
        #[arg(long)] desc: bool, #[arg(short, long)] output: Option<PathBuf> },
    /// SQL (DuckDB) over the file as table `t`, or --stats / --group-by / --pivot; csv|json|jsonl|md|sql|xlsx|parquet output.
    Query(query_cmd::QueryArgs),
    /// Join two files on key columns (`--with FILE2 -k id`).
    Join(query_cmd::JoinArgs),
    /// Row diff of two files by key; exit 1 when they differ.
    Diff(query_cmd::DiffArgs),
    /// Export to json|jsonl|md|sql|csv|tsv|xlsx|parquet.
    Export(query_cmd::ExportArgs),
    /// Set cells (R:C=VALUE, 0-based, header is row 0) and save atomically; unedited cells keep their raw bytes. Without -o, edits in place.
    Edit { #[command(flatten)] i: Input, #[arg(long = "set", required = true)] set: Vec<String>, #[arg(short, long)] output: Option<PathBuf> },
    /// Keep only the named columns (-c, repeatable or comma list), optionally only the first --limit rows.
    Select { #[command(flatten)] i: Input, #[arg(short, long)] column: Vec<String>, #[arg(long)] limit: Option<usize>, #[arg(short, long)] output: Option<PathBuf> },
    /// Keep the rows whose column (-c, or any column) matches --regex; --invert keeps the others.
    Filter { #[command(flatten)] i: Input, #[arg(short, long)] column: Option<String>, #[arg(long)] regex: String, #[arg(long)] invert: bool,
        #[arg(short, long)] output: Option<PathBuf> },
}

fn delim_of(s: &str) -> Result<u8, String> {
    match s { "tab" | "\\t" | "\t" => Ok(b'\t'), _ if s.len() == 1 => Ok(s.as_bytes()[0]), _ => Err(format!("bad delimiter {s:?}")) }
}

fn open(i: &Input) -> Result<Table, String> {
    let enc = match i.encoding.as_deref() {
        None => None,
        Some("utf-16") => {
            let mut b = [0u8; 2];
            let n = std::fs::File::open(&i.file).and_then(|mut f| io::Read::read(&mut f, &mut b)).map_err(|e| e.to_string())?;
            Some(if n == 2 && b == [0xFE, 0xFF] { Encoding::Utf16Be } else { Encoding::Utf16Le })
        }
        Some(e) => Some(Encoding::parse(e).ok_or(format!("unknown encoding {e}"))?),
    };
    let a = if i.lenient { Allow::all() } else {
        Allow { stray_quotes: i.allow_stray_quotes, text_after_quote: i.allow_text_after_quote, unterminated: i.allow_unterminated, ragged: i.allow_ragged,
            mixed_eol: i.allow_mixed_eol, lossy_utf8: i.allow_lossy, encoding_mismatch: i.allow_encoding, header_names: i.allow_header_names }
    };
    let o = OpenOptions { delimiter: i.delimiter.as_deref().map(delim_of).transpose()?, sniff: i.sniff, quote: if i.tsv { None } else { Some(b'"') },
        backslash: i.backslash, tsv_escapes: i.tsv_escapes, comment: i.comment.map(|c| c as u8), header: !i.no_header, allow: a, encoding: enc };
    Table::open(&i.file, &o).map_err(|e| e.to_string())
}

fn report(t: &Table, file: &std::path::Path, max: usize) {
    for e in t.errors().iter().take(max) { eprintln!("{}:{}", file.display(), e) }
    if t.error_count() > max.min(t.errors().len()) { eprintln!("... {} error(s) total", t.error_count()) }
}

/// Open and refuse when errors remain (commands that transform).
/// Expected size of an output (the input's size): the free-space check of `with_output`.
static OUT_NEED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn open_clean(i: &Input) -> Result<Table, String> {
    if let Ok(m) = std::fs::metadata(&i.file) { OUT_NEED.store(m.len(), std::sync::atomic::Ordering::Relaxed) }
    let t = open(i)?;
    if t.is_read_only() { report(&t, &i.file, 20); return Err(format!("{} error(s): fix the file or opt in with --lenient / --allow-*", t.error_count())) }
    Ok(t)
}

fn with_output(out: &Option<PathBuf>, f: impl FnOnce(&mut dyn Write) -> io::Result<()>) -> io::Result<()> {
    match out {
        None => { let so = io::stdout(); let mut w = BufWriter::with_capacity(1 << 20, so.lock()); f(&mut w)?; w.flush() }
        // `<out>.part` + free-space check + rename: a failure or a kill never leaves a half file under the final name
        Some(p) => quoin_export::write_atomic_stream(p, OUT_NEED.load(std::sync::atomic::Ordering::Relaxed), f),
    }
}

fn rows_json(t: &Table, keyed: bool) -> impl Iterator<Item = Value> + '_ {
    let h = t.header_rows();
    let names = t.header_names();
    (h..t.nrows()).map(move |r| {
        if keyed {
            let mut m = serde_json::Map::new();
            for c in 0..t.row_len(r) { m.insert(names.get(c).cloned().unwrap_or_else(|| format!("col{}", c + 1)), Value::String(t.get(r, c).into_owned())); }
            Value::Object(m)
        } else { Value::Array((0..t.row_len(r)).map(|c| Value::String(t.get(r, c).into_owned())).collect()) }
    })
}

fn md_esc(s: &str) -> String { s.replace('|', "\\|").replace("\r\n", "<br>").replace(['\n', '\r'], "<br>") }

fn run() -> Result<u8, String> {
    let cli = Cli::parse();
    let env_lang = match std::env::var("QUOIN_LANG") { Ok(v) => Some(parse_lang(&v)?), Err(_) => None };
    if let Some(l) = cli.lang.or(env_lang) { quoin_core::lang::set_lang(l) }
    match cli.cmd {
        Cmd::Validate { i } => {
            let t = match open(&i) { Ok(t) => t, Err(e) => { eprintln!("{}: {e}", i.file.display()); return Ok(2) } };
            report(&t, &i.file, 1000);
            if t.is_read_only() { println!("{}: {} error(s) [{}]", i.file.display(), t.error_count(), t.mode_label()); Ok(1) }
            else {
                println!("{}: ok, {} rows x {} fields [{}]", i.file.display(), t.nrows() - t.header_rows(), t.ncols(), t.mode_label());
                let s = t.sniff_delimiter();
                if !i.sniff && s != t.dialect().delim { println!("hint: delimiter '{}' looks likelier, rerun with --delimiter {}", s as char, if s == b'\t' { "tab".to_string() } else { (s as char).to_string() }) }
                Ok(0)
            }
        }
        Cmd::Info { i, json, stats } => {
            let t = open(&i)?;
            let d = t.dialect();
            let size = std::fs::metadata(&i.file).map(|m| m.len()).unwrap_or(0);
            let c = t.eol_counts();
            let cols = if stats { Some(t.column_stats()) } else { None };
            if json {
                let mut v = json!({"file": i.file.display().to_string(), "bytes": size, "encoding": t.encoding().name(), "mode": t.mode_label(),
                    "delimiter": (d.delim as char).to_string(), "quote": d.quote.map(|q| (q as char).to_string()), "header": d.header,
                    "rows": t.nrows() - t.header_rows(), "fields": t.ncols(), "eol": {"lf": c[0], "crlf": c[1], "cr": c[2]}, "final_newline": t.has_final_newline(),
                    "comment_lines": t.comment_lines(), "errors": t.error_count(), "lossy": t.is_lossy()});
                if let Some(cs) = &cols {
                    v["columns"] = Value::Array(cs.iter().map(|s| json!({"name": s.name, "type": s.ty.name(), "count": s.count, "empty": s.empty,
                        "distinct": s.distinct, "min": s.min, "max": s.max, "mean": s.mean})).collect());
                }
                println!("{v}");
            } else {
                println!("file       {}\nsize       {size} bytes\nencoding   {}\nmode       {}\ndelimiter  {:?}  quote {:?}\nheader     {}\nrows       {}\nfields     {}\neol        LF {} CRLF {} CR {}  final newline: {}\nerrors     {}",
                    i.file.display(), t.encoding().name(), t.mode_label(), d.delim as char, d.quote.map(|q| q as char), d.header, t.nrows() - t.header_rows(), t.ncols(), c[0], c[1], c[2], t.has_final_newline(), t.error_count());
                for s in cols.iter().flatten() { println!("  {:<20} {:<6} n={} empty={} distinct={}{} min={:?} max={:?} mean={:?}", s.name, s.ty.name(), s.count, s.empty, s.distinct, if s.distinct_capped { "+" } else { "" }, s.min, s.max, s.mean) }
            }
            Ok(0)
        }
        Cmd::Convert { i, to, out_delim, no_escape, output } => {
            let t = open_clean(&i)?;
            let res = with_output(&output, |w| match to.as_deref() {
                None => t.write_to(w),
                Some("csv") | Some("tsv") => {
                    let tsv = to.as_deref() == Some("tsv");
                    let mut d = t.dialect().clone();
                    d.delim = match &out_delim { Some(s) => delim_of(s).map_err(io::Error::other)?, None => if tsv { b'\t' } else if d.delim == b'\t' { b',' } else { d.delim } };
                    if tsv { d.quote = None; d.tsv_escapes = !no_escape } else { d.quote = Some(b'"'); d.tsv_escapes = false; d.backslash = false }
                    t.write_as(w, &d)
                }
                Some("json") => {
                    w.write_all(b"[")?;
                    for (k, v) in rows_json(&t, t.header_rows() == 1).enumerate() { if k > 0 { w.write_all(b",")? } serde_json::to_writer(&mut *w, &v)? }
                    w.write_all(b"]\n")
                }
                Some("jsonl") => { for v in rows_json(&t, t.header_rows() == 1) { serde_json::to_writer(&mut *w, &v)?; w.write_all(b"\n")? } Ok(()) }
                Some("md") => {
                    let n = t.ncols();
                    let names = t.header_names();
                    writeln!(w, "| {} |", names.iter().map(|s| md_esc(s)).collect::<Vec<_>>().join(" | "))?;
                    writeln!(w, "|{}", "---|".repeat(n))?;
                    for r in t.header_rows()..t.nrows() { writeln!(w, "| {} |", (0..n).map(|c| md_esc(&t.get(r, c))).collect::<Vec<_>>().join(" | "))? }
                    Ok(())
                }
                Some(o) => Err(io::Error::other(format!("unknown format {o} (csv|tsv|json|jsonl|md)"))),
            });
            res.map_err(|e| e.to_string())?;
            Ok(0)
        }
        Cmd::Sort { i, column, numeric, natural, desc, output } => {
            let mut t = open_clean(&i)?;
            let c = t.resolve_col(&column).ok_or(format!("no column {column:?}"))?;
            let k = if numeric { SortKind::Numeric } else if natural { SortKind::Natural } else { SortKind::Text };
            t.sort_by(c, k, desc).map_err(|e| e.to_string())?;
            with_output(&output, |w| t.write_to(w)).map_err(|e| e.to_string())?;
            Ok(0)
        }
        Cmd::Query(a) => query_cmd::query(&a),
        Cmd::Join(a) => query_cmd::join(&a),
        Cmd::Diff(a) => query_cmd::diff(&a),
        Cmd::Export(a) => query_cmd::export(&a),
        Cmd::Edit { i, set, output } => edit_cmd::run(&i, &set, output),
        Cmd::Select { i, column, limit, output } => {
            let t = open_clean(&i)?;
            let cols: Option<Vec<usize>> = if column.is_empty() { None } else {
                let mut v = vec![];
                for spec in column.iter().flat_map(|s| s.split(',')) { v.push(t.resolve_col(spec).ok_or(format!("no column {spec:?}"))?) }
                Some(v)
            };
            let h = t.header_rows();
            let end = limit.map_or(t.nrows(), |l| (h + l).min(t.nrows()));
            let rows: Vec<usize> = (0..end).collect();
            with_output(&output, |w| t.write_subset(w, &rows, cols.as_deref())).map_err(|e| e.to_string())?;
            Ok(0)
        }
        Cmd::Filter { i, column, regex, invert, output } => {
            let t = open_clean(&i)?;
            let re = Regex::new(&regex).map_err(|e| e.to_string())?;
            let c = column.map(|s| t.resolve_col(&s).ok_or(format!("no column {s:?}"))).transpose()?;
            let hit = t.filter_rows(c, &re);
            let mut rows: Vec<usize> = (0..t.header_rows()).collect();
            if invert {
                let set: std::collections::HashSet<usize> = hit.into_iter().collect();
                rows.extend((t.header_rows()..t.nrows()).filter(|r| !set.contains(r)));
            } else { rows.extend(hit) }
            with_output(&output, |w| t.write_subset(w, &rows, None)).map_err(|e| e.to_string())?;
            Ok(0)
        }
    }
}

fn main() -> ExitCode {
    match run() { Ok(c) => ExitCode::from(c), Err(e) => { eprintln!("quoin: {e}"); ExitCode::from(2) } }
}

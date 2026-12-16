//! Command-line arguments of the GUI binary, parsed here so tests check them without starting the binary (no window).
use crate::keymap::Theme;
use quoin_core::lang::Lang;
use std::path::PathBuf;

pub const USAGE: &str = "usage: quoin [--light|--dark] [--lang en|fr] [FILE...]\nenv: QUOIN_TIMING=1 QUOIN_EXIT_AFTER=secs QUOIN_AUTOSCROLL=px_per_frame";

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Args { pub lang: Option<Lang>, pub theme: Option<Theme>, pub files: Vec<PathBuf> }

#[derive(Debug, PartialEq, Eq)]
pub enum Parsed { Run(Args), Help, Error(String, i32) }

/// `args` without the program name.
pub fn parse(args: impl IntoIterator<Item = String>) -> Parsed {
    let mut out = Args::default();
    let mut lang = None;
    let mut args = args.into_iter();
    while let Some(a) = args.next() {
        if let Some(v) = a.strip_prefix("--lang=") { lang = Some(v.to_string()); continue }
        match a.as_str() {
            "--lang" => lang = args.next(),
            "--light" => out.theme = Some(Theme::Light),
            "--dark" => out.theme = Some(Theme::Dark),
            "-h" | "--help" => return Parsed::Help,
            _ => out.files.push(PathBuf::from(a)),
        }
    }
    if let Some(l) = lang {
        match Lang::parse(&l) { Some(l) => out.lang = Some(l), None => return Parsed::Error(format!("quoin: unknown language {l:?} (en|fr)"), 2) }
    }
    Parsed::Run(out)
}

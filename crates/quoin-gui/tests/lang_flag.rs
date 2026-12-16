//! T38: the `--lang` flag of the GUI. Release v0.1.3: tested on the library's argument parser (quoin_gui::cli),
//! never by spawning the binary, so a parser regression can never open a real window (headless rule, owner 2026-12-16).
use quoin_core::lang::Lang;
use quoin_gui::cli::{parse, Args, Parsed, USAGE};
use quoin_gui::keymap::Theme;

fn p(a: &[&str]) -> Parsed { parse(a.iter().map(|s| s.to_string())) }

#[test]
fn help_names_the_lang_flag() {
    assert!(USAGE.contains("--lang en|fr"), "{USAGE}");
    assert_eq!(p(&["--help"]), Parsed::Help);
    assert_eq!(p(&["-h"]), Parsed::Help);
}

#[test]
fn an_unknown_language_is_refused_before_any_window_opens() {
    for args in [&["--lang", "de"][..], &["--lang=de"][..]] {
        match p(args) {
            Parsed::Error(msg, code) => { assert_eq!(code, 2, "{args:?}"); assert!(msg.contains("unknown language"), "{msg}") }
            other => panic!("{args:?} gave {other:?}"),
        }
    }
}

#[test]
fn lang_theme_and_files_are_read() {
    assert_eq!(p(&["--lang", "fr", "--dark", "a.csv"]), Parsed::Run(Args { lang: Some(Lang::Fr), theme: Some(Theme::Dark), files: vec!["a.csv".into()] }));
    assert_eq!(p(&["--lang=en", "--light"]), Parsed::Run(Args { lang: Some(Lang::En), theme: Some(Theme::Light), files: vec![] }));
    assert_eq!(p(&[]), Parsed::Run(Args::default()));
}

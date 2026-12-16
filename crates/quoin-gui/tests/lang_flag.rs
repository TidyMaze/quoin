//! T38: the `--lang` flag of the GUI binary (the window itself is not opened for these cases).
use std::process::Command;

fn gui() -> Command { Command::new(env!("CARGO_BIN_EXE_quoin-gui")) }

#[test]
fn help_names_the_lang_flag() {
    let o = gui().arg("--help").output().unwrap();
    assert!(o.status.success());
    assert!(String::from_utf8_lossy(&o.stdout).contains("--lang en|fr"), "{}", String::from_utf8_lossy(&o.stdout));
}

#[test]
fn an_unknown_language_is_refused_before_any_window_opens() {
    let home = tempfile::tempdir().unwrap();
    for args in [&["--lang", "de"][..], &["--lang=de"][..]] {
        let o = gui().env("HOME", home.path()).args(args).output().unwrap();
        assert_eq!(o.status.code(), Some(2), "{args:?}");
        assert!(String::from_utf8_lossy(&o.stderr).contains("unknown language"), "{}", String::from_utf8_lossy(&o.stderr));
    }
}

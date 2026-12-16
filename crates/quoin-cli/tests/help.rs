//! `quoin --help`: every command has its own one-line description, and no stale "not done" text (release v0.1.3).
use std::process::Command;

fn help() -> String {
    let o = Command::new(env!("CARGO_BIN_EXE_quoin")).arg("--help").output().unwrap();
    assert!(o.status.success());
    String::from_utf8_lossy(&o.stdout).into_owned()
}
fn line(h: &str, cmd: &str) -> String {
    h.lines().find(|l| l.trim_start().starts_with(&format!("{cmd} "))).unwrap_or_else(|| panic!("no line for {cmd} in\n{h}")).trim().to_string()
}

#[test]
fn the_help_has_no_stale_text() {
    assert!(!help().contains("not done"), "{}", help());
}

#[test]
fn every_command_has_its_own_description() {
    let h = help();
    for cmd in ["validate", "info", "convert", "sort", "query", "join", "diff", "export", "edit", "select", "filter"] {
        assert!(line(&h, cmd).len() > cmd.len() + 10, "{cmd} has no description:\n{h}");
    }
    assert!(!line(&h, "query").contains("Set cells"), "{}", line(&h, "query"));
    assert!(line(&h, "edit").contains("Set cells"), "{}", line(&h, "edit"));
}

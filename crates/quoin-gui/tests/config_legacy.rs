//! T30: the config dir moved from `~/.config/csvedit` to `~/.config/quoin`. A user with only the old file keeps their settings (read once, never written back to the old dir).
use quoin_gui::keymap::{Config, Theme};

fn home(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("quoin-cfg-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn old_csvedit_config_is_read_when_the_new_one_is_absent() {
    let h = home("old");
    std::fs::create_dir_all(h.join(".config/csvedit")).unwrap();
    std::fs::write(h.join(".config/csvedit/config.toml"), "theme = \"light\"\n").unwrap();
    let (c, err) = Config::load_from(&h);
    assert!(err.is_none());
    assert_eq!(c.theme, Theme::Light);
    assert!(!h.join(".config/quoin").exists(), "loading never writes");
}

#[test]
fn new_config_wins_over_the_old_one() {
    let h = home("both");
    std::fs::create_dir_all(h.join(".config/csvedit")).unwrap();
    std::fs::create_dir_all(h.join(".config/quoin")).unwrap();
    std::fs::write(h.join(".config/csvedit/config.toml"), "theme = \"light\"\n").unwrap();
    std::fs::write(h.join(".config/quoin/config.toml"), "theme = \"dark\"\n").unwrap();
    assert_eq!(Config::load_from(&h).0.theme, Theme::Dark);
}

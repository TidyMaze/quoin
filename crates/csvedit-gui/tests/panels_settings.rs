//! Settings panel logic (design/files.md section 8, tests 35-36): theme, vim, AI and agent switches (off by default), key capture with conflicts.
use csvedit_gui::keymap::{Action, Config, KeyEv, Resolver, Theme};
use csvedit_gui::panels::settings::*;

fn st() -> SettingsState { SettingsState::new(Config::default()) }

#[test]
fn ai_and_agent_control_are_off_by_default_and_toggles_land_in_the_config() {
    let mut s = st();
    assert!(!s.config().ai && !s.config().control && !s.config().vim);
    assert_eq!(s.config().theme, Theme::Dark);
    s.set_theme(Theme::Light);
    s.set_vim(true);
    s.set_ai(true);
    s.set_control(true);
    let c = s.config().clone();
    assert!(c.ai && c.control && c.vim && c.theme == Theme::Light);
    let back = Config::from_toml(&c.to_toml()).unwrap();
    assert!(back.ai && back.control && back.vim && back.theme == Theme::Light);
}

#[test]
fn rows_show_effective_keys_and_filter_by_text() {
    let s = st();
    let rows = s.rows("");
    let save = rows.iter().find(|r| r.action == Action::Save).unwrap();
    assert_eq!(save.keys, vec!["mod+s".to_string()]);
    assert!(!save.modified);
    let f = s.rows("save");
    assert!(f.iter().any(|r| r.action == Action::Save) && f.iter().any(|r| r.action == Action::SaveAs) && f.len() < rows.len());
}

#[test]
fn capture_binds_a_free_key_and_the_resolver_honours_it() {
    let mut s = st();
    s.begin_capture(Action::Find);
    assert_eq!(s.capturing(), Some(Action::Find));
    assert_eq!(s.capture_key(&KeyEv::new("k", "mod+alt")), CaptureResult::Bound);
    assert!(s.rows("").iter().find(|r| r.action == Action::Find).unwrap().modified);
    let mut r = Resolver::new(s.config().clone());
    assert_eq!(r.resolve(&KeyEv::new("k", "mod+alt")), Some(Action::Find));
    assert_eq!(r.resolve(&KeyEv::new("f", "mod")), Some(Action::Find), "the default key stays");
    assert_eq!(s.capturing(), None);
}

#[test]
fn a_conflict_is_flagged_and_never_saved_silently() {
    let mut s = st();
    let before = s.config().clone();
    s.begin_capture(Action::Find);
    let r = s.capture_key(&KeyEv::new("w", "mod"));
    assert_eq!(r, CaptureResult::Conflict { with: Action::CloseTab, key: "mod+w".into() });
    assert_eq!(s.config().keys, before.keys, "nothing written while the conflict is open");
    assert!(s.pending_conflict().is_some());
    s.resolve_conflict(false);
    assert_eq!(s.config().keys, before.keys);
    assert!(s.pending_conflict().is_none());
    s.begin_capture(Action::Find);
    s.capture_key(&KeyEv::new("w", "mod"));
    s.resolve_conflict(true);
    let mut r = Resolver::new(s.config().clone());
    assert_eq!(r.resolve(&KeyEv::new("w", "mod")), Some(Action::Find));
}

#[test]
fn escape_cancels_and_backspace_clears() {
    let mut s = st();
    s.begin_capture(Action::Save);
    assert_eq!(s.capture_key(&KeyEv::new("escape", "")), CaptureResult::Cancelled);
    assert!(s.config().keys.is_empty());
    s.begin_capture(Action::Save);
    assert_eq!(s.capture_key(&KeyEv::new("backspace", "")), CaptureResult::Cleared);
    let mut r = Resolver::new(s.config().clone());
    assert_eq!(r.resolve(&KeyEv::new("s", "mod")), None, "the default key is masked, not deleted from the code");
    s.reset_binding(Action::Save);
    let mut r = Resolver::new(s.config().clone());
    assert_eq!(r.resolve(&KeyEv::new("s", "mod")), Some(Action::Save));
    assert!(s.config().keys.is_empty());
}

#[test]
fn a_plain_letter_cannot_be_bound_typing_must_stay_free() {
    let mut s = st();
    s.begin_capture(Action::Find);
    assert!(matches!(s.capture_key(&KeyEv::new("a", "")), CaptureResult::Refused(_)));
    assert!(matches!(s.capture_key(&KeyEv::new("a", "shift")), CaptureResult::Refused(_)));
    assert_eq!(s.capture_key(&KeyEv::new("f6", "")), CaptureResult::Bound, "function keys are fine");
}

#[test]
fn reset_all_restores_the_defaults() {
    let mut s = st();
    s.begin_capture(Action::Find);
    s.capture_key(&KeyEv::new("k", "mod+alt"));
    s.reset_all_bindings();
    assert!(s.config().keys.is_empty());
}

#[test]
fn the_toml_view_applies_or_keeps_the_previous_config_with_the_line_number() {
    let mut s = st();
    assert!(s.apply_toml("theme = \"light\"\nvim = true\nai = false\ncontrol = false\n").is_ok());
    assert_eq!(s.config().theme, Theme::Light);
    let e = s.apply_toml("theme = \"light\"\nvim = maybe\n").unwrap_err();
    assert!(e.contains("line 2") || e.contains("2:"), "{e}");
    assert_eq!(s.config().theme, Theme::Light, "the previous config is kept");
    assert!(s.apply_toml("theme = \"pink\"").is_err());
    assert!(s.apply_toml("[keys]\n\"mod+j\" = \"nope\"").is_err());
    assert!(s.toml_text().contains("theme = \"light\""));
}

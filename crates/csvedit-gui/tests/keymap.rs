use csvedit_gui::keymap::*;

fn k(key: &str, mods: &str) -> KeyEv { KeyEv::new(key, mods) }

#[test]
fn default_bindings() {
    let mut r = Resolver::new(Config::default());
    assert_eq!(r.resolve(&k("z", "mod")), Some(Action::Undo));
    assert_eq!(r.resolve(&k("z", "mod+shift")), Some(Action::Redo));
    assert_eq!(r.resolve(&k("down", "shift")), Some(Action::ExtendDown));
    assert_eq!(r.resolve(&k("down", "")), Some(Action::MoveDown));
    assert_eq!(r.resolve(&k("f2", "")), Some(Action::Edit));
    assert_eq!(r.resolve(&k("s", "mod")), Some(Action::Save));
    assert_eq!(r.resolve(&k("s", "mod+shift")), Some(Action::SaveAs));
    assert_eq!(r.resolve(&k("f1", "")), Some(Action::Help));
    assert_eq!(r.resolve(&k("j", "")), None);
}
#[test]
fn toml_overrides_and_theme() {
    let c = Config::from_toml("theme = \"light\"\nvim = false\n[keys]\n\"ctrl+j\" = \"move_down\"\n\"mod+z\" = \"redo\"\n").unwrap();
    assert_eq!(c.theme, Theme::Light);
    let mut r = Resolver::new(c);
    assert_eq!(r.resolve(&k("j", "ctrl")), Some(Action::MoveDown));
    assert_eq!(r.resolve(&k("z", "mod")), Some(Action::Redo));
    assert_eq!(r.resolve(&k("y", "mod")), Some(Action::Redo)); // untouched default stays
}
#[test]
fn bad_toml_and_unknown_action_are_errors() {
    assert!(Config::from_toml("[keys]\n\"mod+q\" = \"launch_rockets\"\n").unwrap_err().contains("launch_rockets"));
    assert!(Config::from_toml("theme = \"purple\"").is_err());
    assert!(Config::from_toml("= =").is_err());
}
#[test]
fn vim_mode() {
    let mut r = Resolver::new(Config::from_toml("vim = true").unwrap());
    assert_eq!(r.vim_mode(), VimMode::Normal);
    assert_eq!(r.resolve(&k("j", "")), Some(Action::MoveDown));
    assert_eq!(r.resolve(&k("g", "")), None);
    assert_eq!(r.resolve(&k("g", "")), Some(Action::FirstRow));
    assert_eq!(r.resolve(&k("g", "shift")), Some(Action::LastRow));
    assert_eq!(r.resolve(&k("d", "")), None);
    assert_eq!(r.resolve(&k("d", "")), Some(Action::DeleteRow));
    assert_eq!(r.resolve(&k("d", "")), None);
    assert_eq!(r.resolve(&k("j", "")), Some(Action::MoveDown)); // pending 'd' cancelled by non-matching key
    assert_eq!(r.resolve(&k("i", "")), Some(Action::Edit));
    assert_eq!(r.vim_mode(), VimMode::Insert);
    assert_eq!(r.resolve(&k("j", "")), None); // typing goes to the editor
    assert_eq!(r.resolve(&k("escape", "")), Some(Action::Escape));
    assert_eq!(r.vim_mode(), VimMode::Normal);
    assert_eq!(r.resolve(&k("u", "")), Some(Action::Undo));
    assert_eq!(r.resolve(&k("r", "ctrl")), Some(Action::Redo));
    assert_eq!(r.resolve(&k("slash", "")), Some(Action::Find));
    assert_eq!(r.resolve(&k("n", "")), Some(Action::FindNext));
    assert_eq!(r.resolve(&k("n", "shift")), Some(Action::FindPrev));
    assert_eq!(r.resolve(&k("v", "")), Some(Action::None));
    assert_eq!(r.vim_mode(), VimMode::Visual);
    assert_eq!(r.resolve(&k("j", "")), Some(Action::ExtendDown));
    assert_eq!(r.resolve(&k("escape", "")), Some(Action::Escape));
    assert_eq!(r.vim_mode(), VimMode::Normal);
}
#[test]
fn help_text_lists_bindings() {
    let r = Resolver::new(Config::default());
    let h = r.help_lines();
    assert!(h.iter().any(|(k, a)| k == "mod+s" && a == "Save"));
}

#[test]
fn ai_is_off_unless_the_config_turns_it_on() {
    use csvedit_gui::keymap::Config;
    assert!(!Config::default().ai);
    assert!(!Config::from_toml("theme = \"dark\"").unwrap().ai);
    assert!(Config::from_toml("ai = true").unwrap().ai);
}

#[test]
fn attached_mode_is_off_unless_the_config_turns_it_on() {
    use csvedit_gui::keymap::Config;
    assert!(!Config::default().control);
    assert!(Config::from_toml("control = true").unwrap().control);
}

#[test]
fn config_writes_toml_that_reads_back_the_same() {
    use csvedit_gui::keymap::Config;
    let mut c = Config::default();
    c.vim = true; c.ai = true;
    c.theme = csvedit_gui::keymap::Theme::Light;
    c.keys.insert("cmd+k".into(), "find".into());
    let back = Config::from_toml(&c.to_toml()).unwrap();
    assert_eq!((back.vim, back.ai, back.theme, back.keys), (true, true, c.theme, c.keys));
}

#[test]
fn panel_keys() {
    let mut r = Resolver::new(Config::default());
    assert_eq!(r.resolve(&k("h", "mod")), Some(Action::PanelReplace));
    assert_eq!(r.resolve(&k("e", "mod+shift")), Some(Action::PanelExport));
    assert_eq!(r.resolve(&k(",", "mod")), Some(Action::PanelSettings));
}

#[test]
fn more_panel_keys_and_no_duplicates() {
    let mut r = Resolver::new(Config::default());
    assert_eq!(r.resolve(&k("i", "mod+shift")), Some(Action::PanelTypes));
    assert_eq!(r.resolve(&k("i", "mod")), Some(Action::PanelStats));
    assert_eq!(r.resolve(&k("p", "mod+shift")), Some(Action::PanelGroupBy));
    assert_eq!(r.resolve(&k("m", "mod+shift")), Some(Action::PanelDiff));
    let mut seen = std::collections::HashSet::new();
    for (key, _) in csvedit_gui::keymap::DEFAULT_KEYS { assert!(seen.insert(*key), "duplicate default key {key}") }
}

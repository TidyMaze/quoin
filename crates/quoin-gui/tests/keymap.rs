use quoin_gui::keymap::*;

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
    let c = Config::from_toml("theme = \"light\"\n[keys]\n\"ctrl+j\" = \"move_down\"\n\"mod+z\" = \"redo\"\n").unwrap();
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
fn help_text_lists_bindings() {
    quoin_core::lang::set_thread_lang(Some(quoin_core::lang::Lang::Fr));
    let r = Resolver::new(Config::default());
    let h = r.help_lines();
    assert!(h.iter().any(|(k, a)| k == "mod+s" && a == "Enregistrer"));
}

#[test]
fn ai_is_off_unless_the_config_turns_it_on() {
    use quoin_gui::keymap::Config;
    assert!(!Config::default().ai);
    assert!(!Config::from_toml("theme = \"dark\"").unwrap().ai);
    assert!(Config::from_toml("ai = true").unwrap().ai);
}

#[test]
fn attached_mode_is_off_unless_the_config_turns_it_on() {
    use quoin_gui::keymap::Config;
    assert!(!Config::default().control);
    assert!(Config::from_toml("control = true").unwrap().control);
}

#[test]
fn config_writes_toml_that_reads_back_the_same() {
    use quoin_gui::keymap::Config;
    let mut c = Config::default();
    c.ai = true;
    c.theme = quoin_gui::keymap::Theme::Light;
    c.keys.insert("cmd+k".into(), "find".into());
    let back = Config::from_toml(&c.to_toml()).unwrap();
    assert_eq!((back.ai, back.theme, back.keys), (true, c.theme, c.keys));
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
    for (key, _) in quoin_gui::keymap::DEFAULT_KEYS { assert!(seen.insert(*key), "duplicate default key {key}") }
}

#[test]
fn vim_is_gone_old_configs_still_load() {
    // ADR 0029: an old config with `vim = true` loads (the key is ignored, no error) and is never written back.
    let c = Config::from_toml("theme = \"light\"\nvim = true\n").unwrap();
    assert!(!c.to_toml().contains("vim"));
    let mut r = Resolver::new(c);
    assert_eq!(r.resolve(&k("j", "")), None);
    assert_eq!(r.resolve(&k("h", "")), None);
}

// ---- contexts (ADR 0026): global, grid, cell editor, SQL editor, panel, dialog; the most specific wins ----

#[test]
fn contexts_have_names_and_a_specificity_chain() {
    for (c, n) in [(Context::Global, "global"), (Context::Grid, "grid"), (Context::CellEditor, "cell_editor"), (Context::SqlEditor, "sql_editor"), (Context::Panel, "panel"), (Context::Dialog, "dialog")] {
        assert_eq!(c.name(), n);
        assert_eq!(Context::from_name(n), Some(c));
    }
    assert_eq!(Context::from_name("nowhere"), None);
    assert_eq!(Context::CellEditor.chain(), [Context::CellEditor, Context::Grid, Context::Global]);
    assert_eq!(Context::SqlEditor.chain(), [Context::SqlEditor, Context::Global]);
    assert_eq!(Context::Panel.chain(), [Context::Panel, Context::Global]);
    assert_eq!(Context::Dialog.chain(), [Context::Dialog, Context::Global]);
    assert_eq!(Context::Grid.chain(), [Context::Grid, Context::Global]);
    assert_eq!(Context::Global.chain(), [Context::Global]);
}

#[test]
fn the_defaults_and_old_flat_configs_are_global_and_resolve_in_every_context() {
    let mut r = Resolver::new(Config::from_toml("[keys]\n\"ctrl+j\" = \"move_down\"\n").unwrap());
    for c in [Context::Global, Context::Grid, Context::CellEditor, Context::SqlEditor, Context::Panel, Context::Dialog] {
        assert_eq!(r.resolve_in(&k("z", "mod"), c), Some(Action::Undo), "{c:?}");
        assert_eq!(r.resolve_in(&k("j", "ctrl"), c), Some(Action::MoveDown), "{c:?}");
    }
    assert_eq!(r.resolve(&k("z", "mod")), r.resolve_in(&k("z", "mod"), Context::Grid), "resolve() keeps its old meaning");
}

#[test]
fn the_most_specific_context_wins_and_siblings_do_not_see_it() {
    let c = Config::from_toml("[keys]\n\"enter\" = \"edit\"\n[keys.cell_editor]\n\"enter\" = \"move_down\"\n[keys.panel]\n\"mod+f\" = \"find_next\"\n").unwrap();
    let mut r = Resolver::new(c);
    assert_eq!(r.resolve_in(&k("enter", ""), Context::CellEditor), Some(Action::MoveDown));
    assert_eq!(r.resolve_in(&k("enter", ""), Context::Grid), Some(Action::Edit), "the cell editor binding is invisible in the grid");
    assert_eq!(r.resolve_in(&k("enter", ""), Context::Panel), Some(Action::Edit));
    assert_eq!(r.resolve_in(&k("f", "mod"), Context::Panel), Some(Action::FindNext));
    assert_eq!(r.resolve_in(&k("f", "mod"), Context::Grid), Some(Action::Find));
    // the cell editor sits on top of the grid: a grid binding is seen from the editor, a cell-editor one wins over it
    let mut r = Resolver::new(Config::from_toml("[keys.grid]\n\"j\" = \"move_down\"\n").unwrap());
    assert_eq!(r.resolve_in(&k("j", ""), Context::CellEditor), Some(Action::MoveDown));
    assert_eq!(r.resolve_in(&k("j", ""), Context::SqlEditor), None);
}

#[test]
fn none_in_a_context_masks_the_inherited_binding_there_only() {
    let mut r = Resolver::new(Config::from_toml("[keys.sql_editor]\n\"mod+s\" = \"none\"\n").unwrap());
    assert_eq!(r.resolve_in(&k("s", "mod"), Context::SqlEditor), None);
    assert_eq!(r.resolve_in(&k("s", "mod"), Context::Grid), Some(Action::Save));
}

#[test]
fn contexts_round_trip_through_toml_and_flat_keys_stay_flat() {
    let c = Config::from_toml("[keys]\n\"ctrl+j\" = \"move_down\"\n[keys.dialog]\n\"enter\" = \"escape\"\n").unwrap();
    let text = c.to_toml();
    assert_eq!(Config::from_toml(&text).unwrap(), c, "{text}");
    assert!(text.contains("\"ctrl+j\" = \"move_down\""), "a global binding is written as before: {text}");
    assert_eq!(c.keys.get("ctrl+j").map(String::as_str), Some("move_down"));
    assert_eq!(c.context_keys(Context::Dialog).get("enter").map(String::as_str), Some("escape"));
}

#[test]
fn bad_context_tables_are_errors() {
    assert!(Config::from_toml("[keys.nowhere]\n\"a\" = \"edit\"\n").unwrap_err().contains("nowhere"));
    assert!(Config::from_toml("[keys.grid]\n\"a\" = \"launch_rockets\"\n").unwrap_err().contains("launch_rockets"));
    assert!(Config::from_toml("[keys.global]\n\"a\" = \"edit\"\n").is_err(), "global bindings stay directly under [keys]");
}

#[test]
fn a_clash_is_per_context_a_binding_in_a_sibling_or_parent_is_not_one() {
    let r = Resolver::new(Config::from_toml("[keys.panel]\n\"j\" = \"move_down\"\n").unwrap());
    assert_eq!(r.binding_in(&k("j", ""), Context::Panel), Some(Action::MoveDown));
    assert_eq!(r.binding_in(&k("j", ""), Context::Grid), None);
    assert_eq!(r.binding_in(&k("s", "mod"), Context::Global), Some(Action::Save));
    assert_eq!(r.binding_in(&k("s", "mod"), Context::Panel), None, "binding_in looks at one context only: overriding a global key there is not a clash");
}

#[test]
fn in_a_text_editor_only_the_context_specific_bindings_apply() {
    use quoin_gui::keymap::{Action, Config, Context, KeyEv, Mods, Resolver};
    let ev = |k: &str| KeyEv { key: k.into(), mods: Mods::default() };
    let cfg = Config::from_toml("[keys.grid]\nj = \"toggle_theme\"\nk = \"toggle_theme\"\n[keys.cell_editor]\nk = \"none\"\n[keys.sql_editor]\nf1 = \"help\"\n").unwrap();
    let r = Resolver::new(cfg);
    // a default (global) binding never fires while typing: Enter commits the edit, it is not "Edit cell"
    assert_eq!(r.resolve_in(&ev("enter"), Context::CellEditor), Some(Action::Edit));
    assert_eq!(r.resolve_specific(&ev("enter"), Context::CellEditor), None);
    // a grid binding is inherited by the cell editor, `none` masks it there, the SQL editor never sees grid bindings
    assert_eq!(r.resolve_specific(&ev("j"), Context::CellEditor), Some(Action::ToggleTheme));
    assert_eq!(r.resolve_specific(&ev("k"), Context::CellEditor), None);
    assert_eq!(r.resolve_specific(&ev("j"), Context::SqlEditor), None);
    assert_eq!(r.resolve_specific(&ev("f1"), Context::SqlEditor), Some(Action::Help));
}

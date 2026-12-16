//! T38: every UI text exists in English and in French (ADR 0031). English is the default language.
use quoin_gui::en::{APP_EN, PANELS_EN};
use quoin_gui::i18n::{lookup, t, tf, Lang, APP_FR};
use quoin_gui::keymap::{Action, Config, Context};
use quoin_gui::panels::i18n_panels::{action_fr, tp, PANELS_FR};
use std::collections::BTreeSet;
use std::sync::Mutex;
/// The language is one process-wide setting: tests of this file that change it take turns.
static LANG_LOCK: Mutex<()> = Mutex::new(());

fn keys(t: &[(&str, &str)]) -> BTreeSet<String> { t.iter().map(|(k, _)| k.to_string()).collect() }

#[test]
fn every_app_id_has_both_languages() {
    let (en, fr) = (keys(APP_EN), keys(APP_FR));
    assert!(fr.len() > 100, "{} ids", fr.len());
    assert_eq!(en.difference(&fr).collect::<Vec<_>>(), Vec::<&String>::new(), "ids with no French text");
    assert_eq!(fr.difference(&en).collect::<Vec<_>>(), Vec::<&String>::new(), "ids with no English text");
}

#[test]
fn every_panel_id_has_both_languages() {
    let (en, fr) = (keys(PANELS_EN), keys(PANELS_FR));
    assert!(fr.len() > 200, "{} ids", fr.len());
    assert_eq!(en.difference(&fr).collect::<Vec<_>>(), Vec::<&String>::new(), "ids with no French text");
    assert_eq!(fr.difference(&en).collect::<Vec<_>>(), Vec::<&String>::new(), "ids with no English text");
}

#[test]
fn texts_are_not_empty_and_keep_their_placeholders() {
    let ph = |s: &str| -> BTreeSet<String> { s.split('{').skip(1).filter_map(|p| p.split('}').next()).map(str::to_string).collect() };
    for (en, fr) in [(APP_EN, APP_FR), (PANELS_EN, PANELS_FR)] {
        for (k, e) in en {
            let f = fr.iter().find(|(k2, _)| k2 == k).unwrap().1;
            assert!(!e.is_empty() && !f.is_empty(), "empty text for {k}");
            assert_eq!(ph(e), ph(f), "placeholders of {k} differ: {e:?} / {f:?}");
        }
    }
}

#[test]
fn an_english_text_is_really_english() {
    // a French sentence copied into the English table is the usual slip
    let accents = ['é', 'è', 'ê', 'à', 'ù', 'ç', 'ô', 'î', 'É', '«', '»'];
    let bad: Vec<_> = APP_EN.iter().chain(PANELS_EN).filter(|(k, v)| !k.ends_with(".fr") && !v.contains("Français") && v.contains(accents)).map(|(k, _)| *k).collect();
    assert!(bad.is_empty(), "accented text in the English table: {bad:?}");
}

#[test]
fn every_action_and_context_has_both_languages() {
    let _g = LANG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for a in Action::ALL.iter().chain([&Action::None]) {
        assert!(a.name() == "none" || action_fr(a.name()).is_some(), "no French label for {}", a.name());
        assert!(!a.label_en().is_empty());
    }
    quoin_core::lang::set_lang(Lang::En);
    assert_eq!(Context::Grid.label(), "Grid");
    assert_eq!(Action::Save.label(), Action::Save.label_en());
    quoin_core::lang::set_lang(Lang::Fr);
    assert_eq!(Context::Grid.label(), "Grille");
    assert_eq!(Action::Save.label(), "Enregistrer");
    quoin_core::lang::set_lang(Lang::En);
}

#[test]
fn t_follows_the_current_language() {
    let _g = LANG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    quoin_core::lang::set_lang(Lang::En);
    assert_eq!((t("menu.file"), tp("replace.title"), tf("replace.hits", &[("n", "3".into())])), ("File", "Replace", "3 matches".to_string()));
    quoin_core::lang::set_lang(Lang::Fr);
    assert_eq!((t("menu.file"), tp("replace.title"), tf("replace.hits", &[("n", "3".into())])), ("Fichier", "Remplacer", "3 occurrences".to_string()));
    assert_eq!(lookup(Lang::En, "menu.file"), Some("File"));
    assert_eq!(t("no.such.id"), "no.such.id");
    quoin_core::lang::set_lang(Lang::En);
}

#[test]
fn the_default_config_language_is_english_and_parses_lang() {
    assert_eq!(Config::default().lang, Lang::En);
    assert_eq!(Config::from_toml("").unwrap().lang, Lang::En);
    assert_eq!(Config::from_toml("lang = \"fr\"").unwrap().lang, Lang::Fr);
    assert_eq!(Config::from_toml("lang = \"en\"").unwrap().lang, Lang::En);
    assert!(Config::from_toml("lang = \"de\"").unwrap_err().contains("lang"));
    let mut c = Config::default();
    c.lang = Lang::Fr;
    assert_eq!(Config::from_toml(&c.to_toml()).unwrap().lang, Lang::Fr, "lang round-trips");
}

#[test]
fn type_words_and_error_texts_follow_the_language() {
    use quoin_core::ColType::*;
    let _g = LANG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let w = quoin_gui::panels::typing::Choice::word;
    quoin_core::lang::set_lang(Lang::En);
    assert_eq!([w(Int), w(Float), w(Text), w(Date), w(Bool)], ["integer", "decimal", "text", "date", "boolean"]);
    assert_eq!(quoin_gui::model::GuiError::Busy.text(), "a background job is running");
    quoin_core::lang::set_lang(Lang::Fr);
    assert_eq!([w(Int), w(Float), w(Text), w(Date), w(Bool)], ["entier", "décimal", "texte", "date", "booléen"]);
    assert_eq!(quoin_gui::model::GuiError::Busy.text(), "une tâche de fond est en cours");
    quoin_core::lang::set_lang(Lang::En);
}

#[test]
fn counts_follow_the_language() {
    let _g = LANG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    quoin_core::lang::set_lang(Lang::En);
    assert_eq!(quoin_gui::i18n::int(1_234_567), "1,234,567");
    quoin_core::lang::set_lang(Lang::Fr);
    assert_eq!(quoin_gui::i18n::int(1_234_567), "1\u{202f}234\u{202f}567");
    quoin_core::lang::set_lang(Lang::En);
}

#[test]
fn the_sql_panel_with_no_file_speaks_both_languages() {
    // T38 bug: the SQL panel's "open a file" hint was a French literal in sql_panel.rs.
    assert_eq!(lookup(Lang::En, "sql.no_file"), Some("open a file"));
    assert_eq!(lookup(Lang::Fr, "sql.no_file"), Some("ouvrez un fichier"));
    assert!(!include_str!("../src/sql_panel.rs").contains("\"ouvrez un fichier\""), "the hint must come from the tables");
}

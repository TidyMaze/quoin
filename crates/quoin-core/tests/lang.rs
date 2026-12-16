//! T38: the interface language. English is the default, French is an option; one process-wide setting shared by every crate.
use quoin_core::lang::{self, Lang};
static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(()); // the process-wide setting is shared by the tests of this file

#[test]
fn english_is_the_default_and_the_setting_round_trips() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // own test binary: nothing else touches the setting
    assert_eq!(lang::lang(), Lang::En, "default language");
    lang::set_lang(Lang::Fr);
    assert_eq!(lang::lang(), Lang::Fr);
    lang::set_lang(Lang::En);
    assert_eq!(lang::lang(), Lang::En);
}

#[test]
fn codes_parse_and_print() {
    assert_eq!(Lang::parse("en"), Some(Lang::En));
    assert_eq!(Lang::parse("FR"), Some(Lang::Fr));
    assert_eq!(Lang::parse("de"), None);
    assert_eq!((Lang::En.code(), Lang::Fr.code()), ("en", "fr"));
}

#[test]
fn counts_use_the_group_separator_of_the_language() {
    assert_eq!(Lang::En.int(142_460_000), "142,460,000");
    assert_eq!(Lang::Fr.int(142_460_000), "142\u{202f}460\u{202f}000");
    assert_eq!((Lang::En.int(999), Lang::En.int(1000), Lang::Fr.int(0)), ("999".to_string(), "1,000".to_string(), "0".to_string()));
}

#[test]
fn a_thread_override_wins_on_its_thread_only() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    lang::set_thread_lang(Some(Lang::Fr));
    assert_eq!(lang::lang(), Lang::Fr);
    let other = std::thread::spawn(lang::lang).join().unwrap();
    assert_eq!(other, Lang::En, "other threads keep the process-wide setting");
    lang::set_thread_lang(None);
}

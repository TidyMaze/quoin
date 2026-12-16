//! T43: counts read as real singular and plural in both languages, never "error(s)" or "1 errors".
use quoin_core::lang::{set_thread_lang, Lang};
use quoin_gui::i18n::tn;

fn both(key: &str, n: usize, en: &str, fr: &str) {
    set_thread_lang(Some(Lang::En));
    let e = tn(key, n);
    set_thread_lang(Some(Lang::Fr));
    let f = tn(key, n);
    set_thread_lang(None);
    assert!(e.contains(en), "{key} n={n} en: {e:?} lacks {en:?}");
    assert!(f.contains(fr), "{key} n={n} fr: {f:?} lacks {fr:?}");
    for s in [&e, &f] { assert!(!s.contains("(s)") && !s.contains("{n}"), "{s:?}") }
}

#[test]
fn the_read_only_banner_counts_its_errors() {
    both("banner.readonly", 1, "1 strict error in", "1 erreur stricte dans");
    both("banner.readonly", 3, "3 strict errors in", "3 erreurs strictes dans");
}
#[test]
fn the_read_only_edit_refusal_counts_its_errors() {
    both("err.readonly_n", 1, "1 error to repair", "1 erreur à réparer");
    both("err.readonly_n", 2, "2 errors to repair", "2 erreurs à réparer");
}
#[test]
fn the_show_hidden_columns_item_counts_them() {
    both("hm.show", 1, "Show 1 hidden", "Afficher 1 masquée");
    both("hm.show", 4, "Show 4 hidden", "Afficher 4 masquées");
}
#[test]
fn the_export_refusal_counts_the_parse_errors() {
    both("exp.invalid", 1, "1 parse error:", "1 erreur de lecture :");
    both("exp.invalid", 5, "5 parse errors:", "5 erreurs de lecture :");
}

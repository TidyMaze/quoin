//! T43: the refusal on a file with strict errors reads as a real singular or plural, in English and French.
use quoin_core::lang::{set_thread_lang, Lang};
use quoin_query::QueryError;

fn text(l: Lang, n: usize) -> String { set_thread_lang(Some(l)); let s = QueryError::Invalid { errors: n, first: "x".into() }.to_string(); set_thread_lang(None); s }

#[test]
fn one_parse_error_is_singular_and_more_are_plural_in_both_languages() {
    assert!(text(Lang::En, 1).starts_with("1 parse error,"), "{}", text(Lang::En, 1));
    assert!(text(Lang::En, 3).starts_with("3 parse errors,"), "{}", text(Lang::En, 3));
    assert!(text(Lang::Fr, 1).starts_with("1 erreur de lecture,"), "{}", text(Lang::Fr, 1));
    assert!(text(Lang::Fr, 3).starts_with("3 erreurs de lecture,"), "{}", text(Lang::Fr, 3));
    for l in [Lang::En, Lang::Fr] { for n in [1, 3] { assert!(!text(l, n).contains("(s)")) } }
}

use csvedit_ai::redact::{Mask, RedactionPolicy};
use proptest::prelude::*;

fn masked(s: &str) -> String {
    RedactionPolicy::default().mask_text(s).0
}

#[test]
fn masks_email_iban_phone_card() {
    assert_eq!(masked("write to jean.dupont+x@example.co.uk now"), "write to <EMAIL> now");
    assert_eq!(masked("FR76 3000 6000 0112 3456 7890 189"), "<IBAN>");
    assert_eq!(masked("DE89370400440532013000"), "<IBAN>");
    assert_eq!(masked("call +33 6 12 34 56 78"), "call <PHONE>");
    assert_eq!(masked("call 06 12 34 56 78 ok"), "call <PHONE> ok");
    assert_eq!(masked("(415) 555-2671"), "<PHONE>");
    assert_eq!(masked("card 4111 1111 1111 1111 end"), "card <CARD> end");
    assert_eq!(masked("4111-1111-1111-1111"), "<CARD>");
}

#[test]
fn does_not_mask_dates_or_plain_numbers() {
    for s in ["2024-01-15", "2024-01-15 10:20:30", "12345", "3.14159", "42", "hello world"] {
        assert_eq!(masked(s), s, "{s}");
    }
}

#[test]
fn masking_is_idempotent_and_counts() {
    let p = RedactionPolicy::default();
    let (out, report) = p.mask_text("a@b.com and c@d.org");
    assert_eq!(out, "<EMAIL> and <EMAIL>");
    assert_eq!(report.count(Mask::Email), 2);
    assert_eq!(p.mask_text(&out).0, out);
}

#[test]
fn disabled_mask_is_not_applied() {
    let mut p = RedactionPolicy::default();
    p.masks.remove(&Mask::Email);
    assert_eq!(p.mask_text("a@b.com").0, "a@b.com");
}

proptest! {
    #[test]
    fn no_email_survives(local in "[a-z0-9._]{1,12}", dom in "[a-z0-9]{1,10}", tld in "[a-z]{2,6}",
                         pre in "[a-zA-Z ,.]{0,15}", post in "[a-zA-Z ,.]{0,15}") {
        let email = format!("{local}@{dom}.{tld}");
        let out = masked(&format!("{pre} {email} {post}"));
        prop_assert!(!out.contains('@'), "{out}");
        prop_assert!(out.contains("<EMAIL>"));
    }

    #[test]
    fn no_iban_digits_survive(cc in "[A-Z]{2}", chk in 10u32..99, body in "[0-9]{16,24}") {
        let iban = format!("{cc}{chk}{body}");
        let out = masked(&format!("iban {iban} end"));
        prop_assert!(!out.contains(&body), "{out}");
    }

    #[test]
    fn no_card_survives(d in "[1-9][0-9]{15}") {
        let spaced = format!("{} {} {} {}", &d[0..4], &d[4..8], &d[8..12], &d[12..16]);
        let out = masked(&format!("pay {spaced} now"));
        prop_assert!(!out.chars().filter(|c| c.is_ascii_digit()).count() >= 12, "{out}");
        let out2 = masked(&d);
        prop_assert!(!out2.chars().any(|c| c.is_ascii_digit()), "{out2}");
    }

    #[test]
    fn mask_is_idempotent(s in ".{0,60}") {
        let once = masked(&s);
        prop_assert_eq!(masked(&once), once);
    }

    #[test]
    fn text_without_triggers_is_unchanged(s in "[a-zA-Z ]{0,40}") {
        prop_assert_eq!(masked(&s), s);
    }
}

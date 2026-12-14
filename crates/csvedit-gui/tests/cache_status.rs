//! T29: what the status bar says about the Parquet copy of a big file (French, plain ASCII punctuation plus the ellipsis the app already uses).
#![cfg(feature = "sql")]
use csvedit_gui::cache_status::cache_status;
use csvedit_query::cache::CacheEvent;

#[test]
fn while_converting_the_bar_says_how_far_in_percent_and_never_reaches_100_before_it_ends() {
    assert_eq!(cache_status(Some((0, 1000)), None).unwrap(), "Préparation de la copie rapide… 0 %");
    assert_eq!(cache_status(Some((500, 1000)), None).unwrap(), "Préparation de la copie rapide… 50 %");
    assert_eq!(cache_status(Some((5000, 1000)), None).unwrap(), "Préparation de la copie rapide… 99 %", "the size is an estimate: never over 99 %");
    assert_eq!(cache_status(Some((1, 0)), None).unwrap(), "Préparation de la copie rapide… 0 %", "no division by zero");
}

#[test]
fn without_disk_room_the_message_says_so_in_french_with_the_numbers_and_that_the_csv_is_read() {
    let m = cache_status(None, Some(CacheEvent::RefusedSpace { need: 5 << 30, free: 1 << 30 })).unwrap();
    assert!(m.contains("Pas assez d'espace disque") && m.contains("5120 Mo") && m.contains("1024 Mo") && m.contains("CSV"), "{m}");
}

#[test]
fn a_failed_conversion_is_reported_and_a_hit_or_a_success_says_nothing() {
    assert!(cache_status(None, Some(CacheEvent::Failed("boom".into()))).unwrap().contains("boom"));
    assert_eq!(cache_status(None, Some(CacheEvent::Hit)), None);
    assert_eq!(cache_status(None, Some(CacheEvent::Converted { secs: 1.0, bytes: 1 })), None);
    assert_eq!(cache_status(None, None), None);
}

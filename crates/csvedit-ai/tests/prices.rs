use csvedit_ai::prices::PriceTable;
use csvedit_ai::ProviderKind;

#[test]
fn default_table_is_dated_and_sourced() {
    let t = PriceTable::default();
    assert!(regex::Regex::new(r"^\d{4}-\d\d-\d\d$").unwrap().is_match(&t.as_of));
    let s = t.get(ProviderKind::Anthropic, "claude-sonnet-5-5").unwrap();
    assert_eq!((s.input_per_mtok, s.output_per_mtok), (2.0, 10.0));
    assert!(t.entries.iter().all(|e| !e.source.is_empty()));
    assert!(t.get(ProviderKind::Anthropic, "no-such-model").is_none());
}

#[test]
fn user_can_edit_and_persist() {
    let mut t = PriceTable::default();
    t.set(ProviderKind::OpenAi, "my-model", 1.5, 6.0);
    t.set(ProviderKind::OpenAi, "my-model", 2.5, 7.0); // replaces
    assert_eq!(t.get(ProviderKind::OpenAi, "my-model").unwrap().input_per_mtok, 2.5);
    assert_eq!(t.entries.iter().filter(|e| e.model == "my-model").count(), 1);
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("prices.json");
    t.save(&f).unwrap();
    let back = PriceTable::load(&f).unwrap();
    assert_eq!(back.get(ProviderKind::OpenAi, "my-model").unwrap().output_per_mtok, 7.0);
    assert_eq!(back.as_of, t.as_of);
}

#[test]
fn invalid_prices_are_refused() {
    assert!(PriceTable::from_json("{").is_err());
    let neg = r#"{"as_of":"2026-12-13","entries":[{"provider":"Anthropic","model":"m","input_per_mtok":-1.0,"output_per_mtok":1.0,"source":"s"}]}"#;
    assert!(PriceTable::from_json(neg).is_err());
}

#[test]
fn openai_defaults_come_from_the_official_page_and_cover_short_context_only() {
    let t = PriceTable::default();
    let p = t.get(ProviderKind::OpenAi, "gpt-6.2-sol").unwrap();
    assert_eq!((p.input_per_mtok, p.output_per_mtok), (2.0, 10.0));
    let p = t.get(ProviderKind::OpenAi, "gpt-4o-mini").unwrap();
    assert_eq!((p.input_per_mtok, p.output_per_mtok), (0.15, 0.60));
    assert!(t.get(ProviderKind::OpenAi, "gpt-5").is_none(), "there is no plain gpt-5 row");
    let e = t.entries.iter().find(|e| e.model == "gpt-6.2-sol").unwrap();
    assert!(e.source.contains("developers.openai.com/api/docs/pricing") && e.source.contains("2026-12-13"));
    assert_eq!(e.max_input_tokens, Some(272_000));
    assert_eq!(csvedit_ai::openai::DEFAULT_MODEL, "gpt-6.2-sol");
}

#[test]
fn payload_above_the_short_context_limit_is_unpriced() {
    use csvedit_ai::cost::estimate_priced;
    use csvedit_ai::payload::{Payload, Task};
    let t = PriceTable::default();
    let small = Payload::builder(Task::DescribeFile).system("hi").build();
    assert!(estimate_priced(&small, ProviderKind::OpenAi, "gpt-6.2-sol", 100, &t).usd_max.is_some());
    let big = Payload::builder(Task::DescribeFile).system(&"x".repeat(900_000)).build(); // ~300K tokens
    assert!(estimate_priced(&big, ProviderKind::OpenAi, "gpt-6.2-sol", 100, &t).usd_max.is_none());
    // Anthropic entries have no such limit in the table
    assert!(estimate_priced(&big, ProviderKind::Anthropic, "claude-sonnet-5-5", 100, &t).usd_max.is_some());
}

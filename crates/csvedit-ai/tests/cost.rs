use csvedit_ai::cost::estimate;
use csvedit_ai::payload::{Payload, Task};
use csvedit_ai::ProviderKind;

#[test]
fn estimate_known_model_has_dollars_and_is_marked_approximate() {
    let p = Payload::builder(Task::DescribeFile).system(&"x".repeat(3000)).build();
    let e = estimate(&p, ProviderKind::Anthropic, "claude-sonnet-5-5", 1000);
    assert!(e.approximate);
    assert!(e.input_tokens >= 1000 && e.input_tokens < 1100, "{e:?}");
    let usd = e.usd_max.unwrap();
    assert!((usd - (e.input_tokens as f64 * 2.0 + 1000.0 * 10.0) / 1e6).abs() < 1e-9);
}

#[test]
fn unknown_model_gives_tokens_but_no_invented_price() {
    let p = Payload::builder(Task::DescribeFile).system("hello").build();
    let e = estimate(&p, ProviderKind::OpenAi, "some-model", 500);
    assert!(e.usd_max.is_none());
    assert!(e.input_tokens > 0);
}

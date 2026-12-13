# Optional AI

Purpose: NL to SQL, explain a query, strict-error repair suggestion, regex from examples, column cleaning, describe file. Off by default.
Design: [../../../design/ai.md](../../../design/ai.md). ADRs: 0018, 0019 (Proposed). Crate: csvedit-ai (library, no DuckDB), GUI feature `ai` + config `ai = true`.

## Behaviour
Nothing is sent without an exact preview and an explicit Send; the previewed text is the sent text (sha256 logged). Masking of email/IBAN/phone/card; excluded columns renamed `col_N`, never named; placeholders unmasked locally. Hard cap 5 USD per month (config), blocked before any network; unpriced model refused unless a price is given; per-request cap. Sent-log is append-only, keeps text by default (`log_text` off stores sizes only); erasing texts keeps cost. Global kill switch. Key in keychain, never in logs or errors; plain HTTP to a remote host refused. A proposal is validated (one read-only statement accepted by the engine; regex must compile and satisfy examples; repair maps to known repairs) and never applied by itself.
AI features are not exposed over MCP (proposed by lead, pending owner confirmation).

## Acceptance criteria
| # | Criterion | Test | Status |
|---|---|---|---|
| A1 | off by default, kill switch, missing key send nothing | ai `client::{off_by_default_sends_nothing,kill_switch_blocks_everything,missing_key_sends_nothing}`, `kill_switch::*` | done |
| A2 | request body is exactly the payload; streaming Anthropic and OpenAI | ai `client::{anthropic_streams_and_request_is_exactly_the_payload,openai_streams_via_responses_api}` | done (mock server; real API calls not done) |
| A3 | sent log append-only, no key, blocks if unwritable | ai `client::{sent_log_*,unwritable_sent_log_blocks_the_send}` | done |
| A4 | retries, timeouts, cancel, refusals | ai `client::{retries_429_and_5xx_with_backoff_then_succeeds,gives_up_after_max_retries,client_errors_are_not_retried,cancel_*,silence_times_out,refusal_and_truncation_are_errors}` | done |
| A5 | 5 USD cap default, cap blocks before network, past months ignored, unpriced refused | ai `client::{defaults_are_five_dollars_and_text_logged,hard_monthly_cap_blocks_before_any_network,cap_is_changeable_by_config_and_ignores_past_months,unpriced_model_is_refused_unless_a_price_is_given}`, `wave2::per_request_cap_blocks_big_estimates_before_network` | done |
| A6 | log_text off; erase keeps cost | ai `client::{log_text_off_stores_sizes_only,erasing_texts_keeps_cost_so_the_cap_still_holds_and_erase_all_resets}` | done |
| A7 | masking, exclusion, placeholders | ai `redaction::*`, `payload::*`, `placeholders::*`, `features::every_payload_honours_the_exclusion_policy` | done |
| A8 | feature outputs validated | ai `features::*` (11) | done |
| A9 | scopes | ai `scope::*`, `client::scope_approval_sends_and_is_logged_as_scope` | done |
| A10 | prices table dated and sourced | ai `prices::*` | done; OpenAI default model id taken from a search snippet (TDD 18:20), to verify |
| A11 | GUI flow: preview == sent, send only from preview, proposal never applied, cancel | gui `ai_flow::*` (8) | done (TDD 19:37: written before module, green on first run, not seen red) |
| A12 | real API call, real keychain | none | not done |
| A13 | AI features not exposed over MCP | mcp `coverage::ai_features_are_listed_as_not_exposed` | done (decision Proposed) |

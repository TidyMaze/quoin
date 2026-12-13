# Smart completion (SQL editor and cell editor)

Purpose: one shared popup, async, never applies an edit by itself.
Design: [../../../design/sql-join.md](../../../design/sql-join.md) 1, [../../../design/grid.md](../../../design/grid.md) 4, [../../../design/search.md](../../../design/search.md) 8.

## Behaviour
SQL: lexer, fuzzy match, catalog from `duckdb_functions`, scope, ranking, diagnostics, 5 ms budget. Cell editor: values of the edited column ranked by frequency then alpha, capped, silent on mostly-distinct columns, ghost text (suffix, prefix matches only), Tab/Right/Enter on highlight accepts, Esc dismisses. Result arrives by poll; stale results are dropped.

## Acceptance criteria
| # | Criterion | Test | Status |
|---|---|---|---|
| C1 | SQL completion C1-C20, diagnostics d1-d8, hostile prefix no panic, quoting, 5 ms budget | query `completion::*` (37 tests); six cases (C3, C5, C8, C11, C13, C20) deviate from the design examples, see ADR 0023 | done |
| C2 | popup state machine: async, stale dropped, ghost, accept returns an edit, navigation, token | gui `completion::{request_is_async_and_result_arrives_by_poll,stale_results_are_dropped,ghost_text_is_the_suffix_and_only_for_prefix_matches,accept_returns_an_edit_and_never_applies_itself,navigation_wraps_and_dismiss_clears,token_is_the_word_before_the_cursor,a_candidate_can_carry_its_own_replace_range}` | done |
| C3 | column values source; mostly distinct silent | gui `completion::{column_values_source_ranks_by_frequency_then_alpha_and_caps,doc_column_source_proposes_values_of_the_edited_column_only,mostly_distinct_columns_stay_silent}`; control `cell_completion_ranks_by_frequency_and_stays_closed_on_mostly_distinct_columns` | done |
| C4 | popup rendering and key handling in the real app | verified by scripted launch only (TDD 19:20) | partial |
| C5 | AI completion (F5) | not exposed | not done |

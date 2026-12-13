# Strict format

Purpose: open, validate and save CSV/TSV without ever fixing data silently, with a byte-exact round trip.
Design (UX): [../../../design/strict.md](../../../design/strict.md). API: [../../../API.md](../../../API.md). ADRs: 0001-0006.

## Behaviour
- A file is parsed by RFC 4180 (CSV) or IANA TSV. Any violation is a typed error `LINE:COL: class: message (byte N)`; the table opens read-only, edits return `ReadOnly`, `save` returns `SaveError::Errors` until errors are gone or an explicit repair is chosen.
- Leniency is explicit: `--allow-*` flags / `Allow` struct; badge TOLERANT in the GUI, `LENIENT(a,b)` in tooltip, CLI and logs (`mode_label`).
- Unchanged cells keep their bytes (raw quoting, EOL, BOM, final newline). Edited cells are re-serialized minimally.

## Rules (owner verdicts)
| Case | Verdict | Source |
|---|---|---|
| Empty file | valid, 0 rows, editable | owner (qa: `empty_file`) |
| Blank line | a record with one empty field; error only through the field-count rule | owner (`bad_ragged_blank_line`, `ok_blank_line_single_col`) |
| Final line break | terminator, not a blank record (`ok_final_crlf_only`, `bad_blank_after_final_crlf` is an error) | owner |
| TSV quote | ordinary character (IANA TSV) | owner (`tsv_quote_literal`) |
| UTF-16 BOM | error `Utf16Bom` unless `--encoding utf-16*` | owner (`utf16_*_bom` error, `utf16_*_explicit` ok) |
| UTF-8 BOM | accepted and kept | API.md |
| Invalid UTF-8 | error `invalid_utf8` (4 corpus cases) | owner |
| Delimiter | never guessed; `.csv` = `,`, `.tsv/.tab` = TAB, else `DelimiterUnconfirmed`; sniff is a hint only | owner |
| Mixed EOL, duplicate header, empty header name, comment lines | errors in strict | owner (qa 17:46Z) |
| Ragged rows | error `ragged{expected,found}` | owner |
| Stray quote, text after quote, unterminated quote | errors with line:col:byte | RFC 4180 |
| CRLF inside quotes | not mixed EOL | `strict.rs::crlf_inside_quotes_is_not_mixed` |

Limits: first 1000 errors listed, total counted (`error_count`). Offsets for UTF-16 / lossy files are in decoded text (approximate). Unterminated quote swallows to EOF. Edit-then-save of a value starting with U+FEFF in a no-quote dialect is not protected (API.md, known).

## Acceptance criteria
| # | Criterion | Test | Status |
|---|---|---|---|
| S1 | clean file has no errors | core `strict::clean_file_has_no_errors` | done |
| S2 | stray quote / text after quote / unterminated / doubled quote then EOF report line:col | core `strict::{stray_quote_position,text_after_quote,unterminated_quote,doubled_quote_then_eof_is_unterminated}` | done |
| S3 | ragged short/long/blank | core `strict::ragged_short_long_and_blank` | done |
| S4 | mixed EOL error; CRLF in quotes is not | core `strict::{mixed_eol,crlf_inside_quotes_is_not_mixed}` | done |
| S5 | invalid UTF-8 and encoding mismatch | core `strict::{invalid_utf8,encoding_mismatch_forced_vs_bom,bad_utf16_is_error}` | done |
| S6 | UTF-16 BOM error unless explicit | core `strict::utf16_bom_is_error_unless_explicit` | done |
| S7 | header names rules | core `strict::header_names` | done |
| S8 | each class allowed only by its flag | core `strict::every_class_allowed_by_its_flag` | done |
| S9 | delimiter never guessed; sniff is hint only | core `strict::{delimiter_never_guessed_in_strict,sniff_hint_is_available_but_not_applied}` | done |
| S10 | read-only and save refused until repaired | core `strict::read_only_and_save_refused_until_repaired`; gui `strict::*` | done |
| S11 | repairs (pad ragged, EOL, quotes, rename headers) are undoable; Accept* sets allow flag | core `strict::repairs`; gui `strict::applying_a_repair_is_one_undo_step` | done |
| S12 | error list capped but counted; Display format | core `strict::{error_list_capped_but_counted,display_has_line_col}` | done |
| S13 | empty file valid; TSV quote ordinary; blank line one empty field | core `strict::{empty_file_valid_and_editable,tsv_quote_is_ordinary,blank_line_is_one_empty_field_record}` | done |
| S14 | byte-exact round trip on corpus, encodings, TSV, backslash, comments | core `roundtrip::*` (7), `edit_prop::undo_all_restores_bytes` | done |
| S15 | corpus verdicts via CLI (`qa/run.sh`, `qa/corpus/*.expect.json`) | `qa/run.sh` (64 cases; TDD 17:49: 62/64 then 2 conflicts resolved by the owner empty-header rule) | partial: last full run not recorded after the rule change |
| S16 | grouped error panel, banner, repair preview in GUI | gui `strict::{badge_states,classes_present_group_errors_and_only_those_offer_repairs,repair_preview_*}` | done (logic); visual by screenshot only |
| S17 | Edit/save of U+FEFF value in no-quote dialect | none | not done (known gap) |

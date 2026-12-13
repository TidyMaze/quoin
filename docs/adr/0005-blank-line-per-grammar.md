# 0005. A blank line is a record with one empty field

- Status: Accepted
- Date: 2026-12-13
- Deciders: owner

## Context

RFC 4180 has no blank-line skipping; skipping would hide data errors.

## Decision

A blank line is a record with a single empty field: an error only through the field-count rule (ragged) unless the table has one column. The final line break is a terminator, not a blank record; a blank line after the final CRLF is an error.

## Consequences

Proof: core `strict::blank_line_is_one_empty_field_record`, qa `bad_ragged_blank_line`, `bad_blank_after_final_crlf`, `ok_blank_line_single_col`, `ok_final_crlf_only`.

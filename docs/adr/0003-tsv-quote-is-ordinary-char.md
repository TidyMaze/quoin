# 0003. TSV: the quote is an ordinary character

- Status: Accepted
- Date: 2026-12-13
- Deciders: owner

## Context

IANA TSV has no quoting; treating `"` as a quote would break valid TSV files.

## Decision

In TSV mode (`.tsv`, `.tab`, or quote = None) the double quote is a normal character; embedded TAB/newline cannot be represented (control export refuses such cells). Backslash escapes are opt-in (`--tsv-escapes`).

## Consequences

TSV and CSV share the parser with a quote switch. Proof: core `strict::tsv_quote_is_ordinary`, qa `tsv_quote_literal`.

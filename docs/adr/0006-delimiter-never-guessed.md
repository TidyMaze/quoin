# 0006. The delimiter is never guessed

- Status: Accepted
- Date: 2026-12-13
- Deciders: owner

## Context

A wrong guess silently mis-splits every row.

## Decision

Delimiter comes from the extension (`.csv` = comma, `.tsv`/`.tab` = TAB) or an explicit flag; otherwise open fails with `DelimiterUnconfirmed{proposed}`. `sniff_delimiter()` and a `hint:` line are advice only; `--sniff` is an explicit opt-in.

## Consequences

One extra step for `.txt` or semicolon files. Proof: core `strict::{delimiter_never_guessed_in_strict,sniff_hint_is_available_but_not_applied}`, control `unconfirmed_delimiter_is_refused_with_advice`.

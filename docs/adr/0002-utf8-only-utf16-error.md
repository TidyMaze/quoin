# 0002. UTF-8 only; UTF-16 BOM is an error unless flagged

- Status: Accepted
- Date: 2026-12-13
- Deciders: owner

## Context

Files in other encodings are common; guessing the encoding risks silent corruption.

## Decision

UTF-8 (BOM accepted and kept) is the only encoding read by default. A UTF-16 BOM gives error `Utf16Bom` unless `--encoding utf-16le|be` (or `allow.encoding_mismatch`). Invalid UTF-8 is an error `invalid_utf8` (lossy decode only by explicit `AcceptLossy`).

## Consequences

UTF-16 files need one explicit step. Offsets of UTF-16 / lossy files are in decoded text (approximate). Proof: core `strict::utf16_bom_is_error_unless_explicit`, qa `utf16_*`.

## Notes

Reason beyond strictness not recorded.

# 0009. No app database; the CSV file is the source of truth

- Status: Accepted
- Date: 2026-12-13
- Deciders: owner

## Context

Importing files into a database would copy data, break byte-exactness and blow the 1 GB cap.

## Decision

No application database. SQLite only if a measured gain (lead decides, not before). The only side file is a sidecar `<file>.csvedit.json`, written only when the user sets something worth keeping (type override, local settings per design/types-stats.md); it never changes the CSV bytes; fallback to app data when the directory is read-only.

## Consequences

Settings that are not file-specific live in a TOML config. Core implements `Sidecar` (versioned, strict parse, atomic write; bad sidecar is an error, the CSV still opens), proven by core `sidecar::*`.

## Notes

Sidecar is a lead decision the owner may overrule (design/types-stats.md).

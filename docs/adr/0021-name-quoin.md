# 0021. Product name: quoin

- Status: Accepted
- Date: 2026-12-13
- Deciders: owner

## Context

Product name chosen while the crates were still named csvedit-*; the lead renames them at the end.

## Decision

Product name quoin; do not rename crates before the lead does. Env vars already use `QUOIN_*`.

Done 2026-12-15 (T30): crates `csvedit-*` renamed `quoin-*`, binary `quoin`, env vars `CSVEDIT_*` renamed `QUOIN_*`, config dir `~/.config/quoin`, sidecar `<file>.quoin.json`.

## Consequences

Until the rename, documentation used 'csvedit-*' for crate names. It now uses 'quoin-*'.

## Notes

Alternatives not recorded.

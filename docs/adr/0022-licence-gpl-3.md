# 0022. Licence GPL-3.0

- Status: Accepted
- Date: 2026-12-13
- Deciders: owner

## Context

A licence is needed before publishing as TidyMaze/quoin. The lead had proposed MIT OR Apache-2.0 (the usual Rust convention); the owner chose differently.

## Decision

quoin is licensed GPL-3.0 (owner, 2026-12-13). The variant GPL-3.0-only versus GPL-3.0-or-later is to be confirmed by the owner at publication.

## Consequences

Per the lead, all dependencies are permissive (MIT, Apache-2.0, BSD; DuckDB is MIT) and GPL-3.0-compatible. This is to be re-checked with cargo-deny or cargo-about before publication: not done by docs. A LICENSE file and Cargo.toml `license` fields: not checked by docs.

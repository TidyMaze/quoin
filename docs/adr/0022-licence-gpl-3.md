# 0022. Licence GPL-3.0

- Status: Accepted
- Date: 2026-12-13
- Deciders: owner

## Context

A licence is needed before publishing as TidyMaze/quoin. The lead had proposed MIT OR Apache-2.0 (the usual Rust convention); the owner chose differently.

## Decision

quoin is licensed GPL-3.0 (owner, 2026-12-13). The variant is GPL-3.0-or-later (owner, 2026-12-14); every crate declares `license = "GPL-3.0-or-later"` through the workspace.

## Consequences

Per the lead, all dependencies are permissive (MIT, Apache-2.0, BSD; DuckDB is MIT) and GPL-3.0-compatible. This is to be re-checked with cargo-deny or cargo-about before publication: not done by docs. A LICENSE file and Cargo.toml `license` fields: not checked by docs.

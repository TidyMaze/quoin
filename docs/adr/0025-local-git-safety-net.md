# 0025. Local git commits as a safety net, never pushed without owner approval

- Status: Accepted
- Date: 2026-12-13
- Deciders: owner and lead

## Context

The project directory is not a git repository at the start (no way back after an overwritten file). The owner wants a safety net without publishing anything.

## Decision

Git is used locally for commits only. Nothing is pushed until the owner approves publication. Only the lead commits; agents never run git write commands (they may read git log and git diff). A .gitattributes keeps CSV, TSV and the corpus byte-exact (`-text`: no EOL conversion, no filters).

## Consequences

Byte-exact test data survives git checkouts. Publication (TidyMaze/quoin) remains a separate owner decision, together with the licence (ADR 0022, still Proposed). A .gitattributes file exists at the repo root (content not reviewed by docs).

# 0019. AI features are not exposed over MCP

- Status: Proposed
- Date: 2026-12-13
- Deciders: lead (pending owner confirmation)

## Context

The agent calling MCP is itself an AI; exposing app AI would let it spend the owner's cap and send data out without the preview.

## Decision

The coverage test lists AI features as 'not exposed' with a reason.

## Consequences

If the owner declines, tools must be added and the preview rule re-designed. Proof: mcp `coverage::ai_features_are_listed_as_not_exposed`.

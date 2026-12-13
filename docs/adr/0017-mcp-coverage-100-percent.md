# 0017. 100 % feature coverage over MCP, enforced by a test

- Status: Accepted
- Date: 2026-12-13
- Deciders: owner

## Context

An agent should be able to do whatever the app does, or be told why not.

## Decision

Test `coverage.rs` fails when a GUI action (keymap) or a public core/query/export operation has neither a tool, an edit variant, nor a written reason. The table is generated into README-mcp.md.

## Consequences

New features need a tool or a reason in the same change. Proof: mcp `coverage::every_feature_has_a_tool_or_a_reason`.

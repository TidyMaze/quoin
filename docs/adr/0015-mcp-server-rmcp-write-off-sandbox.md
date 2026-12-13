# 0015. MCP server via rmcp: writes off, path sandbox, attached mode off

- Status: Accepted
- Date: 2026-12-13
- Deciders: owner

## Context

Agents should read CSVs safely; editing must be a user choice.

## Decision

csvedit-control (protocol, policy, transport) plus csvedit-mcp (rmcp 3.13, stdio only). Read tools on; write tools off unless `--allow-write` or the per-tab GUI switch. Path sandbox: only command-line files or `--allow-path`. Attached mode: Unix socket 0600 in a 0700 directory owned by the user, token per launch, off unless config `control = true`; headless permission flags refused when attached. Agent edits go through `Table::group` = one undo step; propose then apply with approval id; no Accept* repair by agent.

## Consequences

No HTTP transport, no SO_PEERCRED check, no Windows (README-mcp Not done). Proof: `mcp-control.md` M1-M12.

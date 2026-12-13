# 0028. TASKS.csv at the repo root is the single task list

- Status: Accepted
- Date: 2026-12-13
- Deciders: owner

## Context

Tasks were handed out by messages, with no single place to see order, status and dependencies.

## Decision

TASKS.csv at the repo root is the only task list. One row per task: id, agent, order, task, status (todo/doing/done/blocked), depends_on, note; RFC 4180, CRLF. Each agent edits only its own rows (status, note) and adds rows for itself with the next free id; new work from the lead or another agent arrives as a row; messages stay for reports and questions. The file is edited only with `qa/task.py <id> <status> [note]` (or `qa/task.py add ...`), which re-reads the file, writes atomically and validates; it must stay valid under `csvedit validate TASKS.csv`.

## Consequences

The project uses its own editor's strictness on its own task list. Rules live in TEAM-BRIEF.md ("TASKS.csv"). Row T14 (agent docs): keep specs, ADRs and acceptance.csv in step with reports.

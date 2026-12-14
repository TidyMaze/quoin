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

## Screenshot after every task (owner, 2026-12-13)

Every finished task ends with a screenshot of the change in the real app (release build, real file, no personal path or name on screen), saved as a PNG under the session scratchpad, its absolute path on the first line of the report. A change with no visible effect shows the app or the terminal at work; if nothing can show it, the report says "screenshot: none, not visible" and why. For docs tasks, a screenshot of the CSV opened in the app is enough. Rule text: TEAM-BRIEF.md "Screenshot after every task".

Docs evidence for the latest task: the session scratchpad: docs-acceptance.png (docs/acceptance.csv opened in the release GUI via CSVEDIT_SHOT: badge STRICT, 162 lignes x 6, no personal path visible).

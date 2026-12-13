# csvedit: optional AI features, UX spec v1 (owner: ui-ux-designer)

Aligned with `tokens.toml` v1 and `global.md` (2026-12-13). UI strings French, keys English in `i18n/fr.toml` + `en.toml` (every `ai.*` key has both). Commands are registered in the single command registry (`ai.sql.ask`, `ai.sql.explain`, `ai.error.explain`, `ai.regex`, `ai.clean`, `ai.complete`, `ai.describe`, `ai.kill`), so menu, palette (Mod-K) and context menu all reach them. Panels dock, never float over the grid.

## 0. Principles (non-negotiable)
1. OFF by default. Not configured = zero AI UI except one muted entry in Settings. No AI buttons, no nag, no network code path touched.
2. Nothing leaves without a per-request PREVIEW of the exact payload (byte-for-byte what is sent). Send button is in the preview only.
3. Output = PROPOSAL (badge `AI` + shape). Never auto-applied, never auto-run. Apply = same preview + diff + one undo step as manual edits; strict validation decides (a proposal producing strict errors is shown with errors and Apply disabled).
4. Key in macOS keychain only: never in file, log, preview, crash report, or UI (shown as `sk-...a4f2`, last 4).
5. Offline/kill switch = AI affordances stay visible but disabled with the reason (discoverable, never silent).
6. Identity strip: every AI surface carries the `AI` chip (icon sparkle + word "AI") and a provider/model label.

## 1. Entry points (one shared "AI request" flow)
| Feature | Where | Shortcut | Result lands in |
|---|---|---|---|
| F1 NL->SQL, Explain query | SQL panel: prompt row above editor; `Explain` button | `F8` in SQL panel (focus prompt; Mod-I is the inspector) | SQL editor as a pending block, not run |
| F2 Explain error + repair | Errors panel row action `Explain (AI)` | palette `ai.error.explain` | Repair preview of ux-strict, source tag `AI` |
| F3 Regex | Find bar: `Regex from...` link; filter bar same | palette `ai.regex` | Pattern field filled, live match count, not applied |
| F4 Cleaning suggestions | Column menu `Suggest cleanup (AI)` | menu | Batch review sheet (checkbox list) |
| F5 Completion | SQL + cell editors, popup source label `AI` | `Ctrl-Space` opens local list, 2nd press with popup open adds AI | Suggestion list, below local items, never first |
| F6 Describe file | File menu `Describe this file (AI)` | menu | Read-only side panel, notes (no edits) |

F5 rule: AI completion is never automatic per keystroke (cost, privacy). Explicit trigger only (Enter/Tab/Esc follow global.md: popup open = accept/close first), goes through compact preview (see 3.2 "remembered scope").

## 2. Settings screen (Réglages > IA)
```
+ Réglages > IA ------------------------------------------------+
| [ ] Enable AI features                  (OFF)   Kill switch: Off|
|-----------------------------------------------------------------|
| Provider   (o) Anthropic  ( ) OpenAI                            |
| Model      [ claude-sonnet-5-5       v ]  (list + free text)    |
| API key    [ ************a4f2 ] [Replace] [Remove] [Test]        |
|            Stored in macOS Keychain. Never written to a file.   |
| Monthly cap  [ 5.00 ] USD   Used 0.42   [x] Hard stop at cap (default)    |
| Per-request cap  [ 20000 ] tokens in / [ 2000 ] out             |
|-----------------------------------------------------------------|
| Redaction defaults                                              |
|  Default mode  (o) Schema + N sample rows  ( ) Schema only      |
|                ( ) Selection only                               |
|  Sample rows N [ 5 ]  (max 50)                                  |
|  Mask: [x] emails [x] IBAN [x] phone [x] card no. [ ] custom... |
|  Never send columns: [ + add column name pattern ]              |
|-----------------------------------------------------------------|
| Data-sent log   [Open log]  [Export]  [Clear]  Keep: 90 days   |
+-----------------------------------------------------------------+
```
- Enable toggle ON with no key: opens key field focused; features stay disabled until `Test` passes (one tiny request, previewed text "ping", no user data).
- Kill switch: also in the status bar (`AI off` / `AI on` chip, click toggles) and `Mod-Alt-.` (new, register in keymap.toml; conflict check at load). One click disables in-flight requests (cancel) and every AI control.
- Defaults (owner 2026-12-13): hard monthly cap 5 USD, sent-log keeps exact text (local, erasable), schema + 5 rows, masks on.

## 3. Consent and preview
### 3.1 First-use consent (shown once per provider; revocable in Settings)
FR / EN keys (i18n keys `ai.consent.*`):
- `ai.consent.title` FR "Activer l'assistant IA ?" / EN "Turn on the AI assistant?"
- `ai.consent.body1` FR "Cette fonction est facultative. Quand vous l'utilisez, une partie de vos donnees est envoyee a {provider} (hors de cet ordinateur)." / EN "This feature is optional. When you use it, part of your data is sent to {provider} (off this computer)."
- `ai.consent.body2` FR "Rien n'est envoye sans un apercu exact de ce qui part, que vous validez a chaque demande." / EN "Nothing is sent without an exact preview of what leaves, which you approve for every request."
- `ai.consent.body3` FR "Les reponses sont des propositions: rien n'est applique sans votre accord, et la validation stricte reste le juge." / EN "Answers are proposals: nothing is applied without your approval, and strict validation still decides."
- `ai.consent.body4` FR "Votre cle API reste dans le trousseau macOS. Vous payez {provider} directement; csvedit n'a pas de serveur." / EN "Your API key stays in the macOS Keychain. You pay {provider} directly; csvedit has no server."
- Buttons: `ai.consent.accept` FR "J'ai compris, activer" / EN "I understand, enable"; `ai.consent.cancel` FR "Non, laisser desactive" / EN "No, keep it off". Default focus = Cancel. Esc = Cancel. Link `ai.consent.policy` "Que contient une demande ?" opens a sample preview.
- Provider change = new consent (data goes to a different company).

### 3.2 Per-request PREVIEW (modal sheet, the only path to Send)
```
+ Send to Anthropic (claude-sonnet-5-5)? ----------- AI -+
| Task: NL -> SQL     Estimate: ~1 840 in / <=2 000 out    |
|       ~ 0.011 USD   Month: 0.42 / 5.00 USD   Size 7.2 KB|
| What leaves this machine:            [Tabs: Payload|Raw]|
|  Prompt   "clients ayant > 3 retards"      [edit]       |
|  Schema   id:int  nom:text  email:text  montant:dec     |
|  Rows     5 sample rows  [-] 5 [+]   (rows 1-5)         |
|  Selection  none                                        |
| Redaction                                               |
|  Columns  [x] id  [x] nom  [ ] email(excluded)  [x]...  |
|  Mask     [x] emails [x] IBAN [x] phone   3 cells masked|
|  Mode     (o) schema+rows ( ) schema only ( ) selection |
| Payload (exact, scrollable, mono):                      |
|  email: <EMAIL_1>   nom: Dupont ...                     |
| [x] Remember scope for this file (no preview for F5 under|
|      200 B, still logged)         <- only F5, see rules |
|            [Cancel]                    [Send  Cmd+Enter]|
+---------------------------------------------------------+
```
Rules:
- Payload pane IS the request body text (built by the same function that sends; a test asserts preview == sent bytes). Edits to controls rebuild it live. Masked values show placeholders `<EMAIL_1>`; the reply's placeholders are mapped back locally and flagged `(unmasked locally)`.
- Default focus = Cancel-safe: Send is the primary but needs deliberate activation (Cmd+Enter or Tab+Enter). No auto-send timer.
- Size/cost: estimate before Send; if over per-request cap: Send disabled, message "Over limit by N tokens: reduce rows or columns". Over monthly cap: disabled when hard stop, else warning chip + extra confirm checkbox.
- `schema only` mode: header names + inferred types only, zero cell values. Header names themselves can be sensitive: per-column exclude replaces name with `col_3`.
- Remembered scope (F5 only): small payload (<=200 B, no cell values beyond the current token context) may skip the sheet for the file session; it is still logged and the status bar shows `AI: sending...`. F1-F4, F6 always preview.
- Cells selected: shown as a mini grid (max 20x20 shown, count "and 40 more"), checkbox "include selection".

### 3.3 "Data left this machine" log
Status bar chip `AI log (3)` -> panel, append-only, local file in app data (no values stored beyond the sent payload hash + preview text; setting "store payload text" owner decision: default ON, local and erasable via `Clear`; can be OFF = hash+size only).
Columns: time (UTC), provider/model, task, bytes, tokens in/out, cost, file, columns sent, masks applied, status (ok/cancelled/failed), `View payload`. Never contains the key. `Clear` asks confirm. Export CSV (opens in csvedit itself).

## 4. Result UI (proposal)
Common frame (bottom of the host panel or a sheet):
```
+ AI proposal --------------- claude-sonnet-5-5 - 0.011 USD -+
| <result>                                                   |
| (i) Generated by AI. Check before use.                     |
| [Discard]  [Refine...]            [Copy] [Insert / Apply >]|
+------------------------------------------------------------+
```
Shape/colour: info token, sparkle icon + word `AI`. Discard = Esc.

### F1 NL -> SQL (SQL panel)
```
| Ask AI: [ clients ayant plus de 3 retards          ] [Ask]|
|---------------------------------------------------------|
| SQL editor (user text)                                  |
|  ~~~ AI proposal (dashed border, AI chip) ~~~           |
|  SELECT nom, count(*) FROM t WHERE ...                  |
|  Explanation: groups late payments per client...        |
|  Uses columns: nom, retard (exist: ok)  [Insert][Replace]|
```
- Insert puts SQL into the editor with an `-- AI` leading comment optional (setting). `Run` stays the existing manual Run; never auto-run. Proposal is parsed locally first: unknown column/table => red chip "references unknown column 'delai'", Insert still allowed (user may fix) but Run is blocked by local engine as usual.
- `Explain` (on the user's own SQL selection): preview sends the SQL + schema only (no rows by default); output in a read-only collapsible note under the editor.

### F2 Strict error explain + repair
Errors panel row -> `Explain (AI)`. Preview sends: error class/message, line, +-3 surrounding raw lines (masking applies), no other rows. Result: plain-language cause (FR/EN per UI language) + proposed repair as a ux-strict repair preview entry tagged `AI` with its diff (before/after bytes). Apply = existing repair path (one undo step); built-in `Repair::*` remain first and unlabelled-by-AI; AI repairs are listed under "Other proposals". Nothing offered if AI cannot produce a diff that makes the file strict-valid for that error (re-validated locally; if still invalid: shown as "does not fix", Apply disabled).

### F3 Regex from examples / NL
Panel inside the find bar:
```
| Examples  match:  AB-1234, AB-9981   no match: AB12, X-1234 |
| or describe: [ code produit ... ]                          |
| Proposal: ^AB-\d{4}$     matches 2/2  rejects 2/2   (local) |
| Live on column [ref v]: 1 204 matches                       |
|                       [Discard] [Use in Find] [Use as filter]|
```
The pattern is checked locally against the user's examples (counts shown). Only the examples + description are sent, no table rows unless the user ticks "sample the column" (preview).

### F4 Column cleaning suggestions (reviewable batch)
```
+ Suggested cleanup: column "date"  (12 ops, 3 groups) --- AI -+
| [x] Normalize dates to ISO       847 cells   e.g. 03/04/21 -> 2021-04-03  |
| [x] Trim spaces                   12 cells                  |
| [ ] Split "nom prenom"            -> 2 columns (insert)     |
| [x] Dedupe exact rows              3 rows                   |
| [ ] Type fix: "1,5" -> 1.5         9 cells                   |
| ambiguity: 03/04/21 could be DD/MM or MM/DD: pick [DD/MM v]  |
| [Select all] [None]        Diff preview >  [Apply selected]  |
```
Design: AI returns *operations* (a typed list: trim/replace/parse-date/split/dedupe/cast) with rule + examples, not rewritten cells. The editor executes them locally and deterministically (so counts are exact and reproducible), shows the Diff view (Diff.dc style: +/-/~), Apply = one undo step per checked batch (the whole batch is ONE step). Ambiguities become explicit user choices, never guessed. Any op that would violate strict (e.g. split changing field count) is marked and disabled.

### F5 Completion
Popup list: local items first; a separator row `AI (Ctrl+Space again)`; AI items have the sparkle + `AI` word, dim italic is not enough: they carry the chip. Accepting inserts text only (Tab/Enter), Esc dismisses. Latency: spinner row after 150 ms; never blocks typing; typing cancels the request. Local engine results appear instantly and are never reordered or delayed by AI.

### F6 Describe this file
Right-side panel (read-only, "Notes"): per column: guessed meaning, type, % empty, notable values (computed locally, AI only adds words), anomalies list. Each anomaly row has `Go to cell` (jump + select) and `Filter` (opens a normal filter, local). No "fix" buttons here; point to F4. Preview default = schema + 5 rows + local stats (counts only), with `schema only` allowed. Copy as Markdown.

## 5. States (all features)
| State | UI |
|---|---|
| Disabled (off) | no AI controls except Settings entry |
| Not configured | controls disabled, tooltip "Add an API key in Réglages > IA" |
| Offline | controls disabled, chip `AI offline` (shape: slash-cloud icon + word); retry on network return; Cancel any queued |
| Kill switch | chip `AI off`; same as disabled but reason shown |
| Preview | modal sheet 3.2 |
| Loading | inline progress bar (indeterminate) + elapsed seconds + `Cancel` (Esc); the document stays fully editable; sheets do not block grid |
| Cancel | aborts request, shows "Cancelled. Nothing applied." Log row status cancelled; tokens may still be billed (note shown if bytes already sent) |
| Failure | toast per global.md 11 (errors stay until closed, also in Erreurs log, key `ai.err.<class>`) + message by class with word + icon: auth (401: "Key rejected", button Settings), rate limit (429: wait N s, Retry), cap reached, timeout (30 s default, Retry), bad output (unparseable: "The answer could not be used", show raw text collapsible, Discard), network. Never auto-retry silently; retry returns to the preview (same payload, re-confirm). |
| Result | proposal frame 4; announced to screen readers |
| Strict-invalid result | shown, error chip, Apply disabled |

## 6. Accessibility
- Every AI control reachable by keyboard; tab order: prompt > Ask > proposal > Discard > Apply. Sheets trap focus, Esc cancels, focus returns to invoker.
- Status never colour only: `AI` chip = sparkle icon + word; error/offline/off = icon + word.
- Live region: polite for progress (max 1 per 5 s), assertive for failures (global.md 7); announces "AI request sent", "proposal ready: N chars", "failed: reason". Preview payload pane is a labelled read-only text area (`aria-label`-equivalent: "Exact data sent to provider").
- Contrast tokens: dashed proposal border uses `accent` (ui pair 3:1 on bg_app/bg_panel); AI chip = `info` on `info_bg` (already a checked pair, 4.5); proposal-error uses `error`/`error_bg`; diffs use `diff_*` tokens with +/-/~ markers. No new colours, no new contrast pairs. Text tokens `type.sm`+ (>= 12 px); targets >= 24 px desktop (`density.compact`), 44 px touch; default `density.normal` button 28. Reduced motion (`motion.reduced`): progress bar static with seconds, no animation.
- Width: layouts tested at 1280 and 1920 and min 640 (inspector goes to bottom tab under 900); narrow window stacks preview sections vertically; sheets max 640 px wide, scroll inside, buttons sticky at bottom.
- FR/EN: all strings through i18n keys `ai.*`; German-length growth (+30 %) must not truncate buttons.

## 7. Acceptance tests (GUI state machine, write first)
Model: `AiState = Disabled | Unconfigured | Idle | Preview(task,payload) | Loading(req) | Proposal(result) | Failed(kind) | Offline`. Events: Enable, Configure, Compose, Confirm, Cancel, Respond, Fail, NetUp/NetDown, Kill, Apply, Discard.
1. T1 Fresh install: state Disabled, no AI widgets rendered (assert widget tree has none), zero network calls.
2. T2 Enable without key: state Unconfigured, features disabled with reason text key `ai.err.nokey`.
3. T3 First enable shows consent; default focus Cancel; Esc keeps Disabled; Accept -> Unconfigured/Idle. Provider switch re-prompts.
4. T4 No network call happens before Confirm: mock transport asserts 0 calls in Compose/Preview, exactly 1 after Confirm.
5. T5 Preview bytes == sent bytes (property test over random schemas/cells incl. unicode, quotes, newlines).
6. T6 Redaction: excluded column absent from payload (name replaced `col_N`); email/IBAN/phone/card regex never appear in payload for values matching masks; schema-only mode has zero cell values (property test with seeded sentinel strings).
7. T7 Mask round trip: placeholders in reply are restored locally; unknown placeholder left as-is and flagged.
8. T8 Estimate shown before Send; over per-request cap disables Send; over hard monthly cap disables Send; soft cap needs extra checkbox.
9. T9 Kill switch during Loading cancels transport, state Disabled-with-reason, no proposal ever delivered afterwards (late response dropped).
10. T10 Offline: NetDown in Idle -> Offline, Compose disabled; NetDown in Loading -> Failed(network) with Retry returning to Preview (not auto-resend).
11. T11 Cancel in Loading: Esc cancels, doc unchanged, undo stack length unchanged, log row `cancelled`.
12. T12 Proposal never mutates: after Respond, doc bytes and undo stack identical; SQL not executed (mock engine run count 0).
13. T13 Apply F4: exactly 1 undo step for the whole batch; undo restores bytes exactly; op that breaks strict is not applicable; ambiguity unresolved blocks Apply.
14. T14 Apply F2 repair: only if post-repair local validation clean; else Apply disabled; goes through the same repair path (undoable, except Accept*, which AI can never propose).
15. T15 F1: inserted SQL lands in editor unrun; unknown column flagged; Run still manual.
16. T16 F5: local suggestions appear with identical order and timing with AI enabled/disabled; AI items only after explicit second trigger and always labelled `AI`; typing cancels pending request.
17. T17 Log: every Confirm appends one row (ok/cancelled/failed) with bytes and masks; no key material anywhere (grep log, preview, crash dump for the test key `sk-TESTKEY`).
18. T18 Keychain: key never in config/prefs files (scan app data dir for test key); Remove deletes keychain item.
19. T19 Failure classes map to the right message key and action (401 -> Settings, 429 -> wait/Retry, malformed -> raw collapsible, timeout -> Retry).
20. T20 A11y: focus trap and return in sheets; live-region messages emitted; every state has icon + word; `check_contrast.py` passes for AI chip pairs.
21. T21 Keyboard-only run of F1..F6 completes without pointer.
22. T22 i18n: every `ai.*` key exists in FR and EN; no hard-coded string (lint).

## 8. Cut for Pareto / open
- Wireframes are ASCII; no `.dc.html` mockups yet (F1 and Preview first if asked). Not run: contrast script (no new pairs added).
- No chat, no streaming text UI (progress only), no multi-turn memory: `Refine...` re-opens Preview with the previous proposal added to the payload (visible).
- Decided by owner 2026-12-13: hard cap 5 USD default; log keeps text; F5 remembered scope as specified.

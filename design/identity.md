# quoin: identity (v1, 2026-12-13)

## 1. Name: **quoin** (CLI `quoin`, 5 letters)
A quoin is the wedge a printer drives into the chase to lock the type so nothing moves; also the cornerstone of a wall. Strictness and "nothing shifts" in one word. Pronounced like "coin" (FR "coin" = corner, same sound). Contains "quo(te)", the CSV delimiter. Repo: `TidyMaze/quoin`.

Candidates checked (crates.io API, `gh search repos`, brew formula/cask, npm, PyPI, web search; 2026-12-13):
| name | verdict |
|---|---|
| quoin | WINNER. crates.io `quoin`: 47 downloads, squatted "reserved name" (publish as `quoin-app`/`quoin-csv` or ask for transfer); no brew, no npm; GitHub `agent-ix/quoin` 20 stars and `2389-research/Quoin` 15 stars (a markdown editor, tiny, different niche); web search: no CSV tool or trademark hit |
| stet | BACKUP 1. Proofreading mark "let it stand" (= keep original bytes). crates.io `stet` taken (PostScript interpreter, 235k dl), PyPI taken; fine as binary name, weak as crate |
| verbatim | BACKUP 2. 8 letters, perfect meaning; crate `verbatim` taken (122k dl, path helper), long to type |
| plumb | rejected: crate (7k dl), npm, PyPI taken; many `plumb*` tools |
| kerf | rejected: Kerf columnar DB (549 stars) is a data tool |
| cellar | rejected: Homebrew "Cellar", crate, an existing DB client |
| gauge | rejected: crate, npm gauge, many chart libs |
| dquote | rejected: free but ugly, shell jargon |
Not checked: USPTO/INPI trademark databases (no access). Do before a public launch.

## 2. Philosophy
Tagline EN: **Your bytes stay yours.**  FR: **Vos octets restent les vôtres.**
Alt EN: Strict CSV editor. Never fixes silently.

Manifesto
1. Your bytes are yours. An unchanged cell is saved byte for byte as it was read.
2. Strict first, lenient on request. RFC 4180 by default; leniency is a visible, per-file choice.
3. Never fix silently. Every repair is previewed, listed, and undoable.
4. Fast is a feature. Open a 1 GB file instantly; scrolling never drops a frame.
5. Nothing leaves the machine without you seeing it. No telemetry. AI is off by default and shows the exact payload before it is sent.
6. Say what you know. Status is colour plus icon plus word, never colour alone.
7. Keyboard first, files first. A file on disk is the truth, not a project format.

Voice (UI and README): plain, short, active, present tense. Say what happened and what can be done: "3 rows have 5 fields, expected 4. Show / Ignore." No exclamation marks, no emoji, no jokes in errors, no "oops", no "we". Numbers over adjectives. French and English are equals; same length, same directness ("Annuler", not "Retour en arrière").

Will NOT do: auto-"clean" or guess types on load; rewrite quoting, line endings or encoding unless asked; save in a proprietary format; send data or usage anywhere by default; require an account; become a spreadsheet (no formulas, no charts, no cell styling); run in a browser.

## 3. Visual identity
Concept: the RFC 4180 straight double quote `"` drawn as two quoins (wedges), plus one green square: a cell locked in place. Straight, not curly, on purpose. Tile is the dark app background with the token border.
Colours (from tokens.toml, dark theme): tile `#14161a`, wedges accent `#8fa8ff`, square strict `#5fd4a0`, border `#6b7686`. Contrast on tile: accent 7.9:1, strict 9.8:1 (python, WCAG formula as check_contrast.py). Light-theme brand pair for README/web on white: accent `#2f4fc4` 6.9:1, strict `#0f5132` 9.4:1. The tile is dark in both themes, so the icon needs no light variant.
Files (`design/logo/`): `mark.svg` (1024 icon), `mark-mono.svg` (white on black, flip for print), `wordmark.svg` (mark + "quoin" in IBM Plex Mono 600, made for dark backgrounds; fonts are live text, outline before release).
Checked: rendered with qlmanage + sips at 16/32/128 px and viewed: two wedges and the green square stay distinct at 16 px, reads like a quote mark. Not done: wordmark render, light-background wordmark, .icns export.

## 4. README header and repo
```
# quoin
**Your bytes stay yours.** A native, GPU-rendered CSV/TSV editor in Rust. Strict RFC 4180 by default, byte-exact round trip, every fix previewed and undoable.
SQL (DuckDB) · join and diff · smart completion · exports · optional, local-first AI
```
Repo description (116 chars): `Strict, GPU-fast CSV/TSV editor in Rust. Byte-exact round trip, no silent fixes, DuckDB SQL, join/diff, optional AI.`
Topics: `csv` `tsv` `csv-editor` `rfc-4180` `rust` `gpu` `duckdb` `sql` `data-tools` `diff` `desktop-app` `privacy` `macos`

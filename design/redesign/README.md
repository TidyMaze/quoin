# Redesign B + C (owner choice, 2026-12-16)

Calm document look (inspired by Notion / Airtable) on a code-editor layout (inspired by VS Code / Zed).
Mockups: Hybrid.dc.html (light), HybridDark.dc.html (dark). Canvas: https://claude.ai/artifact/8Bw4tsHXSKmcCwHrjoK5V1

Layout
- Left side bar: app mark + ⌘K, folder files (open file highlighted), then the open file's columns with type icon and type name.
- File tabs on top of the main area (one per open file).
- File header: file name as title, chips: Strict (check icon), encoding · delimiter · line ends, row count; Filter / Group / Stats on the right.
- Grid: row numbers, roomy 32 px rows, status-like values as labelled pills, selected cell outlined in accent, a bad row underlined + row number in error colour.
- Bottom panel with tabs: SQL (editor left, result right, Run ⌘↵), Problems (count badge), Stats, Compare.
- Status bar: ✓ Strict, ✕ N problems, cell position, "Unchanged cells keep their bytes", Saved. Status = colour + icon + word.

Colours: take them from the two mockups (light and dark) into tokens.toml; check_contrast.py must pass unchanged.

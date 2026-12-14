# Dependency licence audit for GPL-3.0 (T18)

Run 2026-12-13 21:48 UTC by core. Method: `cargo metadata --locked` over the whole lockfile (667 packages, 8 are ours, all targets, all features, so it includes duckdb bundled, gui, mcp and Windows/Linux-only crates), SPDX expression of each package read from its manifest, then `cargo tree -i` for the unusual ones. **cargo-deny is not installed here and I did not install it**, so this is a manifest-level audit, not `cargo deny check licenses`: no clarification of crates with a wrong manifest, and no scan of the licence files shipped inside C/C++ sources (see "Not checked").

## Result: nothing incompatible with shipping a GPL-3.0 work, three points for the owner

| Licence (SPDX as declared) | Packages | GPL-3.0 |
|---|---|---|
| MIT, Apache-2.0 OR MIT (all spellings), Zlib, ISC, BSD-2/3, 0BSD, Unlicense, CC0-1.0, BSL-1.0, Unicode-3.0, CDLA-Permissive-2.0 and their OR/AND combinations | 639 | compatible |
| Apache-2.0 only | 27 (arrow-*, rmcp, rmcp-macros, winit, glutin*, zopfli, sync_wrapper, codespan-reporting, gl_generator, khronos_api, spirv, gethostname, unicode-general-category, borsh-derive) | compatible with GPL-3.0 (not with GPL-2.0-only) |
| MPL-2.0 | colored 2.2.0 | compatible (MPL section 3.3); **dev-dependency only** (egui_kittest -> dify -> colored), not in a shipped binary |
| Apache-2.0 OR GPL-2.0-only | self_cell 1.3.0 | choose Apache-2.0, fine |
| MIT OR Apache-2.0 OR LGPL-2.1-or-later | r-efi 7.2.0 | choose MIT/Apache-2.0, fine (Windows/UEFI only) |
| (MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0 | epaint_default_fonts 0.38.0 (font data embedded by egui in the GUI) | **see point 1** |
| ISC AND Apache-2.0 AND MIT AND BSD-3-Clause AND ... | aws-lc-sys 0.47.0 (via rustls -> ureq, a build dependency of libduckdb-sys) | compatible; the old OpenSSL licence is not in the expression |
| (Apache-2.0 OR MIT) AND BSD-3-Clause | encoding_rs | compatible |
| BSD-3-Clause AND BSD-2-Clause | zstd-sys | compatible |

No package has an empty licence field. No GPL-2.0-only, AGPL, SSPL, BUSL, "non-commercial" or proprietary licence appears.

## Points for the owner (choices are yours)
1. **Ubuntu Font Licence 1.0 (and OFL-1.1) in epaint_default_fonts.** The fonts are data embedded in the GUI binary, not linked code. The FSF lists the Ubuntu Font Licence as free but GPL-incompatible; whether embedding a font in a GPL program triggers that is a legal question I did not settle. Options if you want zero doubt: ship a different font set (egui lets the app replace the defaults) or ask legal-counsel. OFL-1.1 fonts are normally fine to bundle.
2. **The workspace crates declare no licence.** None of the 8 `Cargo.toml` has `license = ...` and there is no LICENSE file at the repository root (checked: `ls LICENSE*` finds nothing). For a GPL-3.0 release add `license = "GPL-3.0-only"` (or `-or-later`) to `[workspace.package]`, a LICENSE file, and the notices; I changed none of it (not my crate's call).
3. **Attribution.** MIT, BSD, Apache-2.0 and Unicode-3.0 require their notices to travel with binaries; nothing in the repo collects them yet. A `cargo about` or `cargo deny` + THIRD-PARTY file at release time would do it.

## Not checked
- Licence files inside the bundled C/C++ of libduckdb-sys (DuckDB itself is MIT; its third_party directory has BSD/MIT/Apache parts such as mbedtls under Apache-2.0 OR GPL-2.0-or-later): not opened.
- Assets (icons, fonts) the GUI ships outside crates, if any.
- Transitive crates behind features not in the lockfile.
- Exact licence texts: SPDX strings from manifests only.

Update (T-fonts): point 1 is closed for the GUI binary. `eframe` is built without `default_fonts`, so `epaint_default_fonts` (Ubuntu-Light, Hack) is no longer in the dependency tree; the app bundles Inter, IBM Plex Mono and Noto Emoji (all OFL-1.1) and Phosphor. Checked with `cargo tree -i epaint_default_fonts` (no match). Dev builds of the tests may still pull egui's default fonts through egui_kittest; they are not shipped.

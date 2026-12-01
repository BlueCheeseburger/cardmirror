# Handoff: native Rust rewrite of CardMirror

For the next Claude Code session picking this up. Read this, then
`rust/README.md` (what works / not ported / speed) and the `## Unreleased`
sections of `CHANGELOG.md` and `DETAILED_CHANGELOG.md` (rationale, what was
verified, what wasn't).

## The ask

The user wants a **one-to-one replica of CardMirror in native Rust**, on the
`cardmirror-rust` branch **only** (an exception to CLAUDE.md's "only `main`
or the working branch" rule that the user granted explicitly). The
TypeScript/Electron app stays in the repo as the behavioral reference:
port its rules faithfully (read the TS source for each feature), don't
invent new behavior. Keep `rust/README.md`, `CHANGELOG.md` and
`DETAILED_CHANGELOG.md` updated with each feature (CLAUDE.md doc rules).
Commit per feature and push to `cardmirror-rust`. No PRs, no releases.

## Layout

```
rust/crates/core   pure library, no UI (most logic + tests live here)
  model.rs         Doc = flat Vec<Para>; Para{kind, runs, id, indent, spacing,
                   num_role/num_restart, zone, raw table}; Run{text, Marks,
                   image|note atom (text = U+FFFC)}; Marks incl. comments, pilcrow
  edit.rs          editing ops on positions (para, char offset), insert_slice
                   (paste semantics), insert_blocks (whole paragraphs), marker toggle
  docx_import/export.rs   .docx (styles, legacy remap, pictures, comments,
                   footnotes, numbering, raw tables); canonical styles.xml in assets/
  native.rs        .cmir (TS-compatible PM JSON, typed serde), slice JSON,
                   linked-copy hashes (cyrb53/stableStringify, TS-identical)
  zones.rs         linked copies; collab.rs Loro mapping (loro-prosemirror layout)
  html_paste.rs    smart paste; shrink.rs; condense.rs; autocorrect.rs
  cites.rs         Copy Previous Cite, Extract Card, matching cite, Create Reference
  colors.rs        Lock / Standardize / convert highlight, pens, Unhighlight stash
  cleanup.rs       analytics→tags, URLs/links, Extract Undertag, formatting gaps
                   (manual + automatic bridge), Repair Paragraph matches
  spell.rs         spellbook over src/editor/dict (en.aff/en.dic/debate.dic)
  readtime.rs      read-aloud counts, readers, CountTable (Left, posAtReadSeconds)
  timer.rs         speech/prep timer state, typed times, pace verdict
  export.rs        Send / Read / Marked / Starred copies, numbering freeze
rust/crates/app/src/reading.rs  readouts, Word Count dialog, timer panel, settings
rust/crates/app/src/dropzone.rs the dropzone shelf and preview
rust/crates/app/src/print.rs    the print page (opened in the browser)
rust/crates/app    egui/eframe desktop app
  app.rs           shell: ribbon, tabs, workspace panes, outline, comments panel,
                   settings window, quick cards, cutter, zones, collab UI
  editor.rs        editor widget (layout cache per para, viewport painting,
                   keys, undo snapshots, Reading view, all edit commands)
  display.rs       display config + LayoutJob; collab.rs relay/crypto/worker;
                   cutter.rs QuickJS engine bridge; persist.rs autosave/recovery
```

Tests: `cd rust && cargo test` (31 core + 47 core-lib + 20 app as of handoff).
Two app tests need a local relay (env `CM_RELAY_URL`, `CM_RELAY_TOKEN`;
`ts_peer` also `CM_TS_PEER=1`, `CM_SHARE_OUT`) and are skipped otherwise.

## How things were verified (reuse these)

- **Differential tests vs the TS code**: `npm ci --ignore-scripts` then
  `npx --no-install patch-package` (applies the loro-prosemirror patch), then
  small `npx tsx script.ts` scripts importing `./src/...` — e.g. compare
  paragraph kinds from `fromDocx` vs the Rust `examples/kinds.rs`, read Rust
  `.cmir` with `parseNative` + `doc.check()`, compare `contentHash`, run the
  real loro-prosemirror binding. For DOM code use jsdom
  (`new JSDOM('').window.DOMParser`). Delete the temp `.ts` files after
  (a Stop hook flags untracked files).
- **Local relay**: Postgres (`apt-get install postgresql`, `pg_ctlcluster 16
  main start`, user/db `relay`), a venv with fastapi/uvicorn/sqlalchemy/
  psycopg, `DATABASE_URL=postgresql://relay:relay@localhost:5432/relay
  RELAY_TOKEN=testtoken uvicorn server:app --port 8410` in `relay/`. Unset the
  proxy env vars for localhost calls.
- **GUI**: eframe restores each scroll area's position from the last run
  (egui memory persistence), so a relaunched test document may open scrolled.
- **GUI**: Xvfb `:99` + xdotool + `import` screenshots work. A fresh
  container may need `apt-get install -y libxkbcommon-x11-0 xdotool` (the
  app panics in xkbcommon-dl without it). Keys only arrive after
  `xdotool windowfocus --sync $W` (no window manager); size the window with
  `xdotool windowsize $W 1400 900`. In the previous container the app once
  hung in Mesa `SwapBuffers`; this one was fine.
  Older note: Xvfb worked for most of the earlier session. **After the container changed mid-session, the app hangs in Mesa
  `SwapBuffers` under Xvfb** (main thread never processes input). Tried
  `LP_NUM_THREADS=0`, `vblank_mode=0`, `LIBGL_DRI3_DISABLE=1`: no fix. If a
  fresh container still hangs, verify with unit tests instead (as done for
  smart paste). Kill test instances with `pkill -f target/debug/cardmirror`
  (no trailing space; an earlier pattern missed instances and stacked windows).
- Example binaries in `crates/core/examples/` generate fixtures (sample,
  bench, numbered, zone_files, notes_sample, loro_interop, inspect, kinds…).

## Group 1 — cutting cards: done

Smart paste, Shrink family, condense family, typing aids, citation and
color tools, cleanup commands (Doc menu → Cleanup), Repair Paragraph
Integrity, automatic gap bridging, spellcheck. Each was checked against the
TS with a fixture example in `crates/core/examples/` (`cite_tools.rs`,
`cleanup_tools.rs`) and a temporary tsx script (delete it afterwards).
Leftovers in this area are under README's "Not ported yet" (Select Similar
needs multi-range selection; paintbrush; acronym variants; Emphasis +
Background; "Highlight underlined text only"; HTML copies to other apps;
spellcheck suggestions are spellbook's, not nspell's).

**Group 2 — reading in a round: done.** Read-time readouts, the timer
(+ pop-out, pace bar, pace line), "Marked at", Mark Card, Auto-Scroll,
stars and the Send / Read / Marked / Starred copies, send to speech at the
end + Undo, the dropzone, Print (an HTML page opened in the browser).
Checked with `examples/read_counts.rs`, `examples/export_tools.rs` and
temporary tsx scripts, and in the GUI. Leftovers: timer beeps and keyboard
transport, the Save As dialog's preset choices (group 3), printing without
the browser.

## Current work: group 3 — files (just started, nothing written yet)

**State at handoff:** everything is committed and pushed
(`0eceeb8`, Print); Rust CI was green for it. No uncommitted work.

**Stylepox cleaning (first item).** Findings from reading the TS, so you
don't have to re-derive them:
- UI: `src/editor/clean-ui.ts` (815 lines; the Home screen's **Clean**:
  file or folder, recursive, destination or beside the original,
  `cleaned_` prefix toggle, overwrite-in-place needs typing
  "I accept the risk", progress bar, **Protected styles** gear: names,
  case-insensitive, or picked from an uploaded template's styles).
  MANUAL.md §16 "Cleaning .docx styles ("stylepox")" describes it.
- Engine: `src/ooxml/style-clean/` (1,437 lines): `style-cleaner.ts`
  (`cleanDocumentBytes`: normalizeRequiredStyleNames → inject canonical
  styles if Style13ptBold / StyleUnderline / Emphasis are missing →
  `remapLegacyStyles` (legacy-remap.ts; mixedMode = required styles were
  present) → protected closure (basedOn + link) → normalizeStyleDefinitions
  → attemptTextConversion: heading detection by outline level + bold/size,
  Analytic by style name, removal of unmapped character styles, the
  run-level pass (Title → Underline, borders → Emphasis, cite rules after a
  heading, bold+underline → Emphasis if the section has underline, etc.),
  sweeps (highlighted plain → Underline, ≤7pt size cleared on styled runs),
  clear font names and paragraph spacing/ind/jc, unwrap hyperlinks →
  processDocumentStyles (keep only `COMBINED_STYLE_MAP` + protected) →
  `fixDanglingStyleRefs`), `ooxml-doc.ts` (a python-docx-like shim over the
  XML DOM: Paragraph / Run / styles with realBold / realUnderline /
  clearFormatting modes 'always' | 'conditional' | 'skip'),
  `template-styles.ts` (`COMBINED_STYLE_MAP`), `style-fixup.ts`.
- It edits raw OOXML and writes it back, so the Rust port needs a mutable
  XML tree. roxmltree (in use) is read-only; add a writable one
  (`xmltree` or quick-xml events) in core, e.g. `core/src/style_clean/`.
  Port it as a faithful line-by-line translation of those files, then
  differential-test: run TS `cleanDocumentBytes` and the Rust port on the
  same .docx files (make fixtures with Word-ish junk styles, legacy
  `Tags`/`Cards`/`Cites`/`Block Headings`, `!!` names, direct bold /
  underline / highlight) and compare the resulting document.xml paragraphs
  (style ids + text) and styles.xml style ids.
- App side: Rust has no Home screen; put **Clean .docx files…** in the File
  menu with the same options window.

Then the rest of group 3, in order: compare/merge (MANUAL §16 "Comparing
two documents"), version history (§16), damaged / encrypted .docx (§16
"Damaged files", "Password-protected Word files"), the Save As dialog
redesign (§16 "Save As": the As-Is / Send / Read / Marked / Starred /
Custom choices — the transforms already exist in `core/src/export.rs`,
saved-folders list, format), disk-change detection (§16 "Saving"), Search
Everything (§5).

## After group 1 (agreed order)

2. Reading in a round: speech/prep timer, auto-scroll + pace guides, read
   times, Mark Card / Marked Doc, stars / Starred Doc, send doc, dropzone, print.
3. Files: stylepox cleaning, compare/merge, version history, damaged /
   encrypted .docx, Save As redesign, disk-change detection, Search Everything.
4. Collaboration: card send/receive (relay mailbox), cursors/presence,
   spectators, comment sync, streaming.
5. Keyboard map/macros/keybinding editor, custom styles, flashcards, other AI
   tools + providers, Send to Verbatim Flow, voice, plugins, multi-window,
   auto-updater/signing.

## Open items to mention to the user

- Collaboration never tried in a live session with the desktop app in a
  window, or on the official relay.
- Card cutter never run with the real `cardcutter.global.js` (not in repo).
- macOS CI legs sometimes get no runner (installers no longer wait on tests;
  `retry-no-runner.yml` only covers CI/Release and only works from `main`).
- Commit messages: end with the Co-Authored-By line; never add a
  `Claude-Session:` line (CLAUDE.md overrides the harness attribution).
- Ctrl+Alt+M changed from New comment to Save Marked Cards (desktop app's
  binding); told the user.
- Not verified in the GUI: Auto-Scroll page turns in the Reading view.
- Each feature's docs go in `rust/README.md` (What works / Not ported yet),
  the one Rust bullet under `## Unreleased` in `CHANGELOG.md`, and a bullet
  in the `### Native Rust rewrite` section of `DETAILED_CHANGELOG.md`
  (rationale, how it was checked, what wasn't); keep the test counts in its
  **Verified:** line and in this file current.

## Session tips

- Container setup if missing: `apt-get install -y libxkbcommon-x11-0 xdotool`
  (GUI), `npm ci --ignore-scripts && npx --no-install patch-package` (TS
  differential scripts). A tsx script that imports `src/editor/*` needs a
  `globalThis.localStorage` stub and must end with `process.exit()` or it
  hangs. Delete temp `cm-*-tmp.ts` files afterwards.
- Glyphs like ▾ ⇱ ↑ ✓ draw as boxes in common UI fonts; use ⏷ ✔ (egui's
  icon font) or words.
- Key shortcuts: egui's `consume_shortcut` matches logically, so check
  Ctrl+Alt+X before Ctrl+X. Read modifiers from the key event itself (a quick
  chord can be released before the frame handles it).
- The Settings window scrolls (`vscroll`); new sections go in it.

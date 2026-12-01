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
rust/crates/app    egui/eframe desktop app
  app.rs           shell: ribbon, tabs, workspace panes, outline, comments panel,
                   settings window, quick cards, cutter, zones, collab UI
  editor.rs        editor widget (layout cache per para, viewport painting,
                   keys, undo snapshots, Reading view, all edit commands)
  display.rs       display config + LayoutJob; collab.rs relay/crypto/worker;
                   cutter.rs QuickJS engine bridge; persist.rs autosave/recovery
```

Tests: `cd rust && cargo test` (31 core + 15 core-lib + 11 app as of handoff).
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
- **GUI**: Xvfb `:99` + xdotool + `import` screenshots worked for most of the
  session. **After the container changed mid-session, the app hangs in Mesa
  `SwapBuffers` under Xvfb** (main thread never processes input). Tried
  `LP_NUM_THREADS=0`, `vblank_mode=0`, `LIBGL_DRI3_DISABLE=1`: no fix. If a
  fresh container still hangs, verify with unit tests instead (as done for
  smart paste). Kill test instances with `pkill -f target/debug/cardmirror`
  (no trailing space; an earlier pattern missed instances and stacked windows).
- Example binaries in `crates/core/examples/` generate fixtures (sample,
  bench, numbered, zone_files, notes_sample, loro_interop, inspect, kinds…).

## Current work: "group 1 — cutting cards"

Done this round: smart paste (Word/web HTML), Shrink/Smart Shrink/Regrow
(Ctrl+8 / Ctrl+Alt+8 / Ctrl+Shift+8), condense family (F3 / Alt-F3 /
Ctrl+Alt-F3 / Ctrl+Alt+Shift-F3 / Shift-F3, Condense with warning), pilcrow
mark, typing aids (smart quotes, custom dash, custom autocorrect,
auto-capitalize, link URLs; Backspace reverts). **Docs for these are NOT yet
written** into README / CHANGELOG / DETAILED_CHANGELOG — do that first.
Also fix the stale "linked copies / live views," at the top of README's
"Not ported yet" (linked copies are done).

Was in the middle of: **citation and color tools** (MANUAL.md §3 "Citations"
and "Colors"). Findings so far from the TS:
- Copy Previous Cite (Alt-F8): `copyPreviousCite` /`findPreviousCites` /
  `computeCitePasteLocation` in `src/editor/ribbon-commands.ts` ~4201, 4539,
  4635 — cites earlier in the current card win; else the last cite group /
  card cites before the card; paste replaces a blank body para, else goes
  before the para at offset 0, else after the current para. Setting
  `copyPreviousCiteNearestOnly`.
- Lock Highlighting: `src/editor/create-reference.ts:332` — highlight →
  shading `C0C0C0` (existing shading kept).
- Standardize Highlighting (+ with exception), highlight↔shading converts:
  dispatch ~`ribbon-commands.ts:6965` (`uniHighlight`, `uniShade`,
  `highlightToShading`, `shadingToHighlight`).
- Extract Card (Alt-Shift-F8), Copy All Cards With Matching Cite,
  Create Reference, Unhighlight/Rehighlight Card are also in that section.
Then remaining group 1: font color / background pickers, document cleanup
and paragraph-integrity repair, **spell check** (TS uses nspell + a Hunspell
dictionary; a Rust option is the `spellbook` crate with the same .dic/.aff).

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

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

Tests: `cd rust && cargo test` (36 core + 74 core-lib + 38 app, plus 1 ignored interop test, as of handoff).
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

## Group 3 — files: done

**Stylepox cleaning: done.** `core/src/style_clean/` (`xml.rs` editable
XML tree over a roxmltree parse, `ooxml.rs` the python-docx shim, `mod.rs`
the pipeline) and `app/src/clean.rs` (File → Clean .docx files…). Checked
against the TS `cleanDocumentBytes` on 1,800 generated .docx files: every
output part is the same XML tree. To re-run that check: a tsx script that
builds random docs with `Docx.empty()` + custom document/styles XML and
runs `cleanDocumentBytes` (jsdom `DOMParser` / `XMLSerializer` on
globalThis), writing `in-N.docx`, `ts-N.docx` and a `manifest.json` of
protected names; then `cargo run -p cardmirror-core --example
style_clean_files -- <dir>` writes `rs-N.docx`; compare the parts with
Python's ElementTree (tag, sorted attrs, text, tail, children).

**Compare / merge: done.** `core/src/doc_diff.rs`, `app/src/compare.rs`
(File → Compare documents…; takes over the window while open).
`CARDMIRROR_COMPARE="a|b"` opens a comparison at startup, handy for GUI
checks since the native pickers can't be driven under Xvfb. Checked with
`examples/diff_check.rs` against a dump from the TS (`diffLines`,
`toDiffRows`, `extractDiffLines`, `planMerge` on the stylepox fixtures).

**Version history: done.** `core/src/history.rs` (store, policy,
digests), `app/src/history.rs` (snapshots on save, Recover Previous
Version, Settings → Files). Store at `~/.local/share/cardmirror/history`
on Linux; seed it by copying `.cmir` files named
`{unixMs}-{12 hex}-{manual|auto}.cmir` into `{docId}/` to test the
dialog. Not ported: the "close" trigger, the shared-session branch.

**Damaged / encrypted files: done.** `core/src/decrypt.rs` (+ the password
modal in `app/src/damaged.rs`); the .cmir reader's `report.dropped` drives
the Repair offer (same file). Test files: `tests/ooxml/fixtures/agile-encrypted.docx`
(password "password").

**Save As dialog: done.** `app/src/save_as.rs`. The system file dialog
(rfd) returns nothing in the container (no portal); to test folder saves,
add a folder to `save_locations` in `~/.local/share/cardmirror/app.ron`
while the app is closed. Run Xvfb with `setsid nohup` or it dies with the
shell that started it.

**Disk-change detection: done.** `app/src/disk.rs`; tab fields `disk_base` / `disk`; `watch_disk`, `reload_tab`, `disk_prompt_window`, `save_to_inner` in `app.rs`. Test it by copying another .docx over an open file while the app runs (4 s poll, then a 1.5 s settle).

**Search Everything: done** (`core/src/search.rs`, `app/src/file_index.rs`,
`app/src/palette.rs`). To test, put folders in `file_search` in
`~/.local/share/cardmirror/app.ron` while the app is closed, and clear
`~/.local/share/cardmirror/recovery` after killing a test instance (or the
recovery prompt covers the window next launch). Leftovers: Logos (`e g`),
author search (`e a`), the in-file dive, folder priorities.

**Group 3 is done.**

## Current work: group 4 — collaboration

**State at handoff:** all work committed and pushed (see the last commit
on `cardmirror-rust`). The CI fix for the Linux AppImage (`905109b`,
pre-seeding an executable `AppRun` in cargo-packager's cache) had not
reported yet: check that `installers (ubuntu-latest)` is green again.

**Card send/receive: written, crypto verified, NOT yet tested end to end.**
- `app/src/pairing.rs`: keystore, seal/open, `Contact`, `InboxItem`,
  inbox file, `send()`, the `Mailbox` worker (catch-up GET, SSE stream,
  30 s polling fallback, DELETE after handling). Relay calls are on
  `collab::Relay` (`post_message`, `get_messages`, `delete_message`,
  `open_stream`). Settings fields: `pairing_enabled` (off by default),
  `pairing_name`, `contacts`; relay URL/token are the collab ones.
- `app/src/app/sharing.rs` (a child module of `app`, so it can use
  App's private fields): the Send/Receive pills (`sharing_pills`, in the
  status bar), subject dialog, Inbox window, `sharing_settings` (in
  Settings → Collaboration), Send to Starred, Ctrl+P.
- Verified: unit tests and a TS↔Rust crypto interop run (the ignored test
  `pairing::interop::interop`, driven by a tsx script that imports
  `apps/desktop/src/pairing-crypto.ts` with a dynamic `import()`, since that
  folder is CommonJS).
- **Next step: the end-to-end test.** Postgres and a venv with the relay's
  requirements were installed in the scratchpad (`$S/venv`) right before
  the handoff; a new container may need them again (`apt-get install -y
  postgresql`, `pg_ctlcluster 16 main start`, create user/db `relay`
  password `relay`; `python3 -m venv venv && venv/bin/pip install -r
  relay/requirements.txt`). Run the relay from `relay/`:
  `DATABASE_URL=postgresql://relay:relay@localhost:5432/relay
  RELAY_TOKEN=testtoken venv/bin/uvicorn server:app --port 8410` (unset the
  proxy env vars for localhost). Then, with the app closed, set in
  `~/.local/share/cardmirror/app.ron`: `pairing_enabled:true`,
  `relay_url:"http://127.0.0.1:8410/relay"`, `relay_token:"testtoken"`,
  and a contact whose code comes from a TS keystore. Desktop side = a tsx
  script with `pairing-crypto.ts` that seals `{schemaVersion, senderCode,
  senderName, item:{label,type,sliceJson}}` to the Rust app's code
  (`pairing-keys.json` in the same folder loads with
  `createPairingKeystore`), POSTs `{v:1, recipientCode: routingId(code),
  sentAt, epk, iv, ct, tag}` to `/relay/messages` with `Authorization:
  Bearer testtoken`; the card should appear in the Receive pill. Reverse:
  Send from the app to the TS code, then GET `/relay/messages?recipient=`
  and `open()` it. Also check the GUI (pills, Inbox, settings rows) and
  that `sliceJson` from the TS side (a real `Slice.toJSON()`) inserts
  correctly.

**Then the rest of group 4, in order:** cursors / presence in co-editing
sessions, spectators (`cmview1` view-only codes; Copy view code/link, Watch),
comment sync in sessions, streaming (the room `/stream` instead of the
current once-a-second poll). Read MANUAL "Co-editing" and "Spectators" and
`src/editor/collab/*` for each.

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
- Card sharing not yet tested through a relay or in the GUI (see above).
- The official relay needs a Debate Decoded account token, which the Rust
  app doesn't do: it uses the relay token from Settings → Collaboration.
- macOS CI jobs on this branch keep getting no runner; the macOS tests
  last ran (green) on `f3f437c`.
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
- GUI testing: start Xvfb with `setsid nohup Xvfb :99 … &` (a plain `&`
  dies with the shell); after `pkill`-ing a test instance, delete
  `~/.local/share/cardmirror/recovery` or the recovery prompt covers the
  next launch. A `TextEdit` whose position changes (rows added above it)
  needs a fixed `.id(...)` or it loses focus. App settings live in
  `~/.local/share/cardmirror/app.ron` (edit only while the app is closed).
- Don't `git add -A` with temp files around: `cm-*-tmp.ts` in the repo
  root got committed once (removed in `f3228ff`).

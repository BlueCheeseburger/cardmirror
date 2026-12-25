# Handoff: native Rust rewrite of CardMirror

For the next Claude Code session picking this up. Read this, then
`rust/README.md` (what works / notes / speed) and the newest
sections of `rust/CHANGELOG.md` and `rust/DETAILED_CHANGELOG.md` (rationale, what was
verified, what wasn't).

## The ask

The user wants a **one-to-one replica of CardMirror in native Rust**, on the
`cardmirror-rust` branch **only** (an exception to CLAUDE.md's "only `main`
or the working branch" rule that the user granted explicitly). The
TypeScript/Electron app stays in the repo as the behavioral reference:
port its rules faithfully (read the TS source for each feature), don't
invent new behavior. Keep `rust/README.md`, `rust/CHANGELOG.md` and
`rust/DETAILED_CHANGELOG.md` updated with each feature (CLAUDE.md doc rules).
Commit per feature and push to `cardmirror-rust`. No PRs. Releases: update-only pre-releases (the Electron app installs Native), cut by bumping the workspace version and pushing (see `rust/CHANGELOG.md` and `rust-release.yml`).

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
  structure.rs     Backspace, Delete, style keys and pastes at card edges
  motion.rs        by word, paragraph, heading; find.rs matches; send.rs what a
                   send takes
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
rust/crates/app/src/print.rs    the print page; os.rs prints it
rust/crates/app/src/os.rs       asked of the system: pointer, dragging a file out, print dialog
rust/crates/app/src/whatsnew.rs release notes: What's new, and drawing them
rust/crates/app    egui/eframe desktop app
  app.rs           shell: ribbon, tabs, workspace panes, outline, comments panel,
                   settings window, quick cards, cutter, zones, collab UI
  editor.rs        editor widget (layout cache per para, viewport painting,
                   keys, undo snapshots, Reading view, all edit commands)
  editor/find.rs   Find's state in a document; app/findbar.rs its bar
  editor/pictures.rs picture handles, toolbar, drag; editor/sections.rs card drags
  app/sectiondrag.rs dragging headings and cards; app/docdrag.rs documents
  app/switching.rs switching from and to the Electron app; app/electron_settings.rs
                   its settings (a new Electron setting must be added there)
  app/carry.rs     the lists, flow and windows a switch takes along, merged; its
                   other half is main's src/editor/native-carry.ts, same rules
  app/rename.rs    renaming a file; app/notices.rs the status bar's notices
  dlg.rs           the larger dialogs' shared look and parts
  app/quickcards.rs Manage Quick Cards; app/inbox.rs the Inbox
  app/prompts.rs   link, speech, quick card, footnote and recovery pop-ups
  editor/tables.rs selecting, copying and pasting cells; column borders
  app/windows.rs   several windows in one process: `Win` (a window's tabs,
                   slots, find bar, close request), `App::others`, `swap_win`,
                   the per-frame split (`global_tick`, `window_pass`,
                   `other_windows`), Open in a new window / Send to …
  display.rs       display config + LayoutJob; collab.rs relay/crypto/worker;
                   cutter.rs QuickJS engine bridge; persist.rs autosave/recovery
```

Tests: `cd rust && cargo test` (40 core + 315 core-lib + 183 app, plus 4 ignored tests, as of 2026-12-22).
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
  smart paste). Kill test instances with `pkill -f target/debug/cardmirror-native`
  (no trailing space; an earlier pattern missed instances and stacked windows).
- Example binaries in `crates/core/examples/` generate fixtures (sample,
  bench, numbered, zone_files, notes_sample, loro_interop, inspect, kinds…).

## Group 1 — cutting cards: done

Smart paste, Shrink family, condense family, typing aids, citation and
color tools, cleanup commands (Doc menu → Cleanup), Repair Paragraph
Integrity, automatic gap bridging, spellcheck. Each was checked against the
TS with a fixture example in `crates/core/examples/` (`cite_tools.rs`,
`cleanup_tools.rs`) and a temporary tsx script (delete it afterwards).
Leftovers in this area are under README's notes (Select Similar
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
(password "password"), and `core/tests/fixtures/standard-*.docx` for Office 2007's scheme.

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

**Card send/receive: done and tested end to end (2026-12-02).**
- `app/src/pairing.rs` (keystore, seal/open, mailbox worker),
  `app/src/app/sharing.rs` (pills, Inbox, settings rows).
- Tested through a local relay with the app under Xvfb and a tsx stand-in
  for the desktop (catch-up and live stream, both directions, subject,
  open-edged slices, TS `checkedSliceFromJSON` on the Rust slice). That
  found and fixed insert-at-cursor splitting the card at the caret:
  `Doc::insert_slot` (core `edit.rs`) ports `nearestValidInsertPos` and
  `Editor::insert_paras` uses it.
- To re-run: the stand-in script is easy to rewrite (see the DETAILED
  changelog entry): `createPairingKeystore(file)`, `seal` an
  `{schemaVersion, senderCode, senderName, subject, item:{label,type,sliceJson}}`
  to the Rust code (`cmk1.` + `x` from `~/.local/share/cardmirror/pairing-keys.json`),
  POST `{v:1, recipientCode: routingId(code), sentAt, ...sealed}` to
  `/relay/messages` with `Authorization: Bearer testtoken`; receive with
  `GET /relay/messages?recipient=<ownRoutingId>`, `open`, then DELETE.
  The tsx script needs `globalThis.localStorage` stubbed; importing
  `src/editor/insert-position.ts` also needs `window`, `location`,
  `addEventListener` stubs. App settings for the test (app closed):
  `pairing_enabled:true`, `relay_url:"http://127.0.0.1:8410/relay"`,
  `relay_token:"testtoken"`, a contact `(name, code, starred, hidden)`.
- Relay setup in a fresh container: `pg_ctlcluster 16 main start`;
  `su postgres -c "psql -c \"CREATE USER relay PASSWORD 'relay'\""`;
  `su postgres -c "createdb -O relay relay"`; a venv with
  `relay/requirements.txt`; run uvicorn from `relay/` with `setsid nohup`
  and the proxy env vars unset (`env -u HTTPS_PROXY -u HTTP_PROXY ...`),
  and launch the app with the same `env -u` so it reaches localhost.

**Cursors / presence and the room stream: done (2026-12-02).**
- `core/src/collab.rs`: `BlockIndex` (paragraph ↔ Loro container, the
  loro-prosemirror cursor conversions), `presence_value` / `read_presence`,
  `peer_hue`. `app/src/collab.rs`: `stream_thread`, `Presence` (the
  EphemeralStore), `ToWorker::{Cursor, Presence, Stream}`,
  `FromWorker::Peers`. Editor: `remote_cursors` / `RemoteCaret`, `hsl`,
  `caret_rect` (also fixed carets in centered paragraphs).
- Relay tests: `CM_RELAY_URL=http://127.0.0.1:8410/relay
  CM_RELAY_TOKEN=testtoken cargo test -p cardmirror e2e` (with the proxy env
  vars unset). **The bundled relay can freeze** when a stream opens while a
  fetch for the same room is in flight (see DETAILED changelog; a separate
  task was suggested to the user). Run a patched copy for tests: in
  `stream_room`, wrap the DB part (`db.get` … `db.commit()`) in a sync
  `_open()` and `last_seq = await run_in_threadpool(_open)`.
- Interop: `cargo run -p cardmirror-core --example cursor_interop -- make
  <dir>`, then a tsx script that imports `snap.bin` into loro-crdt, builds the
  PM doc with loro-prosemirror's `createNodeFromLoroObj(schema, map, mapping)`,
  and runs copies of its module-internal `absolutePositionToCursor` /
  `cursorToAbsolutePosition` over `rust-store.bin` (CursorEphemeralStore),
  writing `ts-store.bin`; then `… -- check <dir>`.
- Two app windows under Xvfb: a second instance with `XDG_DATA_HOME=<dir>`
  (its own settings), Xvfb 2700 px wide, `xdotool windowmove` it to x=1350;
  host → **Copy code**, guest → Join, Ctrl+V. The host's caret reaches the
  guest at the next 15 s keepalive if it hasn't moved.

**Spectators: done (2026-12-02),** against a stand-in relay: the bundled
relay has no view passes. The scratchpad copy got: `VIEW_PASSES` minted in
`POST /rooms` and `GET /rooms/{id}/view-pass`, accepted by
`require_relay_token`, refused (403) on updates / presence / snapshot,
viewers outside `MAX_STREAMS_PER_ROOM` (made an env var; the test wants 2),
`watchers` in hello, `{"t":"w","n"}` on viewer connect / leave, and a 409
body `{"error","viewPass"}`. Run the relay test with `CM_RELAY_SPECTATORS=1`.
Not ported: the home screen's Sessions list.

**Comment sync: done (2026-12-02).** `core::collab::{read_threads,
write_thread_changes}`, `ToWorker::Threads { base, now }`,
`FromWorker::Threads`, `Handle::threads_base`. Interop: `cargo run -p
cardmirror-core --example comments_interop -- write|read <snap>` against a
tsx script that writes / reads the `comments` map the way
`collab-comments.ts` does.

**Group 4 is done.**

## Current work: group 5

**Keys and macros: done** (the keyboard map too: `kbmap.rs`). Done: the key table (`keymap.rs`,
`keymap_table.rs` generated from a tsx dump of the desktop's
`RIBBON_COMMAND_IDS` / `commandLabelFor` / `DEFAULT_RIBBON_KEYS` /
`RIBBON_GROUPS`; regenerate the same way when commands are added), all
command keys through it, `exec(id)`, Settings → Keyboard, plain macros.
To add a command: implement it in `exec`, add its id to the generator's
subset (or `EXTRA_COMMANDS` for one the desktop doesn't have). Formatted
macros are done too (`macro_editor_window`, `keymap::macro_content`).
Custom styles: done (`core/src/custom_styles.rs`, `custom_styles_settings`,
`run_style`). Flashcards: done (`core/src/learn.rs` store / scheduler /
anchors, `core/src/docid.rs` byte-level id stamp, `app/src/learn.rs` UI;
`CARDMIRROR_LEARN_STORE` overrides the store path for tests; check with
`learn_check` + `scratchpad/cm-learn-tmp.ts.keep`). The user said the AI
tools don't matter: skip them. Next: the rest of the not-ported list
(tasks: cutting-card leftovers, in-round leftovers, Verbatim Flow / voice /
plugins / ribbon buttons, files / sharing / workspace / multi-window /
updater). Editing `app.ron` by hand: an `Option`
is `Some(...)`; a field that doesn't parse now only resets that field
(`load_settings`), with a notice and `settings-damaged.ron`.

Rich copy: done (`core/src/clipboard_html.rs`: `selection_html` for a
text selection, `clipboard_html` for command copies; `app/src/clip.rs`
`publish` puts HTML + text on the clipboard through one long-lived arboard
handle; `html_paste::convert_cardmirror` reads it back). Differential check:
`cargo run -p cardmirror-core --example clipboard_check > clip.json`, then a
tsx script that serializes the same selections through a desktop
`EditorView` (`view.serializeForClipboard`, `serializeRangesForClipboard`,
`freezeStylesInto`) under jsdom and compares after normalizing `style`
(kept as `scratchpad/cm-clip-tmp.ts.keep`).
Select Similar: done (`core/src/similar.rs` matcher; editor `Shadow`,
`select_similar`, `select_all_of_style`, `run_on_shadow` (one undo step,
untrimmed ranges via `on_shadow`), `reapply_on_shadow`, `shadow_copy`;
app `on_shadow(id)` routes format commands; the app consumes Esc for it
because egui takes Esc to drop focus). Check: `similar_check` example +
`scratchpad/cm-sim-tmp.ts.keep` against `computeSimilarMatches` /
`computeStyleMatches`. Not ported: Ctrl/Cmd-drag discontinuous selection.
Verbatim Flow: `core/src/flow.rs` (cells), `app/src/flow.rs` (bridge: the
desktop's `verbatim-flow.ps1` embedded with include_str!, written to the
app's data folder, one PowerShell on a thread). Windows-only code is
type-checked with `cargo check -p cardmirror --target x86_64-pc-windows-gnu`
(needs `rustup target add x86_64-pc-windows-gnu` and `gcc-mingw-w64-x86-64`).
GUI testing note: after `xclip` runs, keys stop reaching the app until
`xdotool windowfocus <id>`; with no window manager, keys follow the pointer.

Group 4 leftovers: "AI is editing here" lease ads, a live check with a desktop-app peer and
the official relay (needs the user's machine). Saved sessions and
rejoining are done (`sessions.rs`, `collab::resume`, the Join dialog);
tests use a temporary folder instead, never the real store.
The self-host relay freeze is fixed on `main` (57bf7c5); this branch's
`relay/server.py` still has the old handler until `main` is merged in.

**Multi-window: started (2026-12-02).** One process, extra egui viewports
(see `app/src/app/windows.rs` and the DETAILED changelog entry). Done: the
per-window state split, the speech doc by uid, Open in a new window / Send to
a window, per-window close, Switch Window (Ctrl+Tab, as on the desktop and
this fork's `main`; the user chose that over keeping Ctrl+Tab as next tab,
which is now the unbound `cycleDocNext` / `cycleDocPrev`), the `w` window
list in Search Everything, the workspace doc switcher, Name This Window… and
Minimize Window, Move / Snap Window and Arrange Windows (`placement.rs` is the
pure port; `windows.rs` applies it). Arrange Windows with Panes on is `arrange_slots` and
`ArrangedSplit` there. Real
display geometry would need a platform call (work area, monitor origin);
egui only gives the current monitor's size. Then the rest of group 5 (custom
flashcard decks, installing plugins from GitHub, the auto-updater).
Dialogs draw in `dialog_win` (the last focused window); anything new that is
app-wide must go inside the `if dialogs` parts of `frame_inner` or it draws in
every window. GUI test of windows: a second OS window appears under Xvfb;
`xdotool windowmove` it aside, and close one with a `WM_DELETE_WINDOW`
client message (python-xlib; there is no window manager).

**Auto-update: done (2026-12-02),** minus replacing the app in place:
`core/src/update.rs` (rules), `app/src/update.rs` (check / download / verify
workers, chip, dialog, Settings → Updates). It reads GitHub Releases for tags
`native-vX.Y.Z-bcb.N` and refuses an installer with no published SHA-256, counting
GitHub pre-releases and skipping releases with no installer for this OS. The
first, `native-v0.2.0`, is a Linux-only pre-release from `rust-release.yml`. To try it: serve a `feed.json` shaped like GitHub's releases
list with a local `python3 -m http.server`, a script named like
`N_9.9.9_amd64.AppImage` plus its `.sha256`, and run the app with
`CARDMIRROR_UPDATE_FEED=http://127.0.0.1:8765/feed.json` and the proxy env
vars unset (ureq ignores NO_PROXY, so it would send localhost to the proxy;
the tests use a proxy-free agent for the same reason). The app also needs
focus for the silent check (`xdotool windowfocus`).

**Plugins from GitHub: done (2026-12-02),** curated list only unless started with `--plugins=community-on`,
and no automatic plugin updates (see DETAILED changelog). To try it: serve a
fake GitHub API and relay with `python3 -m http.server` (a `plugin-allowlist`
file, a `plugin-directory` file, `repos/<owner>/<repo>/releases/latest` JSON
naming two assets), run the app with `CARDMIRROR_PLUGIN_API=http://127.0.0.1:PORT`,
`CARDMIRROR_PLUGINS_DIR=<throwaway>` and the proxy env vars unset, and set
`relay_url` in `~/.local/share/cardmirror/app.ron` (an escaped string inside the
settings blob: `sed 's#relay_url:\\"[^"\\]*\\"#...#'`) with the app closed. Restore
it afterwards. Settings → Plugins is reachable with Search Everything's `s plugins`.

**Custom flashcard decks: done (2026-12-02),** which on the desktop means only
the review side: no desktop UI makes, renames or fills a deck (see the DETAILED
changelog), so there is no editor to port. The breakdown is at the top of the
Flashcards window (`app/src/learn.rs`, `core::learn::review_breakdown`).
Test it with `CARDMIRROR_LEARN_STORE=<json>` (camelCase store; `decks` and
`docs` arrays) and Search Everything's `c manage flashcards`.

With this, group 5's list in `rust/README.md` is down to: code signing.

**New Window (live second view): done (2026-12-02)**, by copying rather than
sharing: `app/src/app/linked.rs` (`sync_links`, called from `global_tick`),
`Tab.link / link_seen / follower`, `Editor::follow`. Anything new that edits a
tab's document from outside the editor needs no change (the counter moves), but
anything that writes the file must skip `tab.follower`.

**Home screen: done (2026-12-02)** (`core/src/home.rs`, `app/src/app/home.rs`,
the record in `home.json`; `CARDMIRROR_HOME_STORE` overrides the file). Each
window reports its saved documents to the record from `home_tick`; a window's
close marks it closed (`record_window_closed`); `on_exit` stamps the quit; the
next launch folds it (`load_home`). Home is per-window state (`Win.home_open`),
and `frame_inner` swaps the editor for it with `home`. To test: a launcher
with `CARDMIRROR_HOME_STORE=<tmp>` and `WM_DELETE_WINDOW` closes (python-xlib)
so `on_exit` runs; a kill leaves the live record for the next rollover.

Sharing cluster done (groups, blocking + ledger, inbox tags, flash, drag-to-send;
`core/src/sharing.rs`, `app/src/app/sharing.rs`). A caution for GUI tests: hand
patching `~/.local/share/cardmirror/app.ron` (an RON string inside RON) did not
load, so seed contacts and groups through the Settings editors; the inbox is a
separate JSON (`pairing-inbox.json`) and can be seeded directly.

Biggest left, in my order: collaborative undo, card-sharing groups / blocking
senders / tags on inbox items / drag-and-drop sending, Search Everything's
author search and in-file dive, the wide-scroll layout and dragging text between
panes.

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
- The official relay needs a Debate Decoded account token, which the Rust
  app doesn't do: it uses the relay token from Settings → Collaboration.
- macOS CI jobs on this branch keep getting no runner; the macOS tests
  last ran (green) on `f3f437c`.
- Each feature's docs go in `rust/README.md` (What works),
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

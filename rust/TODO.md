# CardMirror Native: what's left

Every known bug and unfinished job for **CardMirror Native** (the Rust edition),
as of 2026-12-25. Native matches the Electron app at **1.22.0-bcb.1**. The Electron
app is at 1.22.2-bcb.1: upstream 1.22.1 and 1.22.2 (hover select, hat mode and
precision key changes, menus that fade in) are not in Native yet.
Delete an entry when it is done. Bug details are also in [KNOWN_BUGS.md](./KNOWN_BUGS.md); how the code is
laid out is in [HANDOFF.md](./HANDOFF.md).

## 1. Released, not fully checked

- **Switching from the Electron app and back** was tried on a Mac only. Windows and
  Linux are unit-tested: starting the other app, installing and uninstalling.
- **The shared data folder** (`crates/app/src/shared.rs`) on Windows and Linux is from
  reading code. On Windows, "is the Electron app open" relies on a `lockfile` in its
  data folder. Rules to keep: never write a shared library while the Electron app is
  open (it writes the whole file back and would erase Native's cards; they wait in
  `CardMirror/unsaved-<name>`), and don't rename the top-level `display` and `prefs`
  in Native's settings export (the Electron app knows a Native file by them).
- **Drawing text only near the view** on Windows and Linux, and with partners' cursors
  in a co-editing session. Table cells still stay drawn, so documents with many tables
  save less memory.
- **Hover select, hat mode and the precision key** on Windows and Linux.
- **Following a partner** over the live relay.

## 2. Bugs

One, with details in [KNOWN_BUGS.md](./KNOWN_BUGS.md): on Linux, a file can't be
dragged out into another app.

## 3. Missing

- **Code signing.**

The card cutter isn't a gap: the Electron app removed its own on 2026-12-12.

Left out on purpose: Morph Mode, and shared-session history in Recover Previous
Version (the Electron app never writes it).

## 4. Built, but never tried for real

- **Dragging a file out** on Windows.
- **Printing** on Windows and Linux (it opens an installed Chromium browser), and on
  paper from a Mac.
- **What's new** after a real update.
- **The updater replacing the app** on Windows, with a Linux AppImage, and on a
  Mac with the app in Applications (tried with a scratch app and a fake release).
- **Logging out of a Mac** with unsaved changes (menu and Dock quits are tried).
- **"AI is editing here"** with a real Electron partner.
- **The Windows uninstaller** removing its .docx entries, and **color emoji on
  Windows** with the real Segoe UI Emoji (tested with small fonts made for it).
- **Inserts from external apps** with the real ebb and Fast Debate Paste.
- **AI:** every call with a real key, streaming, and how the Cross-Ex,
  Credibility and deeper-analysis panels look.
- **Translate, dictation cleanup, image AI, Clod's dialog.**
- **Card cutter** with the real engine.
- **Logos search** against the live service.
- **The local cite model** with the real download of the newer model.
- **Co-editing** between two real apps over the live relay, the shared timer
  with the Electron app, and signed-in relay accounts.
- **Installers** on real Windows and Linux machines.
- **The settings added in 0.4.0:** mostly unit-tested, not clicked through.
- **Linked copies and quick cards from a Word file:** the file prompt.
- **The restyled pop-ups** for a file changed on disk, rejoining or keeping a shared
  session and a send's subject.
- **Copy and paste** with Word and browsers on Windows, and tables copied from the
  real Word, Excel and Google Sheets.

# CardMirror Native: what's left

Every known bug, missing feature and unfinished job for **CardMirror Native**
(the Rust edition), as of 2026-12-22. Native matches the Electron
app at **1.19.0-bcb.1** and is being brought up to **1.22.0-bcb.1** (section 0).
Delete an entry when it is done. Bug details are also in [KNOWN_BUGS.md](./KNOWN_BUGS.md); how the code is
laid out is in [HANDOFF.md](./HANDOFF.md).

## 0. Catching up to 1.22.0-bcb.1

Native isn't released until this list is empty. Then: the switch from the
Electron app, settings import, go back and uninstall.

**From 1.20:** Downfile · Round Mode (as the fork has it: Search Everything and
a status bar pill, no ribbon button) · a machine id in co-editing · home screen
tips and greetings · an ✕ on each Recent row · Check for CardMirror Updates
command · keys held to drag from the page · "Highlight underlined text only"
takes punctuation · an exact phrase ranks first in search · Word's Cite and
Emphasis styling dropped from a whole tag · Reading view cleaned up on close ·
the newer cite model, updated in the background.

**From 1.21:** theme colors · the title bar in theme colors · Public Forum and
custom flow columns, Aff first · follow a partner · .xlsx opens as a flow ·
Compare documents in a Downfile-style window · "Flow a round" in the Welcome
document · Join a Shared Flow in Search Everything · flow lines that show on any
color · Paragraph Integrity beside Insert image · a flow row that doesn't grow.

**From 1.22:** hover select · hat mode · the precision key · the tally.

**Also:** dragging a file out on Linux.

## 1. Pushed, not released or fully checked

### Shared data folder and the settings-file check

Written and pushed, under `## Unreleased`. The code is mostly in
`crates/app/src/shared.rs`.

**The bugs**
- Native looks for quick cards, flashcards, plugins, voice models and the cite
  model in `CardMirror/`. The Electron app keeps them in
  `@cardmirror/desktop/`, so nothing is shared.
- **Import settings…** accepts an Electron settings file, resets nearly every
  setting, and says "Settings imported". (From reading the code.)

**What the new code does**
- Uses `@cardmirror/desktop` for the shared files. `ai-panels.json` and
  `pairing-entitlement.json` stay in `CardMirror/` on purpose: they are
  Native's own, and each app is its own seat on the relay.
- Merges what is already in `CardMirror/` into the shared library and keeps the
  old file as `<name>.moved`. Plugins and models move over too, unless the
  shared folder already has them.
- Never writes a shared library while the Electron app is open. That app
  reads each library once and writes all of it back on every change, so it
  would erase Native's cards. Native's changes wait in
  `CardMirror/unsaved-<name>` and are merged in once the Electron app closes.
- Backs a library up before the first write of each day (14 kept).
- Stops deleting other versions of the cite model's engine and adapter, since
  the folder is now shared.
- Refuses an Electron settings file, or any file with no Native setting in it,
  and changes nothing. The Electron app knows a Native export by its top-level
  `display` and `prefs`: don't rename those.

**Checked:** all tests pass (8 new). The real app was run on a scratch copy of
the user's flashcard file with a stand-in lock for the Electron app: a card
made in Native waited, survived the file being rewritten, was merged in
afterwards with nothing lost, and the Electron app's own code read the result.

**Left to do**
1. Try it beside the real Electron app, and click through **Import settings…**
   with an Electron file.
2. Windows and Linux are from reading code only. The folder name comes from
   Electron's own startup code and the packaged Mac app. On Windows, "is it
   open" relies on a `lockfile` in the data folder, which needs a real check.

### Memory fix: pushed, not released

Keeping drawn text only near the view (`42682ca0`) is under `## Unreleased`.
0.4.0 doesn't have it. Not checked: Windows and Linux by hand, scrolling by
hand with a trackpad, and partners' cursors in a co-editing session. Table
cells still stay drawn, so documents with many tables may save less.

## 2. Bugs

One, with details in [KNOWN_BUGS.md](./KNOWN_BUGS.md): on Linux, a file can't be
dragged out into another app.

## 3. Missing, from before 1.20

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
- **The local cite model** with its real 2.1 GB download.
- **Co-editing** between two real apps over the live relay, the shared timer
  with the Electron app, and signed-in relay accounts.
- **Installers** on real Windows and Linux machines.
- **The settings added in 0.4.0:** mostly unit-tested, not clicked through.
- **Linked copies and quick cards from a Word file:** the file prompt.
- **The restyled pop-ups** for a file changed on disk, rejoining or keeping a shared
  session and a send's subject.
- **Copy and paste** with Word and browsers on Windows, and tables copied from the
  real Word, Excel and Google Sheets.

## In progress: switching from the Electron app (paused 2026-12-24)

Done: the Electron half, on `claude/changes` (Settings → General → CardMirror Native: switch, download, uninstall; tests in `tests/desktop/native-switch.test.ts`). Not released, and never tried in a running app. It writes `<app data>/CardMirror/switch-from-electron.json` (`{version, at, app, settings, files}`) and needs Native 1.22.0-bcb.1 or later.

Still to do here:

- Read that file at launch and on focus, import the settings, open the files (skip them if `at` is over 10 minutes old), then delete it. Show the first-launch dialog.
- Settings importer, with a test that every one of the Electron app's 333 keys is mapped or ignored on purpose.
- Four Electron options Native lacks: card numbers matching the heading's color (`cardNumberingMatchHeadingColor`), hiding emphasis borders in read mode (`hideEmphasisBordersInReadMode`), the text column's position (`maxTextWidthAlign`, with an on/off for the width), and custom condense-with-warning markers (`condenseWarningCustomPauseMarker` / `ResumeMarker`).
- "Go back to CardMirror…" in Settings → General.
- Rename the Windows file association: "CardMirror Document" is also the Electron app's, so uninstalling Native would remove it.
- `rust-release.yml`: publish only `native-update_<version>_…` files and `SHA256SUMS`, with "Nothing to download here" notes.
- Then test both ways, update the docs, release Native first, and the Electron app after.

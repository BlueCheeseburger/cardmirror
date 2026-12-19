# CardMirror Native: what's left

Every known bug, missing feature and unfinished job for **CardMirror Native**
(the Rust edition), as of 2026-12-18 (Native 0.4.0). Native work is paused:
**don't start on any of this until the user asks.** Delete an entry when it is
done. Bug details are also in [KNOWN_BUGS.md](./KNOWN_BUGS.md); how the code is
laid out is in [HANDOFF.md](./HANDOFF.md).

## 1. Started, not finished

### Shared data folder and the settings-file check

**The code is written but not committed or pushed.** It is only in the user's
local folder, `~/Downloads/cardmirror-rust/rust`. Don't sync over that folder
from GitHub first: this would be lost. Files changed: new
`crates/app/src/shared.rs`; edits in `crates/app/Cargo.toml`, `Cargo.lock`, and
under `crates/app/src/` in `quick_cards.rs`, `learn.rs`, `plugins.rs`,
`voice.rs`, `citemodel.rs`, `main.rs`, `app.rs`, `app/settings_page.rs`,
`app/windows.rs`, `app/aipanels.rs`, `app/accountui.rs`.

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
1. Look at the "Electron app is open" line in the Flashcards and Manage Quick
   Cards windows (never looked at).
2. Try it beside the real Electron app, and click through **Import settings…**
   with an Electron file.
3. Windows and Linux are from reading code only. The folder name comes from
   Electron's own startup code and the packaged Mac app. On Windows, "is it
   open" relies on a `lockfile` in the data folder, which needs a real check.
4. Update `CHANGELOG.md`, `DETAILED_CHANGELOG.md` and `README.md` (it says the
   entitlement file is "beside the quick cards", which is no longer true).
5. Commit and push.

### Memory fix: pushed, not released

Keeping drawn text only near the view (`42682ca0`) is under `## Unreleased`.
0.4.0 doesn't have it. Not checked: its CI run, Windows and Linux, scrolling by
hand with a trackpad, and partners' cursors in a co-editing session. Table
cells still stay drawn, so documents with many tables may save less.

## 2. Bugs

- **Inserts from external apps** (the setting) has no effect.
- **Emoji made of several characters** (skin tones, flags) show as their parts.
- **Emoji on Windows** are one color: Segoe UI Emoji's format isn't drawn yet.
- **A table cell you edit loses its formatting**, and so does the whole table
  when a .docx is saved as .cmir or the reverse. Cells show plain text on screen.
- **Undo while co-editing** skips a step that would remove a partner's card; the
  Electron app rescues the card and keeps the rest of the undo.
- **"AI is editing here"** doesn't show between Native and the Electron app.
- **The Windows uninstaller** leaves its .docx registry entries behind.
- Some older co-editing tests that need a local relay don't pass against it.

## 3. Missing, from before 1.20

- **Run benchmark.**
- **Arrange Windows** when three-pane is on.
- **The updater replacing the app itself** (it downloads and opens the installer).
- **Code signing.**
- **Card cutter:** refine, omissions, bulk cuts, play-up and play-down flags,
  protected spans, genre hints. These need the cutting engine file, which isn't
  in the repository.
- **Older ("standard") Office encryption** for password-protected files.
- **AI comments** box in Custom Save.
- **Installing a plugin from any repository** (the Electron app's console switch).
- **Bold and italic inside a table made from an image** by AI.

Left out on purpose: Morph Mode, and shared-session history in Recover Previous
Version (the Electron app never writes it).

## 4. New in the Electron app since Native last caught up

Native was last matched to the Electron app at **1.19.0-bcb.1**. This list
comes from the Electron app's changelog. Check each against Native before
porting: a few fixes may not apply.

### 1.20.0 and 1.20.0-bcb.1
- **Downfile:** update your copy of a canon file, side by side.
- **Round Mode:** block AI, keep a log, **Export Round Mode Log**, **Round Mode
  History**, and the red pill in the status bar.
- **Which machine each person is on** in a co-editing session.
- **Tips on the home screen,** with its setting.
- **An ✕ on each Recent row,** and a different greeting each time.
- **Check for CardMirror Updates** command, which also brings back a hidden chip.
- **Keys held to drag from the page** setting.
- **Highlight underlined text only** should include underlined quotation marks,
  dashes and commas.
- **Select Speech Document** could open twice.

### Upstream 1.20.1 to 1.21.1
- **Theme colors** (Depth, Intensity, Grain), and color overrides falling back
  to them.
- **A title bar in your theme colors,** with **Use the system title bar**.
- **The newer local cite model,** updating in the background while the old one
  keeps working.
- **Search ranks an exact phrase first.**
- **Co-editing:** a stale outline row could delete the wrong section; lag while
  a partner types; outline, word count and comments going stale.
- **Tags pasted or imported from Word** that look like cites or emphasis.
- **The search bar** hanging off the window from a narrow pane.
- **Reading view** leaving its arrows and page counter behind.
- **Companion apps** losing CardMirror when a second copy starts.
- **Opening a file** while another edition of CardMirror is already running.

### This fork's next release (not out yet on 2026-12-18)
- **Flows for Public Forum and other events:** Speech columns, saved in the
  .xlsx. The user has said this waits until Native next catches up.
- **Follow a partner** while co-editing by clicking their dot.
- **Open .xlsx flows** from Finder or Explorer (**Open With**).
- **Compare documents in a Downfile-style window,** with merge buttons.
- **"Flow a round"** in the Welcome document.
- **Join a Shared Flow…** moved to Search Everything.
- **The Paragraph Integrity button** beside Insert image.
- **A flow row growing** when you click a cell.
- **Send and Receive pills** covering right-click menus.

## 5. Built, but never tried for real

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
- **Copy and paste** with Word and browsers on Windows.

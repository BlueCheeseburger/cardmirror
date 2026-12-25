# CardMirror Native (Rust edition) detailed changelog

The reasoning behind each change to **CardMirror Native**: why, what was
rejected and what hasn't been checked. The short version for users is in
[CHANGELOG.md](./CHANGELOG.md). Changes to the Electron app this is a rewrite of
are in [its own detailed changelog](https://github.com/BlueCheeseburger/cardmirror/blob/main/DETAILED_CHANGELOG.md).

In entries from 0.2.2 and earlier, "the desktop" or "the desktop app" means the
Electron app.

## 1.22.0-bcb.1.1 — 2026-12-25

The Electron app has since moved to upstream 1.22.2. Native hasn't taken that sync, so its version still names 1.22.0-bcb.1.

### Everything else moves with a switch

The Electron app's note now has a `carry`: its recents, pins, dictionary, save folders, per-file choices, flow, presets and open windows, in its own JSON shapes. `app/carry.rs` converts and merges it, and sends the same thing back in `switch-from-native.json`. The other half is `src/editor/native-carry.ts` on `main`; the two follow the same rules and have to change together.

- **Merging needs a record.** `last-switch.json` holds both apps' lists after the last switch, so something removed can be told from something the other app never had. Numbers compare by value, because an arrow at `1` comes back from Rust as `1.0`.
- **The record is written last,** after `app.ron`, `home.json` and the flow are saved. Written first, a crash before eframe's 30-second save would have looked like the user removing every pin and word, and the way back would have removed them in the Electron app too.
- **Two unsaved flows:** the one arriving opens, and this app's becomes a flow preset, "… (kept)". With eight presets already, this app's stays.
- **An Electron app too old to read the note** (no `returns` in its own) still gets file names as arguments, as does one that is already open.
- **New: `autosave_paths` and `lay_paths` in the settings.** Native had no memory per file for either. Only "off" is sent, since on is the Electron app's default; copying its settings now sets `autosave_default` for the same reason.
- Panes on or off is a setting and isn't changed by a switch unless settings are copied. With Panes on there and off here, each document gets a window of its own; as tabs of one window, all but one would be out of sight.
- What the welcome and go-back questions promise depends on what the other app's version can send and read.

Checked with packaged builds of both apps in a scratch home folder, there and back: two windows, three panes, panes on in one app and off in the other, an unsaved flow with no file, a saved one with unsaved edits, a cell still being typed in, autosave off, and Cancel at the save question. The merging is unit-tested on both sides. Not checked by hand: Windows and Linux, a co-flowed flow, and this app's own two-unsaved-flows notice (the Electron app's was seen).

### Formatting Native doesn't know

The .cmir reader dropped a mark it had no name for, and the next save wrote the file without it. The reader now reports each unknown kind once with some of its text, and opening goes through the same panel as a damaged file. The copy has no path, so it can't be saved over the original. A test also checks that all 20 of the Electron app's marks are known. Rejected: keeping unknown marks and writing them back, because editing around formatting the app can't show could still damage it.

### Mac jobs run on Intel runners first

On 2026-12-24 the Mac jobs often found no Apple Silicon runner and were cancelled after 15 minutes in the queue. As on `main`, `rust.yml` and `rust-release.yml` now ask for a different kind of Mac on each attempt: `macos-26-intel`, `macos-15-intel`, then `macos-15`. Nothing re-runs them by itself (main's `retry-no-runner.yml` only follows CI and Release), so a job with no runner still needs `gh run rerun --failed`, which moves it to the next kind.

The release job used to need an arm64 runner and cross-compile the Intel half. It now cross-compiles whichever half the runner's own CPU isn't. It also picks the newest Xcode 26 on every runner, because macOS draws an app's windows by the SDK it was linked with: 1.22.0-bcb.1 was built with 15.5, local builds with 26, so the next release matches local builds. The job fails if either half was built with an older SDK. Tests now run on Intel, not Apple Silicon, unless the third attempt is reached.

Checked: the tests, the installers and the real release job (run once with publishing off) passed on `macos-26-intel`; the release job took 35 minutes. Both halves of its app open a document on an Apple Silicon Mac, the Intel one under Rosetta. Not verified: `macos-15-intel`, or `macos-15` with Xcode 26.

## 1.22.0-bcb.1 — 2026-12-24

### Switching to and from the Electron app

The Electron app writes `<app data>/CardMirror/switch-from-electron.json` (`{version, at, app, settings, files}`), quits, and starts Native. `app/switching.rs` reads it at launch, or when a window gains focus if Native was already open, and deletes it. Files are skipped when the note is over ten minutes old, so a note left by a crash doesn't open yesterday's documents; the settings still count. The Electron app's path is kept in `switched-from.json` for the way back.

Going back uses the ordinary quit, so every window asks about unsaved changes and **Cancel** anywhere calls the switch off (windows that had already closed stay closed, as with any quit). The other app is started by a small shell (PowerShell on Windows) that waits for this process to be gone, because both apps write the shared libraries and only one may be open. If it can't start the other app, it starts Native again.

`app/electron_settings.rs` maps the Electron app's export. A test holds all 333 of its default settings and fails if one is neither mapped nor in `NOT_COPIED` with a reason, so a sync that adds a setting can't be missed quietly.

Rejected: sharing one settings file. The two store different things, and a bug in either would break both.

Checked with the packaged Electron app and a Native bundle in a scratch home folder: there and back with two documents (one with an apostrophe in its name), Cancel at the save question on both sides, saving on the way, uninstalling with Native open (refused) and closed. Not checked by hand: Windows and Linux. Their commands are unit-tested only.

### Releases hold only update files

Each release has `native-update_<version>_…` for the Mac, Windows and Linux, and `SHA256SUMS`, and its notes start by sending people to the Electron app. The name endings stay as they were because 0.4.0 finds its update by them. The .deb and pacman packages were dropped: the switch can't install them without a password, and a package manager's copy can't update itself. A Linux copy installed from one of them is told about the release but has to be replaced by hand.

The Windows file type is now called "CardMirror Native Document". The installer registers types by name, and "CardMirror Document" was also the Electron app's, so uninstalling either removed both.

### Catching up to 1.22.0-bcb.1

Ported from the TypeScript source, rule for rule: Downfile and its Compare window, Round Mode (reports match the Electron app's for the same log), theme colors, hover select, hat mode, the precision key and the tally, flow columns, joining a flow by code, following a partner, the newer cite model, home tips, the drag keys, and the four options Native still lacked (heading-colored card numbers, no emphasis borders in read mode, the text column's position, custom condense markers).

Not ported: Morph Mode, a prototype for one discontinued touchpad. The Electron app removed its own card cutter on 2026-12-12, so there was nothing to bring over; Native's older one is still under **Settings → Card cutter**.

Not verified: the new cite model's real download, following a partner over the live relay, hover select and hat mode on Windows and Linux.

### Two tests that failed only on Windows

One compared paths without a drive letter, the other a report whose line endings Git had changed on checkout. `rust/.gitattributes` now keeps line endings the same everywhere, and CI runs every test crate even after one fails.

### Version numbers follow the Electron app

A Native release now has the version of the Electron release it matches, tagged
`native-v1.22.0-bcb.1`. With its own numbers nobody could tell which features
0.4.0 had. A second Native release that matches the same Electron release adds a
number (`-bcb.1.1`), the shape the fork uses for bug-fix releases. Rejected:
`1.22.0-bcb.1-native.2`, which says "native" twice in the tag. Installed copies
of 0.4.0 compare by semver without filtering pre-release parts, so they are
offered the new numbers (tested in order, `bcb.2` before `bcb.10`).

### Everyday editing compared with the Electron app

Both apps were run on the same sample document at 1.19.0-bcb.1 and given the same
steps by a script: about 6,500 cases of keys, commands with a cursor and with a
selection, deletes, arrow keys, pastes, typing and undo. What each left behind (text,
styles, formatting, cursor) was compared, then the looks side by side.

- **Structure** (`core/src/structure.rs`). Native keeps a flat list of paragraphs
  where the Electron app has nested cards, so an ordinary join could move body
  text out of its card. The rules of `tag-keymap.ts`,
  `whole-paragraph-delete.ts` and `type-over-boundary.ts` are now functions of
  their own with tests. A style key restyles and never toggles.
- **Moving** (`core/src/motion.rs`): by word, paragraph and heading. ⌘ and Option
  were treated alike on a Mac.
- **Find** (`core/src/find.rs`, `editor/find.rs`, `app/findbar.rs`). Hits are found
  again after every edit; they used to go stale. The flow's Find shares the bar.
- **Sending** (`core/src/send.rs`) is `normalizeSelectionForSend`: the selection
  grows to whole cards and sections. 40 random selections gave the same result in
  both apps.
- **Layout.** Margins collapse, as in CSS, except at a card's edge, since a card
  keeps its own (`contain: layout`).
- **Pop-ups** share `chrome::prompt`, `ask` and `confirm`. Add Quick Card lost its
  Note box because the Electron app has none there.

**Different on purpose:** Shift+Enter makes a line break (nothing in the Electron
app). Option or ⌘+Backspace at a card's edge does nothing, where the Electron app
merges text into the tag. The selection stays after a style key, Clear or moving a
card. A double-click doesn't take the space after the word. No blank tag is left
after pasting into a tag, or blank body after deleting across cards. One pasted line
at the end of a heading joins it. Text from Google Docs isn't all bold. Each undo
takes back one step, where the Electron app groups what happens within half a second.

**Not verified:** Windows and Linux by hand; the pop-ups for a file changed on disk,
rejoining or keeping a shared session, and a send's subject, which use the same
parts but weren't seen on screen.

### The gaps next to the Electron app

The eleven differences that had been written down in `KNOWN_BUGS.md`, fixed against the
Electron app's 1.19.0-bcb.1 source and tried on screen with a script, in light and dark.

- **Pictures** (`editor/pictures.rs`, `display::lay_out`). egui has no inline
  objects, so a picture is a blank of its size in the text. A wrapped or centered line
  with one was laid out wrong; the paragraph is now laid out in pieces around it.
- **Renaming** (`app/rename.rs`) keeps the folder and format and refuses a name
  that is taken. Titles show without their extension, as in the Electron app.
- **Sections** (`app/sectiondrag.rs`, `editor/sections.rs`, `Doc::move_ranges`,
  `Doc::copy_ranges`). One drag for the outline, the page, the dropzone and Send, so
  all of them have the same line and rules. The outline's folds were kept by
  paragraph number and moved with every edit; they are now kept by heading.
- **Documents** (`app/docdrag.rs`). The tray shows for a document in the
  three-pane workspace. Alone in its window, a title drags its file, as in the Electron app.
- **Notices** (`app/notices.rs`). Failures go in the list; confirmations
  ("Saved to…") still only pass through the status bar. A problem that repeats counts
  up in one entry. The list holds 50 and is gone when the app quits, as in the Electron app.
- **What's new** (`whatsnew.rs`). The version last shown is stored beside the
  settings, not in them, so resetting those doesn't replay it. A new install shows
  nothing. A failed fetch is silent and tried again at the next launch. It reads the
  release list the updater reads, not one release, so there is one feed to replace in tests.
- **Dragging a file out** (`os.rs`). The system takes over the mouse, so the app
  never hears the button come up; it is told so when the drag ends. The file is copied,
  never moved. Rejected: a crate for it (a new dependency for two system calls). Linux
  isn't covered: X11 and Wayland need a source of their own, and winit gives no
  way to start one.
- **Printing** (`os.rs`, `print.rs`). macOS prints the page from a WebKit view that
  is never shown, so nothing is downloaded or bundled. Windows and Linux have no
  such view everywhere, so an installed Chromium browser opens the page with its print
  preview off, which brings up the system's dialog. Rejected: drawing the pages
  ourselves, a second layout engine to keep in step.

**Not verified:** Windows and Linux by hand (dragging files, printing); a real drop
into Slack, Mail or Finder; a printed sheet of paper (a saved PDF was checked, and the
dialog does open); a screenshot pasted from the real clipboard; a real trackpad
pinch; **What's new** against a real new release; dropping a section on **Send**;
moving a picture between documents.

### Hover states and custom button icons

- **Hover** (`chrome::fill_btn`). egui paints a button's own `.fill()` in every
  state, so about 25 places, the shared dialog buttons among them, had no hover.
  The fill now goes in as the style's color with a hover color beside it, taken from
  the Electron app's `:hover` rules. Don't call `.fill()` on a button again. A
  switched-on ribbon button takes the hover color too, as its style sheet does.
- **How it was checked.** The test driver has a new line, `hovers <file>`: it points
  at every clickable thing on screen and writes how much of it changed. On 21
  screens, in light and dark, what is left at 0% is text boxes, words beside a tick
  box, backgrounds and choices already selected.
- **Custom ribbon buttons** (`Settings.ribbon_custom`). Buttons were saved as a
  command and a label, with no icon. They have a new field because changing the shape of
  the old one would have made it unreadable; the old one is still read once and moved
  over. Labels are dropped, as the Electron app has none. The picker is a grid,
  not the Electron app's list of icon names, so you see what you choose. Buttons now
  fill each column of two before the next, as there. Icons chosen in the Electron app
  don't carry over: its settings can't be read here.

**Not verified:** Windows and Linux by hand; menus and less used dialogs.

### Every window in the Electron app's look

No plain egui windows are left. `dlg.rs` holds what they share, with sizes and
colors read from the Electron app's stylesheet:

- `bulk` is a dialog over a dimmed window (`.pmd-bulk-dialog`), as tall as what it
  holds. `form` is the same for something you type in: a click outside doesn't
  close it, since that would throw the text away. `panel` stays open beside the
  document (Table). `sheet` has a set size (Inbox, Manage Quick Cards, version
  history, previews).
- `mail_row`, `columns`, `search_row`, `bulk_bar`, `notes` and `tag_popup` make the
  list and detail layout that the Inbox and Manage Quick Cards share, as they do in
  the Electron app.
- Yes or no questions (plugins, voice, AI) use `chrome::confirm`.

**Manage Quick Cards** (`app/quickcards.rs`) edits a card's text in a real editor.
Leaving a card with unsaved changes asks first. The old search window is removed:
Search Everything already did the same job, and the Electron app has no other.
**The Inbox** (`app/inbox.rs`) gained filters, ticks, blocking, read mode and timer
invitations. **Insert at cursor** stays, though the Electron app has no such button.

Rejected: a theme for egui's own windows. Their title bar, spacing and close button
can't be made to match.

**Not ported:** the outline tab beside the page in the Inbox and Manage Quick Cards.

**Checked:** nearly all of the windows were photographed in light and dark. Clicked
or typed through: ticking, filters, tags, search and the block question in the
Inbox, a review session, a new flashcard, and editing and saving a quick card. The
Electron versions of Manage Quick Cards, the Inbox, joining a session and memory use
were photographed for comparison; the others were matched to its stylesheet and
source. **Not verified:** Windows and Linux; inviting to a live
session, Merge's error, plugin install and update questions, the question before
Cross-ex on a large document and before reformatting every cite, and the dropzone
and quick card previews weren't seen on screen.

### Quitting on a Mac

The menu's Quit was macOS's own `terminate:`, and winit's app delegate has no
`applicationShouldTerminate:`, so the app ended without a close request: no
prompt, and `on_exit` then cleared the recovery copies as after a clean exit.
Reproduced in the real app. Quit is now our own menu item, and the missing
method is added to winit's delegate for the Dock and logging out: it lets the app
end at once if nothing is unsaved, else cancels and starts our quit (`quit.rs`).
That asks window by window and closes nothing until all have answered, so Cancel
in the second still has the first. Recovery copies now stay if the system ends
the app before anyone was asked. Checked in the real app: menu and Dock, with and
without changes, Cancel, and a second window. **Not verified:** logging out.

### The updater replaces the app

`selfupdate.rs`. The verified download is staged while the app runs and swapped
in by two renames as it exits; if the second fails the old app goes back. On a Mac
the app is copied out of the disk image and must have our bundle id and a whole
signature. The Electron app uses a helper script that waits for it to exit; a
rename doesn't need that. An AppImage keeps its own file name, so shortcuts still
work. On Windows the installer runs with `/P /R` for a restart and `/S` for a plain
quit, once the app is gone (it gives up if the app vanishes while it is closing
it). Unlike the Electron app, nothing downloads until you ask. Checked with a
made-up 9.9.9 release and a scratch Mac app: found, downloaded, swapped, signature
whole, reopened. **Not verified:** Windows, Linux, and an app in Applications, where
macOS may ask for permission to change apps.

### Run benchmark

`app/src/bench.rs` ports `benchmark.ts` and `benchmark-ui.ts`: the same steps,
sample card, footnotes and score. The Electron app edits the open document with
autosave held back and restores a snapshot when the results close. Here the run
gets a copy in its own tab, never saved and with no recovery file, so autosave,
co-editing and undo can't see it at all. A time runs from just before an edit to
the start of the next frame. "Long tasks" are frames that kept the app busy for
over 50 ms. **Not verified:** that a score means the same in both editions; the
reference times are the Electron app's, and Native lands near 100.

### Layouts follow their paragraphs

The benchmark showed 158 ms for adding a heading at the top of a 7,600-paragraph
file. Layouts were kept by position, so one new paragraph made every later one
stale. They are now matched by paragraph revision when the numbers differ (12.5
ms). Undo and Redo gave every paragraph a new revision; now only those that
differ from what was on screen get one. Reuse also checks the space above and
the place in the card, which it didn't, so a paragraph after a changed heading
keeps the right gap. A test compares each kind of edit with a fresh layout. Read
mode keeps the old way: its layouts can cover several paragraphs.

### Arrange Windows with Panes on

`arrangeForSpeech`: the speech doc goes to the outer slot on its side, the rest
stack in the middle one, and the split lasts while exactly those two slots show.
Checked in the real app with three documents.

### Office 2007 passwords

ECMA-376 Standard encryption: SHA-1, 50,000 rounds, AES-ECB. The Electron app
refuses these files, so this goes further than it. The two test files were
written by a script from the specification and read back by msoffcrypto-tool,
whose documented key is also a test. RC4 files are still refused. **Not
verified:** a file saved by Word 2007 itself.

### AI comments in Custom Save

`bakePrivateThreadsIntoDoc`: AI threads, then notes, become comment threads on the
copy. A one-word name now gives two initials, as in the Electron app.

### Plugins from any repository

Native has no developer console, so `window.__plugins('community-on')` became
`--plugins=community-on`, remembered between runs. It is not shown in Settings on
purpose: plugins are full-trust code. Exported settings leave it out and an
imported file can't switch it on. **Not verified:** an install from a real
repository off the list.

### Emoji made of several characters, and emoji on Windows

Our copy of epaint placed one glyph per character. An emoji sequence now goes
through `rustybuzz`, which reads both Apple's `morx` and everyone else's `GSUB`.
The result is drawn on the sequence's first glyph and the others take no room,
so character counts and caret positions are unchanged; the editor then steps over
the whole sequence. If the font has no joined form, the parts show as before.
Shaping all text was rejected: it would change every line's width, which is
matched to Chrome's.

Segoe UI Emoji stores colored outlines (`COLR`), drawn now with `tiny-skia`
masks: flat layers, all three gradients, transforms and blend modes. Tests use
two small fonts made for this and check pixels.

Apple's emoji are drawn an eighth of the text size below the baseline, as Chrome
does (measured from 12 to 200 px; nothing in the font says so), and on the text's
baseline. **Not verified:** the real Segoe UI Emoji, and Linux.

### "AI is editing here" between editions

Native sent paragraph and offset, and Electron sends ProseMirror positions.
Native now sends and reads only those (`PmMap`: UTF-16 units, one for an atom,
one for each node's opening and closing), checked against the Electron app's own
schema. A Native from 0.4.0 or earlier no longer shows these notices from a newer
one, or the reverse. **Not verified:** two real apps.

### Undo that takes a partner's card

As in `undo-guard.ts`, a container that first came from a partner was made by no
step of ours, so when an undo removes only such containers they are written back
after their nearest surviving neighbor, and the undo stands. The Electron app then
clears the redo stack, which the Rust library can't do, so redo steps left from
undos that didn't stand are counted and never run. The rescue is tested on
documents, not on a real case of Loro removing one.

### Windows uninstaller

The installer's `.docx` "Open with" entries are deleted by an `un.` section beside
the one that writes them. **Not verified** on Windows.

### Co-editing tests against a relay

They all pass against the Electron repository's relay. One had read the
partner's starting position as the new one, and two set the same folder variable
at once; tests now share one temporary sessions folder.

### Selecting cells, pasting into tables, dragging borders

Follows prosemirror-tables, which the Electron app uses. The selection
(`editor/tables.rs`) is two corners; `Grid::rect` grows it until no merged cell is
cut. The document's caret waits at the start of the table's paragraph, and the
selection counts only while it is there, so any command, click or Undo that moves
the caret ends it without having to know about cells. A formatting command runs
once on all the cells' paragraphs together, so a toggle turns them all on or all
off; if it changed the number of paragraphs it runs cell by cell instead.

Pasting cells grows the table from one cell, and repeats or cuts to fit over a
selection of several. Merged cells in the way are split first. The text box's own
copy and paste were plain text, so it no longer sees those keys.

Dragging a border works on the widths shown: a wider column first uses free space
on the page, then takes from the columns to its right (25 px at least each). The
Electron app lets a table grow past the page and scrolls it; Native shrinks a table
to the page, which would have made the border run away from the pointer.

Pasted HTML from other apps now keeps a table with more than one cell in a row; one
cell per row is a page's layout and is unwrapped, as in the Electron app.

Scripted test runs now leave the system clipboard alone. **Checked** in the real
app: dragging, Shift+arrows, typing over cells, Esc, merging, bold on all, copy and
paste past the table's end, borders to both limits, Undo. **Not verified:** pasting
from the real Word, Excel or Google Sheets (tested with HTML written like theirs),
and a partner changing the table while its cells are selected.

### Tables hold formatted cells

A table was its original XML or JSON plus a grid of plain strings, so anything
that couldn't reuse the original came out plain. A cell is now a list of
ordinary paragraphs (`tablegrid::Cell`), read when the file opens; `Para::table`
is the same text plain, for whoever only reads it. An untouched table still saves
from its original, and so do the untouched cells of an edited one. The rest is
written as the Electron app writes it, with `rawTblPr`, `rawTcPr`, `colwidth` and
`table_header`.

Text edits go through `Grid::settle`, which finds the changed stretch by its
common start and end and keeps the formatting of what stays. Formatting commands
swap the cell's paragraphs in for the document while they run (`in_cell`), so
every one of them works without a second version. Only the commands that work on
Select Similar's matches, and font size, do this; heading styles do nothing in a
cell, which can only hold body paragraphs.

A cell is still typed in through a text box, now drawn with the cell's own
layout. Rejected: making cell paragraphs part of the document's paragraph list,
which every command that walks it would have to learn about. Consequence: a text
selection can't run from the document into a table. A table wider than the page is shrunk to fit where the
Electron app scrolls it.

Checked: one Word table with merges, alignment, a link, a picture, a line break
and seven kinds of formatting, run through both editions' importers and exporters
(.docx, .cmir, and one to the other, before and after an edit): the Electron app
reads the same table each time. Typing, formatting, undo, Tab, arrows and adding a
row tried in the app. Not checked: a table edited by two people at once, and
files opened in Word itself.

### Line breaks inside a paragraph

Native keeps one as U+2028 and wrote that to .cmir, where the Electron app has
`\n` and shows U+2028 as nothing. Converted both ways at the file, and in
flashcard anchors, which match on the text.

### Inserts from external apps

The setting existed with nothing behind it. `app/src/bridge.rs` is the Electron
app's loopback server (`/ping`, `/docs`, `/insert`, `/jump`, `/replace`,
`/insert-after`; port 17699 or any free one, token header, requests with an
`Origin` refused), written by hand on `std::net` since it needs one request a
connection and nothing else. It writes the same discovery files, and only while
no other live copy holds them, checking every 4 seconds: whichever CardMirror
started first keeps the companion apps, and the other takes over when it quits.
So with both editions open, inserts go to the first one started.

`core/src/external.rs` edits the document, `app/src/app/external.rs` asks the
question and picks the window. A request the window took too long over (1.2 s) is
dropped, not done late, since the sender has been told it failed. `/replace`
and `/insert-after` only accept the exact line a token names; `/jump` may fall
back to its heading. Pasted-in HTML skips script, style, template, iframe,
object, embed and noscript.

Placement matches the Electron app's own insert code on 16 of 17 cases (now a
test). The other is on purpose: inline text with a line break starts a new
paragraph here, where the Electron app leaves a bare break inside one.
Driven for real with a stand-in client under a scratch home folder: asking,
Always Allow, inserts held until answered, tokens, replace, insert-after, jump,
an app that doesn't identify itself, and a minimized window (2 to 19 ms an
answer). **Not verified:** the real ebb and Fast Debate Paste, handing over
between two running editions, Windows and Linux.

### Memory with large documents open

`Editor.layouts` held an egui `Galley` (glyphs and mesh, over 100 bytes a
letter) for every paragraph of every document that had been shown. A layout now
always keeps its height, size, alignment and row heights, and keeps its galley
only within a screen of the view (a page either side in the Reading view), plus
the cursor's paragraph. `Editor::galley` lays a paragraph out again when
something needs it. Measuring a whole document goes through a new
`Fonts::layout_job_uncached` in the vendored epaint, since the normal text cache
holds every galley made in a frame and so kept the peak high.

Freeing only hidden documents' layouts was rejected: it leaves the cost of the
document on screen, and coming back to a tab would need a full layout.

Measured on an M2 with 16 GB, copies of one 5.8 MB .docx (about 5.5M
characters), each shown once, physical footprint about 35 s after the last one:

| Files | Before | After |
|---|---|---|
| 1 | 1.68 GB | 0.32 GB |
| 4 | 4.34 GB | 0.48 GB |
| 7 | 7.89 GB | 0.67 GB |
| 50 | not possible | 2.94 GB |
| 100 | not possible | 5.66 GB |
| 145 | not possible | 7.95 GB |

Frame times for switching tabs, paging, jumping to either end and typing were
the same as before (about 9 ms median, with two of these files open). Pictures
of the old and new builds were identical for the top of a file, a jump, a
selection, Select All, the end, read mode and the Reading view. **Not
verified:** Windows and Linux, wheel scrolling by hand, documents with many
tables (a table's cells still stay drawn) and co-editing cursors.

### Shared data folder

Electron names its data folder after `productName`, else `name`, in the
packaged package.json. Ours has `productName` only in the electron-builder
block, so the folder is `@cardmirror/desktop`, not `CardMirror`. New
`app/src/shared.rs` holds both paths. `ai-panels.json` and
`pairing-entitlement.json` stay in `CardMirror/`: they are Native's own, and
each app is its own seat. The cite model no longer sweeps other versions, as
the Electron app may be using one.

The Electron app reads each library once and writes all of it back on every
change, so a write made while it runs would be lost. Changes are therefore
edits to single records (`was`, `now`), kept in `CardMirror/unsaved-<name>`
while its `SingletonLock` (Windows: `lockfile`) is live, and merged with the
file as it stands once it isn't. The later review or quick card wins; comments
from both sides are kept. An old library in `CardMirror/` goes through the same
merge and is kept as `<name>.moved`. Libraries are backed up before the day's
first write.

**Rejected:** only changing the path (loses cards), and refusing to save while
the Electron app is open.

**Not verified:** beside the real Electron app (a stand-in lock was used, on a
scratch copy), Windows and Linux, and how the "Electron app is open" line looks.

### Settings import

A file with none of `Settings`' top-level keys is refused, with its own message
for the Electron app's `{"version":1,"settings":{…}}`. The Electron app knows
ours by `display` and `prefs`; a test holds those names. **Not verified:** the
file picker itself was not clicked through.

## 0.4.0 — 2026-12-18

### Read mode and the Reading view against the Electron app

Read mode was compared with the Electron app on the 1NC test file (ECON DA and
"Thumped" cards), pictures laid side by side. Hidden runs now keep a
transparent separator space where the Electron app's collapsed whitespace
would be, are drawn at 0.1 pt with zero advance (a "ghost" glyph in the
vendored epaint, so they take no width), and kept text uses a 1.2 line height.
Pictures are hidden like other non-text runs (only notes are kept).
Emphasis boxes and underlines are drawn only between kept runs. Row pitch and
line breaks then matched on both cards. The Reading view's margins, page pill,
edge arrows and a 120 ms ease-out slide were measured from the Electron app's
CSS; `readerReduceMotion` and the system's reduce-motion turn the slide off.

### Settings

All 63 dimmed rows are now working settings, stored in one `Prefs` struct
(serde defaults, so old settings files load) and applied each frame by
`apply_prefs`. Most change display or editor options already present in some
fixed form; new behavior was added for Redo repeating the last command (Native
repeats commands, not typed text), Logos condense/shrink (the chosen command is
run on the inserted card), auto-pin (recent and pinned .cmir files are parsed
in the background and kept in memory for Search's dive into a file), the
pairing poll interval, annotation shapes, the color-vision palette (Okabe-Ito
colors for search matches, comments and the Aff/Neg timers) and the Undo after
a preset save (moves the copy to the trash). **Inserts from external apps**
is stored but has no effect: Native has no local bridge for other apps to call.
**Not verified by eye:** most of these were checked by building and by unit
tests only, not clicked through one by one.

### Linked copies, card bar, fonts, windows

The purple zone header was replaced by the Electron app's hover rail and menu.
The Office font fallbacks are the Electron app's bundled fonts (50 TTFs, zlib
compressed into the binary, licenses in `crates/app/assets/fonts`). Windows on
macOS turn off automatic window tabbing, which had grouped new windows as tabs.
The trackpad change applies point-unit wheel deltas at once instead of easing
them. The new-window fix and the scroll feel were not checked by eye.

### Word tables with links or pictures

A table's XML points at the source file's relationships for its links
(`r:id`) and pictures (`r:embed`). On import each id is now replaced inside the
kept XML by what it points at, base64url encoded (`cmlink-` for a link target,
`cmimg-<ext>-` for picture bytes); on export these become fresh relationships
and media parts. Linked (not embedded) pictures and other relationship types
still flatten the table, as before. Saving to .cmir keeps the grid in the .cmir
table form (links in cells become plain text there, as before). Checked with a
round-trip test and on "Semester 2 Final Study Guide.docx": 4 of 4 tables
saved, none flattened on reopen.

### Color emoji

epaint's atlas is RGBA, so a glyph with a PNG strike (Apple Color Emoji's sbix,
Noto Color Emoji's CBDT) is decoded, box-filtered to the text size and stored in
color; the tessellator paints such glyphs white times the text's alpha, so
hidden text stays hidden. The bitmap is tried before the outline, because
Apple's emoji have blank outlines. The emoji font is memory-mapped (Apple's is
about 180 MB). The variation selectors U+FE0E/FE0F are now invisible. Not done:
emoji sequences that need shaping (skin tones, flags, families) show as their
parts, and Windows' Segoe UI Emoji (COLR) stays one color.

## 0.3.0 — 2026-12-13

### Parity with the Electron app at 1.19.0-bcb.1

Ported from `main` at `98188f6f`, each from its TypeScript source: the flow
(`src/editor/flow`), Search Everything, mark pills and fade, the shared timer,
the Send and Receive pills, inbox mirroring, second views, the home screen's
flows and exports, quick card Unlink, plain Shrink All, partner colors, undo
across a reorder, the local cite model, and the three-pane chrome.

**How it was compared.** Both apps were pictured at the same size and laid over
each other. With a sample flow open at 1400 by 740, pixels that differ by more
than 40 of 255: flow 1.35% (light) and 1.36% (dark), flow tab list 0.70%
(light), document area about 6%. Most of the last is a different file
name, the emoji, and letters drawn by a different text engine.

**Different from the Electron app on purpose**
- The ribbon keeps two rows. On `main` the paragraph-mark button pushes the
  Table group to a third row, which looks like a mistake there.
- The card cutter stays. Upstream removed it.
- Clicking a person's name in the Send list still sends right away.
- A reorder of more than 300 moves in a shared session is applied, then
  reported; the Electron app asks first.

**Still looks different.** Color emoji are drawn as plain outlines.

**Not verified**
- The local cite model has not been run with the real 2.1 GB download. The
  resumable download and its checksum test run against a local server, and the
  checks on the model's answer use the Electron app's own test cases.
- The shared timer ran between two sessions over a local in-memory relay, not
  the real relay, and not against the Electron app. Inbox mirroring is covered
  by tests (its link key and signature equal the Electron app's output), not a
  live pair.
- The Windows and Linux builds are tested and packaged by GitHub; nobody has
  looked at the app on either. The Intel half of the Mac app is built, not run.

### Local cite model

`core/src/localcite.rs` (the checks) and `app/src/citemodel.rs` (download and
server). Files are pinned by SHA-256, resume from a partial file, and are only
renamed into place once the checksum matches. llama.cpp's server listens on
this computer only, falls back to the processor if it can't start on the
graphics card, and stops after ten idle minutes or on quit. The folders are the
Electron app's, so one download serves both.

### Three-pane chrome

One `title_bar` draws both the single-document bar and each pane's. Folds and
selection in the outline are now kept per document (`OutlineFolds`): the old
single set was cleared every time another pane's section was drawn.

### Releases for every platform

`rust-release.yml` now also builds the Windows installer and a universal Mac
app (both halves compiled on one Apple Silicon runner and joined with `lipo`).
It publishes only when all three platforms built: before, a missing Mac runner
meant a release without a Mac file. The installers in `rust.yml` failed on a
stale sherpa-onnx cache; they now clear it first, as the test job did.

### One settings page, in the Electron app's order

The Electron app's setting names and descriptions were dumped from its
`SETTING_METADATA` into `settings_meta.rs`, so the wording can't drift by hand.
Rows are drawn through helpers keyed by the Electron app's setting key. A setting
Native doesn't have is shown dimmed instead of left out, so the two pages line up
row for row.

### Create Reference: sizes from what is shown

`reference_paras` took the body size for any run without a size of its own, so a
13 pt cite shrank as if it were 11 pt. It now asks the display for the run's real
size, as the Electron app does. Text with a background color keeps it when its
highlight is turned into one; the Electron app's comment says it does this too,
but its code replaces the color.

### Background-color dots under the text

The dot grid was painted after the text and emphasis boxes, so it speckled the
letters and cut the box lines. The fill used to be part of the text layout, which
paints over anything drawn earlier, so the editor now paints fill, then dots, then
text. Checked in a screenshot.

### Idle redraws

The window title was sent to the system on every frame, and each send asks for
another frame. It's now sent only when it changes, per window. Measured on one
document: 120 frames a second before, 2 after (the blinking cursor), and about
90% of a core down to 0.7%. The ribbon also no longer re-measures itself over
width changes under half a pixel. `CARDMIRROR_FRAME_TIMES=1` now prints what asked
for each frame.

### The three editions are named and logged separately

Native's entries used to sit in the Electron app's changelogs on this branch,
under its Unreleased heading. They moved here, and the docs now say "the Electron
app" where they said "the desktop app", since Native is a desktop app too.

## 0.2.0 to 0.2.2 — 2026-12-03

Moved here from the Electron app's changelogs on this branch. They were written
as the rewrite went along, so they aren't split by version.

### What was in by 0.2.2

**A native Rust edition of CardMirror is in progress (on the `cardmirror-rust` branch only).** It opens and saves .docx and .cmir, edits with the Verbatim keys (F3 to F12), has tabs with a speech doc and **Send to speech**, an outline you can click and drag, find and replace, read mode (hides all but the read-aloud text, with the keep-entire-cite, bold-as-cite, show-undertags and show-background settings), and light and dark themes. Find lists headings first, then tags, analytics, undertags, cites and the rest (**Find Without Category Grouping**, Alt-F, goes in document order), the outline has a **search** (🔍) and chevrons to collapse headings, **Preview Received Card** and **Invite Starred Partner to Session** work from the palette or a key, **Card numbering can indent** numbered and lettered cards (**Settings → Appearance**, off, tag line or whole card), **Insert Live View of This Document**, **Open Archive** and **Chrome Scale Up / Down / Reset** work from the palette or a key, **Search Everything's commands now list every command**, not a short list, and there is a **Keyboard Shortcuts** reference and **Memory and CPU Use** window, **New Speech Document** (asks "Which speech?", names the file from a template, and can save it into a folder, all under **Settings → Speech documents**), **Select Speech Document** and **Mark Active Doc as Speech Doc**, **Tab on a file in Search Everything searches inside it** (its outline with folding, or its blocks and tags as you type; what is searched and how deep the outline opens are in **Settings → Files**), **Plugins are checked for updates automatically** along with the app (at launch and every 15 minutes; **Settings → Updates** controls it), with a status-bar chip that updates them all once you click it, **You can drag selected text** to move it within a document or into another pane (hold Ctrl or Cmd as you let go to copy instead of move), **Wide-scroll layout for three panes** (**Settings → Workspace**: two full panes and the edge of the third; click the edge to bring it in), **Opening a file that was saved from a co-editing session asks to rejoin it** (**Rejoin session**, also on Esc, or **Leave session** to keep the file as an independent copy), **Compare fits a narrow window** (under 900 px wide the two outlines drop away and each row stacks the first document's line above the second's), **A cloud badge in the status bar** names Dropbox, OneDrive, Google Drive or iCloud Drive when the open file is in one (click to show it in its folder), **Folder priorities** (**Settings → Files → File search**: files in a highest-priority folder list first in Search Everything's file results, preferred folders win ties; the deepest folder wins), **Author search** (`e a stein`, or `e a stein 21`: the author's cards, then the headings that answer them, then the headings that only name them; the attack words are in **Settings → Files**), **Private notes:** **Add Note to Selection**, **Use Selection as Cutter Context** and **Edit File Cutting Guidance** (notes stay on this computer, in the same file as your flashcards, and show in the comments sidebar and as a green wash over the text; the card cutter reads the guidance, the designated sections and the neighbouring tags, and **Custom Save → Include private notes (as comments)** puts them into a copy), **Merge Cell Right, Merge Cell Down and Split Cell** work in the table editor (a merged cell shows as one wide box; adding or deleting a row or column keeps merged cells whole, and Word and .cmir files keep the merges, including ones made in Word), **Read mode flows a card's body paragraphs together** (a card reads as one run of the highlighted text, as in the current app; **Read mode: preserve paragraph integrity** keeps each paragraph on its own line, and clicking, selecting and reading markers work inside the flowed text), **Linked copies use your File search folders** (a source in the same folder as the document is stored relative to that folder, so the link still works after the file moves inside it; a source outside every folder is still stored next to the document), **Type straight into a table cell** (click a cell; Tab, Shift+Tab, Enter and Esc move or leave; one Undo takes the edit back), **Read mode flows a card's tables and the red after a reading marker** (a table's highlighted text joins the card's run; text after a marker is red even on a highlight), **Linked copies badge "source changed"** soon after you edit and every ten quiet minutes, **Undo and redo work inside a co-editing session** without a partner's edit wiping your history, and an undo that would delete a card a partner has edited is skipped with a notice, **Co-editing sessions compact the relay's log** (the host uploads a snapshot every 50 updates, so late joiners download one blob), **Add Quick Card from File** (**File** menu): a quick card that points at a header in a .cmir or .docx and inserts what is under it at that moment, re-reading the file only when it has changed (falling back to its last copy, with a notice, if the file or header is gone), **Linked copies can come from a Word file** (**Insert linked copy from file…** takes a .docx; it asks before adding a small bookmark to the heading so it can be refreshed later), **Editing a table keeps the formatting of the cells you didn't touch** (saved back to the same file type), **The outline's right-click menu has Doc and Card submenus**, and **its search can look inside sections** (**Search content**, a level filter, **Hide non-matches**, a match count, quotes and dashes matching their typographic twins, Up / Down / Enter to walk the hits), **Live views follow their source** (a view of a section in the same document updates as you edit that section, and can't be typed into until you detach it), **Take the UI Tour** (a card that walks through the window; Back / Next, the arrow keys, Esc to skip), **Logos search** in Search Everything (**g**, **e g**, or **e** plus words after your own cards: pick a result and the card is fetched and inserted with its highlighting and cite emphasis; Alt puts it at the end; the bar stays open for the next one, and right-click previews a card),  **Open Card Tools Menu** and **Open Doc Tools Menu**, **Insert Table** and **Edit Table** (a window of cells, with add and delete row and column commands), **Open Highlight / Background / Font Color / Font Size Picker** and **Apply Font Color** work from the palette or a key, **Chrome Scale** scales the whole window (**Settings → Appearance**), and **Convert Cards to Read Mode** rewrites the cards at the cursor or in the selection to just what read mode shows, following the same settings (plus **Read mode: preserve paragraph integrity**). It also keeps pictures, comments (with a sidebar), footnotes and endnotes, card numbering, quick cards (sharing the desktop app's library), the card cutter (with your engine file and API key), the paged **Reading view** with reading markers, linked copies, the three-pane workspace, several windows (right-click a tab for **Open in a new window** or **Send to** another window; **Switch Window** on Ctrl+Tab, as in the current app, which moves the old Ctrl+Tab next-tab to an unbound **Next Document in Slot**; **Name This Window…** and **Minimize Window**; **New window** (a second live view of a document); **Arrange Windows** for the speech doc; **Move Window** and the **Window: Left Half** / corner / third / sixth snap commands), a **Home screen** (recent files and workspaces, the **Last workspace** with **Open N windows**, **Save Current Layout**, saved sessions, and the flashcard review), an **update check** (a chip in the status bar when a newer `native-v…` release with a published SHA-256 is out; **Settings → Updates**), co-editing sessions that work together with the current app (with partners' live cursors and names, shared comments, view-only spectators, and saved sessions you can rejoin with your offline edits), smart paste from Word and web pages, copies that keep their formatting (and their comments) when pasted into Word or the desktop app, **Shrink** / **Smart Shrink** / **Regrow** (Ctrl+8), the **Condense** family on F3 (with paragraph integrity, pilcrows, **Condense w/ warning**, uncondense and toggle case), typing aids (smart quotes, custom dashes, your own autocorrect list, auto-capitalize, links for typed URLs), the citation tools (**Copy Previous Cite**, **Extract Card**, **Copy All Cards With Matching Cite**, **Create Reference**), highlight, background and font color pickers with a "no color" pen, **Lock Highlighting**, **Unhighlight Card** / **Rehighlight Card**, **Standardize Highlighting** and **Standardize Background Color** (with an exception color), the cleanup commands (**Convert Analytics to Tags**, **Fix Formatting Gaps**, **Link URLs**, **Remove Hyperlinks**, **Extract Undertag**, **Add / Remove Hyperlink** on Ctrl+K), **Repair Paragraph Integrity**, automatic bridging of formatting across small gaps, spellcheck with suggestions and a personal dictionary, read-time readouts with your readers and lay speeds, the speech and prep **Timer** with its blue reading-position bar and pace line, **Auto-Scroll** with its speed card, **Mark Card**, stars in the outline, **Save Send Doc**, **Save Read Doc**, **Save Marked Cards** and **Save Starred Doc**, send to speech at the end (Alt+backtick) with an **Undo** notice, the **Dropzone** shelf, **Print…**, **Clean .docx files…** (stylepox cleaning, with protected styles), **Compare documents…** with **Merge into new file…**, version history with **Recover Previous Version…**, the **Save As** dialog (As-Is, Send, Read, Marked, Starred or Custom Save, remembered folders), card sharing with the **Send** and **Receive** pills and the **Inbox** (works with the desktop app), including **Groups** of recipients, **Blocked senders**, inbox **Tags**, the arrival flash and dragging a heading onto a recipient to send it, and the workspace slot commands (focus, send, hide, reveal, expand) with Flip Quote Direction, font size up and down a few other small commands, and selecting several outline headings to cut, copy, delete or alphabetize them, and switching light and dark no longer leaves the document text blank, rebindable keyboard shortcuts with the desktop app's defaults, a keyboard map and keyboard macros (**Settings → Keyboard**), custom styles (**Settings → Editing**), F8, F9 and F10 behaving exactly as in the desktop app with **Remove Emphasis** (Ctrl+F10), the acronym commands (Alt+F10, Alt+F11) and **Emphasis + Background Color**, the highlighter paintbrush, **Highlight underlined text only**, **Move Container Up / Down**, plugins (the ones installed in the desktop app, a bundle from a file, or **install from GitHub** from the curated list, with **Browse…**, update checks and **Uninstall**), custom ribbon buttons, Send to / Pull from Verbatim Flow on Windows, voice control (command words and dictation, on this computer, sharing the desktop app's recognition model), timer beeps at the alert points, **Turn text after a mark red** (carried into Send / Read / Marked Docs saved for Word), pictures in the Reading view, the dot grid that tells background color from highlighting, **Shrink to 4 pt**, **Shrink All**, your own Shrink protections, Condense's Strict / Respect / Demolish heading handling, **Condense With Warning and Shrink**, **Paste and Destructively Condense**, flashcards (create from a selection, manage, review, shared with the desktop app, with a review breakdown by file and custom deck), Ctrl+click / Ctrl+drag to select separate pieces, **Select Similar Formatting** and right-clicking a style button to select every instance (format commands then act on all of them), heading navigation and timer commands you can put on keys, **Search Everything** (your cards, the cards in your files, commands, settings and files in one box), files that change on disk while open (they follow along, or keep both on save), **Reload From Disk**, password-protected Word files, the **Repair** offer for damaged .cmir files, autosaves, and recovers unsaved documents after a crash. Installers for macOS, Windows and Linux are built for every change, as **CardMirror Native**, so it installs next to the current app. If its settings file is damaged it keeps every setting it can read, says which went back to defaults, and saves a copy of the old file. It opens a large file about three times faster than the current app. Many other features aren't in it yet, and it isn't part of any release.

### Rust edition: dark mode toggle

Dark mode existed only as the palette's **Dark Mode** entry and the `cycleTheme` command. The ribbon's right grid had an empty top-left cell (where the desktop shows its update-download button only when an update is waiting); it now holds a moon / sun icon button that runs `cycleTheme`, showing the theme a click switches to. **Settings → Appearance** gets a **Dark mode** checkbox bound to `display.dark`. Rejected: the desktop's three-way Light → Dark → System cycle; egui here has no system-theme follow wired up, so it stays a two-way toggle. Checked by clicking the button under Xvfb (light → dark, icon flips); the checkbox was not clicked.

At the user's request the document page no longer goes dark: `Display::palette()` always returns the light page colors (white page, #111 text, the light selection / find / comment tints), the card-number color no longer switches, and the "black text shows as light text in dark mode" special case is gone, since black on white needs no rescue. `display.dark` now only drives the chrome (`chrome::apply`). The Home screen used the page color for its background, so it now uses the theme's `bg` token instead and still goes dark. Not checked: every dark-mode overlay drawn on the page (comment sidebar, live-view frames, read-mode red text) was written against both palettes, but only the plain editor and outline were looked at.

### Rust edition: Linux builds that start, and a distinct binary name

Reported by a tester: the 0.2.0 .deb installed but didn't open, and the AppImage and pacman package didn't work. Running the released binary gives `libm.so.6: version 'GLIBC_2.43' not found`. `ubuntu-latest` has moved to an image with glibc 2.43, and a binary only runs on a glibc at least that new. The Linux jobs in `rust-release.yml` and `rust.yml` now run on `ubuntu-22.04` (glibc 2.35), and the release job checks with `objdump -T` that nothing needs a symbol newer than GLIBC_2.35 and that `ldd` finds every library, failing the release otherwise. The 22.04 jobs get their own `rust-cache` key: the first 22.04 run restored the `ubuntu-latest` cache and failed to link `rquickjs-sys`'s QuickJS object (`undefined symbol: __isoc23_strtol`, a glibc 2.38+ symbol). Rejected: building with `cargo-zigbuild` against an older glibc target (more moving parts, and the static sherpa-onnx archive would still need checking) and a musl build (eframe/winit and the dlopen'd GL/X11 libraries don't work statically).

Second bug found while looking: the binary was `cardmirror`, so the .deb installed `/usr/bin/cardmirror` and `cardmirror.desktop`, the same names as the Electron app's Linux packages. A `[[bin]] name = "cardmirror-native"` (the crate stays `cardmirror`) renames the executable, and cargo-packager derives the installed binary, .desktop and icon names from it; the NSIS .docx registry entries point at `cardmirror-native.exe`.

The scheduled retry of the 0.2.1 run was cancelled (it would have published the broken Linux build). 0.2.1 hadn't been published, so it carries this fix. 0.2.0 stays up (older releases are never deleted) but can't run, so its users have to install 0.2.1 by hand. Not verified: launching on a real 22.04 machine (the check is symbol versions, not a run).

### Rust edition: Apple Silicon release build

`rust-release.yml` is now check → `linux` + `mac` → `publish`. The Linux job is the old one minus the publish; the `mac` job runs on `macos-15` (arm64; it fails if `uname -m` isn't arm64), builds the bundle with `cargo packager -f app`, signs it ad hoc (`codesign --deep -s -`; an unsigned arm64 bundle downloaded from the web is reported as "damaged"), and builds the `.dmg` with `hdiutil` itself (bundle plus an Applications link) so the dmg holds the signed bundle; cargo-packager's own dmg step would rebuild the bundle unsigned. `publish` downloads both, writes one `SHA256SUMS` over everything and creates the pre-release. It needs Linux to succeed but not the Mac job (`if: always() && needs.linux.result == 'success'`): for an afternoon every macOS job on the repo sat queued with no runner and was cancelled, three runs in a row, while the Linux fix below waited. Without a .dmg the notes drop the Mac download line and the run warns. The dmg is named `CardMirror-Native_X.Y.Z_aarch64.dmg`, which the updater's macOS/aarch64 rule picks. Version bumped to 0.2.1 because 0.2.0 already exists and the workflow only releases a new version; Linux users on 0.2.0 get 0.2.1 with no Linux change. Rejected: adding the dmg to the existing 0.2.0 release (it would need a separate backfill path and an edited `SHA256SUMS`). No Developer ID or notarization, so Gatekeeper still warns on first open; Intel Macs and Windows are not built. Not verified: opening the downloaded dmg on a real Mac.

### Rust edition: Linux pre-releases and updater

New `.github/workflows/rust-release.yml`, triggered by a push to `cardmirror-rust` that touches `rust/Cargo.toml` (or the workflow). A `check` job reads `[workspace.package] version` and does nothing if `native-vX.Y.Z` already has a release or tag; otherwise the `linux` job runs the tests, builds deb / AppImage / pacman with cargo-packager (same AppRun fix as `rust.yml`), renames files to drop spaces (GitHub would turn them into dots and `SHA256SUMS` would no longer name the downloaded asset), writes `SHA256SUMS`, and publishes with `--target <pushed commit> --prerelease --latest=false`, which creates the tag. A tag-push trigger was tried first and dropped: this repo's cloud sessions can't push tags, and `workflow_dispatch` only works for workflows on the default branch. Pre-release and not-latest keep electron-updater (which skips pre-releases) and `/releases/latest` stay on the Electron app. Notes are the `## X.Y.Z` section of the new `rust/CHANGELOG.md`. Linux only, per the user; macOS and Windows stay as workflow artifacts from `rust.yml`. The version scheme is a plain `X.Y.Z` with the GitHub pre-release flag rather than `-pre.N` semver suffixes, because pacman's `pkgver` can't contain a hyphen. Workspace version bumped to 0.2.0 for the first one, so builds from the 0.1.0 artifacts are offered it.

Updater: `update::latest` already ignored the `prerelease` flag; it now also skips releases with no installer for the running OS/CPU (otherwise a Mac would be told about a Linux-only preview it can't install), and the feed asks for 100 releases instead of 30 so the Electron releases can't push the native ones off the page. New test covers both. The Electron side is unchanged.

Not verified until the first run: the workflow itself (cargo-packager's exact file names, and whether the pacman package builds a `.tar.gz` or only a PKGBUILD).

### Rust edition: icon ribbon

The first pass rebuilt the ribbon with text buttons that wrapped to four rows; the desktop uses icons. `app/src/icons_data.rs` is generated from `src/editor/icons.css` (and the GitHub mark in `style.css`): 98 Untitled UI SVGs with the stroke recolored to white so they can be tinted. `chrome::icon_texture` rasterizes each one with `resvg` (new dependency, default features off) at the needed pixel size and caches the texture; `paint_icon` tints it. `fn ribbon` now follows `index.html`'s `#ribbon` panel for panel, with the sizes from `style.css` (row 1.45rem, stack buttons 1.5rem, right grid 1.6rem, style buttons at least 3rem in equal columns, color split buttons 1.75rem + 1.05rem arrow, panel rules at .25rem + 1px + .5rem). Panels are measured each frame; when they don't fit, `custom`, `speech`, `comments`, `panes`, `table`, `marks` and `numbering` drop in that order, standing in for the desktop's narrow cascade instead of wrapping. The quick-card stack is left out because it is off by default on the desktop. The Doc and Card menus keep their ids so their shortcuts still open them. File and Collaborate have no ribbon home on the desktop (they are the native menu), so they moved to a slim menu bar. The Hat / Block underline in the document was drawn across each row's full width; it now follows the row's text rect, as `text-decoration` does. The GitHub button opens this fork's repository.

Not verified: the cascade at window widths other than 1280 px, the dark theme of the new ribbon, and the download/update button (not ported; the updater has no ribbon indicator yet).

### Rust edition: desktop look

New `app/src/chrome.rs` holds the `--pmd-c-*` tokens from `src/editor/style.css` (light and the `[data-theme="dark"]` set) and builds egui `Visuals` for both themes, plus text sizes and spacing. `fonts.rs` now loads an interface font from the desktop's `--pmd-ui-font` stack (Segoe UI, SF Pro, Roboto, Helvetica Neue, then Inter/Arial/Liberation/Noto/DejaVu on Linux) as the head of egui's proportional family, with a semibold face for `chrome::bold`. The query checks the face's family name, because fontdb otherwise hands back any family. The ribbon is rebuilt as two-row groups that wrap as units. Each group's width is remembered from the last frame, because inside a wrapping layout `available_width()` reports the whole row. Style buttons are hand-painted so the F-key never covers the label. Tabs moved out of the ribbon panel into their own strip, painted as the desktop's pane header. The outline got the depth buttons, the chrome font and a full-width current-row tint. Settings keeps its one long body but sits in a fixed modal with a sidebar that scrolls to a section and lights the one at the top.

Rejected: icon buttons like the desktop ribbon. egui's bundled fonts miss most of the glyphs (↶, 🗨 and ✕ rendered as boxes), and shipping an icon font wasn't worth it for this pass, so the buttons stay text. Real settings tabs were also rejected, because they would mean splitting a 500-line function whose sections share locals; the sidebar gives the same look without that risk. There is no Convert tile on Home because the Rust edition has no Convert tool.

Not verified: macOS and Windows font pick-up (only checked on Linux, where Inter was chosen), HiDPI rendering, and every dialog other than Settings and Home. At the 1280 px default window the View group wraps to a second ribbon row; it fits on one row from about 1440 px.

### Rust edition: AI features, AI-editing notices, relay accounts

Ported on `cardmirror-rust`: `core::llm` (Anthropic/OpenRouter/Gemini, SSE streaming, one transient retry, retry without temperature when a model rejects sampling params, doubled `max_tokens` retry on a cut-off reply), `aicite`, `airepair`, `aiedit` (leases that shift on outside edits and refuse inside ones), `aimd` (the panels' small Markdown), `aipanel` (Cross-Ex, trap drill, credibility, deep dive; saved per doc in `ai-panels.json`) and `account` (entitlement rules and the `/connect` response taxonomy). The app side adds the commands, settings, panels and the account UI. Lease notices go over collab presence as a new frame type with paragraph positions; a desktop partner ignores them because it reads editor positions, so there is no interop in either direction. The web-only identity code (WebCrypto key proofs) was left out on purpose.

Rejected: faking desktop interop by guessing paragraph positions from editor positions.

NOT verified: every AI call except a bad key reading as an auth error (no keys here), streaming, how the Cross-Ex, Credibility and deep-dive panels render, account connect against the live relay, lease notices between two real apps, and macOS (no CI runner). Translate is ported too (`core::translate`: languages, chunking at 480 chars, marker names, MyMemory and Google reply parsing, local source detection with the `whatlang` crate instead of tinyld, so a few close languages may be detected differently). Live run not possible here: MyMemory's anonymous quota for this address was exhausted. Ask AI About Selection is ported (`core::aiask`: explain context, prompts, `@AI` rule, flashcard prompt and parser; `AiThread` accessors on the learn store; the app section in the comments panel). AI threads live in `learn-store.json` beside notes, so the desktop sees them. Replies to document comment threads use author and initials "AI", the same way the desktop does (so it survives .docx), and the Clod persona name isn't used. Voice cleanup is ported too (`core::voice` cleanup prompt, reply acceptance, name finder; fragments land in order behind a 2.5 s deadline). Image AI is ported (`core::aiimage`; the picture right-click menu is new on the Rust side and also has Edit alt text). Merged cells are laid out on a grid; bold/italic in cells are dropped because the table editor is plain text. Clod is ported (`core::clod` with the activity lists generated from `clod.ts`; the configurator is a window opened from a "Customize Clod…" button instead of the desktop's shift-right-click easter egg). Cycling is a new line every 4 s picked in a scattered order from a time hash (the desktop picks at random), and there is no slide animation. NOT verified: the panel was never rendered, no live model calls, and desktop-written threads only checked at the JSON level.

### Rust edition: Logos search

Ported `logos-search.ts` and the palette's `g` source. `core::logos` holds the shapes, `parse_results`, `parse_card`, the meta line and `build_card_paras` (tag, cite with emphasis ranges, body, highlight ranges as `[paragraph,start,end]` in UTF-16 units). `app::logos` is a threaded ureq client with the same 450 ms pause and latest-wins results. Picking a row fetches the card on a thread and inserts it; Alt inserts at the end. Prefixes: `g`, `e g` (Logos only) and `e words` (own cards first, then Logos). Not verified: any live call (the sandbox can't reach logos-debate.duckdns.org), so only the parsers and the paragraph builder are tested, against hand-written responses. Right-clicking a Logos row fetches the card and opens the same Preview window your own cards use, with its Insert button. Picking a Logos row leaves the bar open and focused, as for your own cards. Neither was exercised against the live service.

### Native Rust rewrite (`cardmirror-rust` branch, `rust/`)

**Container-safe undo in sessions.** `core::collab_undo` ports the rule of `undo-guard.ts` on top of Loro's `UndoManager`: a ledger of partner-touched containers (heading ids whose fingerprint, `type|childCount|text` of the card or heading, changed in a remote import; cleared when one of our own edits creates or deletes the container), a check after each undo for vanished touched ids, and, when blocked, a put-back write under the excluded origin `cm-undo-skip` followed by carrying on with the step before (up to 25), or for a redo an undo of the redo. Structural edits and the one after them get their own step by zeroing the merge interval around their commit. The worker owns it: the app sends its latest document, then `Undo`, and swaps in what comes back (`Undone`), with the notice. Rejected: porting the collateral-rescue branch (write a partner's container back after its sibling); it needs Loro tree positions I couldn't test here, and skipping instead can't lose text. Verified by three two-doc unit tests; not verified through a relay with two apps (the local relay stalls on a second client, and the older host/guest e2e tests fail on it with or without this), nor against a TypeScript peer, nor by hand in the GUI.

**Host snapshot compaction.** The collab worker (host only) counts confirmed posts and, every 50 (`SNAPSHOT_EVERY`, the desktop's default), posts a sealed full snapshot with `coversThroughSeq` = the last sequence number its catch-up poll has integrated. Guards, from `uploadSnapshot`: nothing queued to post, and no parked operations (`waiting`, built from `ImportStatus::pending` and cleared as the version vector catches up), because the relay deletes its log through `covers` and a snapshot exported with imports pending lacks them. Failures are best effort (retry; give up after five). Because `seq` only advances on the 15 s catch-up poll (stream frames carry no sequence number here), compaction truncates less than the desktop's does; that is the safe direction. Verified against a real relay (the repo's `relay/server.py` on local Postgres): 55 posts, a snapshot POST answered 204, `updates?after=0` returns the snapshot, and a late joiner reads all 55 edits. Not verified: the other relay-backed e2e tests (host/guest exchange, cursors) fail against this local relay with and without the change (checked by stashing it), so no regression check for them; a TypeScript peer; macOS/Windows.

**Add Quick Card from File.** `quick_cards` gained `Link` (the record's `link` object, kept in `extra` so the desktop reads it back), `find_linked_heading` (id, then text+kind, then text), `stored_copy_is_current` (time and size equal and the read at least 2 s after the file's edit) and `resolve`, which the quick card search now uses on insert: current copy as-is, otherwise re-read, store the fresh section and stamp, insert it; on a missing file, unreadable file or missing header it inserts the last copy and says why. Creation is a file picker, a header picker, then the existing Add dialog; a Word source runs the same anchor prompt as a linked copy (`AnchorThen::Card`), and declining saves the card with no id so it finds the header by text. The stamp is saved from the read, not the insert, as the desktop does. Not verified: the pickers by hand (file dialogs don't open headless); macOS/Windows.

**Word files as linked-copy sources.** `core::anchor_docx::ensure_heading_anchor` is `ensureHeadingAnchor`: the importer now records which body `<w:p>` each paragraph came from (`ImportReport::src_paras`, counted the way `walk_body` walks: body paragraphs, through `sdt` and `customXml`, not table cells), the anchor finder checks the paragraph's text against the heading, splices a `pmd-heading-<id>` bookmark pair in with string edits (after `pPr`, before `</w:p>`, fresh `w:id`), copies every other zip entry raw, and re-imports the result to confirm the heading now carries that id before anything is written. The app asks first, writes atomically, and offers Retry. `resolve_source` accepts `.docx` with the same folder and symlink rules. Rejected: re-serializing the document through the model (it would mangle Word content). Not verified: the prompt and write by hand (the file dialog doesn't open under Xvfb); Word files with tracked changes inside the heading; macOS/Windows.

**Table cell formatting survives edits.** `tablegrid::Frag` keeps each origin cell's original `<w:p>` XML (from .docx) or `content` JSON (from .cmir) with the text it had; `Grid` carries them and every row/column insert, delete and shift moves them along. On save a cell whose text still equals its fragment's is written verbatim, otherwise as plain text. Rejected: converting XML fragments to JSON (or back) for cross-format saves, which would need a full run-property mapping. Not kept: the original `tcPr` extras (shading, borders, widths) are rebuilt. Not verified: macOS/Windows; a table with nested tables or images in cells opened from another document.

**Outline search and Doc / Card submenus.** `core::outlinesearch` ports the desktop's `computeSearch`: level filter (0 = all), hide non-matches, content search that credits a text hit to the nearest searched heading whose section holds it, a keep-set of matches plus their ancestors, and typography folding (quotes, dashes, `...` and `…`). The outline row menu gained Doc and Card submenus and read-time rows that call the same command ids as the ribbon, run on the right-clicked section. Up / Down / Enter in the search box are consumed before the text field sees them. Verified by hand on Linux (level, hide, content, match count, Enter jumping the caret to the lit heading) and by 3 unit tests. Not verified: macOS, Windows GUI; the desktop's exact scroll-into-view behaviour on a hit.

**Tables in the page.** A table (`Kind::Raw` with cells) is laid out as a grid: `build_table_layout` gives each origin cell a galley and a rect (merged cells span their columns and rows; row height is the tallest single-row cell, and a tall merged cell adds its deficit to its last row), cached by the paragraph's `rev`. A click in a cell (`table_cell_at`) opens `CellEdit`, an egui `TextEdit` put over the cell rect; typing writes `set_table_grid` with one undo snapshot per session; Tab / Shift+Tab move over origin cells, Enter goes down, Esc or losing focus leaves. The Table window stays for row / column / merge / split. **Rejected:** a real in-page selection model across cells (the editor's positions are paragraph and offset). **Not verified:** macOS and Windows; merged tables by hand (core tests cover the grid); cells show plain text, never the original run formatting, and the first edit rebuilds the table from text as before.

**Read mode: tables and the red tint.** `tablegrid::read_text` pulls each cell's highlighted text (Word `w:highlight` / a highlight style, or the `highlight` mark in `.cmir` JSON); a table inside a card joins the card's fused run (the desktop makes the table `display: contents`) as one yellow-highlighted run, so the original colour is lost. A table with no highlight, or one with no card body to lead the group, still shows as before. `unread_ranges` red is now applied run by run (`redden`) instead of through `apply_marks`, which merged the marker run into the red text after it and put the hidden flags out of step; red wins over a highlight's black / white text, as the desktop's `!important` does. Checked in the GUI on Linux with a four-paragraph card, a table and a marker.

**Linked copy checks.** The desktop checks on open, after refresh, on an in-document debounce (500 ms) and every ten quiet minutes; the Rust app did only the first (plus a menu command). Now `check_zones_scoped` runs for in-document copies 500 ms after an edit and for all copies every ten minutes of no edits. The old "live views from another file" caveat was a misreading: the desktop's live views are same-document only, and cross-file copies are refreshed by hand with an advisory badge. Checked in the GUI (edited the source, the badge appeared).

**Live views stay in sync.** `Doc::sync_live_view` re-reads the source section of an in-document live view and splices it in when its `shape_hash` (id-independent; `content_hash` always differs because fresh heading ids are minted) changed; skipped when the view overlaps its own source. The editor runs it each frame (`live_synced` guards it), shifts the selection and clamps, and `locked()` is true when the selection is inside a live view. Checked in the GUI (typed in the source, the view followed; typing in the view did nothing) and by a core test. **Not done:** views whose source is another file (still refreshed by the Refresh button).

**Private notes.** The desktop's notes live in `learn-store.json` beside the flashcards, and the Rust store already kept them as raw JSON; now they have a typed view (`Note`, `LocalComment`) whose edits touch only the fields they mean to, so a note written by the desktop app (or by a newer version) keeps everything else it had. Add Note to Selection and Use Selection as Cutter Context anchor the selection the way flashcards do, register the document and stamp its id into the file; Edit File Cutting Guidance makes the one anchorless note. The sidebar shows them above the comments, with Go to / reply / edit / delete. The cutter's context now follows `buildCutterContext` (file guidance, designated sections up to 4000 characters each, `SECTION:` with the desktop's separator, and previous / next tags in the same block), replacing the old one-line `Section:`. Custom Save has **Include private notes (as comments)**, which turns each anchored note into a thread on the copy; a save with it ticked no longer counts as a full save. Rejected: the desktop's flashcard-style sidebar tabs, and AI threads (no AI here). Not verified: against a store the desktop wrote; the cutter context with a real engine; there was no test of the Custom Save box itself beyond the baking function.

**Table merge and split.** New `tablegrid` module: a grid with `(colspan, rowspan)` per cell, read from a table's Word XML (`gridSpan`, `vMerge`) or ProseMirror JSON, with merge, split and row / column insert and delete that keep merged cells whole. Edited tables are rebuilt from it on save: Word gets `gridSpan` and `vMerge`, `.cmir` gets `colspan` / `rowspan` with covered cells left out, as ProseMirror does. An untouched table is still written back verbatim. Rejected: the desktop's cell *selection* (drag over cells, then Merge). The table window has no multi-cell selection, so Merge Cell Right and Merge Cell Down join the focused cell with its neighbour, and only when the two line up exactly. Still not done: editing cells inside the page itself (tables show as a text block there), and formatting inside cells is still lost when a table is edited. Covered by round-trip tests through both formats; the window was driven by hand on Linux.

**Read mode's fused flow.** Consecutive body paragraphs of a card (not the cite paragraph, not undertags, not tables) are laid out as one galley owned by the first paragraph with something to read; the others take no height. A map (`fused`, `fuse_groups`) turns a position into the owner's char index and back, used by click, caret, up/down, Home/End, selection and the painters. A space joins two paragraphs that both have read-aloud text. Off in the paged Reading view and with paragraph integrity. Not done: the unread-after-marker red tint inside a flowed card, tables flowing inline (they break a group). Analytic units are fused the same way when their paragraphs are all body text. Checked by clicking, shift-selecting and placing a reading marker in a four-paragraph card on Linux; there's no automated test.

**Library-root source paths for linked copies.** The File search folders are the library roots: a new linked copy whose source and document share one (the deepest wins) stores `root` plus a path relative to it, otherwise `doc` as before. Opening and refreshing follows the desktop's order (stored absolute path, then each root holding the document, deepest first, then the rest) and now also enforces its safety rules: only `.cmir`, must stay inside its folder after symlinks resolve, regular file, 256 MB cap. This is stricter than the earlier Rust behaviour, which accepted any existing absolute path. Rejected: `.docx` sources (the Rust edition can't anchor them). Covered by a unit test; not tried with a real Dropbox folder or on Windows paths.

**UI tour (`startUiTour`).** A 13-step card near the bottom of the window with Back / Next / Skip, arrow keys and Esc. Rejected: the desktop's spotlight cut-out around each part, since it needs screen rects for every ribbon and panel element and would break whenever the layout changes. Step text is written for this UI and names no function keys. Checked by opening it from Search Everything on Linux; not checked on macOS or Windows.

The user asked for a full native rewrite in Rust on this branch only. It lives
in `rust/` as a Cargo workspace beside the TypeScript app, which stays as the
shipping app and the behavioral reference until the Rust edition reaches
parity. `rust/README.md` lists what works and what doesn't.

- **`crates/core`** ports the schema, importer, exporter and native format.
  The model is a flat paragraph list (`Kind` per paragraph, runs with a
  `Marks` struct) rather than ProseMirror's card tree; cards are derived the
  way `assembleDoc` derives them (a Tag starts a card that runs to the next
  heading-level paragraph) and rebuilt as `card` / `analytic_unit` nodes when
  writing `.cmir`. A flat list is what an editor walks and what Word stores;
  the tree only matters at the `.cmir` boundary. The underline invariant
  (named style in body slots, direct underline in structural slots) is
  enforced in `Para::normalize`. `styles.xml` is extracted verbatim from
  `canonicalStylesXml`, and settings keep the `Debate.dotm` hook and
  compatibility mode 15.
- **Tables** are kept as their original `<w:tbl>` XML (or original `.cmir`
  JSON) and shown as a read-only block. A table whose XML references
  relationships (`r:id`, `r:embed`) would break without them, so it is
  flattened to paragraphs and the import notice says so. Moving a table
  between formats rebuilds it from cell text.
- **`.cmir`** reads and writes go through typed serde structs. Building a
  `serde_json::Value` tree first took ~0.5 s for 5,000 cards; the typed path
  writes in ~70 ms. Mark attributes CardMirror doesn't read (font_size
  `origin`, font_color `role`) are dropped on read.
- **`crates/app`** is an egui/eframe app. Layout is cached per paragraph by
  revision, only visible paragraphs are painted, the outline renders only
  visible rows, and word counts are cached by document revision. Before the
  last two, a frame on a 5,000-card file took ~16 ms; after, ~0.7 ms median.
  Fonts come from the OS through fontdb (Calibri, then Carlito, then common
  sans faces), because egui's built-in fonts have no bold or italic.
- **Rejected:** keeping the ProseMirror tree in Rust (no editor wants a tree
  of cards mid-keystroke, and every edit would need re-validation); Tauri
  with the existing web UI (the user chose full native); a hand-rolled XML
  writer for `styles.xml` (a verbatim copy can't drift from Verbatim's).
- **CI:** `.github/workflows/rust.yml` runs `cargo test` and a release build
  on macOS and Windows, only when `rust/` changes. No Linux leg, matching
  `ci.yml`.

- **Pictures, comments, footnotes (second pass).** Pictures and notes are
  atom runs whose text is one U+FFFC, so positions stay one char each and
  copy/paste/undo need no special cases. Layout reserves their box with a
  section's leading space (and line height, for pictures) and the editor
  paints into it. Comments are a `comments: Vec<String>` mark field plus
  `Doc::threads`; typing never extends a comment (`for_typing` clears it),
  matching the TS mark's non-inclusive end. Threads with no anchored text
  are dropped on save, like the TS GC. Footnotes keep the TS plain-JSON body
  shape (`FootnoteContent`), so `.cmir` stays compatible both ways.
- **Importer parity.** The first pass mapped style *names* ("Pocket",
  "heading 1") to headings and promoted any outline level. The TS importer
  does neither, so both were replaced with its rules: legacy remap first
  (`legacy-styles.ts` vocabulary, mixed vs. inferred depth), then exact
  style ids, then the analytic fallback, then outline-level promotion gated
  on the same bold / size / underline checks. A side-by-side run of both
  importers on four files gives identical paragraph kinds.
- **Autosave and recovery.** Autosave follows the TS setting (on per
  document, 5 s idle) and writes from a worker thread with a document
  snapshot; a result only clears the dirty flag if nothing changed since.
  Recovery copies are `.cmir` in the app data folder, tagged with the
  process id so a running instance never offers its own copies back.
- **Card numbering.** The skeleton lives on the card's Tag / Analytic
  paragraph (`num_role`, `num_restart`; a Block's `num_restart` defaults to
  true, a card's to false, as in the schema). `Doc::numbering` ports
  `computeNumbering`, the exporter ports `assignDocxNumbering` /
  `buildNumberingXml` (including the per-num `startOverride`), and the
  importer ports `reconstructNumbering`. The TS app computes the same numbers
  from Rust-written .docx and .cmir. The number is laid out as a prefix
  section of the tag line; editor positions skip it. Not ported: the
  numbering indent settings and "match heading color".
- **Installers.** cargo-packager builds .dmg, NSIS .exe, .deb, AppImage and a
  pacman PKGBUILD in the Rust workflow's `installers` job (artifacts only, no
  release). Identifier `com.cardmirror.native` / name "CardMirror Native" so it
  coexists with the Electron app. `.docx` keeps the fork's rule: only `.cmir`
  is a real association; macOS gets `.docx` through an Info.plist override
  (Word's UTI, rank Alternate), Linux through the desktop file's MimeType, and
  Windows through an NSIS section that writes `.docx\OpenWithProgids` only.
  Not verified: the Windows and macOS installers on real machines, and the
  AppImage, which can't be built in the sandbox (its downloader rejects the
  proxy certificate); the .deb was built, installed and launched here.
  The NSIS section doesn't remove its registry keys on uninstall yet.
- **Quick cards.** The library file is the Electron app's own
  `{userData}/quick-cards.json` (`{version: 1, cards}`), so the two apps
  share one library; unknown record fields (a card's `link`) are kept via
  `serde(flatten)`. Content is ProseMirror slice JSON, converted with new
  `native::slice_json` / `paras_from_slice_json`. Search ports
  `searchQuickCards` (name tier by first-token position, then content tier
  with a snippet; untagged cards always in scope). Inserting a card uses a
  new `Doc::insert_blocks`, so a card lands as its own paragraphs instead of
  merging into the one at the cursor (the first try merged the tag into an
  analytic). Not ported: live re-read of cards from a file, the rest of
  "Search Everything".
- **Card cutter.** The engine isn't in the repo in either app: the TS app
  loads a user-supplied `cardcutter.global.js` that calls
  `window.__registerCardCutter`. The Rust app runs that same file in QuickJS
  (rquickjs) on a worker thread, with a small prelude (`window`, `console`,
  microtask `setTimeout`, `structuredClone`, `crypto.randomUUID`) and an
  `llm` bridge to the Anthropic Messages API matching `makeLlm`/`callLlm`
  (no temperature, 16k max tokens, error on `max_tokens`). Card extraction,
  existing-mark seeding (`highlightCard` for underlined cards), the layers
  applied, and the highlight-color rule follow the TS port; engine offsets
  are UTF-16 and converted per paragraph. Verified with a stand-in engine
  that follows the contract (stages, an llm call, spans after an emoji,
  error propagation, a file that doesn't register, a card edited
  mid-cut). Not verified with the real engine, which isn't available here.
  Not ported: protected-span masking, genre hints, refine / omissions /
  highlight-down / bulk cuts, play-up / play-down flags, other providers.
- **Reading view.** Ports `computeReaderLayout` (1–3 columns of 560 px with
  48 px gaps) and the Word semantics: line-granularity breaks, headings /
  tags / cites kept with the next line, flips by key, wheel (threshold plus
  cooldown so a swipe is one flip) and edge lanes, a page indicator. Rows are
  painted from each paragraph's own layout, clipped to the row, so no second
  layout engine is needed. Editing is locked except the reading marker,
  whose toggle (`buildToggleReadingMarkerTransaction`: on a marker, remove;
  else drop the card's other markers and insert red `Marked h:mm`) lives in
  the core library. A click between paragraphs snaps to the nearest line
  (the first version missed those clicks and dropped the marker at the top).
  Not ported: pictures, Pocket borders and other decorations inside the
  Reading view, the accessibility text-width cap.
- **Linked copies.** A paragraph's `zone` names the copy it belongs to;
  `Doc::zones` keeps the TS `transclusion_ref` attributes verbatim, and
  `.cmir` reads and writes the node (cards are regrouped inside it). The
  edit and divergence checks need the same hashes as TS, so
  `content_hash` / `shape_hash` rebuild ProseMirror's full `toJSON` (every
  default attribute), then port `stableStringify` and `cyrb53` (UTF-16
  units, `Math.imul`, base 36). Checked against the TS functions on a
  varied copy (cards, numbering, cites, highlights, sizes, links, a
  footnote, an image, a comment, non-ASCII text): identical hashes, and the
  TS app reads Rust-saved and Rust-refreshed copies as unedited. Section
  extraction, flattening of nested copies, fresh heading ids, relative
  source paths and the absolute-path tie-breaker follow the TS code.
  Not ported: `self_ref` live views stay editable and aren't kept in sync,
  library-root (`source_ref_base: root`) resolution, re-pick, and the
  automatic background divergence sweep (it runs on open and on request).
- **Multi-pane workspace.** Three slots, each a stack of documents, laid out
  1 / 50-50 / thirds by how many hold a document (`multi-pane-shell.ts`).
  Every tab belongs to a slot; focus follows the pane whose editor has
  keyboard focus, and the existing ribbon / status / save / comments code
  keeps working because it already targets the active tab. Outline
  sections per pane; a drop on another pane's section copies the section
  (cross-pane drag = copy), within one pane it moves. Not ported: the
  wide-scroll three-pane layout, dragging editor text between panes,
  multiple windows and move-to-window, per-pane disk-change badges.
- **Co-editing.** Interop needs three things to match. (1) Crypto and codes:
  AES-256-GCM `iv ‖ ct` blobs, `cmshare1/2` / `cmview1` codes and
  `cardmirror.app/#join=…&pass=…` links (`collab-crypto.ts`, `join-link.ts`).
  (2) Relay protocol (`relay/server.py`, `room-client.ts`): room creation,
  octet-stream update posts, `?after=` catch-up with optional snapshot,
  seed as the first update, `X-CardMirror-Version` header (sent as the
  desktop release whose protocol this is, 1.18.0). (3) Document layout:
  `core::collab` ports the patched loro-prosemirror mapping (root map
  `doc`, `{nodeName, attributes, children}` maps, one `LoroText` per text
  run with `{mark: attrs}` styles, movable-list children for 1.0+ rooms,
  the card head heal) and its reconcile algorithm (prefix/suffix child
  matching, equality factor, text diff + mark reapply), with
  `configTextStyle`'s expand rules. Numbers are written as doubles, as
  loro-wasm does, and integral doubles read back as integers.
  Verified: Rust↔Rust round trip and concurrent-edit merge; a TS
  (loro-prosemirror, patched) room read by Rust, Rust's update read by TS
  with `doc.check()`, concurrent TS + Rust edits converging identically;
  and over a real local relay (Postgres + `relay/server.py`), a TS peer
  using the desktop crypto joined a Rust-hosted room, decrypted it and its
  edit reached the Rust host. Sync model: a worker thread owns the
  LoroDoc; the UI sends the whole document when it changes and takes the
  merged document back only when no newer local edit exists (else it
  re-sends and waits), so remote changes land during pauses in typing.
  Not ported: SSE streaming (1 s polling instead), presence and cursors,
  comment-thread sync, collaborative undo (local undo is cleared on a
  remote change), snapshot compaction, guest-pass minting (signed-in
  accounts), rejoin, history recovery, the leader repair pass and
  invariant heals beyond the card-head one.
- **Smart paste.** `core::html_paste` ports `src/import/html-paste.ts`
  and the dialect routing of `editor/paste-dialect.ts`. Word HTML is
  classified the TS way: style names first (class tokens and
  `mso-style-name`s resolved through the Verbatim vocabulary), then visuals
  (bold 26 / 22 / 16 pt underlined headings; a paragraph whose first text is
  bold 13 pt is a cite line). Word HTML with no debate structure, and any
  other HTML, goes through the generic converter, which keeps only what
  ProseMirror's default paste would (bold, italic, underline, strike,
  super/subscript, links). Parsing uses `scraper` (html5ever). The editor
  asks the system clipboard for HTML through `arboard` only when the
  clipboard isn't one of CardMirror's own copies. Verified with unit tests
  and an app test that reads `text/html` from the X clipboard (served by
  `xclip`); not verified with real Word or browser clipboards on macOS or
  Windows.
- **Shrink / Smart Shrink / Regrow.** `core::shrink` ports `shrinkText`,
  `smartShrinkText` and `regrowText`: scope (body paragraphs of the card at
  the cursor or the selection, never a cite line), exemptions (underline,
  direct underline, emphasis), the 8 → 7 → 6 → 5 → 4 → normal cycle keyed
  off the smallest eligible size, and `BUILTIN_PROTECTED_REGEXES` (omission,
  integrity, footnote, alt-text and translation notes in all six bracket
  styles), forced back to normal size while protection is on. The user's own
  protection rules (`compile_protections`) are in the library but have no
  Settings UI yet. Not ported: Shrink to N pt with warning lines.
- **Condense family and the pilcrow mark.** `core::condense` ports
  `src/editor/condense.ts`: `cleanTextblockContent` for integrity mode
  (invisibles dropped, tabs / odd spaces / breaks folded, runs collapsed,
  empty body paragraphs removed), `condenseMerge` with heading mode
  "respect" (only consecutive body paragraphs merge), merge with spaces or
  6 pt pilcrows, Condense with warning (one card's selected body paragraphs
  between `PARAGRAPH INTEGRITY PAUSES / RESUMES` lines in the chosen
  brackets), Uncondense (split at pilcrows) and Toggle case
  (lower → UPPER → Title → lower, mixed goes to lower). The pilcrow is a new
  `Marks::pilcrow` flag so Uncondense finds only pilcrows Condense wrote,
  not typed ¶ characters; it round-trips through `.cmir` as the TS mark and
  through `.docx` as a 6 pt run. Not ported: the per-heading-mode options
  besides "respect".
- **Typing aids.** `core::autocorrect` ports `autocorrect.ts`,
  `smart-quotes-plugin.ts`, `custom-dash-plugin.ts`,
  `custom-autocorrect-plugin.ts`, `auto-capitalize-plugin.ts` and
  `autolink.ts` as pure functions over the paragraph text before the
  cursor; each returns a replacement and the text to restore. The editor
  applies it and keeps one pending revert, so only the very next Backspace
  undoes the aid (as in the TS plugins). Defaults match the TS settings:
  everything off, `'24` curling on, `---` → em dash. The settings are the
  Rust app's own; they aren't read from the desktop app's settings.
- **Citation and color tools.** `core::cites` ports Copy Previous Cite
  (`findPreviousCites`: the card's own earlier cites, else the latest source
  before the card, a card with cites or a run of free-standing cite
  paragraphs; `computeCitePasteLocation`: replace a blank body paragraph,
  else insert before at offset 0, else after; nearest-only on by default as
  in the TS settings), Extract Card (`buildExtractCardTransaction`: every
  touched paragraph must be card body of one card, even one touched only at
  its edge; fresh heading id, numbering role kept but never a restart),
  Copy All Cards With Matching Cite (`citeQueryFromSelection`,
  `normalizeCiteText` with `\p{Dash}` and the "..." fold, live-view cards
  skipped, numbering cleared) and Create Reference (`buildReferenceNodes`,
  `referenceHeadingText`, `collectCiteText`; whole paragraphs, and the
  converted shading replaces any existing one, as the TS code does despite
  its doc comment). `core::colors` ports Lock Highlighting, `uniHighlight` /
  `uniShade` (document or trimmed selection, null pen strips, exception
  spared), the two converters (`nearestHighlightName` walks the TS table
  order), the background pen's same-color toggle and `setFontColor`.
  **Checked against the TS:** a Rust example (`examples/cite_tools.rs`)
  wrote a fixture and the result of 12 scenarios; a temporary `tsx` script
  ran the real TS commands (`copyPreviousCite` in four placements, the
  extract transaction, `lockHighlighting`, `uniHighlight` with an exception,
  both converters, `buildReferenceNodes`, `collectCardsWithMatchingCite`
  whole and partial) on the same fixture; all 12 gave identical paragraphs,
  types, text and marks.
- **Unhighlight / Rehighlight Card.** The TS keeps the removed highlights
  in a plugin and maps their positions through every later transaction.
  The Rust editor has no position mapping, so the stash records each
  paragraph by its card's heading id and its place in the card, plus its
  text; on rehighlight an edited paragraph's offsets are carried over by the
  unchanged text before and after the edit, and text inside an edit is
  clamped to its edge. The undo-depth rule is the TS one: a stash dies for
  good once its unhighlight is undone. Rejected: adding position mapping to
  every editing op for this one feature. Not verified: rehighlight after
  heavy edits inside the same paragraph (it can then miss or shift), and
  the Card menu offering Rehighlight for a selection spanning several cards.
- **Color pickers.** The "no color" pens are kept outside `Display` (whose
  `Debug` text keys the layout cache) in a new `ColorSettings`, with the TS
  defaults (background pen and default `C0C0C0`, exceptions yellow /
  `FFFF00`). The picker arrow is `⏷` from egui's bundled icon font, since
  `▾` is missing from common UI fonts. The pickers list "No …" as a row
  above the grid rather than the TS's top-left swatch.
  Checked in the GUI under Xvfb (the libxkbcommon-x11 package had to be
  installed in this container, and keys need `xdotool windowfocus` first):
  the pickers, the Card menu turning into Rehighlight after Unhighlight,
  Alt+F8 and Alt+Shift+F8. Not ported: Format Cite (AI), Emphasis +
  Background Color, paintbrush mode, acronym variants, "Highlight
  underlined text only", rich HTML copies for other apps.
- **Cleanup commands.** `core::cleanup` ports `analyticsToTagsCommand`
  (selection or document; the heading keeps id and marks; numbering is
  dropped because the TS builds a fresh card), `removeHyperlinks`,
  `findUrls` / `linkUrlsInRange` (the typing aid's URL linking now uses the
  same detector through `address_before`, replacing its own heuristic; one
  visible change: an address followed by a quote is no longer linked, as in
  the TS), `extractUndertag` (Tag cards only; after the last undertag) and
  `detectLinkHref` for the Ctrl+K dialog (`toggleOrCreateLink`: unlink at
  the cursor / in the selection, else prompt; unchanged text keeps its
  formatting, edited text replaces the selection).
- **Formatting gaps.** Fix Formatting Gaps ports `fixFormattingGaps` (gap
  class allowlist, bookend rule, structural paragraphs skipped, size from
  the smaller effective bookend). The automatic bridge ports `withGapFix` →
  `expandToAdjacentBookends`, edge-only gaps, `gapModRange`,
  `gapStripRange` and `applyFullGapTarget`; the editor runs it after F8 /
  F9 / F10 (named family) and the highlight / background pens and swatches
  (named family untouched), over the trimmed target range. The JS regex's
  lookahead is a manual scan here (the `regex` crate has none). Size
  bridging is wired but unused, since the Rust app has no font-size
  commands yet.
- **Repair Paragraph Integrity.** `repair_matches` ports
  `findBodyMatches` (body, cite and undertag paragraphs, `normalizeForMatch`
  folding with its index map). The editor keeps the workflow state: the card
  by heading id, designated paragraphs as indices shifted on each split
  (the TS maps positions), a per-session action stack so Ctrl+Z undoes only
  the workflow's own steps, and the indents applied on Esc as one undo
  step. The bar reads Enter's modifiers from the key event, since a quick
  Ctrl+Enter is released before the frame that handles it (found in the
  GUI check: Ctrl-Enter split but didn't mark).
- **Spellcheck.** `core::spell` loads the TS app's own `en.aff`, `en.dic`
  and `debate.dic` (included from `src/editor/dict`, not copied) into
  `spellbook` (a Rust Hunspell; builds in about 8 ms in release). The word
  rule, the possessive trim, the short-word / ALL-CAPS skips and
  `looksLikeName` are ported. The editor checks only painted paragraphs,
  cached by paragraph revision and dictionary generation. The personal
  dictionary is a settings field instead of the desktop app's localStorage
  key, so the two apps don't share it yet.
  **Checked against the TS:** `examples/cleanup_tools.rs` plus a temporary
  `tsx` script ran 11 document scenarios (Fix Formatting Gaps in both gap
  classes, both analytics conversions, Extract Undertag, Link URLs, and the
  real `applyUnderline` / `applyEmphasis` / `applyHighlight` with their
  automatic bridge, including a selected trailing space and a selected
  period) and every line of MANUAL.md, README.md and FORK_FEATURES.md (4,764
  lines, about 50,000 words) through `misspelledRangesIn` with nspell,
  `findUrls`, `detectLinkHref` and `findBodyMatches`: all identical.
  **Differs:** suggestions. Of 173 distinct flagged words, nspell's first
  suggestion was spellbook's first for 45 and among its seven for 87;
  spellbook also offers split words ("auto save", "git hub").
  Checked in the GUI: squiggles, the right-click menu replacing a word,
  the Repair bar (box, green match, split, Ctrl-Enter marking, indent on
  Esc) and the Ctrl+K dialog. Rejected for now: Select Similar Formatting,
  which needs the TS's multi-range ("shadow") selection the Rust editor
  doesn't have.
- **Read times.** `core::readtime` ports `word-count.ts` (the two buckets,
  `bold_off` words in a tag left out, the word join across read runs,
  `readTimeSeconds` with lay rates never falling back to flow) and the
  parts of `live-read-time.ts` the bar needs: the enclosing card /
  analytic / block section, the "Left" count from the reading line (a third
  of the way down, easing in from the top as `readingLineOffset` does), and
  `posAtReadSeconds`. The editor caches per-paragraph counts by paragraph
  revision, so an edit recounts one paragraph. The old status bar's fixed
  280 wpm estimate is gone. **Checked against the TS:** per-paragraph
  counts, enclosing-container counts and 11 reading positions on three
  fixtures (the 40-card sample, two small ones) through
  `countReadAloudSplit`, `findEnclosingContainer` and `posAtReadSeconds`:
  identical, except at an exact card boundary, where floating-point rounding
  puts the TS at the next card's start and the Rust at the previous card's
  last word (the same reading point).
- **Timer.** `core::timer` ports `timer-state.ts` (three clocks, the
  stopwatch at 0:00, the ran-out latch cleared only by re-arming, typed
  times via `parseTimeInput`), the pace math of `timer-pace.ts`
  (verdict, tolerance, hue, the whole-doc-into-whole-speech scaling, the
  three-minute masterfile cut-off) and `markerLabel`. State is epoch-ms
  data kept in the settings file, so a running clock survives a restart, as
  the TS's localStorage copy does. The pop-out is an egui always-on-top
  viewport. The blue bar glides with the TS's 0.12 s time constant and
  1,400 px/s cap. Not ported: audible alerts (no audio output in the Rust
  app yet), the compact layout and the keyboard transport commands (there
  is no keybinding editor yet). **Mark Card** ports
  `buildMarkCardsTransaction` (Tag cards only; after the last body
  paragraph, else the last cite, else a new paragraph). In GUI checks: the
  readouts, Card: 26 in a card, the timer panel, the clock surviving a
  restart, the blue bar at card 8 about 45 seconds into a 3-minute speech,
  and the pace line ("Left 4:23", red). The Settings window now scrolls
  (it had grown past the screen).
- **Auto-Scroll.** Ports `auto-scroll.ts`: the velocity is the 220 px
  under the reading line divided by its read time (3 to 900 px/s, 60 when
  unmeasurable), resampled every 300 ms; following the blue bar uses the
  inverse of the reading line (`scrollTopForReadingLine`) on the bar's
  gliding position; the Reading view turns a page after that page's read
  time (counted from the rows the page holds); the speed card
  (`adjustAutoScrollSpeed`, 30 to 1,000 wpm) lets go of the bar; the
  interrupt keys, wheel and click stop it; the timer link
  (`startClockWithAutoScroll` / pause stops it) and stopping when another
  pane takes focus. Checked in the GUI: the scroll advanced at the sampled
  ~14 px/s, ▶ raised 200 to 220 wpm, Stop and the ribbon state. Not
  verified: the Reading view page turns and following the bar in the GUI.
- **Preset copies.** `core::export` ports `transformForExport` (Send:
  analytics, undertags and comments dropped; Read: `applyReadModeTransform`
  with `readKeptMarks` and the bold-cite rule, body text of a card flowing
  as one paragraph; Marked: `extractMarkedCards`; Starred:
  `extractStarred` with the ancestor headings written once) and
  `applyNumberingExport` (numbers settled on the whole document first, as
  the TS does, so a copy keeps the numbers it had). The TS tree's
  top-level items are rebuilt from the flat paragraph list (heading, card /
  analytic unit, loose paragraph). Stars are a new `Para::starred`, written
  as the `starred` heading attribute in .cmir and as `cmirStarred`,
  `cmirStarred2`, … custom properties (240-char chunks) in .docx.
  **Checked against the TS:** `examples/export_tools.rs` wrote a fixture
  (numbered cards, a sub card, an analytic, an undertag, markers, a bold
  cite, two stars) and the five copies; the real `transformForExport` /
  `applyNumberingExport` gave identical paragraphs, types and marks for
  Send, Read, Marked, Starred and number removal, and TS `fromDocxFull`
  read the stars from the Rust .docx. In the GUI: starring from the outline,
  Ctrl+Alt+S and Ctrl+Alt+M writing `SEND_` / `MARKED_` copies with the
  notice and **Show in folder** (found and fixed: Ctrl+S was catching
  Ctrl+Alt+S). Not ported: the Save As dialog's preset choices and Custom
  Save (Save As redesign is group 3), and baking the unread red.
- **Send to speech, dropzone.** Send now follows `insertSpeechSlice`:
  Alt+` appends at the end (filling a blank last line); at the cursor a
  blank loose line is filled, otherwise content holding a heading lands
  between cards at the nearer edge of the cursor's card instead of splitting
  it (the old code inserted after the cursor's paragraph, inside the card).
  The notice ("Sent to speech doc: <first text> · at cursor") has Undo while
  the speech doc's change count is unchanged. Ctrl+Alt+M, which the Rust
  app had used for New comment, is Save Marked Cards as in the desktop app
  (whose Add Comment has no default key); the ribbon's Comment button
  stays. The dropzone ports `splitSendSlice` (pieces by heading rank),
  `deriveDropzoneLabel` and the type chips; the preview is a read-only
  editor (a new `read_only` flag in `locked()`). Session-only, as the
  desktop shelf clears on quit. In the GUI: parking, the shelf and the
  preview. Not ported: dragging from the shelf, the Send / Receive pills
  beside it.
- **Print.** The desktop app prints a clone of the rendered document
  (HTML) through Electron's print dialog. The Rust app writes an HTML page
  of the document (the display's sizes, highlight / shading / font colors,
  underline, emphasis box, card numbers, pictures as data URIs; cards in a
  `break-inside: avoid` block, headings `break-after: avoid`, light
  colors, `print-color-adjust: exact` so highlights aren't dropped) to the
  temp folder and opens it in the default browser, which prints it on
  load. Read mode prints `read_doc`; an empty result gives the TS notice.
  Checked by rendering the sample's page to PDF in headless Chromium:
  5 Letter pages, page breaks only between cards, highlights and emphasis
  boxes present (the first render had no highlights, which the color-adjust
  rule fixed). Rejected: a PDF writer crate (larger, and the desktop app's
  behavior is "the system print dialog", which the browser provides).
  Not ported: printing without leaving the app.
- **Stylepox cleaning (File → Clean .docx files…).** A line-by-line port
  of `src/ooxml/style-clean/` into `core/src/style_clean/`: `ooxml.rs` is
  the python-docx shim (`ooxml-doc.ts`: direct tri-state bold / underline,
  BabelFish UI names, default paragraph and character styles, the
  get-or-add rPr side effect of the "real bold" checks), `mod.rs` the
  pipeline (`style-cleaner.ts`, `legacy-remap.ts`, `style-fixup.ts`,
  `COMBINED_STYLE_MAP`). It edits raw OOXML, and roxmltree is read-only, so
  `xml.rs` is a small owned tree built from a roxmltree parse that keeps the
  source's raw text, prefixes, comments and prolog and writes them back;
  untouched zip entries are copied raw. The legacy vocabulary is the
  importer's (`legacy_role` made crate-visible) rather than a second copy.
  Kept on purpose, as in the TS: the number-sequence branch of the
  entirely-bold rule clears every run with no cite style. The UI is a File
  menu window since the Rust app has no Home screen: file or folder
  (`list-files-recursive`'s skips: `~$`, `._`, `__MACOSX`), destination,
  the `cleaned_` toggle, the typed "I accept the risk" gate for in-place
  overwrites (case- and spacing-insensitive), progress by runs, and the
  Protected styles editor with Add from template; the list is saved in
  settings. Work runs on a thread. **Checked** against the TS
  `cleanDocumentBytes` on 1,800 generated .docx files (two seeds: Verbatim
  styles under their own and `!!` names, aliases, legacy styles, junk
  paragraph / character styles, Title / border / bold character styles,
  Analytic names, protected styles with basedOn / link chains, direct
  bold / underline / size / highlight / border / fonts / spacing, nested
  hyperlinks, tables): every output part is the same XML tree as the TS
  output. The first run found one difference (an outline-0 to 2 paragraph
  that fails the size test still falls through to the Analytic name check
  in the TS), fixed. In the GUI: the window, the protected-styles editor.
  **Not verified:** a run through the native file pickers in the GUI (the
  worker is covered by a test that cleans a folder), files made by Word
  itself (none in the repo), and the web edition's single-file flow (not
  applicable).
- **Compare documents and Merge into new file (File → Compare
  documents…).** `core/src/doc_diff.rs` ports `doc-diff.ts` (line
  extraction, Myers' linear-space diff with the prefix/suffix trim and
  one-sided-line filter, `toDiffRows` / `alignRegion` with the Dice pairing,
  `wordDiff` / `toSegments`, `cellMark`, `outlineDiffStatuses`) and
  `doc-merge.ts` (`extractMergeUnits`, `planMerge`, `buildMerged`). The flat
  paragraph model stands in for the TS containers: a card is a Tag /
  Analytic paragraph plus its body (the blank line goes before each), a
  linked copy is one merge unit like the TS's top-level `transclusion_ref`,
  a table's cells give lines. Lines keep their paragraph, so outline jumps
  and colors go by paragraph instead of the TS's "Nth occurrence of this
  text" (the same answer except where repeated text would have picked the
  wrong row). `buildMerged`'s "card child whose card didn't make it in"
  needs no case: in a flat document it is the same paragraphs either way.
  Added over the TS: comment threads and linked copies from the second
  document are carried into the merged file, with their ids renumbered
  (`-b1`) where they clash with the first's; the TS builds the merged doc
  from the first document's attributes only. The UI takes over the window
  (as `enterTakeover` does): top bar with paths and the +/− count, a
  virtualized two-column table (row heights laid out once per width),
  outline rails with level buttons, folds mirrored through headings that
  share a row, the reading-line follow (a jump pauses it 0.4 s and puts the
  row on the reading line), and the merge screen with the format choice.
  `CARDMIRROR_COMPARE="a|b"` opens a comparison at startup (for testing,
  like `CARDMIRROR_FRAME_TIMES`). **Checked** against the TS: 400 random
  line-list pairs with word edits, inserts, deletes and reversals (diff,
  rows and word segments identical) and 120 .docx pairs (extracted lines and
  the merge plan identical in 118; the other 2 hold tables with hyperlinks,
  which the Rust importer turns into paragraphs, a known gap). In the GUI:
  the comparison, a jump, the merge screen, the radio choices, Esc. Speed:
  two 20,000-line documents in about 10 ms (release). **Not verified:**
  saving the merged file through the native save dialog (the merge itself is
  tested in core), and the "file is also open in Compare" notice and the
  narrow stacked layout (not ported).
- **Version history and Recover Previous Version.** `core/src/history.rs`
  ports the desktop store (`doc-history.ts`: the
  `{unixMs}-{hash12}[-trigger].cmir` names, dedup against the newest by
  hash, tmp + rename, age / per-document / total pruning that never drops a
  document's newest version, usage, clear) with a small SHA-256 (no new
  crate), the tier policies of `version-history.ts` (Custom = Extended's
  cadence and retention with the user's MB caps, 0 = no cap) and the row
  digests (`computeSnapshotStats` with the same djb2-over-UTF-16 tag hash,
  `diffSnapshotStats`, `cardsMissingFrom`, `formatDelta`). The store lives
  in the native app's own data folder (`…/cardmirror/history`), not the
  Electron app's, so the two apps keep separate histories. `app/src/history.rs`:
  the throttled snapshot on Save and autosave (serialized and written on a
  thread, before the save's write; errors ignored), Recover Previous
  Version (version rows filled in by a background digest thread and cached
  per snapshot, arrow keys, a read-only preview with its outline, Open a
  copy as a new unsaved tab with no id), and the Settings → Files section
  with the TS's wording. **Doc ids for Word files:** the Rust app only gave
  .cmir files an id; it now mints one on the first save in either format
  and writes / reads it as the `cmirDocId` custom property, as `writeDocId`
  / `readDocId` do (checked both ways against the TS: each reads the
  other's). **Changed:** Save Send / Read / Marked / Starred copies are
  written without the document's id, so opening and saving a copy doesn't
  add versions to the original's history. Not ported: the "close" trigger
  (the Rust close dialog's Save is a manual save) and the shared-session
  branch of Recover Previous Version (collaboration history is group 4).
  **Checked:** store tests (dedup, bad ids, path traversal refused, expiry,
  per-document and global caps keeping the newest, a version bigger than
  the cap kept alone), digest tests against TS-computed hashes, the docx id
  round trip; in the GUI: the first Save minted the id, wrote it into the
  .docx and stored a snapshot; with two older versions seeded, the list,
  digests, deltas, preview, arrow keys and Open a copy (whose click the row
  had been swallowing, fixed by sensing the row before its children).
  **Not verified:** autosave snapshots and pruning in a long real session.
- **Card sharing (group 4, first item).** `app/src/pairing.rs` ports
  `pairing-crypto.ts` (X25519 sealed boxes: ephemeral key → HKDF-SHA256 with
  salt = ephemeral ‖ recipient key and info `cardmirror-pairing-v1` →
  AES-256-GCM; `cmk1.` codes; the routing id = base64url of the first 16
  bytes of SHA-256 of the key; the same `{v:1,d,x}` key file) and the
  mailbox of `pairing-ipc.ts` (gzip `POST /relay/messages` with the
  `InnerPayload`, a catch-up `GET /relay/messages` on every (re)connect,
  the `/relay/stream` server-sent events with a 5-minute catch-up behind
  them, polling every 30 s on a relay without `/stream`, each handled
  message deleted, dedupe by `msgId`, items `rx-<msgId>`). New crates:
  `x25519-dalek`, `hkdf`, `sha2`, `rand_core`, and `flate2` in the app (all
  standard RustCrypto / dalek). `app/src/app/sharing.rs` is the UI: the
  Send pill (recipients, subject, Send custom with ticked contacts or a
  pasted code, Invite into the session as a `room-invite` item, Start
  session), the Receive pill (insert / Alt append / Preview / Archive /
  Delete / Clear / Join), the Inbox window (Inbox and Archive tabs, search
  over subject, sender, label, note and text, arrow keys, editable subject,
  note, Make quick card, Copy, Join), Send to Starred, Send to Recipient,
  Open Inbox and Insert Latest Received (Ctrl+P, Ctrl+Alt+Shift+P checked
  before Print's Ctrl+Alt+P), and the Settings → Collaboration rows
  (enable, display name, code with Copy and Regenerate, recipients with
  star / hidden / remove, add by code, recent senders). The inbox is kept in
  `pairing-inbox.json`. Off by default, as in the TS. **Checked:** unit
  tests (seal/open, wrong key and tampering refused, codes, routing ids,
  subjects, invite parsing); an interop run against the desktop's own
  `pairing-crypto.ts` (its key file loads in Rust with the same code and
  routing id; it opens what Rust sealed and Rust opens what it sealed).
  **End to end (2026-12-02):** a local relay (Postgres + `relay/server.py`)
  with the Rust app under Xvfb and a tsx script standing in for the desktop
  app (`pairing-crypto.ts` keys, sealing and opening, and a real
  `Slice.toJSON()` from the TS schema). A card sent while the app was
  closed arrived through the catch-up GET; one sent while it ran arrived
  over `/relay/stream` within a second; both were deleted from the relay,
  showed as **Receive · 2 · 2 new**, and inserted with tag, cite, underline
  and highlight intact, including a mid-card copy with open edges (it lands
  as its own card, as `insertReceivedItem` inserts `slice.content`).
  Sending back with a subject from the Send pill's ✏: the desktop side
  opened it, and the TS `checkedSliceFromJSON` accepted the Rust slice.
  The Inbox window and the Settings rows were checked in the GUI.
- **Inserting at the cursor no longer splits the card there.** Found in
  that test: `Editor::insert_paras` (received cards, quick cards, Search
  Everything inserts) split the paragraph at the caret, where the TS
  (`insertAtCursorPos` → `nearestValidInsertPos`) snaps to a drop target.
  `Doc::insert_slot` ports it: content led by a heading goes to the
  nearest outline slot for its level (the start of a heading of that level
  or higher, or the end); other multi-paragraph content to the nearer
  paragraph edge around the caret (after a heading); a lone body paragraph
  stays inline. Distances use the positions the ProseMirror document would
  have (cards and analytic units as wrappers), so near-ties break the same
  way. A received card in read mode goes to the end (`append_received`
  lets it through read mode's lock, as the TS does). One deliberate
  difference: in a blank document the one empty line is replaced rather
  than left above the card. **Checked:** 4 unit tests, and the same
  document and 10 caret / content cases run through the real
  `nearestValidInsertPos` (all 10 slots agree); in the GUI a received card
  with the caret mid-card landed after the card. Not ported: the "headings
  go after the current section" setting (`insertHeadingsAfterSection`, off
  by default; `insert_slot` takes `forward` for it). Not changed: the
  `schemaVersion` sent is the Rust crate version (0.1.0), which the
  desktop only shows in its version-mismatch message.
- **Co-editing: the room stream and partners' cursors (group 4, second
  item).** `app/src/collab.rs` now opens `GET /rooms/{id}/stream?sid=`
  (server-sent `hello`, `u` update, `p` presence, `end`), imports updates
  as they arrive, catches up with `GET /updates` on every hello and every
  15 s behind a live stream, and polls every 0.9 s only while the stream is
  down (it used to poll always). Presence follows `collab-cursors.ts`: a
  loro `EphemeralStore` (45 s expiry) whose entry is `{anchor, focus,
  user: {name, color}}` with encoded loro cursors, sent as AES-GCM `0x01`
  frames to `POST /rooms/{id}/presence?from=<sid>`, throttled to one per
  250 ms (trailing edge, identical frames skipped), re-announced every 15 s
  and on every reconnect, deleted on leave (the farewell frame), colors
  `hsl(hue, 70%, 45%)` with `peerColor`'s hue. Name: the Settings →
  Collaboration display name, else "Partner". `core/src/collab.rs`'s
  `BlockIndex` maps paragraphs to Loro containers and ports
  `absolutePositionToCursor` / `cursorToAbsolutePosition`, quirks
  included (a caret after a picture or note anchors at the end of the text
  before it, in both editions). The editor paints each partner's caret,
  name tag (below the caret where the top of the view would cut it) and
  selection tint; the bottom bar shows one dot per person. New setting:
  **Show partner cursors in sessions** (`hide_partner_cursors`, inverted
  so it defaults on like `collabShowCursors`). Lease ads (`0x02`, "AI is
  editing here") are ignored.
  The worker holds one lock across its stream connect (until hello) and
  its catch-up fetches, and its first fetch waits for hello as the
  desktop's does: the bundled relay freezes if a room's stream opens while
  a fetch for that room still holds the row's share lock (its stream
  handler runs a blocking UPDATE on the event loop). That is a relay bug
  hitting any two clients, desktop ones included; it is flagged separately
  and not fixed on this branch; the tests ran against a copy of the relay
  with that handler's database work moved to the threadpool.
  **Checked:** a core test (paragraph count matches `read_doc`, cursors
  round-trip, a caret keeps its character through a partner's edits);
  `examples/cursor_interop.rs` against loro-prosemirror's own conversion
  code and `CursorEphemeralStore` on 17 positions (emoji, both sides of a
  note, an empty paragraph): all agree both ways; a relay test
  (`cursors_travel_between_peers`: selection, name, color, farewell) and
  the existing edit-exchange test, now 2 s instead of waiting on the poll;
  two app windows in one session under Xvfb (carets, tags, tints, dots).
  **Not verified:** a desktop-app window in the same session, the official
  relay.
- **Co-editing: spectators (group 4, third item).** View code
  `cmview1.<room>.<key>` (`encodeViewCode`); the view link adds the room's
  view pass, which the host gets from `POST /rooms` (`viewPass`) and anyone
  else from `GET /rooms/{id}/view-pass` (asked for when the Invite window
  opens). Joining with a view code authenticates with the view pass only
  (minted with own credentials for a pasted code, as in `joinFlow`); the
  tab is `read_only` (typing, paste, comments, reading markers refused),
  the worker sends no updates and no cursors but shows editors' cursors,
  and the handle holds only the view code, so a spectator can't hand out
  edit invites. Editors see "· N watching" from the hello's `watchers` and
  `w` frames. A 409 on first connect ends the join with the refusal's view
  pass and offers **Watch instead**; on a reconnect it retries (our own
  unreaped stream may be the one counted). **Stop watching** / the end of
  the session turn the copy into an ordinary document. Invites: the Send
  pill gets **Spectate**, and both invite kinds now carry
  `roomInviteFloor`'s `minReceiverVersion` (1.0.0 for an edit invite to a
  movable room, 1.16.0 to spectate); they had none. Edit joins now prefer
  own relay credentials over a link's guest pass, as the TS does.
  Presence posts pause while the stream is down (`sendPresence`).
  Also: the room stream now reads with a 1 s timeout so leaving closes the
  connection at once. Before, the stream thread sat in a read until the
  next heartbeat, so a departed client kept its seat (or watcher count)
  for up to 25 s.
  **Checked:** a relay test (`spectators_watch_without_editing`, needs
  `CM_RELAY_SPECTATORS=1`): the third editor in a two-seat room is refused
  with the view pass, the view link joins past the cap, the host counts
  one watcher, the spectator gets the host's edit, its own edit and caret
  never arrive, the count drops on Stop watching. In the GUI: the Invite
  window's view link, joining with it, "· 1 watching", typing refused.
  **Against a stand-in, not the real thing:** the bundled relay has no
  spectators, so these ran against a scratchpad copy with a minimal
  stand-in (view passes accepted as credentials and refused for writes,
  outside the editor cap, `watchers` in hello, `w` frames, the pass in the
  409 body), written from the TS client's expectations. **Not verified:**
  the official relay, a desktop-app spectator or editor in the session.
  Not ported: the home screen's Sessions list (spectator rows, rejoin).
- **Co-editing: comment threads sync (group 4, last item).** Before, the
  `comment_range` marks travelled with the document but the thread content
  didn't, so a partner saw highlighted text with an empty comments panel.
  Ported `collab-comments.ts`'s layout: a `comments` root map in the
  session doc, a nested map per thread keyed by comment id, each comment the
  same JSON object the TS writes (`parentId` null on roots, `resolved` only
  when set); `core::collab::read_threads` is `threadsFromMap` (root first,
  replies by date then id, root-less threads skipped). The TS mirrors each
  plugin mutation; this edition's editor is whole-state, so
  `write_thread_changes` does a three-way diff instead (the threads the UI
  last exchanged with the worker, sent along with each change, vs. now vs.
  the map) with the same outcomes: per-comment sets, deletes of comments
  and whole threads, and a change to a thread the room no longer has
  dropped (delete wins) unless the thread is new. The host seeds the map
  (`seedFromView`), joiners read it, and the worker hands back the room's
  threads after any merge; the UI takes them only when it has no unsent
  comment change. Spectators send none. **Checked:** a core test
  (concurrent replies merge in date order, an edit lands, delete beats a
  late reply, one reply deleted alone), a relay test (seed → joiner, reply
  → host, delete → guest), both directions against the TS layout (a tsx
  script writing and reading the map the way the mirror does: `resolved`,
  an `ai` reply, `parentId` all survive), and two app windows (comment,
  reply, Resolve). **Not verified:** a desktop-app peer live.
- **The comments panel's Done, Resolve and Delete didn't respond.** Found
  in that GUI check, and older than it: a click sense registered over each
  thread's whole frame (to select the thread) sat on top of the buttons
  inside it in egui 0.32's hit-testing. Selecting is now on the thread's
  header line and comment text.
- **Rebindable keys and keyboard macros (group 5, first item).**
  `app/src/keymap_table.rs` is generated from the desktop's
  `ribbon-commands.ts` / `ribbon-groups.ts` (a tsx dump of
  `RIBBON_COMMAND_IDS`, `commandLabelFor`, `DEFAULT_RIBBON_KEYS`,
  `RIBBON_GROUPS`): the 116 commands this edition implements, with the
  desktop's ids, labels, groups and default keys. `app/src/keymap.rs`
  parses ProseMirror key strings, resolves `ribbonKeyOverrides`-style
  overrides (an override replaces the defaults; `[""]` = unbound, the same
  shape on disk), and takes bound key presses from the frame's input
  before anything else sees them, with the text event the press produced
  (Alt+Q's "q", the backtick), as a handled keypress is in the desktop. All
  command keys now go through it: the editor's hard-coded F3–F12, Ctrl+B /
  I / K / U / Z / Y and Ctrl+Alt+D and the app's `consume_shortcut` list
  are gone, so rebinding or unbinding a default takes effect. Editing
  commands act only while the document has the keyboard (a find box or
  comment field keeps its keys); file / view / session commands work from
  anywhere, as before. `exec(id)` runs a command; the Card and Doc menus
  call it too, and menus and Search Everything show the live keys. The
  editor (Settings → Keyboard) follows `keybindings-editor.ts`: capture
  with Esc to cancel, bare modifiers and unmodified letters / digits /
  symbols refused, a captured key taken from whichever command (or macro)
  had it, per-command reset, Restore all defaults, the fork's macOS
  reserved-key warning. Macros follow `keyboard-macros.ts`
  (`{id, key, text, contentJson?}`; a macro beats a command; plain text is
  inserted as is; `contentJson` is inserted like a paste).
  Defaults changed to the desktop's: New Document is now Ctrl+Alt+N (was
  Ctrl+N), Find and Replace also Ctrl+H, Settings Ctrl+,, Mod-F8 Undertag
  (it used to fall through to Cite), Clear (F12) follows the
  strip-highlight setting like the ribbon button (Shift+F12's variant is
  gone; the desktop has none). Kept as this edition's own defaults where the
  desktop has no key: Ctrl+Shift+R Read Mode (the desktop's is an AI
  command this edition lacks), Ctrl+0 zoom reset, Ctrl+Tab next tab.
  **Checked:** 3 unit tests (every default parses, no default key is
  shared, round trips of key strings, override / steal / unbind rules,
  what may be bound); in the GUI: F7 and Ctrl+Z through the table, Settings
  by Ctrl+,, rebinding F4 to Hat (Pocket loses it, the note says so, F4
  makes a hat), a macro on Alt+Q typing its text and nothing else, the
  backtick no longer typed when it runs Send to Speech. **Not verified:**
  macOS (⌘ vs Control, the reserved-key warning), Windows. **Not ported
  yet:** the keyboard map picture and the desktop commands this edition
  doesn't have.
- **Formatted keyboard macros.** `macro-editor-ui.ts` / `macro-content.ts`
  / `macro-preview.ts`: **Format…** opens a dialog with a real editor (the
  document's `Editor`) and the Style / Emphasis-and-marks buttons; while it
  has the keyboard, the key table sends style and mark commands to it
  (`edit_cmd`, shared with the document so both run the same code) and
  nothing else. Saving follows `macroContentFromDoc`: trailing empty
  paragraph dropped, nothing typed = back to an empty plain macro, one
  plain paragraph saved as an inline slice (open 1/1), anything else as
  blocks. Running one: an inline slice goes in like a paste; a closed slice
  splits the paragraph at the caret and goes in whole, which is what
  `replaceSelection` does in the desktop (checked with a tsx run of the
  real schema: mid-body it splits the card around the macro's tag and
  body; ProseMirror also adds an empty-tag card for the tail, which the
  flat model has no need for). The list shows a styled one-line preview
  (marks, highlight, bold headings), lines joined by ¶ (the desktop uses
  ⏎, which the UI font lacks). **Checked:** a unit test of the save / load
  rules; in the GUI: Format…, F7 / F9 / the Highlight button formatting the
  macro (not the document), Ctrl+Enter saving, the preview, Alt+Q splitting
  a body paragraph around a tag + highlighted body.

- **In-round commands (group 5 batch).** Heading jumps port
  `moveToHeadingOfType` (the start of the nearest heading of that kind past
  the cursor); Select / Copy / Delete Current Heading use the cursor's
  container (`container_at`, the `unitRangeAtPos` port), ignoring the
  selection, and Delete takes the whole range (no empty card left; linked
  copies refused). Timer commands follow `timerCommand` (no-op while the
  timer is hidden): Start / Pause, Start Speech Preset 1–3 (load + start; a
  zero preset does nothing), Start Aff / Neg Prep (select + start), Reset,
  and Cycle Timer Preset through the three profiles. The desktop's ids,
  labels, groups and defaults (Alt-A for Select Current Heading; the rest
  unbound). Timer keys work outside the document too. **Checked:** a unit
  test (jumps, Alt+A on a card body, deleting a block's section) and the GUI
  (Alt+2 bound to Preset 2 loaded 6:00 and started it). **Not ported:** the
  timer's beeps (they need an audio library and its system packages on the
  Linux build).
- **Highlighting, the paintbrush, "Highlight underlined text only", Move
  Container (group 5 batch, card cutting).** `named.rs` adds
  `apply_paint` (`applyHighlight` / `applyShading`: same-colour-only toggle,
  repaint on a different colour, the null pen strips, the whitespace-trimmed
  on/off test, the formatting trim, no word expansion) and
  `underlined_pieces` (`restrictToUnderlinedText`: per-word emphasis /
  underline rule, the dash-join pass, the exempt paragraph kinds, `%` and
  currency signs in words, the remove-only fallback, the blank-colour
  eraser). Swatch picks narrow under the filter too. The paintbrush follows
  `color-panel.ts`: F11 / Ctrl+Shift+F11 or the ribbon button on a bare
  cursor arms it (`highlightOrArmPaintbrush`); a stroke is a drag or a
  double/triple-click selection not begun with Shift (the editor reports it
  on release); the app paints it with the toggle, collapses to its end, and
  Esc disarms; the strip key is Alt (Control on macOS); a crosshair stands in
  for the desktop's brush cursor; new commands Toggle Highlight / Background
  Paint Mode. Double-click now uses the desktop's word (apostrophes
  included). Move Container ports `move-container.ts` + `unitRangeAtPos` on
  the flat model (outline items: heading lines, cards with their bodies,
  analytic units, loose paragraphs), Mod-Alt-Up / Down. **Checked:** unit
  tests, and 10 more differential scenarios (23 in all, identical in both
  editions): F11 on/off, repaint, partial fill, trailing space, shading
  toggle, and five underlined-only cases (dash joins, emphasis winning
  within a word, the remove-only fallback, tags whole, the white eraser);
  in the GUI, arming, a stroke painting and collapsing, a stroke on painted
  text removing it, Esc, and a card moving above its neighbour. **Not
  verified:** the strip key (xdotool's Alt didn't reach egui under Xvfb
  without a window manager).
- **F8 / F9 / F10 now follow the desktop app; acronym commands, Remove
  Emphasis, Emphasis + Background.** The Rust edition's F8 and F10 toggled
  (a second press removed the style), applied inside tags and headings, and
  left direct formatting alone; its F9 didn't count emphasis as underline,
  replaced emphasis when adding, kept formatting on toggle-off, and used
  the Underline style in structural paragraphs; its word rule split
  "they're". `core/src/named.rs` ports the desktop's rules
  (`applyBodyMark`, `applyUnderline`, `removeEmphasis`,
  `acronymTargetRanges`, `emphasizeAcronym` / `underlineAcronym` /
  `highlightAcronym`, `applyEmphasisAndShading`, `wordRangeAtCursor`,
  `trimRangesForFormatting`, the strip lists, `NAMED_STYLE_SKIP_BLOCKS`).
  The editor's `toggle_evidence` routes to them, so the keys, the ribbon
  buttons and the macro editor all run them; Ctrl+U is
  `toggleUnderlineTyping`. New commands with the desktop's keys: Remove
  Emphasis (Mod-F10), Emphasize Acronym (Alt-F10), Highlight Acronym
  (Alt-F11), Underline Acronym, Emphasis + Background Color. New settings:
  F9 toggle-off also clears direct formatting (on, as in the desktop) and
  Custom acronym letters (phrase + clicked letters, `sanitizeAcronymPattern`
  rules). **Checked:** 4 unit tests, and 13 scenarios run through the
  desktop's own commands (a tsx script over `ribbon-commands.ts`, gap
  bridging off on both sides) and through the port (`examples/named_check.rs`
  over the same JSON): all 13 identical, among them F10 twice, F9 twice, F9
  in a tag, a caret on "they're", a selection across a tag and its body,
  and the three acronym commands; in the GUI, F10 twice then Ctrl+F10.
  **Not ported:** shadow (Select Similar) ranges, which need multi-range
  selection.
- **A damaged settings file no longer resets every setting.** eframe's
  `get_value` deserializes the whole settings record or nothing: one field
  that didn't parse (a crash mid-write, a file from another version, a
  hand edit) silently put every setting back to its default, keys, macros,
  styles, relay and recipients included. `load_settings` now reads the
  record whole when it can, and otherwise splits its top-level
  `name: value` pieces (string- and bracket-aware) and tests each on its
  own, keeping every piece that reads (a trip through `ron::Value` was
  tried first and rejected: it loses enums and number kinds, so sound
  fields like the reading and colour settings failed). The damaged text is
  kept as `settings-damaged.ron`, and the bottom bar names the fields that
  went back to defaults. **Checked:** a unit test (a mistyped field and a
  bad custom style among good ones), and the real app with a broken
  `relay_token`: the notice named only it, and the display name and custom
  styles were still there after the app saved again.
- **Custom styles (group 5).** `core/src/custom_styles.rs` ports
  `custom-styles-model.ts` (format fields, `sanitizeCustomStyleFormat`,
  `sanitizeCustomStyles`, `parseCustomStylesJson`, the 24 cap, ids) and
  `custom-styles.ts`'s toggle (on = every mark of the style on all the
  selected text; then removal, an attribute mark only when it holds the
  style's value; a caret changes the typing marks). Checked against the
  desktop's own `sanitizeCustomStyles` on six inputs (duplicates, bad ids,
  super + sub, clamped sizes, flat formats, a 40-character name cut): the
  one difference found, dashes trimmed after the 30-character id cut
  instead of before, is fixed. App: a `custom_styles` setting; each style
  is a `custom-style.<id>` command bindable in Settings → Keyboard (its own
  group there and on the keyboard map) and listed in Search Everything as
  **Style: …**; deleting a style drops its keys. The editor (Settings →
  Editing → Custom styles) follows `custom-styles-ui.ts`: a collapsible row
  per style with name, flags, colour, highlight, font, size and a live
  sample; Add style; Edit as JSON with Apply / Cancel and the parse errors.
  Also added: the desktop's **Strikethrough** command (Mod-Shift-X; the
  model already had the mark). **Checked:** 2 unit tests, the tsx
  comparison above, and the GUI (the editor, the JSON view, running the
  style from Search Everything twice: on, then off). **Not ported:** custom
  ribbon buttons (this edition has no ribbon customizing). The JSON view's
  keys come out sorted (`format`, `id`, `name`) where the desktop puts the
  name first.
- **Saved sessions and rejoining (group 4 leftover).** `app/src/sessions.rs`
  ports `collab-persist.ts` / `collab-store.ts` / `rejoin-picker.ts` without a
  home screen: the worker writes a record (room, key, codes, role, the pass
  it used, title, caught-up seq, the version the relay has confirmed) and
  the Loro snapshot to `sessions/<room>.json|.loro` whenever something
  changed, every 2.5 s (10 s past 4 MB), and once more when the app quits.
  Leave / End / a tombstone / a full room deletes it. To resend offline
  edits exactly, queued updates now carry the version they bring the relay
  to, and the record keeps the last confirmed one; `resume()` imports the
  snapshot, catches up from the saved seq and first sends
  `updates(posted_vv)`. Also: the worker no longer advances its catch-up
  seq to the seq of its own posted update (rows before it might not be
  imported yet; the TS advances only from fetched pages). Closing a
  co-edited tab asks Keep session / Leave (End for everyone, Stop watching)
  / Cancel; keeping closes it without the save prompt (the copy is saved),
  leaving goes on to the usual prompt; co-edited tabs no longer hold up
  quitting. The Join dialog (now **Join or rejoin a session…**) lists saved
  sessions (Rejoin; ✕ forgets, a host chooses End for everyone or Just
  forget my copy) and sessions left in the last week (`left.json`; Rejoin
  joins by link). **Checked:** a relay test (keep → the record is there →
  an edit added to the saved copy offline → resume → a fresh guest gets it
  → End deletes the record), and the GUI (host, close with Keep, the list,
  Rejoin). **Not ported:** the home screen itself, opening a session's
  saved file asking to rejoin, the persistence-failure notice.
- **The keyboard map.** `app/src/kbmap.rs` ports `keyboard-map.ts`: the
  same key layout (Mac and PC bottom rows), the layer buttons (and holding
  the real modifiers), `SHORT` cap names for the commands this edition has,
  bound keys tinted with their command, a dot for a key used on another
  layer, a red "!" for a shared key, the "N keys in use · M free" count,
  and the detail line with the "Use this key for" picker (grouped like the
  list; picking takes the key from whoever had it, Nothing unassigns it)
  and the key's other-layer uses. Drawn with egui shapes; arrow glyphs are
  ◀ ⏶ ⏷ ▶ (the UI font lacks ▲ ▼). **Checked** in the GUI: the ctrl and
  base layers, a selected key's other layers, unassigning F2 from the
  picker. **Not verified:** the Mac layout.
- **Carets in centered paragraphs were drawn half a line to the right.**
  Found in that GUI check: epaint 0.32's `Galley::pos_from_cursor` leaves
  out the row's own x, which is negative for centered and right-aligned
  rows (pockets, hats), so the caret, up/down movement's column, picture
  boxes and the Reading-view caret were off there. `caret_rect` adds it;
  clicks were already right (`cursor_from_pos` subtracts it).
- **Card sharing, not done yet.** Not verified: the official relay (it
  needs a Debate Decoded account token), two real desktop machines. Not ported: groups, drag-and-drop, the arrival flash,
  block sender, tags, the version floor check, spectator (`cmview1`)
  invites from this side, the official relay's account token.
- **CI: Linux AppImage.** The installer job failed from 2026-12-01: the
  appimagetool inside linuxdeploy-plugin-appimage's continuous build (which
  cargo-packager always fetches) now refuses an `AppRun` that other users
  can't execute, and cargo-packager 0.11.8 writes it 0764 (0744 after the
  runner's umask). Read in cargo-packager's source: it downloads each tool
  only when its cache lacks it and sets the mode only then, so the workflow
  now puts an executable `AppRun-x86_64` in `~/.cache/.cargo-packager/AppImage`
  first. Verified only by the next CI run.
- **Search Everything.** `core/src/search.rs` ports the matcher and file
  ranking of `file-search.ts` (`matchTier`, `searchFiles`, `isPathExcluded`
  with deeper search folders winning over an exclusion), `tagline-search.ts`
  (`extractTaglines` with `collectCiteText`'s cite rule, `searchTaglines`
  with the newest-file dedup and `+N`, `findTaglineEntry`), and the folder
  walk of `file-index-core.ts` (`.cmir` / `.docx`, no `~$` files, the
  formats choice). `app/src/file_index.rs` is the crawl of
  `tagline-index-core.ts` on one worker thread: list, then taglines newest
  first, cached per path by modified time in `cmir-tagline-index.json`,
  progress published as it goes, the 600,000 cap, a generation counter so a
  changed scope restarts it, and a re-list when the palette opens after a
  minute. `app/src/palette.rs` is the box: blended results (quick cards,
  file cards, commands, settings, files, dropzone, a version row), the
  prefixes `e` / `e q` / `q` / `d` / `c` / `s` / `f` / `/` / `/c` (with
  `e g`, `e a` and `w` answering that they aren't in this edition), 50 rows
  and Show more, Enter / Alt+Enter / Tab / right-click preview, the bar
  kept open and focused after an insert. Commands are a list that calls
  the same methods as the buttons; settings jump to their Settings section
  (`settings_jump` scrolls to the heading). The old Quick Cards window,
  with its tag filter, stays as a command. Settings → Files → File search
  holds the folders, exclusions, formats and the alphabetical tie-break,
  with the index status. **Checked:** tests for the tiers, file ranking,
  exclusions, tagline extraction / dedup and the folder walk; tagline
  extraction against the TS `extractTaglines` on the 120 random .docx
  fixtures: 116 identical, the other 4 have cite runs inside a table in a
  card (TS walks table cells; the Rust model keeps tables as raw XML); in the
  GUI with a small library (an excluded subfolder left out): card search,
  `f`, `c`, `/` browsing into folders, a settings jump, a card inserted with
  its formatting while the box stayed open, the preview. **Found in the GUI
  and fixed:** the query box lost focus as soon as results appeared (egui
  gave it a new id when rows were added above it; it now has a fixed id),
  the window's fixed height cut the list to three rows, and Enter left the
  box unfocused after an insert. **Not ported:** Logos, author search, the
  in-file dive, folder priorities, the windows source. **Not verified:** a
  large real library (indexing time and memory).
- **Disk-change detection.** `app/src/disk.rs` ports the pieces of
  `disk-conflict.ts`, `disk-watch.ts` and `doc-writes.ts` that apply to one
  window: a per-tab baseline (size, modified time, SHA-256 of the bytes)
  taken on open and refreshed by every write, a stat-only poll every 4 s
  (no reads, as in the TS, so an online-only placeholder isn't hydrated by
  a timer), and the save-time check by content (a timestamp touch doesn't
  count). A save onto a changed file keeps both: `conflictedCopyPath`
  naming (`Name (<user>'s conflicted copy YYYY-MM-DD).ext`, ` (2)`…, a copy
  of a copy numbered from the original; the user is the comment author
  unless empty or "You", else the account name, else "user"), and the tab
  moves to the copy. Autosave does the same on its thread and reports back.
  A missing file isn't recreated: Save says so and opens Save As, which now
  opens at `nearestExistingDir`. Clean documents follow a change after a
  1.5 s settle (re-tried every 5 s while read mode or the timer pop-out is
  up; never with unsaved edits, linked copies or a co-editing session; a
  same-bytes change just refreshes the baseline), through a new
  `Editor::reload_from_disk` that keeps the cursor (clamped), the scroll
  and the undo history. The amber pill and its choices follow
  `resolveBadgeClick` (See what changed opens Compare with the disk version
  against the window's, unsaved edits included, through a new
  `CompareUi::compare_docs`; Keep their changes is withheld while hosting a
  session); the conflicted-copy pill offers the original, the comparison
  and the folder. Reload From Disk (Ctrl+R, File menu) asks over unsaved
  edits and reports a failed read as "Reload problem". The setting is
  stored negated (`no_auto_apply_disk`) so its default, on, needs no
  migration. Not ported: the cloud-provider detection and badge (icons,
  drag-out, copy path), returning to the choices after closing a
  comparison, and the TS's per-window ownership (one window here).
  Checked: tests for the copy names, the same / changed / missing check
  (a rewrite with the same bytes counts as the same), relative times; in
  the GUI with a .docx changed by another process: the clean document took
  it within the settle time, an edited one showed the pill and its four
  choices, See what changed opened the comparison, Ctrl+S wrote the
  conflicted copy and moved the tab (the original's bytes unchanged), a
  deleted copy wasn't recreated (message + Save As), Reload From Disk asked
  first and reported the missing file. **Not verified:** a real Dropbox
  folder; autosave's keep-both path in the GUI (covered by the shared
  check, not watched happening).
- **Save As dialog.** `app/src/save_as.rs` ports `save-as-ui.ts` and
  `save-locations-store.ts`: Name (`sanitizeFilename`, including the DOS
  device names), the six modes with their descriptions and counts, Custom
  Save's boxes (freeze and remove exclusive), the remembered folders (five
  unpinned, pinned ones kept and on top, open/closed remembered, all in
  settings instead of localStorage), Format (switching swaps the
  extension), keys 1–6 / Alt+1–6. `isFullSave` decides between the
  document saved under a new name (it adopts the file and gets a fresh id,
  as `forkDocId`) and a copy (written without an id; the document's file,
  dirty state and id unchanged), with the preset prefixes and the Settings
  → Files card-number choices the silent copies use; Marked and Starred
  copies drop comments as the TS dialog's options do (`send_doc` with only
  comments off, since the Rust `marked_doc` / `starred_doc` keep them). A
  folder save of a taken name writes "name (1)" (`numberIfExists`), unless
  it is the document's own file. Ctrl+Shift+S, File → Save As… and the
  first Save of an untitled document open it; the close-confirmation's
  Save keeps the plain file dialog, since that flow needs an answer at
  once. Not ported: the private notes and AI comments boxes (no such
  layers here), the unread-red bake for preset copies. **Found in the GUI
  and fixed:** Alt+digit also typed the digit into the name (the text
  arrived a frame after the key, by when the frame's Alt state was already
  released); modifiers are now read from each key event and the matching
  character is dropped even a frame later. Checked in the GUI: the layout,
  Alt+1/2/3/5 and a bare 6 (the document behind untouched), a Send Doc into
  a remembered folder (`SEND_1AC.docx`, no id), an As-Is into a folder that
  already had `1AC.docx` (`1AC (1).docx`, the tab moved to it, new id), the
  notice with Show in folder. **Not verified:** the system file dialog
  route (no portal in the test container: it returns nothing, and nothing
  is written).
- **Password-protected Word files.** `core/src/decrypt.rs` ports
  `decrypt-docx.ts`: the compound-file reader (FAT / mini-FAT, the header's
  109 DIFAT entries), the Agile descriptor (roxmltree instead of
  fast-xml-parser; any element named `encryptedKey` that carries
  `encryptedKeyValue`), key derivation with the spin count, the verifier
  check before the package decrypt, and the 4096-byte segments. SHA-512 is
  hand-written (FIPS vectors in the tests); AES-CBC uses the `aes` crate,
  already in the lockfile through the app's `aes-gcm`, so no new crate.
  Standard encryption and binary Office files are refused with the TS
  messages (`classify` = `officeEncryption`). The app asks for the password
  in a modal, keeps it open on **Incorrect password.**, and opens the file
  onto its own path (saving writes it unencrypted, as the TS does).
  Checked: the repo's real Word fixture (`agile-encrypted.docx`, password
  "password") decrypts to a .docx whose text is "lol", a wrong password is
  refused, both in a test and in the GUI.
- **Damaged .cmir files.** The TS refuses a .cmir that fails the schema
  check and offers `parseNativeSalvage`'s repaired copy. The Rust reader
  flattens into paragraphs and never fails that way: it leaves out what it
  can't place. That made a quiet data-loss path (the file opened onto its
  own path, and the next save or autosave wrote it back without the left-out
  content), so the reader now records each left-out element with an
  80-character text preview (`Dropped`, like `DroppedNode`), and a file
  with any gets the TS's two-step offer ("… is damaged and can’t be opened
  as-is." → **Repair** → "Repairing removes N damaged elements:" with the
  previews → **Open repaired copy**), opening an unsaved "(repaired)" copy
  with no path. Also from `parseNative`: the empty-file (online-only
  placeholder) message, and refusing a file with no `doc` or no
  `formatVersion` (the Rust reader had defaulted both, so a file missing
  its doc opened empty and could be saved over), with the TS's wording for
  those and for unknown formats, bad JSON and newer versions;
  `dedupeHeadingIds` (and empty ids) on reading. The dormant
  `reading_marker` atom, which the Rust reader had dropped, now reads as the
  red `Marked h:mm` run the TS exporter writes for it. Checked: 121 .cmir
  files written by the TS (the 120 converted fixtures and the desktop
  template) open with nothing left out and no id repaired, so ordinary files
  never see the offer; tests for each message, the drop list, the marker
  and the id repair; in the GUI the offer, the list and the repaired copy
  (original file unchanged). Not ported: the save-time heal tripwire (the
  writer regroups the flat list, so it can't write an invalid tree).
- **Importer fix found by the Compare check:** a paragraph in a legacy
  cite / card style (Cites, Cards, …) that also has an outline level and
  heading formatting is promoted to a tag or heading again, as in the TS
  (legacy cite/body → "paragraph" → `outlineHeadingNode`); it had stayed
  Normal.
- **Rejected:** a separate inline-object list beside the runs (every
  editing op would need to keep two structures in step).

- **Rich copy to other apps.** Every copy now puts the desktop's clipboard
  HTML beside the plain text, so a paste into Word, Google Docs or an email
  keeps the look, and a paste into the desktop app keeps the structure.
  The markup is the schema's own DOM (`toDOM` of every node and mark the
  Rust model holds, `pmd-*` classes, `data-*` attributes, marks nested in
  schema rank with shared outer marks kept open, as `DOMSerializer` does),
  with `freezeStylesInto`'s inline styles from the display settings (light
  palette, `HIGHLIGHT_HEX`, underline thickness, emphasis and pocket boxes,
  never a property the parser reads back). A text selection is cut the way
  `doc.slice` cuts it (at the deepest node both ends share: one paragraph
  gives bare inline content, two paragraphs of one card give the card's
  children, otherwise top-level nodes open at each end's depth) and gets
  `serializeForClipboard`'s `data-pm-slice` header with its context peel;
  command copies (Copy Current Heading, Matching Cite, Create Reference,
  the Dropzone and Inbox) are whole nodes with no header, like
  `serializeRangesForClipboard`. The Rust paste reads this format back
  (`convert_cardmirror`, the schema's `parseDOM` rules), so a copy between
  the editions or between two Rust windows keeps cards, cites, sizes and
  highlighting. On Linux the copy is served by one arboard handle kept for
  the life of the app (dropping it would drop the copy). Checked: 14 copy
  cases (one paragraph, inside a tag, a whole card, everything, across
  cards, a hat into a card, an analytic unit, undertags, command copies,
  two appearance settings) give the same HTML as a desktop `EditorView`
  under jsdom after normalizing `style`; the same HTML through the
  desktop's clipboard parser gives the original slice in 13 of 14 (the
  14th is the desktop parsing its own identical HTML of a whole document
  as open at the start); a Rust round trip test; in the GUI, Select All
  and Copy served `text/html` and text on the X clipboard, and the HTML
  rendered in Chromium as a card file. Not verified: an actual paste into
  Word, or on macOS / Windows (arboard writes CF_HTML / public.html there).
  Not ported: the comment-thread payload the desktop adds to comment
  anchors (the Rust paste drops comment anchors from HTML rather than
  pointing them at threads that aren't there). Rejected: building the HTML
  from the copied paragraphs alone (a selection inside one card pasted as
  a new card in the desktop app).

- **Select Similar Formatting and "select every instance".** The desktop's
  shadow selection (`similar-selection-plugin.ts`): ranges outlined beside
  a bare caret that the format commands act on together. The matcher
  (`similar.rs`) is `computeSimilarMatches` (paragraph type as the schema
  groups it, marks less `font_size`, the effective size from the display's
  run-size resolver, whitespace-only runs matching on marks alone) and
  `computeStyleMatches` (heading / undertag paragraphs, or runs carrying
  cite / underline / emphasis, touching runs merged). The lifecycle
  follows the plugin: a caret runs it doc-wide, a selection becomes the
  scope and the next click inside picks the sample, running it again while
  waiting cancels; a click in a match keeps it, a click elsewhere inside
  the scope re-picks, anything else dismisses, as do Esc and any edit not
  made through the shadow. Format commands run once per range with the
  ranges used as they are (the desktop's `getOperatingRangesForFormatting`
  doesn't trim shadow ranges), folded into one undo step that puts the
  caret back; a same-style heading key over its own outlined headings
  resets indent, size and color (`bulkReapplyStructuralOnShadow`); copy
  with nothing selected copies every match (`serializeRangesForClipboard`'s
  concatenated HTML, text one per line). Right-click on the ribbon style
  buttons selects every instance, with the sticky scope. The style buttons
  and Clear now run through the command table so they reach the shadow.
  Checked: 150 cases (a caret every third character of a rich document,
  a scope, each of the nine styles with and without a scope) give the
  same ranges as the desktop's functions; editor tests for the flows, one
  undo step, the re-press and the copy; in the GUI, Doc → Select Similar
  outlined the highlighted underlined runs in every card and not the
  emphasized ones, F12 cleared their underline in all cards and one Undo
  restored it, right-click Underline outlined every underline, Esc
  dismissed. Fixed on the way: the outlines are drawn over the text
  (highlight backgrounds paint with it and hid them), and the document
  takes the keyboard back after the Doc menu runs it. Not ported: the
  Ctrl/Cmd-drag discontinuous selection. Not verified: toggles (bold,
  F9) decide on/off per range here, while the desktop decides once across
  all ranges. Select Similar's matches share the sample's marks so the two
  agree; over "select every instance" with mixed formatting they can
  differ.

- **Flashcards.** Create Flashcard From Selection, Manage Flashcards and
  the review session (`learn-create-ui.ts`, `learn-manage-ui.ts`,
  `learn-session-ui.ts`), on a port of the store, the scheduler and the
  anchor descriptors (`learn-store.ts`, `learn-scheduler.ts`,
  `learn-anchor.ts`). The library is the desktop's own
  `learn-store.json` in its data folder (next to `quick-cards.json`), so
  both editions share cards and schedules; AI threads, private notes and
  any unknown fields are carried through as they are. Each change re-reads
  the file first and writes temp-then-rename; a file that can't be read is
  set aside (`.unreadable-<ts>`) rather than overwritten, as the desktop's
  owner does. Anchors are computed over the same flattened text (text
  nodes only, an object character plus FNV fingerprint per picture, UTF-16
  units), so a card made in either edition resolves in the other. Creating
  a card stamps the document id into the file on disk without re-saving
  it (`docid.ts`: the `cmirDocId` custom property in a .docx, every other
  part copied raw; the `docId` field in a .cmir, compressed or not), so the
  tab doesn't become unsaved. Opening a file with cards records its path
  (`adoptDocId`). Anchored text shows a blue wash with a bar, drawn over the
  text so highlights don't hide it. The review owns the keyboard while it
  shows (Space, Enter, 1 to 3, Esc never reach the document). Checked:
  against the desktop's functions, 7 anchors built and resolved on the rich
  test document (inside a word, across paragraphs and cards, the whole
  document), a 6-step grading sequence, the queue and due counts; the
  desktop reads a Rust-written store and Rust reads a desktop-written one
  (a private note kept); the desktop reads the Rust-stamped id; tests for
  the scheduler, dates, the store, anchors after edits and the stamp. In
  the GUI: create from a double-clicked word (file stamped, 8 parts kept,
  tab clean), the blue wash, Manage by file, a review graded with Space and
  2 (schedule and log written, nothing typed into the document), Show in
  context from another tab (switched and selected the word). **Link…** on
  an unanchored card (`linkCardToFile`: reads or stamps the file's id,
  registers it, anchors the card to the file with no text) is in, but its
  file dialog wasn't driven in the GUI test. Not ported: custom decks (the store keeps
  them; no UI on either side's manage window), the home screen's review
  breakdown, AI flashcard generation (the user doesn't want the AI tools).
  Not verified: a picture inside an anchor against the desktop (the
  fingerprint follows the desktop's code but no test document had one),
  and both apps writing the store at the same moment (the desktop's main
  process holds its copy in memory and would not see a Rust change until
  it restarts).

- **Shrink and Condense leftovers.** **Shrink to Size With Warnings**
  (Card menu "Shrink to N pt", `shrinkToSizeWithWarning`): per card (the
  one at the cursor, or each a selection reaches; Tag cards only, as the
  desktop's `node(1) === card` check), each run of touched card-body
  paragraphs is merged between the two warning lines (an empty one left
  out), stripped of highlight, underline and emphasis and set to the size;
  a run already between the lines is resized in place. **Shrink All**
  (`shrinkAllText`): Smart Shrink over the selection or the whole
  document. Your own protections (`shrinkCustomProtections`: words or
  regexes, case-insensitive; an invalid regex is skipped and flagged in
  Settings). Condense's **heading handling** (`headingMode`): Strict,
  Respect, Demolish, including Demolish's rebuilt containers (orphan body
  paragraphs become plain ones, rebuilt cards lose their numbering, a table
  in the way stops it). **Condense With Warning and Shrink**
  (`condenseAndShrink`) and **Paste and Destructively Condense**
  (`pasteTextAndCondense`), each one undo step. Checked against the
  desktop's commands on the rich test document: five Shrink to Size cases
  (each re-run at 6 pt), Shrink All, and 42 condense cases (three modes,
  with and without pilcrows, seven selections from one paragraph to across
  several cards); editor tests for the two combined commands; in the GUI,
  Shrink to Size from Search Everything. Not ported: the desktop's custom
  warning delimiter (Rust has the six built-in ones), so no custom markers
  are added to the protections. Not verified: the Card menu row in the GUI
  (the click landed on the Shrink row above it).

- **Background color cue** (`distinguishShading`, on by default): the
  desktop's `data-shading-cue="dots"` CSS, a 4 px grid of 0.65 px dots in
  the fill mixed 11 % toward black (light fills) or 20 % toward white
  (dark ones), drawn only where no highlight covers the shading. Drawn
  after the text, since egui paints run backgrounds with the glyphs. Checked
  in the GUI on a light grey and a navy fill, with a highlighted shaded run
  and a plain highlight left clean. Not verified: the look at other zooms
  next to the desktop's (the dots follow zoom, the desktop's are CSS px).

- **Ctrl/Cmd multi-piece selection** (`word-selection-plugin.ts`'s
  `beginDiscontinuousSelect`, `discontinuousRangeFor`,
  `selectedRangeIndexForUnit`, `setManualShadowSelection`): the pieces are
  the Select Similar shadow drawn in the selection color, so format
  commands and copy already act on them. A click adds the word, a
  triple-click the paragraph, a drag the range (snapped to words after a
  double-click, paragraphs after a triple); a plain click on a picked word
  (its text, not its trailing space) drops that piece; the drag shows its
  range live and the pieces it extends stay put. Difference kept on
  purpose: Ctrl+click on a link still opens it (the desktop opens links
  from a right-click menu, which the Rust edition doesn't have yet).
  Checked: an editor test for adding, the paragraph, removing, the word
  snap, a format command and copy over the pieces; in the GUI, three
  Ctrl+clicks in three cards, F10 on all of them, and a Ctrl+click
  dropping one. Not verified: a Ctrl+drag in the GUI.

- **Comments travel with a copy** (`comment-clipboard.ts`): the
  clipboard HTML puts each comment span's thread on it as JSON
  (`data-pmd-thread`, the desktop's attribute and field names), and the
  in-app clipboard carries the threads too. On paste, `convert_with_threads`
  reads them back and `Doc::adopt_pasted_threads` follows `transformPasted`:
  a thread new to the document joins under its own id; one already there is
  duplicated with every comment id re-minted (parent links re-pointed) and
  the pasted anchors renamed; an anchor whose thread is neither carried nor
  present is dropped (before, a paste from the desktop dropped all comment
  anchors). Checked: a core test for the round trip, a paste into another
  document, a duplicate into the same one and an orphan anchor; the Rust
  comment JSON uses the desktop's field names. Not verified: an actual
  paste between the two apps with a comment (the HTML path was checked
  byte for byte before threads were added; the thread attribute's key order
  differs from the desktop's `JSON.stringify`, which its parser ignores).
  Not ported: the desktop's tombstone (a comment cut and pasted back into
  the same document comes back as a duplicate there too, since the cut
  removes the thread here as the desktop's GC does).

- **Timer beeps** (`timer-audio.ts`, `timerSoundEnabled` /
  `timerSoundVolume`, off by default, 70): a short 880 Hz beep when the
  running countdown crosses an alert point, a double 988 Hz beep at 0:00,
  synthesized like the desktop's Web Audio (sine, 15 ms attack, held to
  120 ms, exponential fade by 180 ms, peak volume² × 0.35). Output is cpal
  on one audio thread that mixes queued tones; when no device opens, beeps
  are skipped quietly. Crossings are checked every frame from the app (not
  the timer panel, so a hidden timer still beeps), repainting every 100 ms
  while it runs with sound on; the stopwatch never beeps. The desktop
  schedules beeps on the audio clock in advance; here they can come up to
  ~100 ms late. Linux now links ALSA: the packaging job installs
  `libasound2-dev`, and the .deb / pacman packages depend on the ALSA
  library. Checked: tests for the tone (pitch from zero crossings, peak,
  silence after 200 ms, the double pulse, the volume curve) and for the
  crossings of a simulated 7 s countdown (5, 3, 1 s, then 0:00). Not
  verified: hearing it (this container has no sound device), the
  packaging change in CI, and the one-sound-across-windows rule (the Rust
  edition has a single window; its popped-out timer is part of it).

- **Turn text after a mark red, and the Reading view's pictures.**
  `markUnreadAfterMarker` (off by default): `Doc::unread_ranges` is
  `computeUnreadDecorations` (per card or analytic unit, every body /
  undertag text run after the first marker, a marker in the tag or cite
  counting); the editor lays those runs out red, and the layout cache keys
  on each paragraph's ranges so moving a marker refreshes the paragraphs it
  affects. `bakesUnreadRedOnSave`: Send, Read and Marked copies saved as
  .docx (from the Save As dialog or the preset commands) get the red as
  real font colour; never Save, As-Is, Custom, Starred or .cmir. The Rust
  writer drops the marker `role`, which the desktop restores on load
  (`normalizeReadingMarkers`) for any red `Marked h:mm`. The paged Reading
  view now draws pictures (in the boxes the layout reserves, per line) and
  spelling squiggles. Checked: a core test (bounded by the card, the cite
  untouched, the bake); in the GUI, a picture on its page in the Reading
  view. Not verified: the red in the GUI and in a saved Send Doc, the
  squiggles in the Reading view, and the walk against the desktop's.

- **Verbatim Flow (Windows).** `flow-port.ts` / `flow-bridge.ts`: the
  seven commands (send by line or as one cell, headings-only versions,
  pull, create, start). The cells follow `selectionCells` (every touched
  paragraph whole; a caret takes its card or analytic unit, else its
  paragraph; headings-only skips card body prose and sends a cite line's
  cite-marked words, `collectCiteText`; whitespace collapsed; one cell
  joins blocks with newlines). The bridge runs the desktop's own
  `verbatim-flow.ps1` (embedded in the binary, written to the app's data
  folder when it changes) as one long-lived hidden Windows PowerShell,
  newline-delimited JSON, one request in flight, 20 s timeout tearing a
  wedged host down, on a background thread polled each frame. "There's
  already text… Overwrite?" re-sends with `force`; a single pulled cell
  that PowerShell turned into a scalar is read back as one; the error
  messages are `flowError`'s. `flowHostOnLaunch` starts the host at launch.
  Off Windows the commands say the integration is Windows-only. Checked:
  a core test for the cells (a card, headings only, one cell, an empty
  paragraph); the Windows code type-checks (`cargo check --target
  x86_64-pc-windows-gnu`). Not verified: any of it against Excel and
  Verbatim Flow (needs Windows with both).
- **Printing** stays with the browser's print dialog: it is the system
  dialog already, and a native one per platform (GTK, AppKit, Win32) would
  add a lot of code for no visible gain.

- **Custom ribbon buttons** (`ribbonCustomButtons`, at most 10): after
  the comment buttons, each runs a command from the key table through the
  same path as its key. The desktop's pick an icon from its icon set; the
  Rust edition has no icon set, so each shows the command's name or a label
  you type (cut to 18 characters; the hover shows the full name and key).
  Settings → Appearance lists them with a command picker, a label, Up and
  Remove. Plugin commands and the `toggle:` / `cycle:` setting commands
  aren't offered (no plugins or setting commands here). Checked in the GUI:
  two buttons from the settings file, the Select Similar one outlining
  matches. Not verified: the settings list in the GUI.

- **Plugins.** The desktop's plugin system (`plugin-registry.ts`,
  `plugin-api.ts`, `plugin-settings.ts`, `plugin-extract.ts`,
  `plugin-source-token.ts`, `plugin-source-range.ts`, `plugin-jump.ts`,
  the install list / read of `plugin-manager.ts` and the cross-app
  `bridge-handshake.ts`). Bundles run in one long-lived QuickJS context
  with a prelude providing `window.__registerCardMirrorPlugin` (with the
  registry's checks: id, API version 1, `<id>.` command ids, labels, a
  `run`, the settings declarations), `activate`, and an API object whose
  calls go to one native dispatcher working on a snapshot of the open
  documents (the focused one first); what they ask for (notices, timer
  actions, jumps, a document id minted on first extraction) is applied
  afterwards, and promise jobs are drained after every call. Storage and
  settings values live in `plugin-storage.json` (the desktop's
  `plugin:<id>` bag shape, settings under `__settings`); setting changes
  reach `settings.onChanged`, timer changes reach `timer.onChanged` (only
  while someone listens; compared at whole seconds). Flow apps come from
  the shared `cardmirror-bridge` folder (identity and session files, a
  `/ping` with the token, a 3 s POST); tokens never reach plugin code.
  Plugins are the desktop's own installs (its `userData/plugins/<id>/`
  folder, manifests checked, newer-app-only ones listed but not loaded) or
  a bundle picked from a file; switched on in Settings → Plugins, which
  also shows load errors and each plugin's settings. Commands appear in
  Search Everything, on keys (the default key when free, or your own) and
  as custom ribbon buttons. Checked: 8 extract / jump cases against the
  desktop's functions (items, decoded tokens, where each token resolves);
  a test running a bundle (registration, a rejected bad id, an async
  command using extract, jump, storage, settings, a notice and the timer;
  stored values); a test reading the bridge folder (a flow app listed as
  not running, an editor entry skipped, the two errors); in the GUI, a
  demo plugin from the install folder in Search Everything reporting the
  card's tag and cite. Not ported: installing from GitHub, the community
  directory and update checks (the desktop app does those; its installs
  appear here), rebinding plugin keys in Settings → Keyboard (overrides in
  the settings file work), and plugin commands in the Ctrl-key map
  picture. Not verified: a real flow app on the bridge, and plugins
  written for the desktop that touch the browser DOM (they can't run here).

- **Voice control.** `vocabulary.ts`, `dictation-text.ts`,
  `splitDictationBreaks` and the recognition service
  (`apps/desktop/src/voice/service.ts`) are in `core/src/voice.rs`, the
  service behind an engine/VAD trait so it runs on a test double; the
  engine (`engine.ts`: Parakeet TDT 0.6B v2 int8, greedy, 4 threads; Silero
  VAD at 0.35 / 0.2 s / 0.1 s / 10 s), the microphone (cpal, box-averaged
  to 16 kHz as `capture.ts` does), the controller, card, calibration and
  model download are in `app/src/voice.rs`, the verbs in app.rs
  (`dispatch.ts`, `landing.ts`). The recognizer is the official
  `sherpa-onnx` crate, statically linked from k2-fsa's prebuilt archives
  (no runtime download of an engine, unlike the desktop, which fetches
  sherpa-onnx-node on first use); the Windows archive is built with the
  static CRT, so `rust/.cargo/config.toml` sets `+crt-static` for the
  msvc targets. Models go in the desktop's `userData/voice-models`
  (`CARDMIRROR_VOICE_DIR` overrides), same files and layout, unpacked with
  the system `tar` as the desktop does. Earcons go through the timer-beep
  audio thread (same tones and gain ramp as `ui.ts`). Settings: microphone
  (by name), auto-sleep, dash style, dictation key, press-to-toggle and
  its silence limit, per-microphone learned spellings and the card's
  position. Not ported: the AI cleanup pass (AI features aren't planned),
  dictation into a focused text box (palette, dialogs) instead of the
  document, the ribbon's Voice buttons (Card menu and Search Everything
  instead), the voice log in the document's plugin state, and utterances
  as single undo steps (each edit is its own step). Checked: 441 cases
  against the desktop's normalizer, matcher (with and without a profile),
  sleep / wake phrases, `learnAliases`, dictation transform for every dash
  style, breaks and context capitals; service tests on a fake engine
  (commands, rejection, sleep, ignored-while-asleep, wake, dictation
  landing at a pause and at release, auto-sleep); landing into an editor
  (punctuation, a paragraph break, the joining space, the underline pen,
  dash style); calibration learning and its report; the downsampler; the
  earcon envelope. With the real models (opt-in ignored tests): the
  model's sample recording fed as a 48 kHz microphone dictates word for
  word, and in command mode is rejected phrase by phrase; espeak-ng
  recordings of the command words fire **undo**, **delete** and **ship**,
  "go to sleep" sleeps, a word said asleep is ignored, "wake up" wakes
  (the robot voice's "glow", "cite", "condense", "chunk" were misheard:
  what calibration is for). In the GUI under Xvfb with a silent ALSA
  input: the card from the Card menu, "loading model…" then "command /
  listening" (this caught a deadlock in the card's drag code). Not
  verified: a real microphone, the Alt+Shift+V and Alt+Shift+Space keys
  in the GUI (Xvfb here delivers no Alt chords to the app, Ctrl+Alt+N
  included; the key specs parse to the right combos in a test), the
  download through the app (the files were fetched by hand), macOS and
  Windows builds of the sherpa link (CI), and the macOS microphone prompt
  (the bundle's Info.plist now carries the desktop's
  `NSMicrophoneUsageDescription`; an app opening the mic without one is
  ended by macOS).

- **Several windows (first part).** The desktop's windows are separate
  `BrowserWindow`s under one main process (`host:spawn-window`,
  `host:move-doc-to-window`, `host:list-windows`); this does the same inside
  one process, as extra egui viewports (`show_viewport_immediate`), rather than
  one process per window, so moving a document is a plain move in memory and
  two processes never race over `app.ron`.
  `app/src/app/windows.rs`: the window being drawn keeps its state in `App`'s
  own fields (`tabs`, `active`, the workspace slots, find bar, link dialog,
  close request) so the ~6,600 lines that read them stay as they were; the
  others wait as `Win`s in `App::others` and are swapped in around their own
  viewport (`swap_win`). The frame was split: `global_tick` runs once per
  frame (timer expiry and beeps, finished background saves, the recovery
  tick), `window_pass` draws one window, and the app's dialogs (Settings,
  Search Everything, Quick Cards, the timer pop-out, voice, plugins …) are
  drawn only in the window that was focused last (`dialog_win`). The speech
  doc is now tracked by tab uid, not index, so it can live in another window
  and **Send to speech** and its Undo find it. Menu: **Open in a new window**
  / **Send to …** on a tab's context menu and a workspace chip's. A move is
  queued and applied after the window's frame is drawn (the first version
  moved mid-frame and panicked in the status bar when the last tab left).
  Closing: each window asks about its own unsaved changes; closing one of
  several only closes it (the confirm's Save / Don't save used to send a raw
  `Close` to the root viewport, which would have quit the app and every other
  window); closing the main one promotes the next window into the root.
  Rejected: a process per window (IPC for every move, a second voice model and
  speller, settings races). Not ported (still listed in the README): New
  Window as a second *live view* of one document (needs an editor shared by
  two windows), Switch Window, Name Window, Arrange Windows, Move / Snap
  Window. **Verified:** in the GUI under Xvfb with real
  `WM_DELETE_WINDOW` events: open in a new window, send to a window (the
  emptied window closes and the other becomes the root), closing a clean
  second window, closing a dirty one (the Save prompt appears in that window
  only; Don't save closes just it), closing the main window with a second one
  open; unit tests for the window label and a new window's defaults. **Not
  verified:** more than two windows, collaborative tabs moved between windows
  (the session worker is keyed by tab, so it should follow, untested),
  Auto-Scroll or Compare's window takeover with several windows, macOS and
  Windows window behavior (CI builds it, nothing ran it), a speech doc moved
  while the timer is running.

- **Switch Window, Name Window, Minimize Window.** `switchWindow` is
  Mod-Tab on the desktop (and on this fork's `main`), so Ctrl+Tab is now
  Switch Window here too; the edition's own Ctrl+Tab "next tab"
  (`cycleDocNext`, an extra with no desktop key) is unbound and joined by
  `cycleDocPrev`, labeled and grouped like the desktop's "Next / Previous
  Document in Slot" (in the workspace they cycle the focused pane, else the
  tabs). Outside the workspace the command opens Search Everything on `w`
  (`runWindowSearch`, `searchWindowSource`): every other window, most
  recently focused first (the app tracks each window's last focus and
  minimized state from its viewport), a row shows the window's saved
  documents joined by " · " else its title without the app suffix, and
  every query word must hit the row or the OS title, so a window you named is
  found by that name. Enter focuses it and restores it if minimized; Ctrl+Tab
  again steps with wrap-around, Ctrl+Shift+Tab back. In the workspace it is
  the focused pane's doc switcher (`DocSwitcherOverlay`): it opens one step
  from the visible document in the pane's stack order, Tab steps, Shift
  reverses, releasing Ctrl commits, Esc cancels (a first version ignored Esc
  because Ctrl is still down when it arrives). Name This Window…: the ribbon's
  right-click menu (`renameWindowPrompt`); the name is the OS title and is
  kept in memory per window like the desktop's main process does (not saved
  with a layout: there are no saved layouts here yet). Minimize Window is
  Mod-m. Not the same as the desktop: the switcher overlay sits in the middle
  of the window rather than over the pane; the window list doesn't mark the
  speech doc's name amber (it shows a "Speech doc" tag); a window's label
  can't show unsaved documents' names (the desktop doesn't either).
  **Verified:** in the GUI under Xvfb: Ctrl+Tab opens the window list and
  lists the other window, Enter picks without a panic, a named window's
  title changes and the name finds the window from the other one, the
  workspace switcher opens on the next document, commits on Ctrl release,
  cancels on Esc and goes back on Ctrl+Shift+Tab; unit tests for the labels,
  the search, window mode, the switcher's stepping and the title rule.
  **Not verified:** Minimize Window and the Enter-to-focus actually raising
  another window (no window manager under Xvfb, so neither can be seen to
  happen; the commands are sent and nothing panics), macOS (where Mod is
  Cmd, so Switch Window is Cmd+Tab, which the OS keeps), a minimized window's
  "Minimized" tag.

- **Move / Snap Window and Arrange Windows.** The geometry is a direct port of
  `window-placement.ts` / `arrange-windows.ts` (`app/src/placement.rs`: the 17
  placements on a 6 x 2 grid with rounded grid lines, the 8-state Win+Arrow
  move table, match tolerance 8, the 60% x 80% fallback restore, speech share
  clamped 10-90, side right by default) and the 23 command ids, labels and
  search words are generated from `window-placement-commands.ts`, plus
  `arrangeWindows`. Its tests are the desktop's own cases (same second-monitor
  work area) and the move table cell for cell. The glue is in `windows.rs`:
  each window's normal-state rectangle, maximized / minimized / full-screen
  and frame size come from its viewport every frame; a placement leaves any
  special state first and the rectangle is applied once the window is out of
  it (window managers ignore a resize before that; 2 s cap), then sent as an
  outer position plus an inner size (outer minus frame). Restore remembers the
  rectangle from before a window was first snapped out of a free position, and
  falls back to the centred 60% x 80% when that is gone. Arrange Windows:
  the speech doc's window, else a window holding a document named like
  "speech" (Verbatim's fallback), on the chosen side; every other window the
  other side, stacked; the invoking window is raised; a toast says so when no
  speech doc was found. New settings: Settings → Workspace has the side and
  share. **Differs from the desktop:** egui reports a window's monitor size but
  not its position or its work area, so the work area is the whole monitor with
  an origin guessed from where the window sits (right for side-by-side
  monitors of one size, wrong otherwise) and a taskbar, dock or menu bar is not
  excluded; Restore's "is the saved rectangle still on a display" check only
  knows the current one; the desktop's three-pane Arrange (slots and widths)
  isn't ported, so with Panes on the command says so. **Verified:** the
  placement unit tests, and in the GUI under Xvfb (no window manager, so
  position and size commands apply directly): Window: Left Half from Search
  Everything put a 1300x900 window at 0,0 as 1350x1000 on a 2700x1000
  screen; then Move Right (Restore, back to 200,50 at 1300x900), Move Right
  (right half), Up (top right), Left (top left), Bottom Middle Sixth
  (900,500 at 900x500) and Restore Window Size (200,50 at 1300x900);
  Arrange Windows with two windows and the speech doc in one put the speech
  window on the right half and the other on the left half. **Not verified:**
  Maximize / unmaximize / full-screen paths and Minimize (nothing under Xvfb
  without a window manager acts on them), anything on a real multi-monitor
  setup, a taskbar or menu bar (macOS and Windows), HiDPI scale factors
  (egui points are used throughout, so it should hold), Arrange with the
  fallback "speech" name and with the side set to Left (the arithmetic is
  unit-tested, the GUI path was not run).

- **Auto-update.** The desktop lets electron-updater read `latest.yml` and
  swap the app in (`mac-swap-update.ts` for macOS); none of that exists for
  the native edition, which ships only as CI artifacts. What is ported is the
  user-facing contract of `main.ts`' flow and `auto-check-schedule.ts`: a silent
  check at launch and at most every 15 minutes while focused (none with an
  update already waiting, none while paused, none in development builds
  unless a feed is set), the chip in the status bar instead of a dialog for
  automatic finds, a dialog with the release notes for a manual one, "latest"
  and error answers on manual checks only, **Check for updates** in Settings
  that works whatever the toggles say, and the week-long pause. Rules
  (`core/src/update.rs`): releases tagged `native-vX.Y.Z` (so the desktop
  app's tags are never offered), drafts skipped, semver order with
  prereleases below their release, the installer picked by OS and CPU (AppImage
  over .deb; a file naming another CPU is out), and a SHA-256 from the
  installer's own `.sha256` or a `SHA256SUMS` file. **Decision: no hash, no
  install.** electron-updater verifies against `latest.yml`'s hash; the
  builds here are unsigned, so a published SHA-256 is the one integrity check
  available. A release without it shows the dialog with a link to the release
  page instead of a Download button. Assets must come over https (plain http
  only to this computer, for tests). **Rejected:** replacing the running app in
  place (a platform-specific swap on three OSes, and the builds are unsigned
  and unnotarized, so macOS would refuse it anyway); it downloads, verifies and
  opens the installer instead. **Verified:** unit tests for the version, asset
  and checksum rules and the schedule; tests against a real local HTTP feed (a
  newer release is found, downloaded with progress, hashed and kept; a wrong
  hash is thrown away and leaves no file; a missing hash, a checksum file that
  doesn't name the installer, and a 404 feed all fail cleanly); and in the GUI
  with a local feed (the chip appeared by itself after launch, the dialog showed
  the notes, Download fetched and verified the installer, Open installer ran
  it, Settings → Updates shows). **Not verified:** against api.github.com (no
  native release exists to find), the .dmg / .exe / .deb launch paths (only
  the AppImage branch ran), the 15-minute repeat and the pause countdown in a
  live session, and behavior behind a proxy that needs a login. **Privacy:**
  each check sends GitHub the IP address and an app-version User-Agent
  (`CardMirror-Native/<version>`), on by default like the desktop's;
  `PRIVACY.md` describes the desktop app's checks only.

- **Installing plugins from GitHub.** Ports `plugin-manager.ts` (the install,
  update and uninstall half) and the Install / Browse / Check for updates rows
  of `plugins-settings-ui.ts`. Rules in `core/src/plugin_install.rs` with the
  desktop's own test cases (repo refs, version order with prereleases,
  manifest validation and Windows device names, the id-hijack check, the
  allowlist and directory shapes); network and dialogs in
  `app/src/plugin_install.rs`. **Security model kept as is:** plugins are
  full-trust code, so the installer fetches only from the curated allowlist
  (the relay's `/plugin-allowlist`, which replaces the baked list so a repo can
  be revoked; cached beside the plugins folder when it answers; the baked
  `shreerammodi/ebb` + `bluecheeseburger/policy-flow` when neither is available;
  an empty or malformed answer is a failed fetch, not "block everything"; the
  fork's own plugin always added), the check runs before GitHub is asked, and
  Browse is filtered through the same list. **Two-phase install:** the lookup
  validates and stages the release in memory (5 MiB cap per asset, https only,
  manifest checked, `minAppVersion` honored, an installed plugin from another
  repo blocks the id); the consent dialog shows the repo the code was really
  fetched from, which a manifest can't spoof; only consent writes (each file
  through a temp file and rename). The desktop wrote first and asked after,
  so declining a reinstall deleted the working version; this never did.
  Updates: **Check for updates** compares the release's manifest with the
  installed one; its "Update to vX?" confirm is the consent (as on the
  desktop), then lookup and write. Installs go to the desktop's plugins folder
  and stamp `repo` into the manifest, so each app sees the other's. **Not
  ported:** the console flag that unlocks community (any-repo) installs, which
  is a hidden developer switch with no equivalent here (Load a plugin bundle
  from a file stays as the escape hatch), and the automatic hourly plugin update
  checks (`plugin-update-check.ts`), which apply code updates without asking.
  The shared relay URL is the Settings → Collaboration one. **Verified:** the
  desktop's cases ported, plus tests against a local fake GitHub API and relay
  (an allowlisted release is staged and written only on commit; an off-list
  repo is refused before GitHub is asked; the relay away falls back to the
  cache, then the baked list; a missing asset, an asset over 5 MiB, bad JSON, a
  wrong apiVersion, a `minAppVersion` above the app and an id owned by another
  repo are each refused and leave the installed plugin untouched; update checks;
  Browse filtering); and in the GUI against the same fakes (consent shows the
  author and repo, Cancel writes nothing, Install by `owner/repo` and by URL,
  "up to date", an update to 1.3.0 replaces the files, Browse hides an off-list
  repo and marks an installed one, Uninstall removes the folder). **Not
  verified:** against api.github.com or the real relay (the relay's allowlist and
  directory shapes come from the desktop code and tests), a plugin actually
  loading after install (the Demo bundle registered nothing), and
  Windows/macOS paths.

- **Custom flashcard decks and the review breakdown.** The finding first:
  the desktop app has no UI that creates, renames, deletes or fills a custom
  deck. `createDeck` / `renameDeck` / `deleteDeck` / `setDeckMembership` exist
  on the store (and in the `LearnMutation` list) but nothing outside the store
  calls them, and `learn-manage-ui.ts` says "Decks are a later increment".
  What a deck is on the desktop is data in the shared `learn-store.json`, a
  review scope (`{ kind: 'deck' }`), and a row in the Home screen's review
  breakdown. So that is what is ported, not a deck editor (nothing to be a
  one-to-one replica of); a deck editor would be a new feature for the
  desktop first. The store side was already ported (typed `decks`, the four
  operations, `Scope::Deck` counts and queue); it had no tests, so it has
  them now (counts, membership idempotence, a deleted card leaving its decks,
  surviving a round trip). New in core: `review_breakdown` (`renderLearn`:
  every file in the registry's order then every deck, only those with cards
  due, a stable sort by due count, most first) and `strip_known_ext`
  (`stripKnownExt`). In the app the breakdown sits at the top of the
  Flashcards window, as there is no Home screen: **Review all due (N)** (or
  "Review all" with "All caught up · M total", or disabled with "No flashcards
  yet — select text in a document and choose Create Flashcard." and Import
  still live), then one button per row, each starting that scope's session
  titled "Review — <name without .docx / .cmir>". The old toolbar's duplicate
  **Review all due** moved into it. **Verified:** the core tests, and in the GUI
  with a store holding two files, an unanchored card and a deck (the rows read
  `4 Impact cards`, `3 Case`, `1 Neg`; the deck's session shows "4 left";
  an empty store shows the disabled state). **Not verified:** a store written
  by the desktop app with real decks (none could be made, see above), "All
  caught up" in the GUI, and rows for a very long list of files (the buttons
  wrap).

- **Home screen, last workspace, recent files and workspaces.** Ports
  `home-screen.ts`, `recents-store.ts`, `recent-workspaces-store.ts` and
  `workspace-store.ts`. The rules are `core/src/home.rs` (21 tests that follow
  the desktop's `workspace-store.test.ts`: the fold into the last workspace,
  an automatic snapshot cleared by a session that closed everything but a
  pinned one kept, a session that never held a document leaving the snapshot
  alone, windows kept apart and oldest first, de-duplication by path, slots and
  names, closed windows joining the last workspace only within three minutes of
  the end of the session and never listed twice, Save Workspace never including
  a closed window, the 30-day and 120-document caps, the setting off). Recents:
  ten files, five workspaces of two or more documents, a workspace's id the
  sorted paths. **Differs on purpose:** the desktop kept each window's record
  under its own localStorage key because windows were separate renderers; one
  process owns one `home.json` here and writes it as windows change (about once
  a second, only when something changed), so a crash still leaves a record, and
  the previous session's record is folded at launch (`rolloverLastWorkspace`).
  "Mode" (panes or windows) is the app-wide Panes setting, as it is on the
  desktop. A window here holds tabs, so a saved window reopens as one window
  with its tabs (the desktop's one-document windows each got their own); a
  recent workspace is any window closed with two or more saved documents.
  Reopening skips documents open anywhere, counts missing files, uses this
  window while it holds only a blank document and otherwise a new one named
  as before. The screen: the primary tiles (1–3), Last workspace and Saved
  layout (with per-window ticks that start all ticked for each new snapshot),
  Recent (files and workspaces interleaved newest first), Sessions (the saved
  sessions, with the host's "End for everyone / Just forget my copy" choice),
  then Clean, Quick Cards, Learn (the review breakdown from the last round) and
  Settings, keys 1–8 in that order and only when nothing else has the keyboard.
  It goes away when the window's tabs change behind it (something opened, the
  document recovered). **Not ported:** the Bulk convert and Compress tiles (the
  commands don't exist here), the receive pill dock on the screen (card
  sharing's pills stay in the status bar), and the update chip is the status
  bar's (shown at the top). **Verified:** the core tests, and in the GUI: it
  appears at launch; key 1 uses the blank starter; closing two windows
  gracefully and relaunching offers both under Last workspace with their
  documents; Open 2 windows reopens one in this window and one in a new window;
  Save Current Layout writes a Saved layout that shows under Last workspace;
  Go to Home Screen over a document shows Back to document and Esc returns.
  **Not verified:** a crash (the live record is written continuously, but the
  fold after a kill wasn't run), reopening into panes with saved slots, a
  recent-workspace click, the Sessions rows with a real saved session, Forget
  and Clear in the GUI, and macOS/Windows.

- **New Window: a second live view of one document.** The desktop's
  `newWindow` hands the document to a background host (`remote-window.ts`) that
  both windows edit through. Here both windows are in one process, so each view
  is its own tab with its own editor, and `app/src/app/linked.rs` brings them
  in line once a frame: the view that changed hands a copy of its document (and
  its saved state: dirty flag, path, name, format) to the others
  (`Editor::follow`: the cursor keeps its place clamped, the undo history goes
  because it describes a document that has since changed elsewhere). Rejected:
  one editor shared between windows (every one of the ~10,000 lines that read
  `tabs[i].editor` would change), and merging two simultaneous edits (the
  desktop's host merges; here two views edited in the very same frame resolve
  to the one edited more, which a person typing in one window at a time never
  hits; collaboration and dictation are the real ways to get there). Saving
  safety: only the first view (lowest tab id) autosaves, keeps a recovery copy
  and polls the file, so two views never race over one file; when it closes the
  next becomes the first. A view closing with unsaved changes while another
  window holds the document asks nothing (nothing is lost), and neither does
  a window close; the last view asks as before. A document in a co-editing
  session can't be viewed twice ("New Window is not available for a document in
  a co-editing session yet", the desktop's words) and a group that gains a
  session or shrinks to one view is dissolved. **Cost:** a copy of the document
  per edit, per extra view (only while views exist); on the 15,001-paragraph
  benchmark file that is a few milliseconds, not measured here. **Verified:**
  six unit tests (edits both ways, saved state and a new name following, the
  first view writing, groups staying apart, a lone view unlinking, the
  both-edited frame), and in the GUI with two real windows: typing at the top
  of either showed in the other with the outline following, the • appeared in
  both and Ctrl+S in the second cleared it in the first and wrote the merged
  text to the file, and closing the dirty second window asked nothing and left
  the first dirty with the edit. **Not verified:** a very large document,
  dictation or a plugin editing in the background, Reload From Disk and
  Compare with linked views, moving a linked tab to the other window, and the
  Home screen's record with two views of one file (the second is a second
  entry for the same path, which de-duplicates on its fold).

- **Fix: switching the theme blanked the document text.** egui rebuilds its
  glyph atlas when the theme changes (its text-alpha curve differs), when the
  scale changes and when the atlas passes 80% full; every layout the editor
  had cached then pointed into the old atlas and drew nothing (boxes,
  underlines and highlights still showed; launching already in dark was fine).
  The editor now keeps a probe layout in egui's cache and, when that layout is
  replaced, lays everything out again. Keying on the theme did not work: egui
  rebuilds one frame after the switch. **Verified:** light to dark to light in
  the GUI. **Not verified:** the atlas-nearly-full path (it needs a document
  with very many distinct glyphs).
- **Preview Received Card, Invite Starred Partner.** Preview opens the Inbox on the newest non-archived, non-blocked card without inserting it. Invite Starred sends the room-invite (edit code) to the starred recipient or every member of the starred group, refusing with the desktop's messages when there is no session, sharing is off or nothing is starred. **Not verified:** in the GUI or against a relay.
- **Card numbering indent.** Display-only, like the desktop: a number indents 1.6 em, a letter 3.2 em, on the tag line only or on the whole card, each by its own setting (off by default). Lives in `Editor::num_indent`, recomputed each layout pass and part of the layout cache check. **Not verified:** in the GUI (the demo file has no numbered cards); the em is the body size, where the desktop's is the card element's.
- **Read mode takes no room for hidden paragraphs; outline fold glyph fix.** A body or undertag paragraph with nothing read aloud now has zero height in read mode (hit-testing takes the last paragraph at a shared top), so a card shows as tag, cite, highlights without gaps. This is the closest thing to the desktop's fused flow without moving text between paragraphs. Also fixed a bug in the outline fold toggle I shipped earlier: it was a Button placed by `ui.put`, which made the outline panel grow to about 1000 px on every start; it is now a hand-drawn glyph with a click zone. **Verified:** in the GUI (narrow panel, fold, read mode).
- **Insert Live View, Open Archive, Chrome Scale steps.** `insertSelfLiveZone` reuses the linked-copy picker with the live flag the core already had, so the section is mirrored read-only. `openArchive` opens the inbox window on its Archive tab. Chrome Scale Up / Down / Reset move the scale by 10 points between 50 and 300. **Not verified:** in the GUI.
- **Palette lists every command; Keyboard Shortcuts; Memory and CPU Use.** Search Everything's command source was a hand-kept list of about 100; it now adds every key-table command after them (so Insert Table, Open Picker, New Speech Document and so on are reachable without a key). Keyboard Shortcuts is a filterable read-only list of each command with its current keys. Memory and CPU Use reads this process through `sysinfo` (a new dependency) once a second while open and lists the open documents; the desktop shows one row per window process, but windows here share one process, which the window says. **Verified:** in the GUI (palette to Memory and CPU Use, palette to New Speech Document through to the new tab). **Not verified:** the Shortcuts window in the GUI. Also fixed: the speech name box didn't submit on Enter.
- **Speech document commands.** `core::speechname` ports the desktop's filename templating (`{speech}`, `{date:FMT}` with the day.js-style tokens, `[literals]`, unknown fields left as typed, path-safe sanitizing including DOS device names). New Speech Document asks "Which speech?", names the doc, makes a pocket heading from the name (unless turned off), saves into the folder when set (a taken name becomes `name (1)`), and marks it the speech doc. Select Speech Document lists the open tabs; Mark Active Doc toggles the tab. **Not verified:** the dialogs in the GUI (3 core tests cover the naming). **Not done:** the desktop's default-text-style setting for the blank first line (it is an empty body paragraph).
- **Outline search and collapse; a Chrome Scale fix.** Each heading with children gets a +/− toggle (double-click also folds); folds are kept by paragraph index and reset when the tab or paragraph count changes. The 🔍 box filters headings by title (flat, case-insensitive). **Not done:** the desktop's search level picker, hide-non-matching toggle and search-in-card-text option. Also fixed: settings saved before Chrome Scale existed loaded it as 0 and the whole window drew at 50%, so 0 now means 100. Verified in the GUI (fold, search). **Morph Mode** is left unported on purpose: it is a Sensel Morph hardware prototype that can't be tested here.
- **Tables: insert and edit through a window.** Tables stay `Kind::Raw` paragraphs with a `table` grid of cell text. `insertTable` adds a 3x3 grid (as on the desktop) and opens the Table window: one text box per cell, row / column buttons acting on the last-focused cell; the row and column commands from the palette act on the open window's cell, or on the last row / column (first for "before") when it's closed. Deleting the only row or column deletes the table. Edits go straight into the document with one Undo snapshot per session. An edited table drops its original XML / JSON, so saves rebuild it from the text (formatting inside cells is lost; the window says so). **Rejected for now:** in-place cell editing in the editor (the editor's positions are tied to one paragraph per block) and merge / split (the grid has no spans, the commands say so). **Not verified:** in the GUI; one test covers insert, edit, save and reload.
- **Picker commands.** `openHighlightPicker`, `openShadingPicker`, `openFontColorPicker`, `openFontSizePicker` open one small window (egui can't open a ribbon drop-down from a command) with the same swatches and the desktop's size presets; picking applies and closes it, Esc or the X dismisses. `applyFontColor` re-applies the remembered font color; `set_font_size` sets an exact size. **Not verified:** in the GUI. **Not done:** the Doc / Card / Table tools menu open commands (Card and Doc done below; Table menu is the Edit Table window).

- **Automatic plugin update checks.** Port of `plugin-update-check.ts`: same schedule and gates as the app check (focused, enabled, not paused; first check then every 15 min, none while one is waiting), one plugin at a time through the existing `check_update`, a chip "N plugin updates available", and a confirm listing `name: vX → vY` whose "Update all" runs the same inspect → commit as a row's update. Plugins reload straight away (the desktop restarts to load them). **Verified:** builds. **Not verified:** against a real plugin release (no plugin installed from GitHub here).

- **Dragging selected text.** Pressing inside a selection and dragging now carries the text instead of starting a new selection (the desktop gets this from ProseMirror's native drag). The editor copies the selection at drag start and, on release, hands it to the app, which finds the pane under the pointer: same document = move (the original is deleted first and the drop position shifted to match), another pane = insert there and remove the original, Ctrl/Cmd at release = copy. Comments travel with the text. **Verified:** in the GUI with two panes (cross-pane move, in-document move to a later paragraph). **Not verified:** dropping across windows; **Not done:** a drop caret while dragging, dragging out of a read-only document as a copy, undo as one step across two documents (each document gets its own undo step).

- **Wide-scroll layout.** With three documents in three panes and **Settings → Workspace → Compact / Wide-scroll** set to Wide-scroll, two panes are full width and the third shows as a sliver (about 48 px) at an edge; focusing a pane (clicking its sliver) slides the row. The desktop's CSS scroll-snap row is approximated by a two-position slide, not free scrolling. **Verified:** in the GUI with three files (sliver, click-to-slide). **Not done:** free horizontal scrolling.

- **Rejoin on open.** Port of `checkSessionRejoinForOpenedDoc`: the app keeps a `docids.map` (room → the document's id) beside the saved sessions, written once per live session; opening a file whose id matches a saved, not-live session offers Rejoin (also Esc) or Leave (deletes the saved copy). Rejoin opens the saved session copy and closes the tab just opened from disk, so the rejoined tab has no file path (the desktop binds the session into the opened doc). Sessions saved before this version have no id mapping and won't be offered. **Verified:** a unit test of the mapping; builds. **Not verified:** the dialog in the GUI, or against a live relay.

- **"On close" snapshot: nothing to port.** Searched the desktop for any caller passing the `close` trigger: only `manual` (save) and `auto` (autosave) are ever written; `close` exists as a recognised filename tag and label, which the Rust edition already reads and shows. Removed from the not-ported list.

- **Compare, narrow layout.** Mirrors the desktop's `max-width: 900px` rule: outlines hidden, rows stacked left over right, each cell keeping its colour. Row heights are re-measured when the mode flips. **Verified:** builds, existing tests. **Not verified:** in the GUI at a narrow width.

- **Cloud badge.** New core `cloud` (port of `cloud-roots.ts`): by path prefix against Dropbox's `info.json` roots, `~/Dropbox`, macOS CloudStorage mounts and iCloud, `OneDrive*` variables, Windows `X:\\My Drive`, `~/Google Drive`; symlinks resolved first (and Windows' `\\?\\` prefix stripped); looked up once per path. A chip beside Autosave; click reveals the file. **Verified:** a unit test over mac and Windows paths; in the GUI with a file under `~/Dropbox`. **Not done:** the desktop's polling for changes made on another machine (the existing on-disk change check still runs), the amber/kept-copy states on this chip (they have their own pill).

- **Folder priorities.** `folder_priority` and `search_files_by_priority` port `folderPriorityFor` / `searchFilesByPriority` (highest first, then match tier, then preferred before normal, then recency or name; empty query lists highest, preferred, normal). Kept out of the index scope so changing them doesn't re-read files. **Verified:** a unit test. **Not verified:** in the GUI.

- **Tab dive.** Tab on a file row (or a file under `/`) reads it and searches inside: empty query = the outline (headings at or below the setting's depth start folded; right-click folds, `+`/`−` show state), typing = ranked blocks/tags (a tag also matches its cite; Cites adds a row per cite). Enter inserts the section or card and the bar stays open; Esc goes back to the file list with the query restored. Settings → Files: kinds and depth. **Verified:** in the GUI against a folder with the demo file (outline, search, folding). **Not done:** keyboard folding, the desktop's pinned-file warm cache, drilling from a card row.

- **Author search (`e a <name>`).** New core `authorsearch` (a port of `author-search.ts`): `authors_from_cite`, `parse_author_query` (optional year), attack words, `search_authors` over the tagline index. The tagline record now also keeps each card's authors and every heading (level, text, card ordinal), so the cache version went 1 → 2 and old caches re-read in the background. Rows: **BY** (insert the card), **RESP** (heading with an attack word, shown with the word) and **NAMES** (heading naming them); Enter on a heading inserts its whole section (the card, for a tag); Tab opens its file. Attack words are **Settings → Files**. The desktop's look-behind regexes are hand-scanned here (same boundaries: letter-free before, possessive after). **Verified:** 6 unit tests (cites, queries, attack words, name boundaries, extraction, the three lists). **Not verified:** in the GUI against a real indexed folder. **Not done:** Logos search (`e g`, online service).

- **Open Card / Doc Tools Menu.** `openCardToolsMenu` and `openDocToolsMenu` remember the menu button ids and call `Popup::open_id` on the next frame. **Verified:** builds. **Not verified:** in the GUI.
- **Find ordering, Find Without Category Grouping, Chrome Scale.** Find was flat; the desktop's default is categorized (heading, tag, analytic, undertag, cite with cite-marked text first, other), each walking from the cursor to the end then wrapping. `set_find` now sorts that way; `openFindByProximity` (Alt-F) sorts by document order from the cursor. **Rejected:** the category-order setting UI (default order only). Chrome Scale is `ctx.set_zoom_factor` from a 50 to 300% slider, so it scales everything, as `webFrame.setZoomFactor` does. **Not verified:** Chrome Scale and Alt-F in the GUI (Alt-F may collide with a window-manager menu key on Linux); one new app test covers the ordering.
- **Convert Cards to Read Mode.** `core::readmode::convert_cards` rewrites each selected card (Tag start; analytic units skipped, as on the desktop) from `hidden_runs`: tag loses pictures; cites and undertags keep their own paragraph with audible text only; body paragraphs flow into one (or stay separate with the new Read mode: preserve paragraph integrity setting). Whitespace collapses to one space and a hidden stretch between kept ones leaves an unmarked space, like `AudibleInlineBuilder`. **Not verified:** in the GUI (core test only); tables inside a card are dropped instead of contributing their cell text.
- **Read mode hides what isn't read aloud (hide-only).** `core::readmode::hidden_runs` ports the keep rules from `read-mode-rules.ts` and `read-mode-plugin.ts`: headings, tags, analytics and tables whole; cite paragraphs keep cite-marked and highlighted runs; bodies keep highlights; bold-cite adds bold runs; Keep entire cite shows a cite whole once anything in it is kept; Show undertags shows undertags whole; Show background keeps shaded text; reading markers stay. White/none highlights don't count. The four settings are under Settings and replace the invented "dim" setting. Hidden text stays in the galley as one char each, size 0.1 and transparent, so every position mapping (caret, selection, find) is untouched and the document is never changed. **Rejected:** displaying a derived document (editor positions are tied to real paragraphs; too risky for data). **Not verified / not done:** fusing a card's body paragraphs into one flow (hidden paragraphs leave a hairline gap), Paragraph integrity (nothing to do without the fusing), Convert Cards to Read Mode, read-mode copy, and the emphasis-border rule. Verified: 3 new core tests; GUI check on a demo file (only cites and highlights show).

- **Second audit of the port, slot commands and small commands.** I
  diffed the desktop's command list (`ribbon-commands.ts`, 247 ids) against
  this edition's (keymap table, extra rows and the app's own dispatcher).
  About 70 ids were missing. This pass ports the ones that are plain logic:
  `focusSlot1-3`, `sendDocToSlot1-3`, `toggleSlotExpand`, `hideSlot`,
  `revealAllSlots` (same rules as the shell: hiding refuses when no other pane
  shows, a hidden slot comes back when focused, expand moves to the focused
  slot), `flipQuoteDirection` (a plain character toggle, selection only, so
  twice is a no-op), `adjustFontSizeUp/Down` (each run from its own effective
  size via `Display::run_pt`, clamped 1 to 409 pt, a caret changes what is
  typed next), `setNavDepth1-4`, `wordCountSelection`, `toggleAutosave`,
  `toggleParagraphIntegrity`, `cycleTheme` (light and dark only: there is no
  "system" step here), `openContainingFolder`, `openJournalsFolder`. Slot
  hiding and expansion are per window (they swap with the rest of a window's
  state). **Found, not ported, and listed in the README:** real tables,
  Morph Mode, Find Without Category Grouping, the outline's multi-select and
  context menu, Alphabetize, the AI commands (not planned), the UI tour, the
  performance and shortcut screens, and **read mode itself**: the desktop
  hides everything that is not read aloud and fuses a card's paragraphs into
  one flow, with five settings (keep entire cite, bold as cite, show
  undertags, show background, paragraph integrity); this edition only dims
  unhighlighted text (its own setting). The core already has the desktop's
  keep rules for Read Doc (`export::read_doc`), but showing them in the editor
  needs a view whose positions map back to the real document, and I did not
  want to risk saving a derived document, so it is left for a deliberate pass.
  **Outline multi-select (same pass):** Ctrl-click toggles, Shift-click takes
  the shown headings at the clicked level between the anchor and the click;
  Cut / Copy / Delete heading and contents (outermost sections only, one undo
  step, a section holding a linked copy is not deleted) and Alphabetize
  (`alphabetizeSlots`: sorted by heading text with `Intl.Collator(numeric,
  base)`-style ordering, written back into the selected sections' own slots).
  **Differs:** the desktop's drag-select and the Doc / Card submenus and read
  times in that menu are not here. **Verified in the GUI:** three Ctrl-clicked
  headings, the menu counting "3 headings", Delete removing them, Undo
  restoring them, and Alphabetize putting "Card 2" before "Card 10".
  **Verified:** 155 core tests (three new: the quote flip, the per-kind
  mark mapping and alphabetize) and 102 app tests; the whole workspace compiles. **Not
  verified:** any of these commands in the GUI (no click-test of the slot
  commands, Ctrl+1/2/3 against other bindings, or the font size on a real
  card).
- **Card sharing: groups, blocked senders, inbox tags, the arrival flash and
  drag-to-send.** Ports `PairingGroup` / `sanitizePairingGroups`,
  `resolveStarredTarget`, `filterBlockedItems`, the recent-senders ledger,
  `cleanInboxTag(s)` / `allTags` and the tag filter (rules in
  `core/src/sharing.rs`, 7 tests), and the screens in `app/src/app/sharing.rs`.
  All of it is client-side over the existing mailbox, so nothing changes on
  the relay or the wire except that a group send puts the group's name in the
  sealed payload as `via` (the field the receiver already read). **Groups:** a
  group needs a label (80 characters), a unique id and members that are known
  recipients, once each; a send reaches its reachable members in the group's
  order; one star across recipients and groups (`pairingStarred`), cleared
  when its target goes; removing a recipient takes it out of every group. A
  group is not sanitized while you type in its name (an empty label would make
  it vanish mid-edit); that happens at startup. **Blocking:** codes compared
  after trimming and removing spaces; an unsigned message is never matched by a
  blank entry; blocked messages stay in the saved inbox (so unblocking brings
  them back) and are left out of the pill's count, the unread number, the
  popup, the Inbox, Ctrl+P and the flash. The recent-senders ledger (ten,
  newest first, newest name wins) is filled as items arrive and from the inbox
  at start, so someone whose invitation was consumed can still be blocked. The
  desktop keeps it in localStorage; it is in the settings file here. **Tags:**
  40 characters, 30 per message, one of each ignoring case; an inbox-wide tag
  list; the filter needs at least one ticked tag; search looks in tags.
  **Flash:** once is a 0.7 s green fill, repeat re-pulses every 10 s while
  something is unread and the pill is closed. **Drag-to-send:** the outline
  already carries a (tab, heading) payload for moving sections; while one is
  in flight the Send list opens and its rows take the drop (a section is the
  heading's whole section, labelled like a dropzone item). **Differs:** the
  desktop's drop targets are on the expanding pill itself and also take cards
  dragged from the editor body; here only outline headings can be dragged,
  and the unread count comes from the existing read flag (the desktop marks
  everything read when the pill opens). **Verified:** the core tests, and in
  the GUI with a seeded inbox: groups and recipients added from the Settings
  editors and kept across a restart; the Send list's Groups section with the
  starred group; "Bo · Team" and tags in the Receive popup and Inbox; blocking
  Bo from Recent senders dropped the pill to "Receive · 1" and moved him to
  Blocked senders; the tag pop-up created tags by click and by Enter (saved to
  the inbox file); dragging a heading opened the Send list and the drop sent
  to Ann (the sandbox has no relay, so it reported "Couldn't reach Ann").
  **Not verified:** a send reaching a group's members through a real relay,
  the arrival flash (it needs a card to arrive), the Tags filter menu in the
  GUI, unblocking, and starring a group then using Send to Starred.

**Verified:** 188 core tests and 102 app tests (also voice control against the desktop vocabulary and dictation text and with the real recognizer, plugins against the desktop extract / jump, Verbatim Flow cells, the unread-after-marker red, timer beeps, comments travelling with a copy, the Ctrl/Cmd multi-piece selection, Shrink to Size, Shrink All and the condense heading modes against the desktop, flashcards against the desktop store, scheduler and anchors, Select Similar against the desktop matcher, rich copy against the desktop serializer, custom styles, saved sessions resuming with offline edits, the key table and formatted macros, comment-thread sync through a local relay and against the TS layout, spectators against a stand-in relay, partners' cursors through a local relay and against loro-prosemirror, card sharing end to end through a local relay and the GUI, insert-at-cursor slots against `nearestValidInsertPos`, card-sharing crypto interop, Search Everything, disk-change detection, the Save As dialog, encrypted .docx, damaged .cmir, version history, compare / merge, stylepox cleaning, smart paste, shrink, condense, the typing aids, the citation and color tools, cleanup, repair and spellcheck) (incl. two relay end-to-end tests run against a local relay) (also the reading marker, linked copies and the column plan) (also card numbering, quick-card slices and search, the card-cutter bridge) (docx and cmir round-trips, pictures, comments
with replies and resolved state, footnotes and endnotes, legacy templates, import
classification by style name / alias / outline level, accepted track changes,
unsafe link schemes refused, table round-trip, editing operations); a
Rust-written `.cmir` loads in the TypeScript app and passes `doc.check()`, and
a TypeScript-written `.cmir` loads in Rust; Rust-written `.cmir` files with
pictures, a comment thread and footnotes pass `doc.check()` in TS; LibreOffice
opens Rust-exported `.docx` and shows the comment on the right text;
autosave and crash recovery were exercised (including `kill -9`); the app was driven under Xvfb (typing, F7, F9, F11, Ctrl+F, Ctrl+S,
outline, a 5,000-card file). Timings are from this container, in
`rust/README.md`.

**Not verified:** opening Rust-exported files in Word or with Verbatim
installed; real macOS and Windows builds (CI will be the first); IME input;
high-DPI rendering; screen readers.

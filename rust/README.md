# CardMirror Native (the Rust edition)

A full native rewrite of CardMirror in Rust, on the `cardmirror-rust` branch
only. It copies **CardMirror (this fork)**, the TypeScript app on `main`, called
"the Electron app" here: that app is the reference for behavior. It doesn't
follow upstream CardMirror directly; upstream changes arrive through the fork.
See [the three editions](../README.md#three-editions).

Changes: [CHANGELOG.md](./CHANGELOG.md), with the reasoning in
[DETAILED_CHANGELOG.md](./DETAILED_CHANGELOG.md). Bugs put off for later:
[KNOWN_BUGS.md](./KNOWN_BUGS.md).

```
rust/
  crates/core   document model, editing operations, .docx and .cmir (no UI)
  crates/app    CardMirror Native itself (egui / eframe)
```

## Build and run

Needs a current stable Rust toolchain.

```bash
cd rust
cargo run --release -p cardmirror -- path/to/file.docx
```

Tests:

```bash
cargo test --workspace
```

On Linux, the app needs the usual X11/Wayland libraries (`libxkbcommon-x11`,
`libGL`) at runtime.

## Installers

Every push to `cardmirror-rust` that touches `rust/` builds installers in
the **Rust** workflow (Actions → Rust → the run → Artifacts):

- macOS: `CardMirror Native.app` in a `.dmg`
- Windows: an NSIS `-setup.exe`
- Linux: `.deb`, `.AppImage`, and a pacman `PKGBUILD` + tarball

They install as **CardMirror Native** (`com.cardmirror.native`), so they sit
next to the Electron app instead of replacing it. Builds are unsigned, like
the Electron app's. `.cmir` is associated with the app; `.docx` and `.xlsx`
only appear under "Open with" (on Windows `.docx` is never made the default,
which would break Word's New > Word Document).

To build locally: `cargo install cargo-packager --locked`, then
`cd rust/crates/app && cargo packager --release`.

**Releases.** People don't download these. The Electron app installs Native from
**Settings → General → CardMirror Native**, and Native then updates itself. So a
release, tagged `native-vX.Y.Z-bcb.N` on this branch, holds only
`native-update_<version>_universal.dmg` (Apple Silicon and Intel),
`…_x64-setup.exe`, `…_x86_64.AppImage` and `SHA256SUMS`. It is a GitHub
**pre-release** and never "latest", and the Electron app's updater skips it. Don't
change the ends of those names: both apps find their file by them. Notes come from
`rust/CHANGELOG.md`. The version is that of the Electron release Native matches (now
**1.22.0-bcb.1**), so the two show the same number and "Native" in the name tells
them apart. To cut one: set `[workspace.package] version` in `rust/Cargo.toml`, add
its `## X.Y.Z-bcb.N` section to `rust/CHANGELOG.md` and push; the **Rust release**
workflow (`rust-release.yml`) sees a version with no release yet, then tests,
builds, tags and publishes.
Once the Rust edition is done testing, its releases move to `main`.

## What works

- **Switching editions.** The Electron app installs Native, opens it with your
  settings, open documents, flow, recents, pins and dictionary, and can uninstall it, all in **Settings → General →
  CardMirror Native**. Here the same section has **Go back to CardMirror…**, which
  takes them back there. **Import settings…** also takes the Electron app's
  settings file. API keys, sign-ins and pairing don't come across.
- **A file with formatting Native doesn't know** (saved by a newer CardMirror) says so
  and opens as a copy, so the original keeps it.
- **Hover select** (F1) and **hat mode** (Shift+F1) format a card without dragging,
  with a precision key and an optional tally. Keys and options are in **Settings →
  Accessibility**.
- **Downfile**: a canon file and your copy side by side, with buttons to add,
  replace, keep or move each difference. **Compare documents** uses the same window.
- **Round Mode** (Search Everything): blocks AI, keeps a log on this computer, and
  exports the same report as the Electron app.
- **Theme colors** (**Settings → Appearance**), with the title bar to match on a Mac.
  Windows keeps the system title bar.
- **Follow a partner** in a co-editing session: click their colored dot.
- **Looks like the Electron app.** The chrome uses the Electron app's colors
  (light and dark), its system UI font, white bordered buttons and the blue
  accent. The ribbon is the Electron app's: one strip of two-row icon panels
  (file, speech, styles, cite, colors, Doc/Card, undo, B I U, table,
  numbering, integrity, view, three-pane, comments, custom buttons) with
  the light/dark, shortcuts, settings / GitHub, timer, home grid on the right
  (the sun / moon button switches dark mode, as does **Settings →
  Appearance → Dark mode**), using
  the Electron app's own Untitled UI icons. A narrow window drops the optional
  panels instead of wrapping. **File** and **Collaborate** sit in a slim
  menu bar above it. The active document is the blue bar under the ribbon.
  The nav pane has the 1-4 depth buttons and a tinted current heading. The
  Home screen has the Electron app's card grid and uppercase section labels.
  Settings is a modal with a section sidebar. Hat and Block underlines run
  under the text only, double for a Hat, as in the Electron app.
- Opens and saves `.docx` with Verbatim's canonical styles, the
  `Debate.dotm` attached-template hook and compatibility mode 15, so files
  open cleanly for Verbatim teammates. Heading ids round-trip as
  `pmd-heading-*` bookmarks. Tables open with their cells' formatting; one you don't edit is saved back as it was.
- Opens and saves `.cmir`. Files written here open in the TypeScript app and
  vice versa (checked both ways, including ProseMirror's `doc.check()`).
  Comment threads in a `.cmir` are kept and written back, though not shown.
- Editing: typing, selection (mouse, Shift+arrows, double/triple click),
  word movement, Enter/Shift+Enter, Backspace/Delete, Tab indent, undo/redo,
  copy/cut/paste (formatting kept between CardMirror tabs; F2 pastes plain
  text). Copies carry the Electron app's clipboard HTML too, so a paste into
  Word, Google Docs or an email keeps the cards' look (your display sizes,
  underlines, boxes and highlights), and a paste into the Electron app (or
  from it into this one) keeps cards, cites and highlighting. This covers
  copy and cut, **Copy Current Heading**, **Copy All Cards With Matching
  Cite**, **Create Reference**, and the Dropzone and Inbox copies. Comments
  come along: pasted into another document (either app) the comment and
  its replies arrive with the text; pasted where the comment already is,
  it's duplicated as a new comment, as Word does.
- Verbatim keys: F3 condense (below), F4 Pocket, F5 Hat, F6 Block, F7 Tag,
  Ctrl+F7 Analytic, F8 Cite, F9 Underline, F10 Emphasis, F11 Highlight,
  Ctrl+F11 highlight with white, Ctrl+Shift+F11 background color, F12 Clear (Shift+F12 also strips
  highlighting). Ctrl+B / Ctrl+I / Ctrl+U.
- Tabs for several documents; mark one as the speech doc (right-click its
  tab) and send the card, section or selection at the cursor to it with the
  backtick key (at the speech doc's cursor, between cards) or Alt+backtick
  (at its end). A notice names what was sent, with **Undo** while the
  speech doc is unchanged since.
- **Workspace slot commands** (Settings → Keys, group *Multi-pane workspace*):
  **Focus Slot 1/2/3** (Ctrl+1/2/3), **Send Doc to Slot 1/2/3**
  (Ctrl+Shift+1/2/3), **Toggle Slot Expand / Restore** (Ctrl+Shift+F: the
  focused pane fills the workspace), **Hide Slot** and **Reveal All Slots**
  (unbound). Hiding the only visible pane says so and does nothing.
- Small commands from the Electron app's list, all rebindable and in the palette
  of keys: **Flip Quote Direction** (swaps each curly quote in the selection,
  twice is a no-op), **Increase / Decrease Font Size by 1pt** (each run from
  its own effective size; a caret changes what you type next),
  **Navigation Pane: Show Level 1–4**, **Word Count Selection**,
  **Toggle Autosave**, **Toggle Paragraph Integrity**, **Cycle Theme**,
  **Open Containing Folder**, **Open Crash-Recovery Journals Folder**.
- Outline panel with a level filter (also **Navigation Pane: Show Level 1–4**); **Ctrl-click** or **Shift-click** headings to select several (Shift takes the headings at that level in between), right-click for **Cut / Copy / Delete heading and contents** and, with two or more selected, **Alphabetize** (numeric-aware: Card 2 before Card 10; the sections are written back into the places the selected ones held, so unselected ones never move; also a command, **Alphabetize Selected Headings**); click to jump. **Drag a heading, or several selected ones,** to move their sections: a line shows where they land, in the outline, the page, another pane, the dropzone or **Send**. Ctrl (Option on a Mac) copies. Resting on a folded heading opens it. In the page, Ctrl+Shift+Alt (Cmd+Shift+Option) and drag moves a card.
- Find and replace (Ctrl+F) with match case, whole word, search within the
  selection and a list of results, read mode (Ctrl+Shift+R) that locks editing
  and hides everything but the read-aloud text (see below), zoom (Ctrl+= / Ctrl+- / Ctrl+0), light and dark themes.
- Settings (File → Settings…): sizes per paragraph kind, un-underlined text
  scale, display font, text width, the font written into exported .docx.
- Drag files onto the window, or pass them on the command line.
- Pictures: imported from .docx (DrawingML and old VML) and .cmir, drawn
  inline, saved back; insert with File → Insert picture…, by pasting a
  screenshot or copied picture, or by dropping an image file on the window.
  Click one for its handles and toolbar (25% / 50% / 75% / Original size, Fit
  width, Alt text, Replace, Delete); drag it to move it, with Ctrl (Option on a
  Mac) to copy.
- **Double-click a document's name** to rename its file. Pinch or Ctrl+scroll
  zooms in 10% steps.
- **Notices:** problems are kept under a count in the status bar, to read again,
  copy, act on or dismiss.
- **Files that moved:** a missing recent file offers **Locate…** or **Remove from
  Recents**; closing unsaved changes whose file is gone offers **Bind new
  filepath…**.
- **Drag the file badge or title into another app** to share the saved file
  (macOS and Windows).
- Comments: imported and saved with Word's comments and replies (and
  resolved state); a sidebar to read, add (**Comment** on the ribbon), reply, edit
  (double-click), resolve and delete; commented text is tinted. Your name
  and initials are in Settings.
- Footnotes and endnotes: kept through .docx and .cmir, numbered in
  document order, note text on hover, click to read, edit or delete, File → Insert
  footnote / endnote.
- Autosave (status bar checkbox per document; Settings → "Turn autosave on
  for documents I open") saves 5 seconds after you stop typing, on a
  background thread. Unsaved documents are copied to a recovery folder every
  20 seconds and offered back after a crash.
- Older Verbatim and pre-Verbatim templates: the legacy heading remap and
  the outline-level promotion rules are the TypeScript importer's, and both
  importers classify the test files identically.

- Card numbering: **1.** numbers a card, **a)** marks substructure,
  **Restart** starts the count over (on a Block: continues it through), **#**
  shows or hides numbers. Numbers are derived from the stored skeleton exactly
  as in the TypeScript app, saved to .docx as native Word numbering and to
  .cmir as card attributes; separators, capital and bold substructure letters
  are in Settings.

- Quick cards: **File → Add Quick Card…** saves the selection, grown to
  whole cards (or the card / section at the cursor), with a name (prefilled from
  its block, hat or pocket) and tags; **Ctrl+Shift+Space** (or **Quick Card** on the
  ribbon) opens Search Everything, where **q** and a space keeps to quick cards and
  Enter inserts; the tag button on the ribbon picks which tags show.
  **File → Manage Quick Cards…** edits a card's text, name, tags and note, filters
  by tag, deletes or exports several at once, and imports.
  The library is the Electron app's own `quick-cards.json`, so both apps
  share it. Cards from a file are read again when inserted.
- **The flow**, docked under the document: aff and neg columns, flow tabs in
  the outline's place, arrows, find, undo, links back to cards, presets and
  **Settings → Flow**, with Public Forum's speeches or your own columns, and sharing
  by code. It is the Electron app's flow and the same .xlsx.
- **Shared timer** and the **Send and Receive pills**, and one inbox mirrored on
  two of your own computers.
- **Second views** of one document, in another pane or window.
- **Local cites**: the Electron app's downloadable cite model
  (**Settings → Comments & AI → Local cite model**), run on this computer with
  llama.cpp. Both apps share the download.
- Card cutter: turn it on in **Settings → Card cutter**, choose the engine
  file (`cardcutter.global.js`, the file the Electron app used; by
  default it's looked for in the Electron app's `plugins` folder) and an
  Anthropic API key. **Cut Card** on the ribbon cuts the card at the cursor
  (an already-underlined card only gets highlighted), with an optional
  purpose and read-time cap; the engine's progress shows at the bottom and
  the result is one undoable edit.

- Reading view (**Reading view** on the ribbon): Word-style pages of 1 to 3
  columns depending on the window width, breaking between lines and keeping
  tags, cites and headings with the line after them. Arrow keys, PgUp/PgDn,
  Space / Shift+Space, the wheel (one notch = one page) or the edges of the
  page flip; Home/End jump; Esc leaves. Editing is locked except for the
  reading-position marker: click where you are and press **Ctrl+Shift+D** for
  a red `Marked h:mm` (pressing it on a marker removes it; one per card).
- Linked copies: **File → Insert linked copy from file…** (or from this
  document) copies the section under a heading and keeps it linked. A header
  over the copy shows where it's from, whether you've edited it, and whether
  the source has changed since (checked when the document opens, or with
  **File → Check linked copies for source changes**); **Refresh**,
  **Open source** and **Detach** are on the header, and **File → Refresh all
  linked copies** updates every one. Copies keep the Electron app's format,
  including its edit and change hashes, so each app reads the other's copies
  correctly. In .docx they're saved as plain content.

- Three-pane workspace (**Panes** on the ribbon): up to three documents
  side by side. Each pane has the Electron app's title bar (speech mark, the
  stack of documents, slot number, Save, Autosave, Expand, outline, Close) and
  a footer with its read times, **+ New** and **+ Open file**. The pane you
  click is the one the ribbon acts on. Drag a title bar to another pane, or
  to a target along the bottom (a slot, a new window, another window), or
  right-click it. Drag the rows of a pane's document list to reorder them. New and Open ask which slot, or a new window. The
  outline shows one section per pane, each with its own folds; dragging a heading onto another pane's
  outline copies that section there.

- Several windows: right-click a tab (or a pane's title chip) for **Open in a
  new window**, which moves that document into its own window, or **Send to
  …** another open window (named by its documents). Each window has its own
  tabs, panes, find bar and Save prompt; settings, the timer, the speech doc,
  voice, plugins and the other dialogs are shared and show up in the window
  you used last. Marking a tab as the speech doc works across windows, so
  **Send to speech** reaches it wherever it is. Closing a window asks about
  its own unsaved changes and leaves the others running (closing the main one
  hands over to the next); a window whose last document is sent away closes.

- **New window** (File menu, or the command): another window with a **live
  view of the same document**. Typing in either shows up in the other as you
  type, and so do a save (the • goes in both), Save As and a changed name. The
  first view autosaves, keeps recovery copies and watches the file, so the
  document is only written from one place; if it closes, the other takes over.
  Closing a view with unsaved changes asks nothing while another window still
  holds the document (the changes are there); the last one asks. Each view has
  its own cursor and scroll, and an edit made in the other window clears this
  view's undo history. Not for a document in a co-editing session.

- **Switch Window** (Ctrl+Tab): opens Search Everything on the `w` source,
  your other windows most recently focused first (a window shows its saved
  documents' names, and a name you gave it is searchable too); Enter brings
  one forward and restores it if minimized, Ctrl+Tab again steps down the
  list (Ctrl+Shift+Tab back). In the three-pane workspace it is the focused
  pane's document switcher instead: hold Ctrl, tap Tab to step (Shift
  reverses), release Ctrl to switch, Esc to cancel. **Name This Window…**
  (right-click the ribbon's background; **Rename Window…** / **Clear Window
  Name** after) sets the name the OS shows as the window's title.
  **Minimize Window** (Ctrl+M). All three are commands, so they can be
  rebound and found in Search Everything.

- **Home screen**: shown when the app starts with no document, when the last
  document in a window is closed, and by **Go to Home Screen** (Search
  Everything; **Back to document** or Esc return to the document you had).
  It has **New document**, **Open…** and **Compare documents** (keys 1–3),
  then **Last workspace**: the windows and documents you had open when you
  last quit (windows closed just before the quit count too), each window with
  a tick box and **Open N windows**, which reopens the ticked ones (the first
  in this window if it is blank, the rest in windows of their own with the
  names they had, back in their panes when Panes is on; documents already open
  are skipped and ones whose file is gone are said). **Save Current Layout**
  (right-click the ribbon's background, or the command) keeps what is open now
  on the Home screen as a **Saved layout** until you forget it. **Recent**
  lists the last ten files and the last five groups of two or more documents
  closed together (click to reopen them together; ✕ removes one), newest
  first; a file that no longer exists is dropped when you click it.
  **Sessions** lists your saved co-editing sessions (click to resume, ✕ to
  forget). Then **Clean styles**, **Manage quick cards**, the Learn card and
  **Settings** (keys 4–8, in that order). **Reopen Last Workspace** does the
  Last workspace in one command. **Settings → Workspace → Remember my last
  workspace** turns all of it off. The record is kept in `home.json` beside
  the settings and written as windows change, so even a crash leaves the last
  workspace to offer.

- **Updates** (**Settings → Updates**): a silent check at launch and about
  every 15 minutes while the app has focus puts an **Update 1.22.0-bcb.1 available**
  chip in the status bar (never a dialog); click it for the release notes and
  **Download and open installer**. Automatic checks can be turned off or paused
  for a week (tournament mode); **Check for updates** always works. It reads
  this repository's GitHub Releases for tags named `native-vX.Y.Z-bcb.N`, pre-releases
  included (the Electron app's `v…-bcb.N` releases are ignored), skips any
  that has no installer for your OS and CPU (so the Linux-only previews are
  never offered on a Mac or PC), picks the installer, and **only installs a release that publishes a SHA-256** for it
  (a `<installer>.sha256` or a `SHA256SUMS` file): the download is hashed as it
  streams and thrown away if it doesn't match. The new version then
  takes the app's place when you quit; **Update … ready — restart to install**
  does it now, asking about unsaved changes first. A .deb or pacman install, or
  a Mac app run from its disk image, opens the installer instead. Development builds
  don't check unless `CARDMIRROR_UPDATE_FEED` points at a feed (a URL for a
  GitHub-shaped releases list).

- **Move / Snap Window** (no keys by default; **Search Everything**, **Settings
  → Keyboard** or a custom ribbon button): **Move Window Left / Right / Up /
  Down** step a window through the Electron app's Win+Arrow table (halves, then
  corners, maximize, restore, minimize; a move with nowhere to go does
  nothing), and **Window: Left Half**, **Top Right Corner**, **Left Third**,
  **Right Two Thirds**, **Bottom Middle Sixth** and the rest, **Maximize
  Window** and **Restore Window Size** put it in one fixed place. Restore
  goes back to where the window was before it was first snapped. **Arrange
  Windows** puts the window holding the speech doc (else one with "speech"
  in a document's name) on one side of the screen and every other window,
  stacked, on the other; **Settings → Workspace** sets the side (right by
  default) and its share of the width (50%). With Panes on it arranges the
  panes instead: the speech document in the outer one, the rest stacked in
  the middle one. Display geometry: this edition
  only knows the size of the monitor a window is on, not what a taskbar, dock
  or menu bar takes, so a snapped window can overlap those, and with
  monitors of different sizes side by side the guessed origin can be off.

- Co-editing (**Collaborate** menu): **Start a session…** shares the
  current document and shows an invite link and code; **Join a session…**
  takes a code or link and opens the shared document in a new tab; edits
  flow both ways, and **Leave** / **End session** stop it. Sessions are
  end-to-end encrypted and use the same relay, encryption, share codes and
  document format as the Electron app, so the two apps can be in one session
  together. Starting a session needs a relay URL and token
  (**Settings → Collaboration**; the bundled `relay/` server works);
  joining with an invite link doesn't. A view-only (`cmview1`) code joins
  read-only (see **Spectators** below). Changes arrive over the relay's live stream (with a catch-up
  on every reconnect, and polling once a second while the stream is down).
  Partners' **cursors** show live: a caret in their color with their name
  (your **Settings → Collaboration** display name), their selection tinted,
  and one colored dot per person next to **Shared session** in the bottom
  bar (hover for the name). **Settings → Collaboration → Show partner
  cursors in sessions** (on by default) hides them and stops sending yours.
  **Comments** travel with the session: threads, replies, edits, Resolve
  and deletes show for everyone (concurrent replies both survive; a reply
  to a thread someone just deleted is dropped).
  **Saved sessions:** closing a co-edited tab asks **Keep session** (rejoin
  later) or **Leave session** / **End for everyone** / **Stop watching**;
  quitting keeps them too. **Collaborate → Join or rejoin a session…** lists
  saved sessions (**Rejoin** reconnects your copy and sends the edits you
  made offline; ✕ forgets it, and as host asks whether to end it for
  everyone) and sessions you left in the last week. A session the host
  ended drops off when you try it.
  **Spectators:** **Invite…** also shows a **view link** and **view code**
  (and **Collaborate → Copy view code**; the Send pill's **Spectate**
  invites a contact to watch). Whoever joins with one watches every edit
  live but can't change the document (typing, pasting, comments and
  reading markers are refused, and the relay refuses their writes); they
  see editors' cursors, editors see them only as "· N watching". A
  spectator can pass on view invites only. **Stop watching** leaves; the
  copy stays as an ordinary document, as it does when the host ends the
  session. If a session is full, you're offered **Watch instead**. View
  links need a relay that hands out view passes (the official one does;
  the bundled `relay/` server doesn't).

- Smart paste: pasting from Word keeps the debate structure (tags, cites,
  underline, emphasis, highlight) by Verbatim style names, or by look
  (bold 26 / 22 / 16 pt underlined headings, bold 13 pt cites) when the
  names are missing. Pasting from a web page, Google Docs or Word text with
  no debate structure keeps bold, italic, underline, strikethrough,
  super/subscript and links in plain paragraphs. F2 still pastes plain text.
- **Settings → Display → Turn text after a mark red** (off by default):
  a card's body text after a reading marker shows red, the part you didn't
  read; Send, Read and Marked Docs saved as Word files carry the red.
  The paged Reading view shows pictures and spelling squiggles too.
- Background color shows a faint dot grid so it can be told apart from
  highlighting (**Settings → Display → Distinguish background color from
  highlighting**, on by default; display only).
- Shrink: **Ctrl+8** (or **Shrink** on the ribbon) makes the unread text of
  the card at the cursor (or the selection) smaller, one step a press:
  8, 7, 6, 5, 4 pt, then back to normal. **Ctrl+Alt+8** is Smart Shrink
  (5 pt for paragraphs with nothing underlined, 8 pt between the marked
  words of the rest); **Ctrl+Shift+8** regrows it. Cite lines, underlined
  and emphasized text are never shrunk, and omission notes such as
  `[Table Omitted]` stay full size (turn that off in **Settings → Editing**,
  where you can also add your own text to protect, as words or a regex).
  **Card → Shrink to 4 pt** merges the card's body paragraphs into one
  between two warning lines (`<<TEXT CONDENSED, NONE OMITTED>>` and
  `<<PARAGRAPH BREAKS RESUME>>`), takes off its highlighting, underlining
  and emphasis, and sets all of it to 4 pt; run it again for a new size.
  The size and both lines are in Settings → Editing (an empty line is left
  out). **Doc → Shrink All** smart-shrinks the selection or the whole
  document. **Condense With Warning and Shrink** and **Paste and
  Destructively Condense** are in Search Everything and can go on keys.
- Condense (F3): with **paragraph integrity** on (the **¶ Integrity**
  button on the ribbon, or **Settings → Editing**), F3 only tidies spaces,
  tabs and line breaks in the card's paragraphs and removes empty ones;
  with it off, F3 merges the card's body paragraphs into one, marking each
  old break with a small 6 pt pilcrow (or a space, in Settings). **Alt+F3**
  merges with spaces, **Ctrl+Alt+F3** with pilcrows, **Ctrl+Alt+Shift+F3**
  splits a paragraph back apart at its pilcrows, and **Shift+F3** cycles the
  selection through lowercase, UPPERCASE and Title Case. **Condense w/
  warning** merges the selected paragraphs between `[PARAGRAPH INTEGRITY
  PAUSES]` and `[PARAGRAPH INTEGRITY RESUMES]` lines (bracket style in
  Settings). Tags, cites and undertags are never merged.
  **Settings → Editing → Condense: heading handling** sets what a merging
  condense does with headings, cites and undertags in a selection:
  **Strict** refuses, **Respect** (default) keeps them as they are,
  **Demolish** merges everything selected into one paragraph.
- Typing aids (all off by default; **Settings → Typing aids**): smart
  quotes (with `'24` curled as an apostrophe), a custom dash (`---` or `--`
  becomes an em or en dash, spaced or not, with an optional second rule),
  your own autocorrect list, auto-capitalizing sentences in tags and
  analytics, and turning typed URLs into links. Backspace right after one
  of them fires puts back what you typed.

- Colors: **Highlight**, **Background** and font color (**A**) on the
  ribbon each apply the active color, and their arrow opens Word's 15
  colors plus a "no color" pen (**No highlight**, **No background color**,
  **Automatic**), which then removes the color wherever you apply it.
  Picking a swatch also paints the selection. Pressing a color again over
  text that already has exactly that color removes it.
- Card menu (ribbon): **Copy Previous Cite** (Alt+F8) copies the cite from
  earlier in the card, or else from the previous card, into the current
  one; **Extract Card** (Alt+Shift+F8) copies the selected body text into a
  new card below, under the same tag and cite; **Copy All Cards With
  Matching Cite** copies every card sharing the cite at the cursor (or
  whose cite contains the selected part of one); **Create Reference**
  copies a `<<SMITH 24 FOR REFERENCE>>` excerpt of the selected body text,
  3 pt smaller with gray backgrounds for highlights; **Lock Highlighting**
  turns highlights into a light gray background; **Unhighlight Card** /
  **Rehighlight Card** strips a card's highlighting and puts it back while
  the unhighlight can still be undone; **Highlight to Background** and back.
- Doc menu (ribbon): **Standardize Highlighting** and **Standardize
  Background Color** (the whole document, or the selection) turn every color
  into the active one, with **(except …)** versions that spare one color;
  **Reset to Default Colors**.
- Plugins (**Settings → Plugins**): the plugins installed in the Electron app
  show up here to switch on, or load a plugin bundle from a file, or
  **install from GitHub**: type `owner/repo` or a github.com URL and
  **Install** (or **Browse…** the relay's directory). A plugin repo publishes
  `cardmirror-plugin.json` and `plugin.js` as release assets. Plugins run
  with full access to CardMirror and your documents, so only a curated list
  can be installed: the relay's (cached for offline use), else the built-in
  one (`shreerammodi/ebb`, `bluecheeseburger/policy-flow`), and Browse only
  lists what Install would accept. Starting the app with
  `--plugins=community-on` accepts any repository (`community-off` undoes it,
  `status` says which). A lookup writes nothing; a dialog names the
  plugin, its author and the repo the code came from, and only **Install**
  writes it (decline and nothing is kept). It installs into the same folder as
  the Electron app, so a plugin installed in either shows up in both. Each
  installed plugin has **Check for updates** (then **Update**, which asks once)
  and **Uninstall**. Their
  commands go in Search Everything, on keys (their default keys work) and
  on custom ribbon buttons; their own settings show under the list. They
  get the same API as in the Electron app: extract the selection's
  headings, tags, cites and undertags with links back to the source, jump
  back, send to running flow apps, notices, storage, settings and the
  timer.
- Voice control (**Card → Voice → Toggle voice control**, Alt+Shift+V):
  runs on this computer with the Electron app's recognizer (Parakeet and
  Silero, a one-time download of about 640 MB into the Electron app's
  `voice-models` folder, so either app's download serves both). Say a
  command word with no key held: **line** / **box** / **glow** underline,
  emphasize or highlight the selection (with nothing selected they arm a
  pen for the next dictation), **bare** clears those marks, **shrink**,
  **tag**, **cite**, **card** (a new empty card), **condense**, **chunk**
  (select the heading), **ship** (send to speech), **return**, **undo**,
  **delete**. "Go to sleep" / "wake up", and it sleeps by itself after a
  minute idle. Hold **Alt+Shift+Space** and speak to dictate (spoken
  punctuation, "dash", "new paragraph"), or set it to press once to start
  and again to stop. A floating card shows the mode, the armed pen, what
  it heard and the input level; drag it anywhere, and its **...** menu
  picks the microphone, sleeps or wakes, calibrates or stops.
  **Calibrate voice control…** learns how your microphone hears each word.
  Settings under **Settings → Voice control**.
- **Settings → Appearance → Custom ribbon buttons**: up to 10 buttons after
  the comment buttons, each running a command you choose, with one of the
  Electron app's 54 icons (click the button at the start of its row). The
  arrows change their order; they fill each column of two before the next.
- Verbatim Flow (Windows): **Send to Flow** (one cell per line, or a
  single cell), **Send Headings to Flow** (tags, headings and the short
  cite only), **Pull Selection from Flow**, **Create New Flow** and **Start
  Flow Connection**, in the Card menu, Search Everything and on keys. With
  a caret the whole card goes. It talks to your running Excel the way the
  Verbatim add-in does (no change to Verbatim Flow), asks before writing
  over cells, and **Settings → Verbatim Flow → Keep a Verbatim Flow
  connection warm** starts the connection at launch.
- Flashcards (Card menu → Learn, Search Everything, or a key in Settings →
  Keyboard). **Create Flashcard From Selection** makes a Q & A or cloze
  card (wrap the blank in {{double braces}}) anchored to the selected text,
  which then shows a blue wash in the document; the file gets its document
  id on disk right away so the card finds it again. **Manage Flashcards**
  lists cards by file with filter, **Show suspended**, **New card**,
  **Import** / **Export** (the Electron app's JSON), and Edit / Suspend /
  Delete (click twice) per card; an unanchored card also has **Link…** to tie
  it to a file. At the top is the review breakdown (also on the Home
  screen's Learn card): **Review all due
  (N)** with "N due · M total" or "All caught up", then a button for every
  file and every **custom deck** that has cards due (the due count and its
  name, most due first), each reviewing just that file or deck; a **Review**
  per file is under it too. Custom decks are read from the shared store and
  kept intact; the Electron app has no screen for making, renaming or
  filling a deck, so neither does this edition.
  The review shows the question, Space reveals, 1 = Forgot, 2 =
  Remembered, 3 = **Show in context** (opens the file and selects the
  text); forgotten cards come back later in the session. The library and
  its schedule are the Electron app's own (`learn-store.json`), shared with
  it.
- Doc menu → **Select Similar Formatting** (also in Search Everything, and
  bindable in Settings → Keyboard): with the cursor in some text, every run
  formatted the same way (same marks, same size, same kind of paragraph)
  gets a dashed outline; with a selection, click inside the tinted area to
  pick the sample and only matches inside it are outlined. Right-click a
  ribbon style button (Pocket, Hat, Block, Tag, Analytic, Cite, Underline,
  Emphasis) to outline every instance of that style (inside the selection
  or the area already tinted, else the whole document). While the outlines
  show and nothing is selected, the format commands (F8 to F12, highlight
  and background color, bold, italic and the other marks, the color
  pickers) act on all of them as one undo step, and copy copies them all.
  Pressing a heading key on its own outlined headings resets their indent,
  size and color. Esc, a click elsewhere or an ordinary edit dismisses them.
- Selecting separate pieces: **Ctrl+click** (⌘ on a Mac) adds a word,
  Ctrl+triple-click a paragraph, Ctrl+drag the dragged range (snapped to
  words after a double-click); Ctrl+click a picked word to drop its piece.
  An existing selection becomes the first piece. The format commands and
  copy then act on all the pieces. Ctrl+click on a link still opens it.
- Doc menu → Cleanup: **Convert Analytics to Tags**, **Convert Cited
  Analytics to Tags** (only analytics with a cite), **Fix Formatting
  Gaps**, **Remove Hyperlinks**, **Link URLs** (the selection, or the whole
  document), **Add / Remove Hyperlink** (Ctrl+K: removes the link at the
  cursor or in the selection, otherwise asks for the text and address,
  prefilled when the selection already looks like an address), and
  **Repair Paragraph Integrity…**: a bar opens and a green box marks the
  card; type a phrase that starts a paragraph, and once exactly one match is
  left (green), Enter breaks before it and Ctrl-Enter also marks the new
  paragraph to be indented when you leave (Esc). Ctrl+Z undoes the last
  break while the bar is open.
- Card menu → **Extract Undertag** copies the selection into a new undertag
  below the tag (optionally in quotes).
- Formatting bridges small gaps automatically: underlining, emphasizing,
  citing or highlighting a word next to an already-formatted one also formats
  the space or punctuation between them (body text only). Turn it off, or
  limit it to spaces, in **Settings → Editing**.
- Spellcheck (**Settings → Editing → Editor spellcheck**, off by default):
  red wavy underlines, the same dictionary as the Electron app including its
  ~1,100 debate terms, names and capitalized words skipped (on by default),
  and a right-click menu with suggestions, **Add to Dictionary** (kept
  between sessions) and **Ignore** (this session). No underlines in read
  mode.
- Read times: the bottom bar shows the read-aloud time of the document,
  the card / analytic / block you're in (or the selection) and, if you turn
  it on, what's left from the line you're reading, for the first two
  readers. Readers (name, words per minute, an optional faster rate for
  tags and cites, optional lay rates) are in **Settings → Read times**,
  with which readouts to show and their order. Click the times to switch a
  document to lay speed (blue). **Σ** opens Word Count with every reader.
  The counting is the Electron app's: highlighted body text at the main
  rate, headings, tags, analytics and cites at the tag rate.
- Timer (**Timer** on the ribbon): reset, the clock (click it while paused
  to type a time, `8:00` or `800`), start / pause, three speech presets
  (four if you like) from the College / High school / Pomodoro profile,
  and Aff / Neg prep. It flashes red at the alert points and stays red when
  time runs out; at 0:00 Start counts up instead. **Settings → Timer →
  Audible timer alerts** (off by default) also beeps at each alert point
  and double-beeps at 0:00, with a volume slider and a Test button. **Pop out** moves it to a
  small always-on-top window. With the speech clock started, a blue bar in
  the margin of the speech doc shows where you should be reading, and with
  "Left" on, a line under the clock shows the time left and a colored dot
  for your pace. It keeps running across a restart.
- Auto-Scroll (**Auto-Scroll** on the ribbon): scrolls at the pace the
  text under the reading line takes to read aloud at the first reader's
  rate (fast through unread text), or, once the speech clock has started,
  keeps the blue bar on the reading line. In the Reading view it turns
  pages instead. A wheel, a click, Esc, Page Up/Down, Home, End or the
  up/down arrows stop it; so does the end of the document. A small card
  shows the pace with ◀ / ▶ (Shift for 50 wpm) and Stop. **Settings → Timer
  → Start and pause Auto-Scroll with the timer** links it to the speech
  clock.
- Dropzone (**Settings → Files → Show the dropzone**, off by default):
  Ctrl+backtick parks the card, section or selection at the cursor (a
  section with blocks comes apart into one item per block). **Dropzone** in
  the bottom bar opens the shelf: click an item to insert it at the cursor,
  **Preview** shows it full size, read-only, with **Read mode** and **Copy to
  clipboard**; **×** removes one and **Clear** all. The shelf lasts until
  you quit.
- **File → Print…** (Ctrl+Alt+P): the document as it looks on screen, in
  light colors, with highlights, underlines, emphasis boxes and card
  numbers; a card that fits on a page isn't split, and headings stay with
  what follows. In read mode it prints what read mode shows. It opens
  your computer's print dialog: directly on a Mac, and through a small window of
  an installed Edge, Chrome or other Chromium browser on Windows and Linux (the
  default browser if there is none).
- Password-protected Word files: opening one asks for the password (a wrong
  one says **Incorrect password.** and lets you try again) and opens it;
  saving writes a normal, unencrypted file. Word 2007
  and later; older schemes and binary .doc files say what to do instead.
- **Run benchmark** (**Settings → General → Performance benchmark**): scrolls,
  jumps between headings and cuts a card on a copy of the open document, then
  shows a 0–100 score with frame rates and times. **Run again** or **Close**
  drops the copy.
- Damaged .cmir files: an empty file (a cloud "online only" placeholder)
  or one missing its parts says so. A file with content this app can't
  place doesn't open onto itself (saving would lose that content): it
  offers **Repair**, lists what would be removed with its text, and opens
  an unsaved "(repaired)" copy, leaving the original untouched. Headings
  with repeated ids get fresh ones on opening, and a reading marker saved
  in the Electron app's newer form reads as its red `Marked h:mm`.
- Version history (**Settings → Files → Keep version history**: Off,
  Standard (default: 30 days, 500 MB), Extended (90 days, 2 GB) or Custom
  caps; with the disk use shown and **Clear version history**). Every Save
  and autosave, at most every few minutes per document, keeps a snapshot in
  the app's data folder, written before the file itself so a save that
  hangs or fails still leaves a version. Word files get a document id as a
  hidden property on their first save here (the Electron app reads and
  writes the same one). **File → Recover Previous Version…** lists the
  versions newest first: when and how each was saved, its words and cards,
  what changed from the version before, and how many of its cards your
  current document doesn't have. Click one (or use the arrow keys) to read
  it with its own outline; **Open a copy** opens it as a new unsaved
  document. Copies saved with **Save a copy** don't share the original's
  history.
- **File → Compare documents…** (the Electron app's Home-screen **Compare
  documents**): choose two .cmir or .docx files (or both at once). They open in
  Downfile's window: the first file read-only on the left, a copy of the second on
  the right, each with an outline. Buttons add, use, move or keep both sides of each
  difference in the copy, with **Undo**, and **Save as…** keeps it. Neither file
  changes.
- **File → Clean .docx files…** (the Electron app's Home-screen **Clean**,
  "stylepox" cleaning): pick one .docx or a folder (every .docx under it,
  skipping Word lock files). The formatting is converted to the Verbatim
  styles (bold cite lines to Cite, underline to Underline, bold underline
  and boxed text to Emphasis, headings by outline level and size, legacy
  Tags / Cards / Cites / Block Headings styles remapped), junk styles are
  removed and hyperlinks unwrapped. It writes `cleaned_` copies next to the
  originals or into a folder you choose; with the prefix off and no other
  folder it overwrites the originals, only after you type "I accept the
  risk". **Protected styles** (names, case-insensitive, typed or picked from
  a template .docx) are never removed or reassigned.
- **Card sharing** (**Settings → Collaboration → Enable collaboration**,
  off by default): your pairing code (copy it to whoever should send you
  cards; **Regenerate** cuts off old shares), your display name, and your
  **Recipients** (name + their code; ☆ marks the one **Send to Starred**
  uses; hidden ones stay out of the Send pill), plus recent senders to add.
  **Groups** are named sets of recipients (tick the members): the Send pill
  lists them under **Groups**, a send reaches every member, the group's name
  rides on the card (the receiver sees "Ann · Team"), ✏ sends with a subject,
  **Invite** / **Spectate** invite every member, and ★ can star a group
  instead of one recipient (one star in all). **Blocked senders** drops a
  code's cards and invitations from your inbox without deleting them
  (unblock and they are back; paste a code, or block anyone from **Recent
  senders**, a ledger of the last ten who sent you a card or invitation,
  kept after the message is gone). **When a card arrives, the Receive pill**
  flashes once (the default), not at all, or keeps flashing every ten
  seconds until you open it. **Drag a heading out of the outline** and the
  Send list opens: drop it on a recipient or group to send that section.
  The bottom bar gets **Send** (the card at the cursor to a recipient, with
  ✏ for a subject, **Send custom…** for several recipients or a pasted
  code, **Invite** into the document's session) and **Receive · N · M new**
  (click a card to insert it near the cursor, Alt+click at the end; Preview,
  Archive, Delete, Clear; a session invite has **Join**). **Inbox** shows
  everything received, with an Archive tab, search (both lists, with your tags
  and notes), **Filter** (sender, date, tag), ticks to archive or delete several,
  an editable subject, a note, **Tags** (a pop-up to find or create a tag and
  tick the ones that apply, Enter takes the first row), Make quick card (tags
  come along), Copy, Send to speech or dropzone and **Block sender**. **Ctrl+P** inserts the newest received
  card (Ctrl+Alt+Shift+P at the end). Cards are end-to-end encrypted to the
  recipient's code and travel through the relay set under Collaboration;
  the format is the Electron app's, so the two can send to each other.
- **Inserting near the cursor** (received cards, quick cards, Search
  Everything) never splits the card the cursor is in: a card lands at the
  nearest card boundary, a block at the nearest block boundary, and body
  paragraphs at the nearer paragraph edge, as in the Electron app. In read
  mode a received card goes to the end.
- **Search Everything** (Ctrl+Shift+Space, or **Search** in the bottom bar):
  one box over your quick cards, the cards in your files, the dropzone,
  commands, settings and files. With no prefix it blends them; a letter and
  a space narrows it: **e** (or **q**) your cards (quick cards, then the
  taglines of the cards in your files: every word in the tag, the cite as a
  weaker match, a card in several files shown once from the newest with
  `+N`), **d** the dropzone, **c** commands (with their keys), **s**
  settings (opens Settings at that section), **f** files by name, **/**
  browse your search folders (**/c** this document's folder). Enter
  inserts a card at the cursor and keeps the box open (Alt+Enter: at the end
  of the document), runs a command, or opens a file; right-click a card to
  read it first; Tab opens a card's file. 50 results at a time, **Show
  more** for the rest. Folders, exclusions and formats are under **Settings
  → Files → File search**; the files are read in the background, newest
  first, and remembered between runs (only changed files are read again;
  at most 600,000 taglines).
- Files changed on disk while open (by another program, or a teammate
  through Dropbox): with no unsaved edits the new version simply appears
  (cursor, scroll and undo stay; it waits while read mode or the timer
  pop-out is on; **Settings → Files → Show changes saved by someone else**
  turns it off). With unsaved edits an amber **Changed on disk** pill in
  the bottom bar offers **See what changed** (Compare), **Keep their
  changes**, **Keep my changes** and **Keep both**. A save never overwrites
  someone else's version: it keeps both, writing your version beside it as
  `Name (you's conflicted copy YYYY-MM-DD).docx` and moving the tab there
  (the pill then reads **Conflicted copy**: open or compare with the
  original). A file that was moved or deleted is never recreated: Save
  explains and opens Save As. **File → Reload From Disk** (Ctrl+R) takes
  the file's version (asking first over unsaved edits).
- **Save As** (Ctrl+Shift+S, and the first Save of a new document) is a
  set of choices; nothing is written until **Save As** or Enter. **Name**
  (characters a file system can't take, like `/`, become a hyphen), what
  to **Save**: **As-Is**, **Send Doc**, **Read Doc**, **Marked Doc** (with
  how many cards are marked), **Starred Doc** (how many are starred) or
  **Custom Save** (comments, analytics, undertags, freeze or remove card
  numbers, private notes and AI comments as comments), picked with 1–6 or Alt+1–6 while typing the name; **Save in a
  previously saved location** (the folders you've saved into, five recent
  plus any you pin with ☆; a taken name saves as "name (1)"); and
  **Format**. As-Is (or Custom with everything) saves the document under the
  new name and the document moves to that file, with an id of its own;
  anything less writes a copy and leaves the document as it was. The
  notice says where it went, with **Show in folder**.
- Copies to share (**File → Save a copy**): **Save Send Doc** (Ctrl+Alt+S:
  no comments, analytics or undertags), **Save Read Doc** (what read mode
  shows: headings, cites, highlighted text), **Save Marked Cards**
  (Ctrl+Alt+M: only cards with a reading marker) and **Save Starred Doc**
  (what you starred in the outline, with the pocket, hat and block headings
  above it). They save next to the file with `SEND_`, `READ_`, `MARKED_` or
  `STARRED_` in front, or into a folder you choose, as .docx or .cmir
  (**Settings → Files**). Card numbers are frozen into the text (or removed)
  so dropping cards doesn't renumber the rest. Right-click a heading in the
  outline for **Star** / **Unstar**; stars are saved in .cmir and, as a
  hidden property, in .docx, and the Electron app reads both.
- Reading markers say "Marked at 2:15" while the speech clock runs; in read
  mode Space and Enter drop one too. **Ctrl+Alt+D** (Mark Card) marks the
  whole card at the end of its text, or unmarks it.
- **Settings → Editing**: Copy Previous Cite nearest-only, default colors,
  the standardize exceptions, and the Create Reference options (heading,
  brackets, cite, custom label with `%Cite%`, heading style, shrink amount,
  what highlights become, Gray-50% text).

- **F8 / F9 / F10 work as in the Electron app**: Cite (F8) and Emphasis
  (F10) apply, so pressing again keeps them, and **Ctrl+F10** (**Remove
  Emphasis**) takes emphasis back to underline; they skip tags, analytics,
  undertags and headings, and clear direct formatting but keep highlight.
  F9 toggles; on underlined text it removes the underline and, by default,
  the direct formatting too (**Settings → Editing → F9 toggle-off also
  clears direct formatting**). A bare cursor acts on the word under it
  (apostrophes count as part of a word), and a double-click's trailing
  space is left out. **Ctrl+U** underlines what you type next. **Emphasize
  Acronym** (Alt+F10), **Highlight Acronym** (Alt+F11) and **Underline
  Acronym** mark each selected word's first letter, or the letters you
  picked for that phrase under **Settings → Editing → Custom acronym
  letters**. **Emphasis + Background Color** does F10 and the background pen
  in one step.
- **Highlighting as in the Electron app**: F11 (and Ctrl+Shift+F11 for
  background) repaints in the pen's colour and only removes when the
  selection already wears that colour; a double-click's trailing space is
  left out. With nothing selected, F11 (or the **Highlight** /
  **Background** button) arms the **paintbrush**: every selection you drag
  or double-click is painted, the cursor shows a crosshair, holding **Alt**
  (Control on a Mac) while selecting removes instead, and **Esc** puts it
  down. **Settings → Editing → Highlight underlined text only** limits
  painting to underlined and emphasized body text (tags, cites, analytics
  and headings are painted whole).
- **Move Container Up / Down** (Ctrl+Alt+↑ / ↓): the card or section at
  the cursor moves one spot in the outline; a card next to a heading moves
  into that section, a block hops a whole sibling block.
- **In round**: **Go to Next / Previous Pocket, Hat, Block, Tag**;
  **Select Current Heading** (Alt+A), **Copy Current Heading** and **Delete
  Current Heading** act on the card or section at the cursor; and the timer
  commands **Start / Pause**, **Start Speech Preset 1–3**, **Start Aff / Neg
  Prep**, **Reset** (they act while the timer shows) and **Cycle Timer
  Preset** (College → High School → Pomodoro). Give any of them a key in
  **Settings → Keyboard**.
- **Custom styles** (**Settings → Editing → Custom styles**): your own
  named character styles, up to 24. Each opens to its controls (bold,
  italic, strikethrough, super/subscript, a text colour, a highlight, a
  font, a size) with a live sample; **Edit as JSON** shows the whole list
  (`{ "name", "format" }` items, the Electron app's format) to paste between
  machines. Every style is a **Style: …** command: run it from Search
  Everything or give it a key in **Settings → Keyboard**. Running it on
  text that already has all of it removes it again; with just a cursor it
  changes what you type next. **Strikethrough** has its own command too
  (Ctrl+Shift+X).
- **Keyboard map** (top of **Settings → Keyboard**): a picture of the
  keyboard where each key shows what it runs on the current modifier layer;
  the ctrl / alt / shift buttons (⌘ ⌃ ⌥ ⇧ on a Mac) switch the layer, or
  hold the real keys. A dot means the key is used on another layer, a red
  **!** that two commands share it. Click a key for its command, a **Use
  this key for** list (pick a command, or **Nothing (unassigned)**; a key
  another command had is taken from it) and the same key on other layers.
- **Keyboard** (**Settings → Keyboard**): every command's keys, grouped as
  in the Electron app, with search. **+** captures a new key (Esc cancels),
  **×** removes one, **↺** restores a command's defaults, **Restore all
  defaults** resets everything. A key already used by another command is
  taken from it (a note says so); letters, numbers and symbols need Ctrl,
  ⌘ or Alt. On macOS, binding one of the system's own keys (Quit, Hide,
  Log Out, screenshots) warns. The defaults are the Electron app's (so
  **New** is Ctrl+Alt+N, **Find and Replace** is also Ctrl+H, **Settings**
  is Ctrl+,); this edition keeps Ctrl+Shift+R for Read Mode, Ctrl+0 for
  zoom reset. Ctrl+Tab is **Switch Window**, as in the Electron app (the old
  Ctrl+Tab "next tab" is now **Next / Previous Document in Slot**, unbound
  until you bind it). Menus and Search Everything
  show your current keys. **Keyboard macros**: **+ Add macro**, type the
  text, set its key with **+**; pressing it types the text, and a macro key
  beats a command on the same key. **Format…** opens a small editor to type
  it with styles and emphasis (the Style and Emphasis buttons, or the usual
  keys: F7 Tag, F8 Cite, F9 Underline …); **Save macro** (Ctrl+Enter) or
  **Cancel** (Esc). A single plain line is typed into the line you're on;
  a tag, cite or several lines go in as a card shell. The row then shows a
  styled preview and **Edit formatting**.

## Notes on some features

Every feature of the Electron app is here except **Morph Mode** (a prototype for one
discontinued touchpad). On **Linux**, a file can't be dragged out of the window into
another app. Installers aren't code-signed.

**Cutting cards:** the cutter calls the model through **Settings → AI** (Anthropic, OpenRouter or Gemini, your key and model there; the older card-cutter key still works as a fallback). The Electron app removed its own card cutter on 2026-12-12, so there is nothing more to port.

**Files and search:** Logos search is ported (`g`, `e g`, and `e words` after your own cards; it calls the online service, and the sandbox this was built in can't reach it, so it has only been checked against sample responses, never live). A shared session's change
history in Recover Previous Version (the "On close" label is read, but the Electron app never writes such a snapshot, so there is nothing to port) is left out.

**Live views** now follow their source section while you edit it and can't be typed into (a view of a section in the same document; detach it to edit).

**Private notes** are in: **Add Note to Selection**, **Use Selection as Cutter Context** and **Edit File Cutting Guidance** keep notes in the same local store as flashcards, show them in the comments sidebar and as a green wash over the text, feed the card cutter (the guidance, the designated sections, where the card sits and its neighbours' tags), and **Custom Save → Include private notes (as comments)** bakes them into a copy.

**Tables** are drawn in the page with their cells' formatting, pictures, links and column widths, and you type straight into a cell: click one, then Tab / Shift+Tab move between cells, the up and down arrows move between rows and out of the table, Enter starts a new line, Esc or a click elsewhere leaves. The style, mark, highlight, color and font size commands work on what is selected in the cell. Row, column, merge and split commands act on the cell you are in, and are also in the **Edit Table** window (**Insert Table**, **Merge Cell Right / Down**, **Split Cell**). Formatting is kept between .docx and .cmir. Drag from one cell to another (or Shift+click, or Shift and an arrow at a cell's edge) to select several: formatting, copy, cut, Delete, merging and the row and column commands act on all of them, and typing replaces them. Pasting keeps formatting; copied cells, or a table from Word, a spreadsheet or a web page, fill the cells from where you are, and the table grows if needed. Drag a column's right border to change its width. A table wider than the page is shrunk to fit instead of scrolling.

**The outline's Doc / Card submenus and content search** are in: right-click a heading for **Doc** and **Card** submenus (the same actions as the ribbon menus, run on that section) and the read time. The search box has a level filter, **Hide non-matches**, **Search content** (a hit is credited to the nearest searched heading whose section holds the text, and shown with a bullet), typography-folded matching (curly and straight quotes, dashes, `...` and `…` match each other), a match count, and Up / Down / Enter to walk the hits and jump to the lit one.

**Linked copies can come from a Word file.** **Insert linked copy from file…** takes a `.docx` as well as a `.cmir`. A raw Word heading has no stable id, so it asks first ("Add a live-update anchor to this file?") and then writes one small `pmd-heading` bookmark around that heading, copying every other part of the file as it was and checking it reads back before it replaces your file (Retry if Word has it open). Files CardMirror saved already carry the bookmarks. Checked with unit tests only: the file picker doesn't open in the headless Linux test setup, so the prompt itself was not clicked through.

**Quick cards from a file** are in: **File → Add Quick Card from File…** (or the palette) picks a `.cmir` or `.docx`, then a header in it, then a name and tags. The card points at that header, and inserting it inserts whatever is under the header at that moment (the header with its section). It keeps its last copy and the file's time and size, uses the copy while the file is unchanged (a read made within two seconds of the file's own edit isn't trusted), and otherwise re-reads the file and saves the fresh copy. If the file or header is gone it inserts the last copy and says why. The header is found by its id, then by its text and kind, then by its text. A Word header gets a `pmd-heading` bookmark first, with the same prompt as a linked copy; decline and the card finds the header by its text. Shared with the Electron app's library. Unit-tested (refresh, text fallback, racy window, missing file); the picker and prompt weren't clicked through because the file dialog doesn't open headless.

**Read mode's flow** now fuses a card's body paragraphs into one, as the Electron app does (turn on **Read mode: preserve paragraph integrity** to keep each on its own line); a table in a card flows its highlighted cell text inline (shown in yellow, whatever its original colour), and text after a reading marker turns red even on a highlight. The paged Reading view has its own layout and is unchanged.

**Linked copies** are checked against their sources soon after you edit (copies of this document), when a file opens, and every ten quiet minutes, as in the Electron app; a badge says "source changed" and **Refresh** is still by hand. (The Electron app's live views are only of the same document, which already follow their source.)

**Snapshot compaction** is in: the host of a co-editing session uploads a snapshot of the whole document to the relay every 50 posted updates, so a late joiner downloads one blob instead of the whole log. It only runs once every update the host has been sent is integrated (the relay truncates its log through the snapshot, so one taken while any wait would lose them), and a failed upload is simply retried. Tested against a real local relay: after 55 updates the relay holds a snapshot and a late joiner gets the full document from it.

**Undo and redo in a co-editing session** are the room's own now (Ctrl+Z / Ctrl+Y or the Undo / Redo buttons): a partner's edit no longer wipes your undo history. Your steps are undone in the shared document (Loro's undo manager, merging typing within a second), and a step that would delete a card a partner has edited is **skipped** (a notice says so) and the undo carries on with the step before it; a redo that would do the same is reversed and refused. Creating or deleting a card is an undo step of its own. A card a partner made that an undo takes with it by accident (undoing a dragged section, say) is put back where it was and the rest of the undo stands, as in the Electron app. Tested with two peers at the document level (a partner types in a card you created, you undo: skipped, their text stays and so does yours on both sides; your own untouched card undoes and redoes). Not tried with two real apps.

**"AI is editing here"** shows between partners, whichever edition each one uses: while an AI task holds a region of your document, that region gets a purple wash, an edit you make inside it is refused (it flashes amber for a moment), and edits elsewhere shift it along. Partners see a tinted "✦ Name's AI" label over the same region. The notice rides the presence channel and is re-sent every 2 s, and a partner's ad expires after 8 s. Positions are sent as the Electron app's own, and checked against its document schema. Tested at the unit level (shift outside, refuse inside, a partner's edit releases the lease, one undo step) and the frame round trip; not tried with two real apps.

**Signed-in relay accounts** are ported from the Electron app's flow: paste a connect code in **Settings → Collaboration**, and the app links this machine as a seat, shows the linked email and a lapse warning, picks which seat to evict when the limit is hit, renews quietly in the last 24 h, and has **Disconnect**. The entitlement lives in `pairing-entitlement.json` in CardMirror Native's own data folder, and on the official relay it is the bearer (with this machine's routing code in a header) unless you've set your own relay token. The browser-only web identity code (WebCrypto key proofs) doesn't apply to a desktop app and isn't ported. Tested at the response-interpretation level only; never run against the live relay.

**AI features** (Settings → AI): Anthropic, OpenRouter or Gemini with your own key, lite/full model tiers, streaming. Ported: **Format Cite** (with prompt presets), **Repair Text**, **Repair Formatting**, **Reformat Every Cite**, and the side panels for **Cross-Ex Practice** (with the trap drill and grading), **Card Credibility** and the **deeper analysis** chat, saved per document. **Not verified live:** the only real network check is that a bad key reads as an auth error; every other AI call, streaming, and how the panels look on screen were not run (no keys here).
**Translate** (command **Translate Selection**, Settings → AI → Translation): copies the translation and leaves your selection alone. Backends are MyMemory (no key; the source language is detected locally when set to Auto), your AI provider, or Google Cloud Translation, with the optional "TRANSLATION BY …" marker in your Condense-with-warning brackets, and a visible INCOMPLETE marker when an AI reply is cut off. Unit-tested (chunking, marker, reply parsing, language detection); not run live, because MyMemory's anonymous daily quota for this sandbox's address was already used up.
**Ask AI About Selection** (Settings → AI on; command **Ask AI About Selection**): your selection gets a purple highlight and an **AI questions** card in the comments panel, kept only on this computer like private notes (never saved into the document). Every message you send there is answered by the model with the card's tag, undertags, cites and the source paragraphs as context (up to 5 images from the selection go along), streamed as it arrives. **Convert to Flashcard** asks the model for one card from the conversation and opens the flashcard editor filled in, grounded to the same selection. `@AI` in a private note, or in a document comment thread, calls the model too (and once an AI has answered in a thread, every later message does); its reply is added as an "AI" comment. Tested: the context, prompts, mention rule, flashcard reply parsing and the store. Not run live (no keys), and the panel was never rendered or screenshotted.
**Dictation cleanup** (Settings → Voice → **Clean up dictation with AI**, on by default, only acts when AI features and a key are set): each dictated fragment goes through a short model call with the text before the cursor and the names near it, so fillers and self-corrections are fixed before it lands; fragments land in order, and after 2.5 s or any error the raw words land as heard. The reply is only taken if it is non-empty and not far longer than what you said. Tested: reply acceptance, the message and the name finder; not run live.
**Image AI:** right-click a picture for **Edit alt text…**, **Generate alt text from image (AI)** and **Generate table from image (AI)**. Alt text is written to the picture and added as a bracketed `[ALT TEXT: …]` line under it (in your Condense-with-warning brackets; a picture that already has alt text asks keep or regenerate first). The table comes back as a real table under the picture, with merged cells; a malformed reply gets one text-only repair pass, and one cut off by the token limit says it was too big. The picture is held while the model works, so the result lands at it even if the document shifts. Tested: the prompts, context, table JSON and its merged grid, and finding a picture and setting its alt text; not run live.
**Clod** (Settings → AI → **Enable Clod mode**, off by default): while the model is working, the line under the pill and in AI threads becomes the persona's ("Clod is making toast…", a new line every 4 seconds from the time-of-day lists, with holiday lists on their days) instead of "Thinking…", the AI signs its replies with the persona's name, and a step in flight reads "Clod is formatting the cite…". **Customize Clod…** (shown once Clod mode is on; the Electron app hides it behind a shift-right-click) sets the name, pronouns, the hours of each period, and your own list per period. The activity lists are copied from the Electron app's. Tested: period and holiday choice, pronoun swapping on whole words, the line; the dialog was never rendered.


See [DETAILED_CHANGELOG.md](./DETAILED_CHANGELOG.md) for details.

## Speed

Measured on the same machine with a generated 5,000-card file (15,001
paragraphs), TypeScript run through Node 22:

| Step        | TypeScript | Rust   |
|-------------|-----------:|-------:|
| Open .docx  | ~660 ms    | ~200 ms |
| Save .docx  | ~340 ms    | ~100 ms |
| Save .cmir  | ~240 ms    | ~70 ms  |
| Open .cmir  | ~150–200 ms | ~145–185 ms |
| Documents open at once in 8 GB | 41 | ~145 |

The last row is a separate test, with the real apps on a Mac: copies of one
5.8 MB .docx opened in a single window, each shown once, until the app's
memory reached 8 GB. The TypeScript figure is the Electron app's three-pane
window (23 with a window per file). One copy takes about 0.32 GB in Native
and 0.45–0.49 GB in the Electron app.

The 5,000-card file opens to a ready window in about a third of a second,
and a frame while typing in it takes about 0.7 ms (median). `cargo run
--release -p cardmirror-core --example bench -- 5000` reproduces the Rust
column.

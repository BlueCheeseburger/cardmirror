# CardMirror Native (Rust edition) changelog

Releases of the native Rust edition, cut from the `cardmirror-rust` branch as
GitHub **pre-releases** tagged `native-vX.Y.Z` (Linux, macOS and, from 0.3.0,
Windows). The `## X.Y.Z` section matching the tag becomes the release
notes. The reasoning behind each change is in
[DETAILED_CHANGELOG.md](./DETAILED_CHANGELOG.md).

Only CardMirror Native's changes belong here. The Electron app (this fork's
`main` branch) and upstream CardMirror are in
[the main changelog](https://github.com/BlueCheeseburger/cardmirror/blob/main/CHANGELOG.md).
In 0.2.2 and earlier, "the desktop app" means the Electron app.

To cut one: bump `version` under `[workspace.package]` in `rust/Cargo.toml`,
add its `## X.Y.Z — YYYY-MM-DD` section here, and push to `cardmirror-rust`.
The `Rust release` workflow sees a version with no release yet, builds the
Linux, Windows and Mac installers, tags the commit and publishes the pre-release. No tag push
needed.

## Unreleased

## 0.3.0 — 2026-12-13

This release brings in what was new in the Electron app up to 1.19.0-bcb.1, and is the first with a Windows installer and a Mac app that runs on both Apple Silicon and Intel.

### Added
- **The flow is built in.** Flow a round in a spreadsheet docked under your document: aff and neg columns, a list of flow tabs where the outline goes, arrows between cells, find, undo, and cells that link back to the card they came from. It saves as an .xlsx that opens in Excel and in the Electron app. Its colors, text size, row height, typeface and autosave are in **Settings → Flow**.
- **Search Everything does much more.** It suggests a spelling when nothing matches (**Did you mean**), groups an author's cards from your files with Logos results, searches flows, opens a path you paste, switches settings on and off, and lets you pin or exclude files. You can also pick the file and heading for a linked copy or quick card in the bar.
- **Share your timer with a partner.** Invite them from the **Send** pill and both timers stay together. Either of you can leave, and the owner can end it.
- **Send and Receive are floating pills** at the bottom left, beside the dropzone, as in the Electron app.
- **Keep one inbox on two of your own computers.** Link them under **Settings → Collaboration → Mirror your inbox on your other machine**: what either one receives shows up on both, along with your tags, notes, read marks and archiving. Both need this version or a recent Electron app.
- **Cites can be formatted on your own computer.** Download the local cite model once (about 2.1 GB) under **Settings → Comments & AI → Local cite model** and turn on local cites; no API key is needed. If you already have it from the Electron app, it is used as is. A reply that names an author or year your text doesn't have is refused and the cite is left alone.
- **Opening a file that is already open asks** whether to go to it or open a second view. A second view is the same document: type in either and both change.
- **The home screen lists your flows and recent exports.**
- **Unlink** on a quick card cuts its tie to the file it came from.

### Changed
- **Three panes look like the Electron app's.** Each pane has its own title bar (speech mark, stack, slot number, Save, Autosave, Expand, outline, Close), a footer with its read times, **+ New** and **+ Open file**, and its own outline. New and Open ask which slot, or a new window.
- **The reading-position marker is a pill,** and text before it can be faded.
- **Analytics, undertags and highlights use the Electron app's default sizes and colors.**
- **The speech document's title bar is cream,** as in the Electron app, and the speech mark in a title bar stays hidden until you point at it.
- **Partners' colors are the same on every computer,** and a partner who is in another document has a hollow dot.
- **Settings has the Electron app's exact layout.** Every tab now lists the same sections and settings, in the same order and with the same names and descriptions. Settings Native doesn't have yet are shown dimmed and marked **Not in CardMirror Native yet**. The **Keyboard** tab opens the **Keyboard shortcuts** screen, as in the Electron app. **General** now also has **About this install**, **Crash dumps** and **Back up settings** (export and import your settings).
- **The Auto-Scroll popup matches the Electron app's:** a card in the bottom-right corner with the pace in words per minute between slower and faster buttons, and **Stop**. Drag it anywhere; it stays where you leave it.
- **A Mac menu bar like the Electron app's:** CardMirror (About, Settings…, Hide, Quit), File (with Open Recent), Speech, Edit, View, Window and Help, with the same items and shortcuts.
- **The Home screen matches the Electron app's:** the same tile sizes and corners, full-width workspace buttons, bordered workspace rows and colored CMIR / DOCX chips, and the Bulk convert tile.
- **Settings matches the Electron app's layout and wording:** the same dialog size, header, tabs and section order; rows with the Electron app's titles and descriptions (about 70 settings); and search that shows only the matching settings.
- **Word Count, Flashcards, Compare and Clean look like the Electron app's dialogs,** and dialogs open centered in the window.
- **Text spacing matches the Electron app's:** its line heights and heading margins, so a document lines up with the Electron app line for line.
- **The document title in the blue bar is left-aligned,** as in the Electron app.
- **The theme follows your system, like the Electron app.** The ribbon's light/dark button is gone; **Settings → Appearance → Theme** offers System (default), Light and Dark.
- **Documents look like the Electron app's:** Times New Roman by default, Block headings centered, emphasis boxed, and the Electron app's spacing around headings.
- **The ribbon matches the Electron app's:** the right-hand group is Keyboard, Settings, Timer and Home, and the browser-only Paste Text button is gone, leaving room for the comments and flashcards group.
- **Settings is closer to the Electron app's dialog:** the Electron app's tabs (including Accessibility), its checkbox, number-box and segmented-button styles, and search that filters settings across every tab.
- **The window now has the Electron app's layout.** The File / Collaborate menu bar is gone (both menus are on the ribbon's right-click menu), the outline runs the full height on the left, and the blue document title bar and the status bar sit beside it. The title bar has the speech mark, Save, Autosave, hide-outline and Close; click the name to switch documents.
- **The text fills the window** with 20 px either side instead of a centered 780 px column (set Text width to get a narrower one).
- **Ribbon and outline colors now match the Electron app in both themes.** The ribbon uses the Electron app's panel grey (it was a shade off), the outline has its own header band with a rule under it, and dark-mode links use the Electron app's blue.
- **Settings looks like the Electron app's dialog.** It is a wide window over a dimmed backdrop, with a search box and a row of tabs (General, Files, Appearance, Editing, Keyboard, Comments & AI, Collaboration, Plugins) instead of a sidebar and one long page. The search box jumps to the tab of the first section whose name matches.
- **Settings rows match the Electron app's layout.** Most checkboxes, sliders and choices are now a row with a title and a grey description on the left and the control on the right, with a rule between rows. The hover tips became the descriptions.
- **The Home screen has a Convert tile.** It turns a .docx into a .cmir, or a .cmir into a .docx, saved beside the original (an existing file is never overwritten).
- **More of Settings uses the row layout:** updates, voice, AI, history, reading, colors, custom styles and the card cutter settings.
- **The app icon is the Electron app's folder icon in red**, so the two are easy to tell apart. Only the colour changed: the folder's shape, size and outline are the same, and on a Mac it sits in the same rounded tile as the Electron app in the Dock, including when run without being installed.
- **The status bar** has the icon-only Search pill and `- 100% +` zoom buttons, as in the Electron app.
- **The ribbon hides groups in the Electron app's order** when the window is narrow, so the speech group no longer disappears first.

### Fixed
- **Undo in a co-editing session can take back a reordered outline.** Undoing a reorder after your partner had deleted a card could remove a different card; now the cards only go back to where they were.
- **Folding headings works with several panes open.** The outline used to unfold them again at once.
- **Shrink All no longer shrinks further each time you run it.**
- **Create Reference keeps each part of the card at its own size.** Cites and other larger text used to shrink as if they were body text and come out too small; now every part shrinks by the set amount from the size it actually shows at, as in the Electron app. Text that already had a background color keeps it instead of turning grey.
- **Background colors show their faint dots behind the text,** as in the Electron app. The dots used to be drawn over the letters and broke the outline of boxed emphasis into a dashed line.
- **The app no longer uses a CPU core while it sits idle.** It redrew about 120 times a second even when nothing changed; now it redraws only when something does (about twice a second, for the blinking cursor), which saves battery.

## 0.2.2 — 2026-12-03

### Added

- **A dark mode switch.** The moon button at the top right of the ribbon turns dark mode on (it becomes a sun to switch back), and **Settings → Appearance** has a **Dark mode** checkbox.

### Changed

- **The document stays white in dark mode.** Dark mode now darkens the window around the page (ribbon, nav pane, status bar, Home screen), but the page itself stays white with black text, so cards look the way they print and highlights look the way they do in Word.

## 0.2.1 — 2026-12-03

### Fixed

- **The Linux downloads now start.** 0.2.0's AppImage, .deb and Arch package installed but did nothing when opened: they were built against a newer system library (glibc 2.43) than almost any Linux has. They're now built to run on Ubuntu 22.04, Debian 12, Fedora 36, Arch and anything newer. If you installed 0.2.0, install this one by hand; 0.2.0 can't run, so it can't update itself.
- **Installs beside the regular CardMirror app without clashing.** The program is now called `cardmirror-native` (menu entry **CardMirror Native**), so it no longer takes over the regular app's `cardmirror` command and menu entry on Linux.

### Known gaps

- The Apple Silicon Mac build is set up but only ships in a release when GitHub has a Mac machine free to build it; check the files below for a **.dmg**.
- No Intel Mac or Windows build yet.

## 0.2.0 — 2026-12-03

The first Linux preview of CardMirror Native, the Rust rewrite. It installs
beside the regular CardMirror app and doesn't touch its settings.

### Added

- **Opens and saves .docx and .cmir** with Verbatim's styles and keys (F3 to F12), so files go back and forth with Verbatim and the desktop app.
- **Looks like the desktop app.** The same icon ribbon, colors (light and dark), nav pane with the **1 2 3 4** depth buttons, Home screen and **Settings** window.
- **Most of the desktop app's tools:** the speech doc and **Send to speech**, read mode and the paged **Reading view**, the timer, find and **Search Everything**, the card cutter, condense and shrink, highlighting and color pickers, quick cards, flashcards, comments and private notes, card sharing, co-editing sessions with the desktop app, the three-pane workspace and several windows, plugins, voice control and the AI tools (with your own key).
- **Updates itself from these pre-releases.** When a newer Linux preview is out, a chip appears in the status bar; the installer is downloaded, checked against its published SHA-256 and opened. **Settings → Updates** controls it.

### Known gaps

- Linux only for now; macOS and Windows builds come later.
- Some desktop features aren't ported yet (see the Rust edition README).

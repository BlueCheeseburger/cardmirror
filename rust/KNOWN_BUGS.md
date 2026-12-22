# CardMirror Native: known bugs

Bugs in **CardMirror Native** (the Rust edition) that can be fixed some day.
**Not scheduled work: don't start on one until the user asks for it.** Add a bug
when it's found and put off; delete its entry when it's fixed (the fix goes in
[CHANGELOG.md](./CHANGELOG.md)). Whole features that were never ported are in
[README.md, Not ported yet](./README.md#not-ported-yet).

Everything below was found on 2026-12-22 by comparing the code with the Electron
app's 1.19.0-bcb.1 manual and source. None of it was tried on screen. The most
noticeable come first.

## Pasting a screenshot does nothing

Only text and HTML are read from the clipboard (`clipboard_paras` in `editor.rs`),
never a picture. The Electron app inserts it. Workaround: **Insert picture…**, or
drop an image file on the window.

## Pictures can't be resized or moved

The Electron app has resize handles that keep the shape, dragging to move (Ctrl, or
Option on a Mac, to copy), and a toolbar under a clicked picture: **25% / 50% / 75% /
Original size**, **Fit width**, **Alt text**, **Replace**, **Delete**. Native has only
the right-click alt text and table items.

## Dragging headings and cards is limited

- An outline drag moves one heading, even with several selected.
- No line shows where it will land.
- Holding Ctrl (Option on a Mac) doesn't copy.
- A heading can only be dropped on another heading or the Send pill, not in the
  page or on the dropzone.
- Ctrl+Shift+Alt (Cmd+Shift+Option) and dragging a card in the page isn't there.

The outline's part is `outline_section` and `OutlineAct::Move` in `app.rs`.

## Documents can't be dragged between panes

Dragging a pane's title should move the document to another pane, another window or
a new one, with a tray of targets at the bottom. A pane's document list should also
reorder by dragging. Workaround: right-click the title, then **Move to slot**.

## A file can't be renamed

Double-clicking a document's name should rename the file on disk, keeping its folder
and format and never replacing another file. Native has no way to rename one.

## Pinching or Ctrl+scrolling doesn't zoom

The Electron app zooms the document in 10% steps (`gestureZoom`, on by default, no
Settings row).

## Messages disappear

Each message is one line in the status bar. A new one replaces it, and most are gone
after 6 seconds. The Electron app keeps them under a notice chip, where they can be
read again, copied and dismissed.

## Files that were moved or deleted

- Opening one from Recent drops it from the list. The Electron app offers
  **Locate…** or **Remove from Recents**.
- Closing a document with unsaved changes whose file is gone doesn't offer
  **Bind new filepath…**.

## The file badge can't be dragged out

Dragging it, or the document's title bar, into Slack, Mail or Finder should share the
file. Needs separate code for each operating system.

## Printing goes through the browser

**Print…** opens a page in the default browser, which then shows the print dialog. The
Electron app opens the dialog itself. This was a choice when it was built: a native
dialog needs separate code for each operating system.

## No What's new after an update

The Electron app shows the release notes once, the first time a new version opens.

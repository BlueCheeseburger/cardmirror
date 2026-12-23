# CardMirror Native: known bugs

Bugs in **CardMirror Native** (the Rust edition) that can be fixed some day.
**Not scheduled work: don't start on one until the user asks for it.** Add a bug
when it's found and put off; delete its entry when it's fixed (the fix goes in
[CHANGELOG.md](./CHANGELOG.md)). Whole features that were never ported are in
[README.md, Not ported yet](./README.md#not-ported-yet).

## On Linux, a file can't be dragged out

On a Mac and Windows, dragging the file badge or a document's title into another app
shares the file. Linux needs a drag source written for X11 and another for Wayland, and the
window library offers neither. Workaround: click the badge to open the file's folder.

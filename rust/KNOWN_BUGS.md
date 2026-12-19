# CardMirror Native: known bugs

Bugs in **CardMirror Native** (the Rust edition) that can be fixed some day.
**Not scheduled work: don't start on one until the user asks for it.** Add a bug
when it's found and put off; delete its entry when it's fixed (the fix goes in
[CHANGELOG.md](./CHANGELOG.md)). Whole features that were never ported are in
[README.md, Not ported yet](./README.md#not-ported-yet).

## Run benchmark is missing

The Electron app's **Run benchmark** button times its own editor; Native has
no equivalent yet. Every setting is ported (0.4.0).

## Emoji made of several characters show as their parts

- **What happens:** a skin-tone emoji shows the emoji and then a color swatch,
  and a flag shows as two boxed letters. Single emoji draw in color (0.4.0).
- **Cause:** joining them needs the font's shaping tables (`morx` on macOS,
  `GSUB` elsewhere), and egui's text drawing doesn't shape.
- **Also:** on Windows, Segoe UI Emoji is a COLR font, which isn't drawn in
  color yet, so emoji there stay one color.

Found 2026-12-18, while fixing color emoji.

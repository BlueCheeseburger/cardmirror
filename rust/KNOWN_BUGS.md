# CardMirror Native: known bugs

Bugs in **CardMirror Native** (the Rust edition) that can be fixed some day.
**Not scheduled work: don't start on one until the user asks for it.** Add a bug
when it's found and put off; delete its entry when it's fixed (the fix goes in
[CHANGELOG.md](./CHANGELOG.md)). Whole features that were never ported are in
[README.md, Not ported yet](./README.md#not-ported-yet).

## Run benchmark is missing

The Electron app's **Run benchmark** button times its own editor; Native has
no equivalent yet. Every setting is ported (0.4.0).

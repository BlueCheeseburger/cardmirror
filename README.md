<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./rust/logo-dark.png">
    <img src="./rust/logo.png" alt="CardMirror Native" width="280" />
  </picture>
</p>

# CardMirror Native (Rust edition)

This branch is **CardMirror rewritten in Rust**: a native app (egui / eframe)
with the same look, documents, settings and shortcuts as the Electron app, but
without Electron underneath. For what CardMirror is and what it does, see the
[main README](https://github.com/BlueCheeseburger/cardmirror#readme).

## Three editions

| Edition | What it is | Where | Releases |
|---|---|---|---|
| **Upstream CardMirror** | The original, by `ant981228` | [`ant981228/cardmirror`](https://github.com/ant981228/cardmirror) | `vX.Y.Z` |
| **CardMirror (this fork)** | Upstream plus this fork's features, on Electron | [`main`](https://github.com/BlueCheeseburger/cardmirror/tree/main) here | `vX.Y.Z-bcb.N` |
| **CardMirror Native** (you are here) | This fork rewritten in Rust, without Electron | [`cardmirror-rust`](https://github.com/BlueCheeseburger/cardmirror/tree/cardmirror-rust) here | `native-vX.Y.Z-bcb.N` |

Native copies this fork, so it has the fork's features, not just upstream's.
It has the version number of the fork release it matches, now **1.22.0-bcb.1**,
with "Native" in the release name. Each edition has its own changelog.

## Why native

Both apps on the same Mac, median of three runs:

| What | CardMirror (Electron) | CardMirror Native |
|------|-----------------------:|------------------:|
| Launch to a usable window | 850 ms | **380 ms** |
| Memory at idle, no files open | 690 MB | **180 MB** |
| Open a big file (5–7 MB .docx) | 1.4–1.6 s | **0.46–0.48 s** |
| Memory with that file open | ~1 GB | **230–325 MB** |
| Save a 7 MB file after an edit | ~300 ms | **~110 ms** |
| Select all + apply a style (1,900 paragraphs) | ~390 ms | **~56 ms** |
| Undo that | ~256 ms | **~40 ms** |
| App size | ~300 MB | **57 MB** |

Typing and scrolling stay well inside one frame: a frame takes about 0.2 ms
while you type and under 1 ms while you scroll a large file.

## Install

You install Native from CardMirror itself, not from the Releases page:

1. Install [CardMirror](https://github.com/BlueCheeseburger/cardmirror#install).
2. Open **Settings → General → CardMirror Native** and choose **Switch to CardMirror
   Native…**.

Your settings and open documents come with you. Both apps stay installed. To go
back, choose **Go back to CardMirror…** in the same place in Native, and to remove
Native, choose **Uninstall CardMirror Native…** in CardMirror. Native updates
itself; the files on its releases are only for that.

Native is a preview: it's newer than CardMirror and less tested.

## Run it from source

You need a current stable Rust toolchain ([rustup.rs](https://rustup.rs)).

```bash
git clone -b cardmirror-rust https://github.com/BlueCheeseburger/cardmirror.git
cd cardmirror/rust
cargo run --release -p cardmirror
```

Add a file path after `--` to open it straight away
(`cargo run --release -p cardmirror -- path/to/file.docx`). Run the tests with
`cargo test --workspace`. On Linux the app needs the usual X11/Wayland
libraries (`libxkbcommon-x11`, `libGL`).

## Good to know

- **Same files:** it reads and writes the same `.docx` and `.cmir` files as
  the Electron app and Verbatim, so you can switch between them freely.
- **Shared:** quick cards, flashcards, plugins and downloaded models are the same in
  both apps.
- **Separate settings:** each app keeps its own. Switching copies yours over the first
  time, and offers to again later.
- **Voice control** runs on your computer; the recognition model is a one-time
  download from Settings → Accessibility.
- **Known bugs** are in [rust/KNOWN_BUGS.md](./rust/KNOWN_BUGS.md).
- What changed in each release is in [rust/CHANGELOG.md](./rust/CHANGELOG.md);
  how the code is laid out, and what works, is in
  [rust/README.md](./rust/README.md).

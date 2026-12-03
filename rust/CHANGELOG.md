# CardMirror Native (Rust edition) changelog

Releases of the native Rust edition, cut from the `cardmirror-rust` branch as
GitHub **pre-releases** tagged `native-vX.Y.Z` (Linux, and macOS on Apple
Silicon from 0.2.1). The
`## X.Y.Z` section matching the tag becomes the release notes. The Electron
app's own history is in the top-level `CHANGELOG.md`.

To cut one: bump `version` under `[workspace.package]` in `rust/Cargo.toml`,
add its `## X.Y.Z — YYYY-MM-DD` section here, and push to `cardmirror-rust`.
The `Rust release` workflow sees a version with no release yet, builds the
Linux installers and the Apple Silicon .dmg, tags the commit and publishes the pre-release. No tag push
needed.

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

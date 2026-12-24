# Development

- [Design](design.md): how it works and why
- [Performance](performance.md), measured
- [Release checklist](release-checklist.md): what the automated checks cannot see

## What you need

- Rust through [rustup](https://rustup.rs). The version is pinned in `rust-toolchain.toml`.
- [Node](https://nodejs.org) 24 or later.
- On Windows, the "Desktop development with C++" part of the Visual Studio Build Tools. On a Mac, `xcode-select --install`.
- For the interface checks, Edge or Chrome, or `MB_BROWSER` set to another Chromium-based browser.

If an older Rust is earlier on your `PATH`, put `~/.cargo/bin` first.

## Run it from source

The window starts the `muxboard` program that sits beside it, so build that first.

```sh
cargo build -p muxboard
cd app
npm ci
npm run tauri dev
```

Set `MUXBOARD_DATA_DIR` to another folder to keep this apart from a muxboard you use.

## Checks

None of them opens a window.

```sh
cargo test
cargo test --release -p muxboard --test window  # that a release lets only the window type
cd app
npm test                           # unit tests
node scripts/check-panes.mjs       # end to end, against a real daemon and real shells
node scripts/check-repos.mjs 1     # the same for branches, worktrees and project commands
node scripts/check-terminal.mjs 2  # and for copy, paste, find, links and settings
node scripts/perf.mjs 3            # speed with 12 panes
```

The number at the end lets several run at once. One that fails leaves a screenshot, `mb-check-failure-*.png`, in the system's temporary folder.

A debug build takes a client that calls itself `dev` for the window, which is how the tests and the interface checks can type. A release build does not, so `perf.mjs` has a build of its own: `cargo build --profile perf -p muxboard`.

On Windows, `MUXBOARD_TEST_WSL=1` adds the tests that need a WSL distribution named Ubuntu. Run those by themselves with `cargo test wsl`: WSL is slow to answer while every other test is running.

## The native window

`crates/window` is to replace the window in `app`. It draws with [GPUI](https://gpui.rs) and needs no web view and no Node. `crates/term` keeps what is on a terminal's screen, with Alacritty's terminal, and draws nothing.

```sh
cargo build -p muxboard
cargo run -p muxboard-window                  # try it, with MUXBOARD_DATA_DIR set to a folder of its own
cargo test -p muxboard-term -p muxboard-window
```

One of these tests, `hidden`, draws the real window without showing it and leaves pictures of it in `MB_SHOTS`. With `MB_MUXBOARD` set to a debug build of `muxboard` it also types into a real shell.

Still to come from the old window: the settings page, the user's own keys, find, links, the command palette, worktrees and project commands, notifications and sounds, dragging the line between two panes, dropping files, and text that is composed, such as Japanese.

## Pictures

```sh
node scripts/shots.mjs out          # screenshots of a sample scene
node scripts/demo.mjs ../docs/media # the README's pictures, needs ffmpeg
```

## Build the app

`npm run bundle` makes the installer on Windows, in `target/release/bundle/nsis`, and `muxboard.app` on a Mac, in `target/release/bundle/macos`. With `npm run bundle -- --no-bundle` it leaves two programs in `target/release` instead, which work from any folder as long as they stay together.

An app that was built on a Mac opens there without a warning. Copied to another one, macOS blocks it until it is allowed under System Settings, Privacy & Security.

If the app opens but shows no terminal, `daemon.log` in the data folder says why.

## Release

1. Raise the version in `Cargo.toml`, `app/package.json` and `app/src-tauri/tauri.conf.json`.
2. Push a tag such as `v1.2.3`. The [release workflow](../.github/workflows/release.yml) runs every check on Windows and macOS, packs the source download, builds both installers from it without getting anything else, installs each one, opens the window and watches the network, and makes a draft release.
3. Go through the [release checklist](release-checklist.md), then publish the draft.

`node app/scripts/source.mjs <folder>` makes the source download from the last commit, on Linux. It names the tool Tauri builds the Windows installer with, which has to be updated along with Tauri.

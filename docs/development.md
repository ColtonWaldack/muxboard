# Development

- [Design](design.md): how it works and why
- [Performance](performance.md), measured
- [Release checklist](release-checklist.md): what the automated checks cannot see

## What you need

- Rust through [rustup](https://rustup.rs). The version is pinned in `rust-toolchain.toml`.
- On Windows, the "Desktop development with C++" part of the Visual Studio Build Tools. On a Mac, `xcode-select --install`.

If an older Rust is earlier on your `PATH`, put `~/.cargo/bin` first.

## Run it from source

The window starts the `muxboard` program that sits beside it, so build that first.

```sh
cargo build -p muxboard
cargo run -p muxboard-window
```

Set `MUXBOARD_DATA_DIR` to another folder to keep this apart from a muxboard you use.

## Checks

None of them shows a window.

```sh
cargo test                                      # everything but the window
cargo test -p muxboard-window                   # the window, with real shells
cargo test -p bundle                            # what goes into the installer
cargo test --release -p muxboard --test window  # that a release lets only the window type
```

`hidden`, one of the window's tests, uses the real window without showing it. It presses keys and buttons, types into real shells through a real daemon, and leaves pictures in `MB_SHOTS`. It needs `cargo build -p muxboard` first. Its parts can run at the same time: `cargo test -p muxboard-window --test hidden -- panes`, or `pictures`, `terminal`, `settings` or `repos`.

A debug build takes a client that calls itself `dev` for the window, which is how the tests can type. A release build does not.

On Windows, `MUXBOARD_TEST_WSL=1` adds the tests that need a WSL distribution named Ubuntu. Run those by themselves with `cargo test wsl`: WSL is slow to answer while every other test is running.

## Speed and pictures

These need an optimized build that still lets the tests type, which is what the `perf` profile is for.

```sh
cargo build --profile perf -p muxboard
cargo test --profile perf -p muxboard-window --test hidden -- speed  # with 12 terminals
cargo test --profile perf -p muxboard-window --test hidden -- demo   # the README's pictures, needs ffmpeg
```

## Build the app

`cargo run -p bundle` makes the installer on Windows, and `muxboard.app` on a Mac, in `target/bundle`. With `--programs` it only builds the two programs, in `target/release`, which work from any folder as long as they stay together. On a Mac, `--dmg` makes a disk image that works on Apple silicon and Intel.

An app that was built on a Mac opens there without a warning. Copied to another one, macOS blocks it until it is allowed under System Settings, Privacy & Security.

If the app opens but shows no terminal, `daemon.log` in the data folder says why.

## Release

1. Raise the version in `Cargo.toml`.
2. Push a tag such as `v1.2.3`. The [release workflow](../.github/workflows/release.yml) runs every check on Windows and macOS, packs the source download, builds both installers from it without getting anything else, installs each one, opens the window and watches the network, and makes a draft release.
3. Go through the [release checklist](release-checklist.md), then publish the draft.

`node tools/source.mjs <folder>` makes the source download from the last commit, on Linux.

# Development

Needs Rust through rustup (the toolchain is pinned in `rust-toolchain.toml`) and Node 24. If an older standalone Rust is earlier on `PATH`, put `~/.cargo/bin` first so rustup's cargo is used.

- [Design](design.md) and [plan](design.md), with what was found along the way
- [Performance](performance.md), measured
- [Smoke checklist](smoke.md), for what the automated checks cannot see

## Run it from source

The app starts the `muxboard` program that sits beside it, so build that first.

```sh
cargo build -p muxboard
cd app
npm ci
npm run tauri dev
```

A build of its own keeps its hands off the one you use if `MUXBOARD_DATA_DIR` names another folder.

## Checks

```sh
cargo test
cargo test --release -p muxboard --test window  # that a release lets only the window type
cd app
npm test                          # unit tests
node scripts/gate.mjs             # end to end, against a real daemon and real shells
node scripts/gate-repos.mjs 1     # the same for branches, worktrees and project commands
node scripts/gate-terminal.mjs 2  # and for copy, paste, find, links and settings
node scripts/perf.mjs 3           # speed with 12 panes
```

A debug build takes a client that calls itself `dev` for the window, which is how the tests and the interface checks can type. A release build does not, so `perf.mjs` has a build of its own: `cargo build --profile perf -p muxboard`.

The interface checks run in a headless browser and open no window. They need Edge or Chrome, or `MB_BROWSER` set to another Chromium-based browser.

On Windows, `MUXBOARD_TEST_WSL=1` adds the tests that need a WSL distribution named Ubuntu. Run those by themselves with `cargo test wsl`: WSL is slow to answer while every other test is running.

## Pictures

```sh
node scripts/shots.mjs out          # screenshots of a sample scene
node scripts/demo.mjs ../docs/media # the README's recordings, needs ffmpeg
```

## Release

1. Raise the version in `Cargo.toml`, `app/package.json` and `app/src-tauri/tauri.conf.json`.
2. Push a tag such as `v0.1.0`. The [release workflow](../.github/workflows/release.yml) runs every check on Windows and macOS, packs the source download, builds both installers from it without getting anything else, installs each one, opens the window and watches the network, and makes a draft release.
3. Read the draft, then publish it.

`node app/scripts/source.mjs <folder>` makes the source download from the last commit, on Linux. It names the tool Tauri builds the Windows installer with, which has to be updated along with Tauri.

`npm run bundle` makes the installer for the system you are on. On Windows it is in `target/release/bundle/nsis`, and the first run downloads the tool that builds it into `target/.tauri`. With `npm run bundle -- --no-bundle` it leaves two programs in `target/release` instead, which work from any folder as long as they stay together.

# muxboard

A local-only terminal manager built around one question: which agent needs me?

- Design: `docs/design.md`
- Plan: `docs/design.md`

## Build

Needs Rust through rustup (the toolchain is pinned in `rust-toolchain.toml`) and Node 24.

```
cargo build
cargo test
```

Interface checks run in a headless browser and open no window:

```
cd app
npm install
npm test                     # unit tests
node scripts/gate.mjs        # end to end, against a real daemon and real shells
node scripts/shots.mjs out   # screenshots of a sample scene
```

If an older standalone Rust is earlier on `PATH`, put `~/.cargo/bin` first so rustup's cargo is used.

## Run the app

The app starts the `muxboard` binary that sits beside it, so build that first.

```
cargo build -p muxboard
cd app
npm install
npm run tauri dev
```

Closing the window leaves the background process and its terminals running. To stop them, end the `muxboard` process.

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

## Agents

muxboard learns what an agent is doing from the agent's own hooks. Add them once per agent:

```
muxboard hooks install claude --dry-run   # shows what it would add
muxboard hooks install claude
muxboard hooks install codex              # then approve them in Codex with /hooks
```

`muxboard hooks uninstall claude` takes them out again. `muxboard --help` lists the rest.

## Worktrees

Open a folder that is a git repo and its worktrees are listed under it. The + beside the repo's name, or Ctrl+Shift+N (⌘⇧N), makes a new one in `<repo>.worktrees/`, from a new or an existing branch, and starts a shell, Claude Code or Codex in it. Closing a worktree's workspace offers to remove the worktree as well. Branches are never deleted.

## Project commands

A `.muxboard.json` in the repo adds commands to the command palette and prepares new worktrees:

```json
{
  "commands": [
    { "name": "Run the tests", "command": "npm test" },
    { "name": "Reset the database", "command": "npm run db:reset", "confirm": true }
  ],
  "worktree": {
    "setup": "npm ci",
    "layout": [{ "split": "right", "run": "npm run dev" }, { "split": "down" }]
  }
}
```

All of it is optional. Nothing in the file runs until you have approved it, and every change to it has to be approved again. `setup` runs first. If it fails, the rest is not started.

## Settings

`config.json` in the data folder (`%APPDATA%\muxboard`, or `~/Library/Application Support/muxboard`):

```json
{
  "shell": ["pwsh.exe", "-NoLogo"],
  "shell_integration": true,
  "notification_sound": false,
  "keymap": { "split_right": "ctrl+shift+r", "close_pane": null }
}
```

Shell integration is how muxboard knows a terminal's folder and running command. It works in PowerShell, bash, zsh, and bash or zsh inside WSL, after your own startup files.

## Checks

Interface checks run in a headless browser and open no window:

```
cd app
npm install
npm test                     # unit tests
node scripts/gate.mjs        # end to end, against a real daemon and real shells
node scripts/gate-repos.mjs 1  # the same for branches, worktrees and project commands
node scripts/shots.mjs out   # screenshots of a sample scene
```

If an older standalone Rust is earlier on `PATH`, put `~/.cargo/bin` first so rustup's cargo is used.

On Windows, `MUXBOARD_TEST_WSL=1` adds the tests that need a WSL distribution named Ubuntu.

## Run the app

The app starts the `muxboard` binary that sits beside it, so build that first.

```
cargo build -p muxboard
cd app
npm install
npm run tauri dev
```

Closing the window leaves the background process and its terminals running. To stop them, end the `muxboard` process.

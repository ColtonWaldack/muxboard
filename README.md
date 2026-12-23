# muxboard

A local-only terminal manager built around one question: which agent needs me?

- Design: `docs/design.md`
- Plan: `docs/design.md`
- Checking a version by hand: `docs/smoke.md`

## Install

```
cd app
npm ci
npm run bundle
```

On a Mac, follow `docs/build-mac.md`. On Windows this makes an installer in `target/release/bundle/nsis`; the first run downloads the tool that builds it. It installs for your account only and is not signed, so Windows may warn about an unknown publisher. Before uninstalling, run `muxboard hooks uninstall claude` (and `codex`) in a pane, or the agents go on calling a program that is gone. With `npm run bundle -- --no-bundle` it leaves two programs in `target/release` instead, `muxboard-app.exe` and `muxboard.exe`, which work from any folder as long as they stay together.

Closing the window can leave the background process and its terminals running. `muxboard stop` ends both.

## Keys

| | Windows | macOS |
|---|---|---|
| Command palette | Ctrl+Shift+P | ⌘⇧P |
| Next agent that needs you | Ctrl+Shift+J | ⌘J |
| Open project, new worktree | Ctrl+Shift+O, Ctrl+Shift+N | ⌘O, ⌘⇧N |
| New tab, next, previous | Ctrl+Shift+T, Ctrl+Tab, Ctrl+Shift+Tab | ⌘T, ⌃Tab, ⌃⇧Tab |
| Split right, split down, close pane | Alt+Shift+=, Alt+Shift+-, Ctrl+Shift+W | ⌘D, ⌘⇧D, ⌘W |
| Move between panes | Alt+arrows | ⌥⌘ arrows |
| Tab 1 to 9, from the top of the sidebar | Ctrl+Alt+1 to 9 | ⌘1 to ⌘9 |
| Copy, paste | Ctrl+C with text selected, Ctrl+V, or a right click | ⌘C, ⌘V |
| Find, clear scrollback | Ctrl+Shift+F, Ctrl+Shift+K | ⌘F, ⌘K |
| Larger, smaller, normal text | Ctrl+=, Ctrl+-, Ctrl+0 | ⌘=, ⌘-, ⌘0 |
| Open the folder in the editor | Ctrl+Shift+E | ⌘⇧E |
| Settings, sidebar | Ctrl+comma, Ctrl+Shift+B | ⌘comma, ⌘B |

Ctrl+click (⌘click) opens files and web addresses in the output. Files dropped on a pane type their path. In Claude Code and Codex, Shift+Enter starts a new line.

## Build

Needs Rust through rustup (the toolchain is pinned in `rust-toolchain.toml`) and Node 24.

```
cargo build
cargo test
```

## Folders and tabs

The sidebar holds tabs, in folders. "New folder" makes one. Double-click a folder or a tab to rename it, or press F2 on it. Drag tabs and folders to where you want them. A right click, or the ⋯ beside a folder's name, has the rest. Deleting a folder keeps its tabs.

"Open project" opens one tab. A tab of a git repo starts in a folder named after the repo, unless you opened it in a folder of your own.

A tab without a name of yours is called what its agent calls the session. Until the agent has said, it is your first prompt, and without an agent the branch or the folder. `muxboard tab rename <name>` names a tab from inside it.

## Agents

muxboard learns what an agent is doing from the agent's own hooks. Add them once per agent:

```
muxboard hooks install claude --dry-run   # shows what it would add
muxboard hooks install claude
muxboard hooks install codex              # then approve them in Codex with /hooks
```

`muxboard hooks uninstall claude` takes them out again. `muxboard --help` lists the rest.

## Worktrees

In a tab of a git repo, Ctrl+Shift+N (⌘⇧N) makes a new worktree in `<repo>.worktrees/`, from a new or an existing branch, and starts a shell, Claude Code or Codex in it. "Open worktree…", in the folder's menu and the command palette, lists the ones the repo already has. Closing the last tab of a worktree offers to remove the worktree as well. Branches are never deleted.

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

Ctrl+comma (⌘comma) opens `config.json`. Changes apply when you come back to the window. The file is in `%APPDATA%\muxboard`, or in `~/Library/Application Support/muxboard` on a Mac.

```json
{
  "font_family": "JetBrains Mono",
  "font_size": 14,
  "ui_zoom": 1.1,
  "scrollback": 10000,
  "editor": ["cursor"],
  "shell": ["pwsh.exe", "-NoLogo"],
  "shell_integration": true,
  "start": [{ "name": "Claude Code", "command": "claude" }, { "name": "Codex", "command": "codex" }],
  "notification_sound": false,
  "keymap": { "split_right": "ctrl+shift+r", "close_pane": null }
}
```

`start` is what the new worktree dialog offers besides a shell. For an `editor` that muxboard does not know, say where the file goes: `["idea", "--line", "{line}", "{file}"]`. The names for `keymap` are at the top of `app/src/keymap.ts`.

Shell integration is how muxboard knows a terminal's folder and running command. It works in PowerShell, bash, zsh, and bash or zsh inside WSL, after your own startup files.

## Checks

Interface checks run in a headless browser and open no window:

```
cd app
npm install
npm test                     # unit tests
node scripts/gate.mjs        # end to end, against a real daemon and real shells
node scripts/gate-repos.mjs 1     # the same for branches, worktrees and project commands
node scripts/gate-terminal.mjs 2  # and for copy, paste, find, links and settings
node scripts/perf.mjs 3           # speed with 12 panes, see docs/performance.md
node scripts/shots.mjs out   # screenshots of a sample scene
```

If an older standalone Rust is earlier on `PATH`, put `~/.cargo/bin` first so rustup's cargo is used.

On Windows, `MUXBOARD_TEST_WSL=1` adds the tests that need a WSL distribution named Ubuntu. Run those by themselves with `cargo test wsl`: WSL is slow to answer while every other test is running.

## Run it while developing

The app starts the `muxboard` binary that sits beside it, so build that first.

```
cargo build -p muxboard
cd app
npm install
npm run tauri dev
```

A build of its own keeps its hands off the one you use if `MUXBOARD_DATA_DIR` names another folder.

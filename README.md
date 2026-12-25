<div align="center">

<img src="docs/media/logo.png" width="96" alt="" />

# muxboard

**Run many coding agents side by side and see which one needs you.**

A native terminal for Windows and macOS, inspired by [cmux](https://github.com/manaflow-ai/cmux).<br />
No account, no telemetry, works offline.

![Windows and macOS](https://img.shields.io/badge/Windows%20%7C%20macOS-2f6feb) ![Works offline](https://img.shields.io/badge/works-offline-2ea043) ![No telemetry](https://img.shields.io/badge/telemetry-none-2ea043) ![Native, in Rust](https://img.shields.io/badge/native-Rust-b7410e) [![MIT license](https://img.shields.io/badge/license-MIT-8250df)](LICENSE)

**[Download](https://github.com/ColtonWaldack/muxboard/releases/latest)** · [Features](#features) · [Install](#install) · [Shortcuts](#shortcuts) · [Configuration](#configuration) · [Security](#security) · [Compared with cmux](#compared-with-cmux)

<img src="docs/media/attention.gif" width="900" alt="Three agents work. One asks for permission and gets an amber mark in the sidebar, another finishes and gets a check mark. Ctrl+Shift+J goes to the one that asks, and pressed again to the one that has finished." />

</div>

muxboard runs Claude Code, Codex and any other command-line tool in ordinary terminals and lists them in a sidebar. When an agent needs a permission, its row turns amber. When it finishes, it gets a check mark. One shortcut takes you to the agent that has waited longest.

## Features

<table>
<tr>
<td width="36%" valign="top">
<h3>Folders</h3>
Group terminals into colored folders. Drag to move them, double-click to rename, click to collapse. A terminal is named after its agent's session, so you can tell them apart without opening them.
</td>
<td><img src="docs/media/folders.gif" alt="A new folder called Billing is made, two terminals are dragged into it, another is renamed, and a folder is collapsed." /></td>
</tr>
<tr>
<td width="36%" valign="top">
<h3>Git worktrees</h3>
Type part of a branch name to open its worktree. If there is none, muxboard creates it, runs your setup command, arranges the panes and starts the agent you choose. It asks before it creates a new branch and never deletes one.
</td>
<td><img src="docs/media/worktree.gif" alt="Four letters find a branch and Tab fills it in. Its worktree opens with Claude Code in one pane and the tests in another." /></td>
</tr>
<tr>
<td width="36%" valign="top">
<h3>Settings</h3>
Theme, fonts, shell, editor, agents, sounds and shortcuts are in one place. Changes apply immediately.
</td>
<td><img src="docs/media/settings.gif" alt="In the settings the text size is raised, and the terminals behind them follow. Then Codex is connected with a switch, and an action gets a new key by pressing it." /></td>
</tr>
</table>

- **Agent status** comes from the hooks of Claude Code and Codex. Other programs can call for attention with a terminal notification or the bell.
- **Terminals keep running** when you close the window. Open it again and everything is where it was.
- **Split panes** with draggable dividers, and a command palette for every action.
- **Sounds and notifications** when an agent needs you. Choose from eight sounds or the system's own.
- **Find, scrollback and mouse support**, also in programs such as vim and lazygit. Hold Shift to select text in those.
- **Links and file paths** open with Ctrl+click (⌘click on a Mac). `src/main.rs:42` opens in your editor at that line.
- **Project commands** from a `.muxboard.json` in the repo, which run only after you approve them.
- **A command line** for scripts and hooks: `muxboard notify`, `split`, `tab` and `status`.
- **PowerShell, bash, zsh and WSL**, with light and dark themes.
- **Drawn on the graphics card.** There is no web view. The Windows installer is 5 MB. See the [measurements](docs/performance.md).

## Install

Download the file for your system from the **[latest release](https://github.com/ColtonWaldack/muxboard/releases/latest)**.

| | File | First start |
|---|---|---|
| **Windows** | `muxboard_…_x64-setup.exe` | The installer is not signed yet, so SmartScreen shows a warning. Choose *More info*, then *Run anyway*. It installs for your account only. |
| **macOS 13 or later** | `muxboard_…_universal.dmg` | The app is not notarized yet, so macOS blocks it the first time. Allow it under *System Settings → Privacy & Security → Open Anyway*. It runs on Apple silicon and Intel. |

`SHA256SUMS.txt` in the release has the checksums.

### Connect your agents

Open the settings with the gear at the bottom of the sidebar. Under *Agents*, switch on Claude Code, Codex or both. muxboard adds its hooks to the agent's settings and changes nothing else there. Codex then asks you to approve them with `/hooks`.

- To see the hooks before they are added, run `muxboard hooks install claude --dry-run` in a muxboard terminal.
- Agents inside WSL have their own settings. Run `muxboard hooks install claude` in a WSL terminal in muxboard.
- Before you uninstall muxboard, switch the agents off again to remove the hooks.

## Shortcuts

Shortcuts can be changed in the settings, under *Keys*.

| | Windows | macOS |
|---|---|---|
| **Next agent that needs you** | Ctrl+Shift+J | ⌘J |
| **Command palette** | Ctrl+Shift+P | ⌘⇧P |
| New, next, previous terminal | Ctrl+Shift+T, Ctrl+Tab, Ctrl+Shift+Tab | ⌘T, ⌃Tab, ⌃⇧Tab |
| Split right, split down, close pane | Alt+Shift+=, Alt+Shift+-, Ctrl+Shift+W | ⌘D, ⌘⇧D, ⌘W |
| Move between panes | Alt+arrows | ⌥⌘ arrows |
| Open project, open or create a worktree | Ctrl+Shift+O, Ctrl+Shift+N | ⌘O, ⌘⇧N |

<details>
<summary>More shortcuts</summary>

| | Windows | macOS |
|---|---|---|
| Terminal 1 to 9 in the sidebar | Ctrl+Alt+1 to 9 | ⌘1 to ⌘9 |
| Copy, paste | Ctrl+C with text selected, Ctrl+V, or right-click | ⌘C, ⌘V |
| Scroll up or down a page | Shift+PageUp, Shift+PageDown | ⇧PageUp, ⇧PageDown |
| Find, clear scrollback | Ctrl+Shift+F, Ctrl+Shift+K | ⌘F, ⌘K |
| Larger, smaller, normal text | Ctrl+=, Ctrl+-, Ctrl+0 | ⌘=, ⌘-, ⌘0 |
| Open the folder in the editor | Ctrl+Shift+E | ⌘⇧E |
| Settings, show or hide the sidebar | Ctrl+comma, Ctrl+Shift+B | ⌘comma, ⌘B |
| New line in Claude Code and Codex | Shift+Enter | ⇧Enter |

</details>

## Configuration

<details>
<summary><b>Project commands and worktree setup</b> (<code>.muxboard.json</code>)</summary>

<br />

Add this file to a repo to put commands in the palette and to prepare new worktrees. Every part is optional.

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

`setup` runs first. If it fails, nothing else is started. New worktrees go to `<repo>.worktrees/`. When you close the last terminal in a worktree, muxboard offers to remove the worktree too.

</details>

<details>
<summary><b>Settings file</b> (<code>config.json</code>)</summary>

<br />

The settings are stored in `%APPDATA%\muxboard\config.json` on Windows and `~/Library/Application Support/muxboard/config.json` on macOS. You can edit the file by hand. Changes apply when you switch back to muxboard.

```json
{
  "theme": "system",
  "folder_colors": true,
  "font_family": "JetBrains Mono",
  "font_size": 14,
  "ui_zoom": 1.1,
  "scrollback": 10000,
  "editor": ["cursor"],
  "shell": ["pwsh.exe", "-NoLogo"],
  "shell_integration": true,
  "start": [{ "name": "Claude Code", "command": "claude" }, { "name": "Codex", "command": "codex" }],
  "notification_sound": "chime",
  "keymap": { "split_right": "ctrl+shift+r", "close_pane": null }
}
```

| Setting | Values |
|---|---|
| `theme` | `dark` (the default), `light` or `system` |
| `editor` | A command. If muxboard does not know the editor, include the placeholders: `["idea", "--line", "{line}", "{file}"]` |
| `start` | What a new worktree can start with, besides a shell |
| `notification_sound` | `none`, `system`, `chime`, `bell`, `ping`, `marimba`, `pluck`, `knock`, `pop` or `rise` |
| `keymap` | The action names are in [`keymap.rs`](crates/core/src/keymap.rs). `null` removes a shortcut |
| `shell_integration` | Lets muxboard show a terminal's folder and running command. Works in PowerShell, bash and zsh, also inside WSL |

</details>

<details>
<summary><b>Command line</b> (<code>muxboard</code>)</summary>

<br />

Commands act on the terminal they run in, or on another one with `--pane`.

| Command | What it does |
|---|---|
| `muxboard notify "Deploy finished"` | Marks the pane as needing you |
| `muxboard status set tests "2 failing"` | Shows a short text on the terminal's row. `status clear tests` removes it |
| `muxboard split right` | Splits the pane. Also `split down` |
| `muxboard tab new --name Logs` | Opens a new terminal. `tab rename` renames one |
| `muxboard list --json` | Lists all panes with their state and folder |
| `muxboard stop` | Ends the background process and all terminals |

For security, no command can type into a terminal or choose what runs in it. Programs can also call for attention with the standard sequences OSC 9, 99 and 777.

</details>

## Privacy

muxboard makes no network connections. It has no account, telemetry, crash reports or update check. Its build fails if a networking library is included, and every release is installed on a clean Windows and a clean Mac and monitored for connections before it is published.

The programs you run in it, such as Claude Code, use the network as usual. Web links open in your browser.

Your layout and settings are stored in local files. Terminal output and prompts are never written to disk.

## Security

Terminal output can come from anywhere, so muxboard treats it as untrusted.

| Risk | Protection |
|---|---|
| Malicious terminal output | Escape sequences cannot type into your shell, access your clipboard or make your computer contact another one |
| Malicious clipboard content | Control characters are removed. If pasted lines would run immediately, muxboard shows them and asks first |
| A repo with a `.muxboard.json` | Nothing in it runs until you approve it. Any change to the file needs a new approval |
| Misleading links | The real address is shown before you open a link. Files open in an editor and are never executed |
| Other programs under your account | They cannot type into your terminals or read their content through muxboard. They can list terminal names and folders |
| Other accounts on your computer | They cannot connect to muxboard |

muxboard starts agents without wrappers or extra flags and does not change their permission mode.

muxboard is new software. It has had two security reviews, both done by AI, and no outside audit. The findings are fixed or documented in [SECURITY.md](SECURITY.md), which also covers known limits and how to report a problem.

## Compared with cmux

muxboard takes its idea from cmux. It shares no code with cmux and is not affiliated with it. cmux is the better choice if you want a built-in browser, SSH or cloud machines on a Mac. muxboard runs on Windows too and stays offline.

| | muxboard | cmux |
|---|---|---|
| Systems | Windows and macOS | macOS |
| Shows which agent needs you | Yes | Yes |
| Splits, vertical tabs, scripting | Yes | Yes |
| Terminals keep running after you quit | Yes | With its optional tmux mode |
| Built-in browser, SSH, cloud machines | No | Yes |
| Telemetry | None | On by default, can be switched off |
| Update checks | None | Automatic |
| Built with | Rust, [GPUI](https://gpui.rs), Alacritty's terminal engine | Swift, AppKit, Ghostty |

<sub>Based on cmux's public README and source on 23 December 2026 (version 0.65). Corrections are welcome.</sub>

## Build from source

You need [git](https://git-scm.com/downloads). The script asks before it installs anything else that is missing: Rust, and the compiler from Apple or Microsoft. On Windows the compiler takes several GB.

**macOS**

```sh
git clone https://github.com/ColtonWaldack/muxboard.git && muxboard/build.sh
```

**Windows**, in PowerShell

```powershell
git clone https://github.com/ColtonWaldack/muxboard.git; muxboard\build.cmd
```

To build offline, download `muxboard-<version>-source.zip` from the [latest release](https://github.com/ColtonWaldack/muxboard/releases/latest). It includes the source of every dependency. Unpack it and run `sh build.sh` or `build.cmd`. The released installers are built from the same file.

See [Development](docs/development.md) for running, testing and releasing muxboard, and [Design](docs/design.md) for how it works.

## License

[MIT](LICENSE). The licenses of the open source software in muxboard are in `THIRD-PARTY-NOTICES.txt`, which is installed with the app.

<sub>The recordings show the real interface with sample data.</sub>

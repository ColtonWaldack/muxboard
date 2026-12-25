<div align="center">

<img src="docs/media/logo.png" width="96" alt="" />

# muxboard

**Run many coding agents side by side, and see at a glance which one needs you.**

A native terminal for macOS **and** Windows, inspired by [cmux](https://github.com/manaflow-ai/cmux).<br />
No account, no telemetry, no online calls.

![macOS and Windows](https://img.shields.io/badge/macOS%20%7C%20Windows-2f6feb) ![Works offline](https://img.shields.io/badge/works-offline-2ea043) ![No telemetry](https://img.shields.io/badge/telemetry-none-2ea043) ![Native, in Rust](https://img.shields.io/badge/native-Rust-b7410e) [![MIT license](https://img.shields.io/badge/license-MIT-8250df)](LICENSE)

**[Download](https://github.com/ColtonWaldack/muxboard/releases/latest)** · [Features](#features) · [Offline](#offline-by-design) · [Security](#security) · [Compared with cmux](#compared-with-cmux) · [Keys](#keys)

<img src="docs/media/attention.gif" width="900" alt="Three agents work. One asks for permission and gets an amber mark in the sidebar, another finishes and gets a check mark. Ctrl+Shift+J goes to the one that asks, and pressed again to the one that has finished." />

</div>

With five agents running, the hard part is noticing which one has stopped to ask you something. In muxboard, agents work in ordinary terminals, listed in a sidebar. When one needs a permission, its row turns amber. When one has finished, it gets a check mark. One key takes you to whoever has waited longest.

## Features

<table>
<tr>
<td width="36%" valign="top">
<h3>Folders with names and colors</h3>
Sort your terminals into folders. Drag them around, rename anything with a double click, and collapse what you don't need. A terminal takes the name its agent gives the session, so you can tell "CSV import" from "Rounding errors" without opening either.
</td>
<td><img src="docs/media/folders.gif" alt="A new folder called Billing is made, two terminals are dragged into it, another is renamed, and a folder is collapsed." /></td>
</tr>
<tr>
<td width="36%" valign="top">
<h3>A worktree per task</h3>
Type a few letters of a branch, press Tab to take it and Enter to go there. If it has no worktree yet, muxboard makes one, runs your setup command, lays out the panes and starts Claude Code or Codex in it. A new name asks before it creates the branch. Branches are never deleted.
</td>
<td><img src="docs/media/worktree.gif" alt="Four letters find a branch and Tab fills it in. Its worktree opens with Claude Code in one pane and the tests in another." /></td>
</tr>
<tr>
<td width="36%" valign="top">
<h3>Settings without a restart</h3>
Theme, text and fonts, your shell and editor, which agents report to muxboard, and every key are in one place. A change applies as you make it. To give an action another key, click it and press the new one.
</td>
<td><img src="docs/media/settings.gif" alt="In the settings the text size is raised, and the terminals behind them follow. Then Codex is connected with a switch, and an action gets a new key by pressing it." /></td>
</tr>
</table>

- **Status that isn't guessed.** Claude Code and Codex report it themselves, through their hooks. Other programs can ask for you with a standard notification or the bell. muxboard never reads the output to guess what is going on.
- **Terminals that outlive the window.** Close the window, or lose it to a crash, and your agents keep working. Open it again and everything is where it was.
- **Split panes** with a divider you can drag, keys that you can change, and a command palette for the ones you don't remember.
- **The mouse works** in vim, lazygit and other programs that use it. Hold Shift to select text there.
- **Hear when an agent needs you.** Choose from eight sounds or the system's own. A desktop notification comes as well while you are in another app.
- **Project commands** in a `.muxboard.json`, which run only after you have approved the file.
- **Scriptable.** `muxboard notify`, `split`, `tab` and `status` work from any script or hook. None of them can type into a terminal.
- **Clickable paths.** Ctrl+click (⌘click) opens `src/main.rs:42` in your editor at that line.
- **At home on both systems.** PowerShell, bash, zsh and WSL, light and dark, the window controls you know.
- **Small and quick.** The graphics card draws the window, with no browser inside. The Windows installer is 5 MB ([measurements](docs/performance.md)).

## Install

Get the file for your system from the **[latest release](https://github.com/ColtonWaldack/muxboard/releases/latest)**. `SHA256SUMS.txt` beside it lets you check the download.

| | File | On the first start |
|---|---|---|
| **Windows** | `muxboard_…_x64-setup.exe` | The installer is not signed yet, so SmartScreen warns. Choose *More info*, then *Run anyway*. It installs for your account only. |
| **macOS 13+** | `muxboard_…_universal.dmg` | Not notarized yet, so macOS blocks it once. Allow it under *System Settings → Privacy & Security → Open Anyway*. For Apple silicon and Intel. |

Then let muxboard hear from your agents: open the **settings** with the gear at the bottom of the sidebar, and under *Agents* switch on Claude Code, Codex or both. This adds a few hooks to the agent's own settings and leaves everything else in them alone. Codex asks you to approve them with `/hooks`.

To see what would be added first, run `muxboard hooks install claude --dry-run` in a terminal of muxboard. An agent inside WSL has settings of its own, so run `muxboard hooks install claude` in a WSL terminal of muxboard.

Before you remove the app, switch the agents off again. That takes the hooks out.

## Offline by design

muxboard has no server to talk to. There is no crash reporting and no update check either. It has no browser inside, and it cannot be built with a networking library in it.

Every release is installed on a clean Windows and a clean Mac, opened, and watched. If it connects to another computer, the release fails.

What still goes online is what you run in it. Agents such as Claude Code talk to their own services, and a web address you Ctrl+click opens in your browser.

Your layout, names and settings are plain files in your own data folder. Terminal output and prompts are never written to disk.

## Security

A terminal shows text from everywhere: logs, web pages, other people's repos, whatever an agent prints. muxboard is built to treat all of it as hostile.

| If someone… | then |
|---|---|
| prints escape sequences at you | they cannot type into your shell, read or set your clipboard, or make your PC contact another computer |
| puts something nasty in your clipboard | control characters are removed, so a paste cannot press keys. If the pasted lines would run at once, you see them first and are asked |
| hands you a repo with a `.muxboard.json` | nothing in it runs until you have seen every command and approved it, and any change asks again |
| makes a link that lies | the real address shows before you open it. Files open in an editor and are never run |
| runs another app under your account | it cannot type into your terminals through muxboard, or read what is in them. Only muxboard's own window can. It can list their names and folders |
| has another account on your computer | the background process does not answer them, and the window checks that they have not taken its place |

It starts your agents as you would, without wrappers or extra flags, and never changes their permission mode.

No software can promise to have no holes, and this one is young. Its code has been searched for security problems twice, both times by an AI. What that found is fixed or documented. Dependencies are checked for known vulnerabilities before every release. [SECURITY.md](SECURITY.md) has the details, the limits, and how to report a problem.

## Compared with cmux

The idea comes from cmux. muxboard shares no code with it and is not affiliated with it. Choose cmux if you want its browser, SSH and cloud machines on a Mac. Choose muxboard if you work on Windows, or want a tool that stays on your computer.

| | muxboard | cmux |
|---|---|---|
| Systems | macOS and Windows | macOS |
| Shows which agent needs you | ✅ | ✅ |
| Splits, vertical tabs, scripting | ✅ | ✅ |
| Terminals keep running after you quit | ✅ Built in | With its optional tmux mode |
| Telemetry | None | On unless you switch it off |
| Update checks | None | Automatic |
| Built-in browser, SSH, cloud machines | No | ✅ |
| Built with | Rust, [GPUI](https://gpui.rs), Alacritty's terminal | Swift, AppKit, Ghostty |

<sub>From cmux's public README and source on 23 December 2026 (version 0.65). Corrections are welcome.</sub>

## Keys

| | Windows | macOS |
|---|---|---|
| **Next agent that needs you** | Ctrl+Shift+J | ⌘J |
| **Command palette** | Ctrl+Shift+P | ⌘⇧P |
| New terminal, next, previous | Ctrl+Shift+T, Ctrl+Tab, Ctrl+Shift+Tab | ⌘T, ⌃Tab, ⌃⇧Tab |
| Split right, split down, close pane | Alt+Shift+=, Alt+Shift+-, Ctrl+Shift+W | ⌘D, ⌘⇧D, ⌘W |
| Move between panes | Alt+arrows | ⌥⌘ arrows |
| Open project, go to a branch or start a new one | Ctrl+Shift+O, Ctrl+Shift+N | ⌘O, ⌘⇧N |

<details>
<summary>All the others</summary>

| | Windows | macOS |
|---|---|---|
| Terminal 1 to 9, from the top of the sidebar | Ctrl+Alt+1 to 9 | ⌘1 to ⌘9 |
| Copy, paste | Ctrl+C with text selected, Ctrl+V, or a right click | ⌘C, ⌘V |
| Scroll back a page | Shift+PageUp | ⇧PageUp |
| Find, clear scrollback | Ctrl+Shift+F, Ctrl+Shift+K | ⌘F, ⌘K |
| Larger, smaller, normal text | Ctrl+=, Ctrl+-, Ctrl+0 | ⌘=, ⌘-, ⌘0 |
| Open the folder in the editor | Ctrl+Shift+E | ⌘⇧E |
| Settings, show or hide the sidebar | Ctrl+comma, Ctrl+Shift+B | ⌘comma, ⌘B |
| New line in Claude Code and Codex | Shift+Enter | ⇧Enter |

</details>

## Make it yours

<details>
<summary><b>Project commands and worktree setup</b> (<code>.muxboard.json</code>)</summary>

<br />

Put this in a repo to add commands to the palette and to prepare new worktrees. All of it is optional.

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

`setup` runs first. If it fails, the rest is not started. New worktrees go to `<repo>.worktrees/`. When you close the last terminal in one, muxboard offers to remove it as well.

</details>

<details>
<summary><b>Settings as a file</b> (<code>config.json</code>)</summary>

<br />

The settings are saved in `config.json`, in `%APPDATA%\muxboard` on Windows and `~/Library/Application Support/muxboard` on a Mac. *Open config.json* in the settings opens it. You can edit it by hand, and your changes apply when you come back to muxboard.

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

`theme` is `dark`, `light` or `system`. `start` is what the new worktree dialog offers besides a shell. For an `editor` that muxboard does not know, say where the file goes: `["idea", "--line", "{line}", "{file}"]`. `notification_sound` is `none`, `system`, `chime`, `bell`, `ping`, `marimba`, `pluck`, `knock`, `pop` or `rise`. The names for `keymap` are at the top of [`keymap.rs`](crates/core/src/keymap.rs).

Shell integration is how muxboard knows a terminal's folder and running command. It works in PowerShell, bash, zsh, and bash or zsh inside WSL, after your own startup files.

</details>

<details>
<summary><b>Scripting</b> (<code>muxboard</code>)</summary>

<br />

Commands act on the terminal they run in, or on another with `--pane`.

| Command | Does |
|---|---|
| `muxboard notify "Deploy finished"` | Marks the pane as needing you |
| `muxboard status set tests "2 failing"` | Shows a short text on the terminal's row in the sidebar. `status clear tests` removes it |
| `muxboard split right` | Splits the pane. `split down` does so the other way |
| `muxboard tab new --name Logs` | Opens a terminal in the sidebar. `tab rename` names one |
| `muxboard list --json` | Lists every pane with its state and folder |
| `muxboard stop` | Ends the background process and every terminal |

No command types into a terminal or chooses what runs in one, so that no other app can. Tools that know nothing of muxboard can still ask for you, with the notification sequences OSC 9, 99 and 777.

</details>

## Build it yourself

You need [git](https://git-scm.com/downloads). One line does the rest.

**Mac**, in the Terminal:

```sh
git clone https://github.com/ColtonWaldack/muxboard.git && muxboard/build.sh
```

**Windows**, in PowerShell:

```powershell
git clone https://github.com/ColtonWaldack/muxboard.git; muxboard\build.cmd
```

It builds muxboard and installs it. If Rust or the compiler from Apple or Microsoft is missing, it asks before it gets them. On Windows the compiler takes several GB. An app you built yourself usually opens without the warnings above.

**With every package included:** `muxboard-<version>-source.zip` from the [latest release](https://github.com/ColtonWaldack/muxboard/releases/latest) also holds the code of everything muxboard is built from. Unpack it and run `sh build.sh` on a Mac or `build.cmd` on Windows. With Rust and the compiler in place, it builds without a connection. The installers in the release are built from this same file.

[Development](docs/development.md) covers running it from source, the checks and releases. [Design](docs/design.md) explains how it works and why.

## License

[MIT](LICENSE). The licenses of the open source software in muxboard come with the app, in `THIRD-PARTY-NOTICES.txt`.

<sub>The pictures show the real interface with sample data.</sub>

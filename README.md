<div align="center">

<img src="docs/media/logo.png" width="96" alt="" />

# muxboard

**Run many coding agents side by side, and see at a glance which one needs you.**

A local-only alternative to [cmux](https://github.com/manaflow-ai/cmux) for macOS **and** Windows.<br />
No account, no telemetry, no online calls.

![macOS and Windows](https://img.shields.io/badge/macOS%20%7C%20Windows-2f6feb) ![Works offline](https://img.shields.io/badge/works-offline-2ea043) ![No telemetry](https://img.shields.io/badge/telemetry-none-2ea043) ![Rust and Tauri 2](https://img.shields.io/badge/Rust-Tauri%202-b7410e) [![MIT license](https://img.shields.io/badge/license-MIT-8250df)](LICENSE)

**[Download](https://github.com/ColtonWaldack/muxboard/releases/latest)** · [Features](#features) · [Offline](#offline-by-design) · [Security](#security) · [Compared with cmux](#compared-with-cmux) · [Keys](#keys)

<img src="docs/media/attention.gif" width="900" alt="Two agents start to need attention: an amber dot appears in the sidebar and an amber ring around the pane. Pressing Command J goes to the one that has waited longest, then to the next." />

</div>

With five agents running, the hard part is noticing which one has stopped to ask you something. muxboard is a terminal built around that question. Agents work in ordinary terminals. The moment one needs a permission or has finished, its tab turns amber and says why, and one key takes you to whoever has waited longest.

## Features

<table>
<tr>
<td width="36%" valign="top">
<h3>Folders and named tabs</h3>
Sort your work into folders you name. Drag tabs between them, rename anything with a double click, and collapse what you don't need. A tab takes the name its agent gives the session, so you can tell "CSV import" from "VAT rounding" without opening either.
</td>
<td><img src="docs/media/folders.gif" alt="A new folder called Billing is made, two tabs are dragged into it, and a tab is renamed." /></td>
</tr>
<tr>
<td width="36%" valign="top">
<h3>A worktree per task</h3>
Type a few letters of a branch, press Tab to take it and Enter to go there. If it has no worktree yet, muxboard makes one, runs your setup command, lays out the panes and starts Claude Code or Codex in it. A new name asks before it creates the branch. Branches are never deleted.
</td>
<td><img src="docs/media/worktree.gif" alt="Four letters find a branch and Tab fills it in. Its worktree opens with Claude Code in one pane and the tests in another. Then the command palette finds the project's test command." /></td>
</tr>
<tr>
<td width="36%" valign="top">
<h3>Settings that show at once</h3>
Everything is in one window: text and fonts, your shell and editor, which agents report to muxboard, and every key. A change applies as you make it. To give an action another key, click it and press the new one.
</td>
<td><img src="docs/media/settings.gif" alt="In the settings the text size is raised, and the terminals behind them follow. Then Codex is connected with a switch, and an action gets a new key by pressing it." /></td>
</tr>
</table>

- **Status you can trust.** It comes from the agent's own hooks (Claude Code and Codex) or from standard notification sequences. It is never guessed from output.
- **Terminals that outlive the window.** Close the window, or lose it to a crash, and your agents keep working. Open it again and everything is where it was.
- **Split panes** with a draggable divider, full keyboard control, and a command palette for the rest.
- **Hear when an agent needs you.** Choose from eight sounds or the system's own. A desktop notification comes as well while you are in another app.
- **Project commands** in a `.muxboard.json`, which run only after you have approved the file.
- **Scriptable.** `muxboard notify`, `split`, `tab` and `status` work from any script or hook. None of them can type into a terminal.
- **Clickable paths.** Ctrl+click (⌘click) opens `src/main.rs:42` in your editor at that line.
- **At home on both systems.** PowerShell, bash, zsh and WSL, light and dark, native window controls.
- **Small.** The Windows installer is 3 MB. Twelve idle terminals use under 1% of one processor core ([measurements](docs/performance.md)).

## Install

Get the file for your system from the **[latest release](https://github.com/ColtonWaldack/muxboard/releases/latest)**. `SHA256SUMS.txt` beside it lets you check the download.

| | File | On the first start |
|---|---|---|
| **Windows** | `muxboard_…_x64-setup.exe` | The installer is not signed yet, so SmartScreen warns. Choose *More info*, then *Run anyway*. It installs for your account only. |
| **macOS 13+** | `muxboard_…_universal.dmg` | Not notarized yet, so macOS blocks it once. Allow it under *System Settings → Privacy & Security → Open Anyway*. For Apple silicon and Intel. |

Then let muxboard hear from your agents: open the **settings** with the gear at the bottom of the sidebar, and under *Agents* switch on Claude Code, Codex or both. This adds a few hooks to the agent's own settings and leaves everything else in them alone. Codex asks you to approve them with `/hooks`.

Switch them off again before you remove the app. In a terminal, `muxboard hooks install claude --dry-run` shows what is added, and `muxboard hooks uninstall claude` takes it out. An agent inside WSL has settings of its own, so there you run `muxboard hooks install claude` in a WSL terminal of muxboard.

## Offline by design

muxboard has no server to talk to. There is no account, no telemetry, no crash reporting and no update check. No networking library is built into it, and its window may load only its own files. On Windows the window is drawn by Microsoft's WebView2, which would go online by itself, so muxboard starts it with its networking switched off.

Every release is installed on a clean Windows and a clean Mac, opened, and watched. If it connects to another computer, the release fails.

What still goes online is what you run in it. Agents such as Claude Code talk to their own services, and a web address you Ctrl+click opens in your browser. On a PC without Microsoft's WebView2, which is part of Windows 11, the *installer* fetches it from Microsoft once.

Your layout, tab names and settings are plain files in your own data folder. Terminal output and prompts are never written to disk.

## Security

A terminal shows text from everywhere: logs, web pages, other people's repos, whatever an agent prints. muxboard is built to treat all of it as hostile.

| If someone… | then |
|---|---|
| prints escape sequences at you | they cannot type into your shell, read or set your clipboard, or make your PC contact another computer |
| puts something nasty in your clipboard | control characters are removed, so a paste cannot break out and run. If pasted lines would run by themselves, you see them first and are asked |
| hands you a repo with a `.muxboard.json` | nothing in it runs until you have seen every command and approved it, and any change asks again |
| makes a link that lies | the real address shows before you open it. Files open in an editor and are never run |
| gets another app on your computer to try | it cannot type into your terminals or read them through muxboard. Only muxboard's own window can |
| has another account on your computer | the background process does not answer them, and the window checks that they have not taken its place |

It never adds flags to your agents, never changes their permission mode, and puts nothing in front of them on your `PATH`.

No software can promise to have no holes, and this one is young. It has had one security review, whose findings are fixed or documented. Dependencies are checked for known vulnerabilities before every release. [SECURITY.md](SECURITY.md) has the details, the limits, and how to report a problem.

## Compared with cmux

The idea comes from cmux. muxboard shares no code with it and is not affiliated with it. Choose cmux if you want its browser, SSH and cloud machines on a Mac. Choose muxboard if you want Windows, or a tool that stays on your computer.

| | muxboard | cmux |
|---|---|---|
| Systems | macOS and Windows | macOS |
| Shows which agent needs you | ✅ | ✅ |
| Splits, vertical tabs, scripting | ✅ | ✅ |
| Terminals keep running after you quit | ✅ Built in | With its optional tmux mode |
| Telemetry | None | On unless you switch it off |
| Update checks | None | Automatic |
| Built-in browser, SSH, cloud machines | No | ✅ |
| Built with | Rust, Tauri, xterm.js | Swift, AppKit, Ghostty |

<sub>From cmux's public README and source on 23 December 2026 (version 0.65). Corrections are welcome.</sub>

## Keys

| | Windows | macOS |
|---|---|---|
| **Next agent that needs you** | Ctrl+Shift+J | ⌘J |
| **Command palette** | Ctrl+Shift+P | ⌘⇧P |
| New tab, next, previous | Ctrl+Shift+T, Ctrl+Tab, Ctrl+Shift+Tab | ⌘T, ⌃Tab, ⌃⇧Tab |
| Split right, split down, close pane | Alt+Shift+=, Alt+Shift+-, Ctrl+Shift+W | ⌘D, ⌘⇧D, ⌘W |
| Move between panes | Alt+arrows | ⌥⌘ arrows |
| Open project, go to a branch or start a new one | Ctrl+Shift+O, Ctrl+Shift+N | ⌘O, ⌘⇧N |

<details>
<summary>All the others</summary>

| | Windows | macOS |
|---|---|---|
| Tab 1 to 9, from the top of the sidebar | Ctrl+Alt+1 to 9 | ⌘1 to ⌘9 |
| Rename the folder or tab that has the focus | F2 | F2 |
| Copy, paste | Ctrl+C with text selected, Ctrl+V, or a right click | ⌘C, ⌘V |
| Find, clear scrollback | Ctrl+Shift+F, Ctrl+Shift+K | ⌘F, ⌘K |
| Larger, smaller, normal text | Ctrl+=, Ctrl+-, Ctrl+0 | ⌘=, ⌘-, ⌘0 |
| Open the folder in the editor | Ctrl+Shift+E | ⌘⇧E |
| Settings, sidebar | Ctrl+comma, Ctrl+Shift+B | ⌘comma, ⌘B |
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

`setup` runs first. If it fails, the rest is not started. New worktrees go to `<repo>.worktrees/`. Closing the last tab of one offers to remove it as well.

</details>

<details>
<summary><b>Settings as a file</b> (<code>config.json</code>)</summary>

<br />

The settings window writes this file, and *Open config.json* in it opens it. You can edit it by hand or keep it with your other dotfiles. Changes apply when you come back to the window. It is in `%APPDATA%\muxboard`, or in `~/Library/Application Support/muxboard` on a Mac.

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
  "notification_sound": "chime",
  "keymap": { "split_right": "ctrl+shift+r", "close_pane": null }
}
```

`start` is what the new worktree dialog offers besides a shell. For an `editor` that muxboard does not know, say where the file goes: `["idea", "--line", "{line}", "{file}"]`. `notification_sound` is `none`, `system`, `chime`, `bell`, `ping`, `marimba`, `pluck`, `knock`, `pop` or `rise`. The names for `keymap` are at the top of [`keymap.ts`](app/src/keymap.ts).

Shell integration is how muxboard knows a terminal's folder and running command. It works in PowerShell, bash, zsh, and bash or zsh inside WSL, after your own startup files.

</details>

<details>
<summary><b>Scripting</b> (<code>muxboard</code>)</summary>

<br />

Commands act on the terminal they run in, or on another with `--pane`.

| Command | Does |
|---|---|
| `muxboard notify "Deploy finished"` | Marks the pane as needing you |
| `muxboard status set tests "2 failing"` | Shows a short text on the tab's row. `status clear tests` removes it |
| `muxboard split right` | Splits the pane. `split down` does so the other way |
| `muxboard tab new --name Logs` | Opens a tab. `tab rename` names one |
| `muxboard list --json` | Lists every pane with its state and folder |
| `muxboard stop` | Ends the background process and every terminal |

No command types into a terminal or chooses what runs in one, so that no other app can. Any other tool can call for you with the notification sequences OSC 9, 99 and 777.

</details>

## Build it yourself

One line, and nothing but [git](https://git-scm.com/downloads) needed beforehand.

**Mac**, in the Terminal:

```sh
git clone https://github.com/ColtonWaldack/muxboard.git && muxboard/build.sh
```

**Windows**, in PowerShell:

```powershell
git clone https://github.com/ColtonWaldack/muxboard.git; muxboard\build.cmd
```

It asks before it gets what you don't have yet, builds muxboard, and installs it. What it may get is Rust, Node (into that folder only) and the compiler from Apple or Microsoft, which on Windows takes several GB. An app you built yourself usually opens without the warnings above.

**With every package included:** `muxboard-<version>-source.zip` from the [latest release](https://github.com/ColtonWaldack/muxboard/releases/latest) also holds the code of everything muxboard is built from, about 235 MB. Unpack it and run `sh build.sh` on a Mac or `build.cmd` on Windows. With Rust, Node and the compiler in place, it builds without a connection. The installers in the release are built from this same file.

[Development](docs/development.md) covers running it from source, the checks and releases. [Design](docs/design.md) explains how it works and why.

## License

[MIT](LICENSE). The licenses of the open source software in muxboard come with the app, in `THIRD-PARTY-NOTICES.txt`.

<sub>The pictures show the real interface with sample data.</sub>

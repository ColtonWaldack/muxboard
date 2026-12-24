# Design

muxboard runs many terminals side by side and answers one question: which agent needs me? This page explains how it works and why. The [README](../README.md) says how to use it, and [SECURITY.md](../SECURITY.md) what it defends against.

It takes its idea from cmux, but none of its code. cmux is GPL-3.0; no cmux source, assets or names are used.

## Parts

```
+---------------------+   local socket   +------------------------+
| Window              | <--------------> | Daemon                 |
| muxboard-app        |                  | muxboard daemon        |
| draws, reads keys   |                  | terminals, state, git  |
+---------------------+                  +------------------------+
                       muxboard command  -----------^
                       (the same program as the daemon)
```

| Folder | Holds |
|---|---|
| `crates/core` | What the others share: model, split tree, output scanner, protocol, git, settings, keys |
| `crates/cli` | The program `muxboard`: the daemon and the command line |
| `crates/term` | What is on a terminal's screen, kept with Alacritty's terminal. It draws nothing |
| `crates/window` | The program `muxboard-app`: the window, drawn on the graphics card with [GPUI](https://gpui.rs) |
| `crates/bundle` | Makes the installers |

The **daemon** owns every terminal, the model below and the saved layout. It has no window, and it is the only process that has to stay alive. So terminals keep running when the window closes or crashes. They also survive an update, unless it changes the protocol version.

- The window starts the daemon if none answers, detached from itself.
- The daemon ends by itself when it has no terminals and no client.
- After a reboot the saved layout comes back, with fresh shells in the saved folders.

**The socket** is a Unix domain socket on a Mac (mode 0600, in a folder with mode 0700) and a named pipe for the current user on Windows. Frames have a length and a one-byte type. Control messages are JSON; terminal output and input are raw bytes. The first message each way carries a protocol version. If they differ, the window offers to restart the daemon. `stop_all` never changes, so any version can end any other.

**A window that falls behind** a terminal by more than 1 MB is sent nothing more of it until it has caught up, and then a replay. A flood never slows the program down, and nothing piles up while the window is hidden.

## Model

```
Repo       { id, root, name }
Workspace  { id, repo, folder, is_worktree, tabs[], active_tab }    a folder on disk that has tabs open
Folder     { id, name, root?, own, collapsed, color, tabs[] }           a folder in the sidebar
Tab        { id, name?, placed, layout, focused_pane, statuses }
Layout     = Split { dir, ratio, a, b } | Leaf { pane }
Pane       { id, command, cwd, branch, title?, prompt?, running?, state, exit_code? }
```

- The sidebar is the only list of tabs. The folders come first, then the tabs outside any folder. Nothing reorders it but the user. On screen a tab is called a terminal.
- A tab in a git repo goes into a folder named after the repo, made when it is first needed and gone with its last tab. Once the user has put a tab somewhere, it stays there.
- **A tab's name** is the first of these that exists: the name the user gave it, the title its agent gives the session, the first prompt of the session, the branch, the folder's name. A terminal title counts only while an agent runs in the pane.
- A row shows its most urgent pane: needs, then working, then idle. A collapsed folder does the same for its tabs.
- `state` and `running` are separate. `running` is the shell command in progress and is only shown as text. It never makes a row look busy.

## Attention

Status has to be right to be useful, so it is only ever set by an explicit event, and never guessed from output.

**Sources, in this order**

1. **Agent hooks.** The agent's own hooks call `muxboard hook <agent> <event>`. The call prints nothing, always succeeds and gives up after 8 seconds, so it cannot disturb the agent.
2. **Notification sequences** in the output: OSC 9, 99, 777 and the bell. They work through SSH and WSL. Once a pane has had a hook event, they no longer change its state until that session ends, so the two can never disagree.
3. **The process ending.**

**Rules**

- *Working* begins with a prompt, or with a tool call if the agent goes on without one, and ends with the turn.
- A turn that ends only to wait for the agent's own background tasks still counts as working. One that leaves a shell running, such as a dev server, counts as finished.
- *Done* is news. It never appears on a pane you are looking at, and looking at the pane clears it.
- *A permission* is a question. It is hidden while you look at the pane, but only an answer settles it. If you leave without answering, it comes back with its original wait time.
- What the agent says and what it is asked are never written to disk. The session's title is, so that a tab keeps its name.

**No wrappers.** muxboard never puts anything ahead of an agent on `PATH`, never adds to its command line, and never changes its permission mode. Hooks are only added when the user asks for it, and can be taken out again without a trace.

## Folders and commands of a shell

muxboard adds a small script when it starts zsh, bash or PowerShell, after the user's own startup files. It reports the folder on every prompt and, where the shell allows it, when a command starts and ends. The branch is read from git's files on each prompt and agent event, so nothing polls. The bash that comes with macOS can only report the folder.

## Worktrees

- Opening a project opens one tab, however many worktrees it has. The others are in a searchable list.
- A branch that is checked out somewhere is gone to, as git allows that only once. One that is not gets a worktree in `<repo>.worktrees/<branch>`. A name that no branch has is asked about first.
- The search knows the local branches and those of the last `git fetch`. It asks no server.
- The project's setup command runs before the layout and the agent. If it fails, those are not started and the pane needs you.
- Removing one asks again if there are uncommitted changes, commits on no branch, or submodules. On Windows it first waits until no program is in the folder, because git would otherwise delete half of it. The branch is never deleted.
- All of this is done by the `git` on `PATH`.

## What is saved

| File | Holds |
|---|---|
| `state.json` | The layout: folders, tabs and their names, splits, commands and folders of panes. Written after each change to a temporary file that then replaces it |
| `config.json` | The settings. The settings window changes only what was changed in it, and it can be edited by hand. With a mistake in it, the last good settings stay |
| `trusted.json` | The project files that were approved, by their exact text |
| `window.json` | What the window remembers by itself: the tab on screen, larger or smaller text, what the last worktree was started with |

Each pane keeps its last 2 MB of output in memory, and the window is sent that when it opens. Output is never written to disk.

## Interface

- **Amber means "needs you" and nothing else.** Folders have colors of their own, amber is not among them, and they can be switched off.
- System fonts. Monospace is for terminal text and paths.
- Corners grow with what they belong to, from 7 px for controls to 16 px for the sidebar.
- Icons are Phosphor, regular weight, and a few drawn to match.
- Dark, light, or whichever the system has. Dark is the default.
- Everything that can be clicked has a name for screen readers. The checks find it by that name too.

## When something goes wrong

| What | Then |
|---|---|
| A shell does not start | The pane says why and stays open. Enter tries again |
| A process ends | The pane shows its exit code. Enter starts it again |
| `state.json` cannot be read | It is kept as `state.json.bak`, and the window says so once |
| The connection breaks | The window connects again by itself, or offers to start a new daemon |
| The daemon is killed | Its shells end with it. Programs with a window of their own stay |
| A saved folder is gone | The pane opens in the repo or the home folder and says so |
| git fails | The window shows git's own message |

## Speed

- The daemon and the window only react to events. Nothing is drawn while nothing changes.
- A line of text is laid out again only when it has changed.
- Scrollback has a limit, in the window and in the daemon.

[Measurements](performance.md) say what that comes to.

## Left out

A built-in browser, SSH, cloud machines, pull request status and automatic updates: each of them needs the network, and the point of muxboard is that it does not.

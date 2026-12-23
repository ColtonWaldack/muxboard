# Smoke checklist

What the automated checks cannot see: the real window in use, and the real desktop. GitHub's machines install every release on Windows and macOS, open the window and run a command in it, but nobody looks at it there. Go through it before calling a version done. Everything else is covered by `cargo test` and the three gates in `app/scripts` (see the README).

Use a repo you can throw away for the worktree part.

## Both platforms

**Window**
- [ ] The app starts and shows a shell in your home folder.
- [ ] Close the window with something running: it asks, and "Keep running" is the default. Open the app again: the program is still running and its earlier output is there.
- [ ] Close it again and choose "Stop all". No `muxboard` process is left.
- [ ] Open project shows the system's folder picker, and the project opens as one tab.
- [ ] Switch the system between light and dark: the window follows.

**Folders and tabs**
- [ ] Make a folder, name it, rename it. Drag a tab into it and out again. Collapse it. After a restart of the app all of it is as you left it.
- [ ] Rename a tab. Right click it and choose "Name it after its session".

**Terminal**
- [ ] Select text and copy it, then paste it into another app. Paste something back.
- [ ] Ctrl+C stops a running program.
- [ ] Ctrl+click (⌘click on a Mac) a file name with a line number opens the editor there. The same on a web address opens the browser.
- [ ] Drag a file from the file manager onto a pane that is not in front: its path is typed into that pane.
- [ ] Larger text, smaller text, normal size.
- [ ] Run `vim` or another full-screen program, resize the window, close and reopen it.
- [ ] Type in another language's input method, if you use one.

**Agents**
- [ ] `muxboard hooks install claude --dry-run`, then without `--dry-run`. Start `claude` in a pane.
- [ ] Give it something to do and switch to another tab. Its row takes the name of the session and shows it working, then waiting, with its own words.
- [ ] Put the window behind another one. When the agent needs you, the desktop shows one notification. With `"notification_sound": true` it makes a sound.
- [ ] Shift+Enter in the agent's prompt starts a new line.
- [ ] The same with Codex. It asks you to approve the hooks with `/hooks` first.

**Worktrees**
- [ ] Ctrl+Shift+N (⌘⇧N), a few letters of a branch, Tab, Enter: its worktree opens. The same again goes back to it.
- [ ] Make a worktree from the ⋯ beside a repo's folder, starting Claude Code in it. Close its tab, find it again with "Open worktree…", then remove it.

**After an update**
- [ ] With an older version's background process running, the new app offers to restart it.

## Windows

- [ ] Open a folder inside WSL (`\\wsl.localhost\Ubuntu\home\...`). Its shell is the one inside WSL, `cd` updates the header, and `muxboard list` works in it.
- [ ] Right click in a terminal copies a selection, and without one pastes.
- [ ] Install over a running version: the installer says that terminals will end, and then succeeds.

## macOS

- [ ] The app opens after you have allowed it under Privacy & Security.
- [ ] The traffic lights sit in the sidebar's top left corner and nothing overlaps them. Dragging there moves the window.
- [ ] ⌘Q and the Quit menu item ask before anything ends.
- [ ] ⌘C, ⌘V, ⌘W, ⌘T, ⌘D and ⌘F do what the README says, and ⌘W does not close the window.
- [ ] Text is sharp and scrolling is smooth. In `app/scripts/gate.mjs` terms: the panes use WebGL. If the text looks wrong, that is the first suspect.
- [ ] `cd` updates the header in zsh, and a running command shows its name.
- [ ] Type `ä 日本 🙂` in a shell and in `vim`: started from the Finder, the app has to set the language itself.
- [ ] `git` works inside a pane, and `code .` if you use VS Code.

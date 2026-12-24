# Release checklist

What the automated checks cannot see: the real window in use, and the real desktop. The release workflow installs every version on Windows and macOS and opens the window and a terminal in it, but nobody looks at it there. So go through this before publishing.

Use a repo you can throw away for the worktree part.

## Both platforms

**Window**
- [ ] The app starts and shows a shell in your home folder.
- [ ] Close the window with something running: it asks, and "Keep running" is the default. Open the app again: the program is still running and its earlier output is there.
- [ ] Close it again and choose "Stop all". No `muxboard` process is left.
- [ ] Open project shows the system's folder picker, and the project opens as one tab.
- [ ] In the settings, choose Light and then the system's theme. Switch the system between light and dark: the window follows.
- [ ] Move the window to a screen with another scale: text stays sharp and the right size.

**Folders and terminals**
- [ ] Make a folder, name it, rename it. Drag a terminal into it and out again. Collapse it. After a restart of the app all of it is as you left it.
- [ ] Rename a terminal. Right click it and choose "Name it after its session".

**Terminal**
- [ ] Select text and copy it, then paste it into another app. Paste something back.
- [ ] Ctrl+C stops a running program.
- [ ] Ctrl+click (⌘click on a Mac) a file name with a line number opens the editor there. The same on a web address opens the browser.
- [ ] Drag a file from the file manager onto a pane that is not in front: its path is typed into that pane.
- [ ] Larger text, smaller text, normal size.
- [ ] Settings, from the gear at the bottom of the sidebar: another text size, font and interface size show at once. A new key works. All of it is still there after a restart.
- [ ] Drag the line between two panes, and the edges of the window. Text wraps again as it should.
- [ ] Run `vim` or another full-screen program, resize the window, close and reopen it. With `:set mouse=a` a click moves the cursor.

**Agents**
- [ ] In the settings, under Agents, switch on Claude Code. Start `claude` in a pane.
- [ ] Give it something to do and switch to another tab. Its row takes the name of the session and shows it working, then waiting. Point at the row to read the agent's own words.
- [ ] Put the window behind another one. When the agent needs you, the desktop shows one notification.
- [ ] In the settings, under Agents, choose a sound: it plays at once. It plays again when an agent in another tab needs you, also while the window is behind another one. "System default" comes with the notification.
- [ ] Shift+Enter in the agent's prompt starts a new line.
- [ ] The same with Codex. It asks you to approve the hooks with `/hooks` first.
- [ ] Switch both off again: their own settings are as they were before.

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
- [ ] Text is sharp and scrolling is smooth.
- [ ] `cd` updates the header in zsh, and a running command shows its name.
- [ ] Paste `ä 日本 🙂` in a shell and in `vim`: started from the Finder, the app has to set the language itself.
- [ ] `git` works inside a pane, and `code .` if you use VS Code.

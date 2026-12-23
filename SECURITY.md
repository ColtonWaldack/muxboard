# Security

## Reporting a problem

Please report it privately, through **Security → Report a vulnerability** on GitHub, and not in a public issue. Say what an attacker controls, what happens, and how to reproduce it.

## What muxboard assumes

**Hostile:** everything a program prints, everything in a repo you open, whatever is in the clipboard, the names of files, and other accounts on the same computer.

**Kept out of your terminals:** other programs that run under your account. They cannot use muxboard to type into a terminal, read one, or run something in one.

**Trusted:** you. Also, a program under your account that is written to attack muxboard cannot be stopped by it: it could replace muxboard's own files, or your shell's startup files.

## What it does about it

**Terminal output**
- A path on another computer is never looked at because output or a repo named it, in any of the spellings Windows has. Windows would otherwise sign in there.
- Output cannot type into your shell, and nothing it prints reaches the clipboard. Old output that is shown again is not answered again.
- Links open only with Ctrl (⌘) and a click, and show where they lead. Web addresses go to your browser. Files go to an editor and are never run. Folders are shown in the file manager.
- Text goes into the window as text, never as markup. The window may load and run only its own files.
- What a pane keeps in memory has a limit.

**Repos**
- Opening a project starts no program. The branch is read from git's files.
- Nothing in `.muxboard.json` runs before you have approved it. The approval is for that exact text in that repo, and the dialog shows every command. Commands with line breaks or invisible characters are refused.
- Branch names cannot turn into options for git, and git is told not to start the file watcher that a repo's settings can name.

**Clipboard and dropped files**
- Control characters are removed from pasted text, so it cannot end the paste early or press other keys.
- If the program in the terminal would run pasted lines by itself, you see them first and are asked.
- Dropped file names are quoted for the shell in the pane.

**Other programs of yours**
- Only muxboard's own window may type into terminals, read them, choose what runs in them, change the settings, approve a project's commands, or close and remove things. The background process looks up which program is connecting, and it has to be the window that was installed beside it. What a program says about itself does not count.
- The `muxboard` command can mark a pane, set a status, rename a tab, list panes with their folders and titles, open a terminal with your shell or with what the pane beside it runs, and end muxboard. There is no command that types, and no setting that adds one.

**Other accounts**
- The background process can be reached only by your account. On Windows the window also checks whose process it is talking to. On a Mac the data folder is closed to others.

**Building and releasing**
- Dependencies are checked against the RustSec and npm advisories before a release is made. The build steps it uses from others are pinned to exact versions.
- Each release comes with the code of every package in it. The installers are built from exactly that download, with package downloads cut off, so nothing else can get in.
- Each release is installed on a clean Windows and a clean Mac and watched for connections to other computers. There must be none.

## Managed Macs

cmux lets an organization lock its browser, cloud and remote access features with a configuration profile. muxboard has no such keys, because there is nothing to lock:

| What a profile for cmux can turn off | In muxboard |
|---|---|
| The built-in browser, and which sites it may open | There is none. Web addresses open in the system's browser, where its own policies apply |
| Cloud machines, remote control, finding other devices, SSH, file transfer | There are none. It opens no network port and connects to nothing |
| Telemetry, automatic updates, webhooks, computer use, uploading of AI credentials | There are none |
| The local automation socket (`SocketControlMode`) | There is one, and it is always limited: no other program can type into terminals or read them through it. No policy turns off the rest, such as `muxboard notify` and `muxboard list` |

So a Mac keeps those locks when someone uses muxboard instead of cmux. What people run inside a terminal, such as `ssh`, is up to them in both. To allow or block muxboard itself, its bundle ID is `dev.muxboard.desktop`.

This is checked, not just promised: a release cannot be built with a networking library in it, and fails if the installed app connects to another computer or opens a port. If a browser, cloud or remote feature is ever added, it has to honor forced preferences from its first version.

## What it does not do

- **Approving a command approves what it calls.** After you approve `npm ci`, it runs whatever the `package.json` of that branch says.
- **Git's own hooks still run** when a worktree is made, as they do on the command line. A clone does not bring hooks along, but an archive with a `.git` folder in it can.
- **Other ways to press keys are up to the system.** On a Mac a program needs your permission under Accessibility to press keys in another app. Windows has no such permission, for any terminal.
- **It is not a sandbox.** An agent can do what you can do. muxboard shows you its questions and does not answer them.
- **Output can still lie.** It can look like a prompt, or like an agent's question.
- **Links inside a folder are followed.** On Windows, making one takes special rights.
- **WebView2 belongs to Windows.** Windows keeps it up to date, and if it crashes, may tell Microsoft, as your privacy settings say.
- **The installers are not signed yet.** Compare the download with `SHA256SUMS.txt`.

## Reviews

In December 2026 the code was read for ways to attack it, by an AI reviewer that had not written it. It found three serious problems and several smaller ones. All of them were fixed before the first release, or are listed above. No outside firm has audited muxboard.

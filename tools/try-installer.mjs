// Installs what was just built, opens the real window, and checks that a terminal starts in it and
// that nothing connects to another computer. Leaves a picture of the screen.
// Only for a machine that nobody works on:  CI=true node tools/try-installer.mjs <folder>

import { execFileSync, spawn } from "node:child_process";
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join, resolve } from "node:path";

if (!process.env.CI) throw new Error("This installs muxboard and opens its window, so it only runs with CI=true.");
const windows = process.platform === "win32";
const WATCHED = 60; // Seconds.
const out = resolve(process.argv[2] ?? "tried");
mkdirSync(out, { recursive: true });
const run = (program, ...args) => execFileSync(program, args, { encoding: "utf8", stdio: "pipe" }).trim();
const powershell = (script) => run("pwsh", "-NoProfile", "-Command", script);
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
async function until(check, what, ms) {
  for (const end = Date.now() + ms; ; await sleep(200)) {
    if (await check()) return;
    if (Date.now() > end) throw new Error(`timed out waiting for ${what}`);
  }
}
const made = resolve(import.meta.dirname, "../target/bundle");
const only = (ending) => join(made, readdirSync(made).find((name) => name.endsWith(ending)));

let window, muxboard, notices;
if (windows) {
  run(only("-setup.exe"), "/S");
  const installed = join(process.env.LOCALAPPDATA, "muxboard");
  [window, muxboard, notices] = ["muxboard-app.exe", "muxboard.exe", "THIRD-PARTY-NOTICES.txt"].map((name) => join(installed, name));
} else {
  const volume = join(out, "volume");
  run("hdiutil", "attach", "-nobrowse", "-mountpoint", volume, only(".dmg"));
  run("cp", "-R", join(volume, "muxboard.app"), "/Applications/");
  run("hdiutil", "detach", volume);
  run("codesign", "--verify", "--deep", "--strict", "/Applications/muxboard.app");
  const contents = "/Applications/muxboard.app/Contents";
  [window, muxboard, notices] = ["MacOS/muxboard-app", "MacOS/muxboard", "Resources/THIRD-PARTY-NOTICES.txt"].map((name) => join(contents, name));
  for (const program of [window, muxboard]) console.log(`${program}: ${run("lipo", "-archs", program)}`);
}
if (!existsSync(notices)) throw new Error("the licences of what is in the app are missing");

/** Connections of the window and its background process, apart from those within this computer, and open ports. */
function connections() {
  if (windows) {
    return powershell(`
      $ours = @(Get-Process muxboard-app, muxboard -ErrorAction Ignore)
      Get-NetTCPConnection -ErrorAction SilentlyContinue | Where-Object { $_.OwningProcess -in $ours.Id -and ($_.State -eq 'Listen' -or $_.RemoteAddress -notin '127.0.0.1', '::1', '0.0.0.0', '::') } |
        ForEach-Object { "$($_.OwningProcess) $($_.State) $($_.LocalAddress):$($_.LocalPort) -> $($_.RemoteAddress):$($_.RemotePort)" }`)
      .split(/\r?\n/).filter(Boolean);
  }
  let text = "";
  try { text = run("lsof", "-nP", "-i"); } catch {} // It ends with an error when there is nothing to list.
  return text.split("\n").filter((line) => line.startsWith("muxboard") && (line.includes("(LISTEN)") || (line.includes("->") && !/->(127\.0\.0\.1|\[::1\])/.test(line))));
}

const picture = (name) => {
  const file = join(out, `${name}.png`);
  if (!windows) return run("screencapture", "-x", file);
  powershell(`Add-Type -AssemblyName System.Windows.Forms, System.Drawing; $b = [Windows.Forms.SystemInformation]::VirtualScreen
    $p = New-Object Drawing.Bitmap $b.Width, $b.Height; [Drawing.Graphics]::FromImage($p).CopyFromScreen($b.Location, [Drawing.Point]::Empty, $b.Size); $p.Save('${file}')`);
};

const data = windows ? join(process.env.APPDATA, "muxboard") : join(homedir(), "Library/Application Support/muxboard");
// A layout to open, as a first start waits for a click. The window starts its shell.
mkdirSync(data, { recursive: true });
const home = homedir();
writeFileSync(join(data, "state.json"), JSON.stringify({
  repos: [{ id: 1, root: home, name: "home" }],
  workspaces: [{ id: 2, repo: 1, folder: home, is_worktree: false, active_tab: 3, tabs: [{ id: 3, name: "tried", layout: { type: "leaf", pane: 4 }, focused_pane: 4 }] }],
  panes: [{ id: 4, command: [], cwd: home, branch: null, running: null, state: "idle", exit_code: null }],
  next_id: 5,
}));

const started = spawn(window, [], { stdio: "ignore", cwd: home });
let complaint = "";
const list = () => { try { return run(muxboard, "list"); } catch (error) { complaint = String(error.stderr); return ""; } };
const seen = new Set();
try {
  // Not too soon: a background process without terminals ends when its last visitor leaves.
  await sleep(15_000);
  if (started.exitCode !== null) throw new Error(`the window ended with code ${started.exitCode}`);
  await until(async () => /idle/.test(list()) || void (await sleep(2000)), "a terminal in the window", 45_000);
  console.log(`it runs:\n${list()}`);
  for (const end = Date.now() + WATCHED * 1000; Date.now() < end; await sleep(1000)) {
    for (const one of connections()) seen.add(one);
  }
  if (started.exitCode !== null) throw new Error(`the window ended with code ${started.exitCode}`);
} catch (error) {
  const log = join(data, "daemon.log");
  console.log(`the command says: ${complaint}\ndaemon.log: ${existsSync(log) ? readFileSync(log, "utf8") : "missing"}`);
  throw error;
} finally {
  picture("window");
  writeFileSync(join(out, "connections.txt"), [...seen].join("\n"));
  started.kill();
  run(muxboard, "stop");
}
if (seen.size > 0) throw new Error(`something went online or waits for a connection:\n${[...seen].join("\n")}`);
console.log(`no connection to another computer and no open port in ${WATCHED} seconds`);

if (windows) {
  run(join(window, "../uninstall.exe"), "/S");
  await until(() => !existsSync(muxboard), "the uninstaller to finish", 30_000);
  console.log("uninstalled");
}

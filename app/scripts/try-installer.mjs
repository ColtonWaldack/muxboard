// Installs the bundle that was just built, opens the real window, and checks that a terminal
// starts in it and that nothing connects to another computer. Leaves a picture of the screen.
// Only for a machine that nobody works on:  CI=true node scripts/try-installer.mjs <folder>

import { execFileSync, spawn } from "node:child_process";
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join, resolve } from "node:path";
import { app, sleep, until } from "./browser.mjs";

if (!process.env.CI) throw new Error("This installs muxboard and opens its window, so it only runs with CI=true.");
const windows = process.platform === "win32";
const out = resolve(process.argv[2] ?? "tried");
mkdirSync(out, { recursive: true });
const run = (program, ...args) => execFileSync(program, args, { encoding: "utf8", stdio: "pipe" }).trim();
const powershell = (script) => run("pwsh", "-NoProfile", "-Command", script);
const only = (folder, ending) => join(folder, readdirSync(folder).find((name) => name.endsWith(ending)));

let window, muxboard;
if (windows) {
  run(only(join(app, "../target/release/bundle/nsis"), ".exe"), "/S");
  const installed = join(process.env.LOCALAPPDATA, "muxboard");
  [window, muxboard] = ["muxboard-app.exe", "muxboard.exe"].map((name) => join(installed, name));
} else {
  const volume = join(out, "volume");
  run("hdiutil", "attach", "-nobrowse", "-mountpoint", volume, only(join(app, "../target/universal-apple-darwin/release/bundle/dmg"), ".dmg"));
  run("cp", "-R", join(volume, "muxboard.app"), "/Applications/");
  run("hdiutil", "detach", volume);
  run("codesign", "--verify", "--deep", "--strict", "/Applications/muxboard.app");
  [window, muxboard] = ["muxboard-app", "muxboard"].map((name) => join("/Applications/muxboard.app/Contents/MacOS", name));
  for (const program of [window, muxboard]) console.log(`${program}: ${run("lipo", "-archs", program)}`);
}

/**
 * Connections of the app, its background process and its web view, apart from those within this
 * computer, and ports on which they wait for one.
 */
function connections() {
  if (windows) {
    return powershell(`
      $all = Get-CimInstance Win32_Process
      $ids = @(($all | Where-Object Name -in 'muxboard-app.exe', 'muxboard.exe').ProcessId)
      $ids += ($all | Where-Object { $_.Name -eq 'msedgewebview2.exe' }).ProcessId
      Get-NetTCPConnection -ErrorAction SilentlyContinue | Where-Object { $_.OwningProcess -in $ids -and ($_.State -eq 'Listen' -or $_.RemoteAddress -notin '127.0.0.1', '::1', '0.0.0.0', '::') } |
        ForEach-Object { $id = $_.OwningProcess; $one = $all | Where-Object ProcessId -eq $id
          "$($one.Name) $([regex]::Match($one.CommandLine, '--utility-sub-type=\\S+|--type=\\S+').Value) $($_.State) $($_.LocalAddress):$($_.LocalPort) -> $($_.RemoteAddress):$($_.RemotePort)" }`)
      .split(/\r?\n/).filter(Boolean);
  }
  let text = "";
  try { text = run("lsof", "-nP", "-i"); } catch {} // It ends with an error when there is nothing to list.
  return text.split("\n").filter((line) => /^(muxboard|com\.apple\.WebKit|com\.apple)/.test(line) && (line.includes("(LISTEN)") || (line.includes("->") && !/->(127\.0\.0\.1|\[::1\])/.test(line))));
}

const picture = (name) => {
  const file = join(out, `${name}.png`);
  if (!windows) return run("screencapture", "-x", file);
  powershell(`Add-Type -AssemblyName System.Windows.Forms, System.Drawing; $b = [Windows.Forms.SystemInformation]::VirtualScreen
    $p = New-Object Drawing.Bitmap $b.Width, $b.Height; [Drawing.Graphics]::FromImage($p).CopyFromScreen($b.Location, [Drawing.Point]::Empty, $b.Size); $p.Save('${file}')`);
};

const started = spawn(window, [], { stdio: "ignore", cwd: homedir() });
let complaint = "";
const list = () => { try { return run(muxboard, "list"); } catch (error) { complaint = String(error.stderr); return ""; } };
const data = windows ? join(process.env.APPDATA, "muxboard") : join(homedir(), "Library/Application Support/muxboard");
const seen = new Set();
try {
  // Not too soon: a background process without terminals ends when its last visitor leaves.
  await sleep(15_000);
  await until(async () => /idle/.test(list()) || void (await sleep(2000)), "a terminal in the window", 45_000);
  console.log(`it runs:\n${list()}`);
  run(muxboard, "send", "--pane", /^\s+(\d+)/m.exec(list())[1], "--enter", "git --version");
  // WebView2 goes online by itself if it is let, some of it only after a minute or two.
  for (const end = Date.now() + (windows ? 180_000 : 60_000); Date.now() < end; await sleep(1000)) {
    for (const one of connections()) seen.add(one);
  }
} catch (error) {
  const log = join(data, "daemon.log");
  console.log(`the command says: ${complaint}\ndaemon.log: ${existsSync(log) ? readFileSync(log, "utf8") : "missing"}`);
  console.log(windows ? powershell("Get-CimInstance Win32_Process -Filter \"Name like 'muxboard%'\" | ForEach-Object { \"$($_.ProcessId) $($_.CommandLine)\" }") : run("sh", "-c", "ps ax | grep -i muxboar[d]; true"));
  throw error;
} finally {
  picture("window");
  writeFileSync(join(out, "connections.txt"), [...seen].join("\n"));
  started.kill();
  run(muxboard, "stop");
}
if (seen.size > 0) throw new Error(`something went online or waits for a connection:\n${[...seen].join("\n")}`);
console.log(`no connection to another computer and no open port in ${windows ? 180 : 60} seconds`);

if (windows) {
  run(join(window, "../uninstall.exe"), "/S");
  await until(() => !existsSync(muxboard), "the uninstaller to finish", 30_000);
  console.log("uninstalled");
}

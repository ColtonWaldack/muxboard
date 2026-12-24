// What the interface checks share: a real daemon in a folder of its own, the interface in a headless
// browser connected to it, and ways to use both. Several can run at once if each gets
// its own number:  node scripts/check-panes.mjs 2

import { spawn, spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { defaults } from "../src/keymap.ts";
import { app, sleep, startBrowser, startVite, until } from "./browser.mjs";

export const windows = process.platform === "win32";
const mac = process.platform === "darwin";
export const prompt = windows ? "PS " : mac ? "%" : "$";
/** A folder for this run, removed afterwards. */
export const root = mkdtempSync(join(tmpdir(), "mb-check-"));
/** The daemon's data folder. */
export const data = join(root, "data");
mkdirSync(data);
// What a Mac gives its users. The bash that comes with it cannot say when a command starts.
// Its prompt is short here: GitHub's machines have names so long that it takes two lines, and a
// shell that redraws such a prompt in a narrower pane wipes the line above it from the replay.
if (mac) {
  writeFileSync(join(data, "config.json"), JSON.stringify({ shell: ["/bin/zsh"] }));
  mkdirSync(join(root, "zsh"));
  writeFileSync(join(root, "zsh/.zshrc"), "PS1='%# '\n");
  process.env.ZDOTDIR = join(root, "zsh");
}

/** What stands in for the settings of the agents on this computer, which no check may touch. */
export const agents = { claude: join(root, "claude"), codex: join(root, "no-codex") };
mkdirSync(agents.claude);
writeFileSync(join(agents.claude, "settings.json"), "{}\n");

// MB_MUXBOARD names another build.
const muxboard = process.env.MB_MUXBOARD ?? join(app, "../target/debug", windows ? "muxboard.exe" : "muxboard");
export const daemon = spawn(muxboard, ["daemon"], {
  env: { ...process.env, MUXBOARD_DATA_DIR: data, CLAUDE_CONFIG_DIR: agents.claude, CODEX_HOME: agents.codex }, windowsHide: true, stdio: "ignore",
});
process.on("exit", () => daemon.kill());
const slot = Number(process.argv[2] ?? 0);
const [vite, browser] = await Promise.all([startVite(1440 + slot, { MB_LIVE_DIR: data }), startBrowser(9440 + slot)]);
export const page = browser;
if (mac) {
  // The checks press the keys of Windows. On a Mac the same actions have others.
  const [there, here] = [defaults("windows"), defaults("macos")];
  const same = { "ctrl+shift+c": "cmd+c", "ctrl+v": "cmd+v" };
  for (const [action, chord] of Object.entries(there)) if (chord && here[action]) same[chord] = here[action];
  const { press, clickAt } = page;
  // Copying is left to the browser there, which has to be told what the keys mean.
  page.press = (chord, commands) => press(same[chord] ?? chord, chord === "ctrl+shift+c" ? ["copy"] : commands);
  page.clickAt = (at, how = {}) => clickAt(at, { ...how, modifiers: how.modifiers?.map((key) => (key === "ctrl" ? "cmd" : key)) });
}
/** The interface connected to the daemon. */
export const url = `${vite.url}?live`;

let passed = 0;
export async function check(what, run) {
  try {
    await run();
    passed++;
    console.log(`ok    ${what}`);
  } catch (error) {
    await page.shot(join(tmpdir(), `mb-check-failure-${slot}.png`)).catch(() => {});
    const state = await page.eval("JSON.stringify({ front: muxboard.front(), model: muxboard.model() })").catch(() => "?");
    throw new Error(`${what}: ${error.message}\n${state}`);
  }
}

// Expressions to use in the page.
export const model = "muxboard.model()";
export const tab = "muxboard.model().workspaces.flatMap((w) => w.tabs).find((t) => String(t.id) === document.querySelector('.ws.on').dataset.tab)";
/** The sidebar as text: loose tabs, then every folder with its tabs, or with how many it hides. */
export const sidebar = `[...document.querySelectorAll('.group')].map((g) => {
  const names = [...g.querySelectorAll('.ws .name')].map((n) => n.textContent).join(', ');
  const folder = g.querySelector('.folder');
  return folder ? folder.querySelector('.name').textContent + (folder.matches('.collapsed') ? ' (' + g.dataset.count + ')' : ': ' + names) : names;
}).join(' | ')`;

export const front = () => page.eval("muxboard.front()");
export const shows = (pane, text, timeout) =>
  page.until(`muxboard.panes.term(${pane})?.text().includes(${JSON.stringify(text)})`, `${JSON.stringify(text)} in pane ${pane}`, timeout);
export const paneCount = (n) => page.until(`document.querySelectorAll('.pane').length === ${n}`, `${n} panes on screen`);

/** Types a command whose output differs from what was typed, and waits for that output. */
export async function runs(pane, a, b) {
  await page.type(windows ? `echo ('${a}'+'${b}')` : `echo ${a}''${b}`);
  await page.press("enter");
  await shows(pane, a + b);
}

/** Runs the command-line tool as if from inside `pane`. */
export function tool(pane, args, input = {}) {
  const env = { ...process.env, MUXBOARD_DATA_DIR: data, MUXBOARD_PANE: String(pane) };
  const { status, stderr } = spawnSync(muxboard, args, { env, input: JSON.stringify(input), encoding: "utf8", windowsHide: true });
  if (status !== 0) throw new Error(`muxboard ${args.join(" ")} failed: ${stderr}`);
}

/** Keeps a list of the sounds that the page starts, in `window.heard`. */
export const listen = () => page.eval(`void (window.heard = [], window.AudioContext = class extends AudioContext {
  constructor() { super(); heard.push(this); }
})`);

/** Runs all the checks, then stops and removes everything. */
export async function runChecks(checks) {
  try {
    await page.goto(url);
    await checks();
    // The second is what xterm.js says on a slow machine.
    const complaints = [...new Set(page.complaints)].filter((text) => !text.includes("[vite]") && !text.startsWith("task queue exceeded"));
    await check("the page logged no errors or warnings", async () => {
      if (complaints.length) throw new Error(complaints.join("\n"));
    });
    console.log(`\n${passed} checks passed`);
  } catch (error) {
    console.error(`\nFAILED  ${error.message}`);
    process.exitCode = 1;
  } finally {
    // Ask before killing: on Windows a killed daemon leaves its console hosts running.
    if (daemon.exitCode === null) {
      await page.eval("void muxboard.stopAll().catch(() => {})").catch(() => {});
      await until(() => daemon.exitCode !== null, "the daemon to end", 3_000).catch(() => {});
    }
    await page.stop();
    vite.stop();
    if (daemon.exitCode === null) daemon.kill();
    await sleep(300);
    rmSync(root, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
  }
}

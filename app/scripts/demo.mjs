// Records the README's GIFs from the real interface showing the sample scene:
//   node scripts/demo.mjs <folder> [attention] [folders] [worktree] [settings]
// Frame by frame, with a clock of its own, so they do not depend on how fast this computer is.
// Needs ffmpeg on the PATH.

import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { sleep, startBrowser, startVite } from "./browser.mjs";

const [folder = "demo", ...wanted] = process.argv.slice(2);
const out = resolve(folder);
mkdirSync(out, { recursive: true });
const SIZE = { width: 1180, height: 720 };
const GIF_WIDTH = 1300;

const vite = await startVite(1451);
const page = await startBrowser(9451, 2);
await page.send("Emulation.setDeviceMetricsOverride", { ...SIZE, deviceScaleFactor: 2, mobile: false });
await page.theme("dark");

// What a browser page lacks: the clock of the recording, the Mac's window buttons, the pointer,
// and the keys that are pressed.
const STAGE = `(() => {
  const start = Date.now();
  window.clock = 0;
  Date.now = () => start + window.clock;
  document.body.insertAdjacentHTML("beforeend", \`<div id="stage" popover="manual">
    <i style="left:16px;background:#ff5f57"></i><i style="left:36px;background:#febc2e"></i><i style="left:56px;background:#28c840"></i>
    <svg id="pointer" width="20" height="24" viewBox="0 0 20 24"><path d="M2 1v17.5l4.6-4.2 3 6.9 3.1-1.4-3-6.7h6.2z" fill="#111" stroke="#fff" stroke-width="1.4" stroke-linejoin="round"/></svg>
    <b id="keys"></b></div>
    <style>
      #stage { position: fixed; inset: 0; width: 100vw; height: 100vh; margin: 0; padding: 0; border: 0; background: none; pointer-events: none; overflow: hidden; }
      #stage i { position: absolute; top: 16px; width: 12px; height: 12px; border-radius: 50%; }
      #pointer { position: absolute; left: 0; top: 0; visibility: hidden; filter: drop-shadow(0 1px 2px #0008); }
      #keys { position: absolute; left: 50%; bottom: 34px; transform: translateX(-50%); padding: 9px 18px; border-radius: 10px; background: #f2f2f0; color: #161719; font: 600 19px/1.2 system-ui; box-shadow: 0 6px 24px #0009; visibility: hidden; }
      .xterm-cursor-layer { visibility: visible; }
    </style>\`);
  document.querySelector("#stage").showPopover();
  const s = window.scene;
  const find = (name) => s.model.panes.find((p) => p.title === name) ?? s.model.panes.find((p) => p.running === name);
  window.demo = {
    state(name, state) {
      const p = find(name);
      for (const key of ["kind", "text", "since"]) delete p[key];
      Object.assign(p, state.state === "idle" ? state : { since: Date.now(), ...state });
      s.show();
    },
    print: (name, text) => s.print(find(name).id, text),
    prepare: (name, text) => { s.text[find(name).id] = text; },
  };
})()`;

const E = "\x1b[";
const paint = (n) => (s) => `${E}${n}m${s}${E}0m`;
const [bold, red, green, blue, dim] = [1, 31, 32, 34, 90].map(paint);
const dot = green("●");

let frames, shots, clock, at;
async function frame(ms) {
  // The spinners would follow by themselves, but a little late.
  await page.eval(`window.clock = ${clock}; for (const one of document.querySelectorAll(".spin")) one.style.transform = "rotate(${(Math.floor(clock / 150) % 8) * 45}deg)";
    { const stage = document.querySelector("#stage"); if (document.querySelector("dialog[open], [popover]:popover-open:not(#stage)")) { stage.hidePopover(); stage.showPopover(); } }
    new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)))`);
  const file = join(shots, `${String(frames.length).padStart(4, "0")}.png`);
  await page.shot(file);
  frames.push({ file, ms });
  clock += ms;
}
const hold = async (ms) => { for (let left = ms; left > 0; left -= 150) await frame(Math.min(left, 150)); };
const call = (what, ...args) => page.eval(`void demo.${what}(${args.map((one) => JSON.stringify(one)).join(", ")})`);
/** Prints lines the way a program does, one after another. */
async function lines(name, list, ms = 110) {
  for (const line of list) {
    await call("print", name, line);
    await sleep(30);
    await frame(ms);
  }
}
/** Presses keys and shows which. `then` is what the daemon would do about it. */
async function keys(chord, label, then) {
  await page.eval(`{ const keys = document.querySelector("#keys"); keys.textContent = ${JSON.stringify(label)}; keys.style.visibility = "visible"; }`);
  await hold(450);
  await page.press(chord);
  await sleep(120);
  await then?.();
  await hold(600);
  await page.eval(`document.querySelector("#keys").style.visibility = "hidden"`);
}
async function typing(text, ms = 55) {
  for (const letter of text) {
    await page.type(letter);
    await frame(ms);
  }
}
/** Moves the pointer there, holding the button if `pressed`. */
async function glide(to, { ms = 550, pressed = false } = {}) {
  const from = at;
  const steps = Math.round(ms / 45);
  for (let n = 1; n <= steps; n++) {
    const t = n / steps;
    const eased = t < 0.5 ? 2 * t * t : 1 - (2 - 2 * t) ** 2 / 2;
    at = { x: from.x + (to.x - from.x) * eased, y: from.y + (to.y - from.y) * eased };
    await page.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...at, button: pressed ? "left" : "none", buttons: pressed ? 1 : 0 });
    await page.eval(`{ const pointer = document.querySelector("#pointer"); pointer.style.visibility = "visible"; pointer.style.transform = "translate(${at.x}px, ${at.y}px)"; }`);
    await frame(45);
  }
}
const row = (name) => page.eval(`(() => { const r = [...document.querySelectorAll(".ws .name, .folder .name, .open, dialog label, dialog button")].find((one) => one.textContent.trim().startsWith(${JSON.stringify(name)})).getBoundingClientRect(); return { x: r.x + Math.min(r.width / 2, 70), y: r.y + r.height / 2 }; })()`);
async function click(to, count = 1) {
  await glide(to);
  await page.clickAt(at, { count });
  await sleep(60);
  await frame(150);
}
async function drag(from, to) {
  await glide(from);
  await page.mouse("mousePressed", at);
  await frame(120);
  await glide(to, { ms: 750, pressed: true });
  await hold(200);
  await page.mouse("mouseReleased", at);
  await sleep(60);
  await hold(500);
}

const CSV = "CSV import for bank statements", MIGRATION = "Import batches migration", CHECKOUT = "Checkout address form";
const wipe = `${E}2J${E}H`;

/** The sample's own text is for a wider window. */
async function fitting() {
  await call("print", CSV, [wipe + `${dim(">")} Add CSV import for bank statements, without repeats`, "", `${dot} ${bold("Update")}(src/import/csv.rs)`, dim("  └ Added 3 lines, removed 1"), "",
    `${dot} ${bold("Bash")}(cargo test import)`, dim("  └ 2 passed, 1 failed"), "", `${dot} Two coffees on one day would count as a repeat, so`, "  I'm adding the row number as a tiebreaker.", "", `${dim(">")} `].join("\r\n"));
  await call("print", "cargo", [wipe + `${dim("$")} cargo watch -x "test import"`, `${green("    Finished")} test profile in 6.41s`, "", "running 3 tests",
    `test import::parses_quoted_fields ... ${green("ok")}`, `test import::same_day_same_sum ... ${red("FAILED")}`, `test import::drops_exact_repeat ... ${green("ok")}`].join("\r\n"));
  await call("print", MIGRATION, [wipe + `${dot} The migration is written. The import tests`, "  need it in the dev database.", "", bold("Bash command"), "", "  sqlx migrate run --database-url $DEV_DB", "",
    "Do you want to proceed?", blue("❯ 1. Yes"), "  2. No, and tell Claude what to do differently"].join("\r\n"));
  await call("prepare", "npm run dev", [`${dim("$")} npm run dev`, "", `  ${green("VITE")} v8.4.5  ready in 212 ms`, "", `  ${green("➜")}  Local:   ${blue("http://localhost:5173/")}`]);
  await sleep(200);
}

const scenes = {
  /** Agents work, two of them come to need you, and one key goes to each. */
  async attention() {
    await call("state", CSV, { state: "working" });
    await call("state", MIGRATION, { state: "working" });
    await call("state", CHECKOUT, { state: "working" });
    await page.eval(`scene.model.workspaces.flatMap((w) => w.tabs).find((t) => t.statuses.tests).statuses = {}; scene.show()`);
    await call("print", CSV, `${wipe}${dim(">")} Add CSV import for bank statements, without repeats\r\n\r\n${dot} I'll start with the row parser, then drop the repeats.\r\n\r\n`);
    await call("print", "cargo", `${wipe}${dim("$")} cargo watch -x "test import"\r\n`);
    await call("print", MIGRATION, `${wipe}${dim(">")} Write the migration for import batches\r\n\r\n${dot} ${bold("Write")}(0007_import_batches.sql)\r\n`);
    await call("prepare", CHECKOUT, [
      `${dim(">")} Rebuild the address form on the checkout page`, "",
      `${dot} ${bold("Update")}(src/checkout/AddressForm.tsx)`, dim("  └ Added 84 lines, removed 131"), "",
      `${dot} ${bold("Bash")}(npm test -- checkout)`, dim("  └ 42 passed"), "",
      `${dot} The new address form is ready to look at. It fills in the city from the`, "  postcode, and every field now has a label that screen readers announce.", "",
      `${dim(">")} `]);
    await sleep(300);
    await hold(900);
    await lines(CSV, [`${dot} ${bold("Read")}(src/import/mod.rs)\r\n`, `${dim("  └ 212 lines")}\r\n\r\n`, `${dot} ${bold("Update")}(src/import/csv.rs)\r\n`, `${dim("  └ Added 3 lines, removed 1")}\r\n`]);
    await lines("cargo", [`${green("   Compiling")} ledger-api v0.4.2\r\n`, `${green("    Finished")} test profile in 6.41s\r\n\r\n`, "running 3 tests\r\n"]);
    await call("state", CHECKOUT, { state: "needs", kind: "done", text: "The new address form is ready to look at" });
    await hold(900);
    await lines(CSV, [`${dim("     58 ")}fn parse_row(record: &StringRecord) -> Result<Txn> {\r\n`,
      `${E}48;2;51;36;36m${E}31m     59 -   let amount = record[2].parse::<f64>()?;${E}K${E}0m\r\n`,
      `${E}48;2;36;49;42m${E}32m     59 +   let amount = Decimal::from_str(&record[2])?;${E}K${E}0m\r\n`,
      `${E}48;2;36;49;42m${E}32m     60 +   let payee = normalise_payee(&record[3]);${E}K${E}0m\r\n`, `${dim("     61 ")}  Ok(Txn { date, amount, payee })\r\n`]);
    await lines("cargo", [`test import::parses_quoted_fields ... ${green("ok")}\r\n`, `test import::drops_exact_repeat ... ${green("ok")}\r\n`]);
    await lines(MIGRATION, [`\r\n${dot} The migration is written. The import tests\r\n  need it in the dev database.\r\n\r\n`,
      `${bold("Bash command")}\r\n\r\n  sqlx migrate run --database-url $DEV_DB\r\n\r\nDo you want to proceed?\r\n${blue("❯ 1. Yes")}\r\n  2. No, and tell Claude what to do differently`]);
    await call("state", MIGRATION, { state: "needs", kind: "permission", text: "Allow Bash? sqlx migrate run" });
    await hold(1500);
    await keys("cmd+j", "⌘ J", () => call("state", CHECKOUT, { state: "idle" }));
    await hold(1600);
    await keys("cmd+j", "⌘ J", () => call("state", MIGRATION, { state: "idle" }));
    await hold(600);
    await lines(MIGRATION, [`${E}2K\r${E}1A${E}2K\r${E}1A${E}2K\r`, `${dot} ${bold("Bash")}(sqlx migrate run)\r\n`]);
    await call("state", MIGRATION, { state: "working" });
    await lines(MIGRATION, [`${dim("  └ Applied 7/import batches (38 ms)")}\r\n`], 450);
    await lines("cargo", [`test import::same_day_same_sum ... ${green("ok")}\r\n\r\n`, `test result: ${green("ok")}. 3 passed; 0 failed\r\n`]);
    await hold(2000);
  },

  /** Making a folder, moving tabs into it, and renaming one. */
  async folders() {
    await fitting();
    await page.eval(`{ const [release] = scene.model.folders; const csv = release.tabs.shift(); scene.model.folders.find((f) => f.name === "ledger-api").tabs.unshift(csv); release.name = "Shop"; scene.model.folders.find((f) => f.name === "storefront-web").collapsed = true; scene.show(); }`);
    await hold(500);
    await click(await row("New folder"));
    await hold(250);
    await typing("Billing");
    await page.press("enter");
    await hold(400);
    const inside = async () => { const { y } = await row("Billing"); return { x: 120, y: y + 34 }; };
    await drag(await row("CSV import"), await inside());
    await drag(await row("Rounding errors"), await inside());
    await click(await row("Dev server"), 2);
    await hold(200);
    await page.press("cmd+a", ["selectAll"]);
    await typing("API server");
    await page.press("enter");
    await hold(400);
    await click(await row("Reviews"));
    await hold(1800);
  },

  /** A branch found by a few letters, its worktree with an agent in it, then a command of the project from the palette. */
  async worktree() {
    await fitting();
    await page.eval(`scene.answers.project.trusted = true`);
    await hold(500);
    await keys("cmd+shift+n", "⌘ ⇧ N");
    await page.until("!document.querySelector('dialog select').disabled", "the branches");
    await typing("rcpt", 130);
    await hold(900);
    await page.press("tab");
    await hold(600);
    await click(await row("Claude Code"));
    await hold(300);
    await page.eval(`{
      const s = window.scene, folder = "/Users/sam/code/ledger-api.worktrees/feat-receipt-ocr";
      const agent = s.pane("claude", folder), run = s.pane("cargo", folder);
      s.text[agent] = [""]; s.text[run] = [""];
      const tab = s.tab("", { type: "split", dir: "right", ratio: 0.55, a: s.leaf(agent), b: s.leaf(run) }, agent);
      s.model.workspaces.push(s.workspace(1, "feat/receipt-ocr", [tab]));
      s.model.folders.find((one) => one.name === "ledger-api").tabs.unshift(tab.id);
      s.answers.worktree_create = { tab: tab.id, setup_skipped: false };
      window.made = { agent: s.model.panes.find((p) => p.id === agent), run };
      s.show();
    }`);
    await page.press("enter");
    await page.until("!document.querySelector('dialog[open]')", "the dialog to close");
    await sleep(200);
    await hold(600);
    const say = async (which, text, ms = 130) => { await page.eval(`void scene.print(made.${which}, ${JSON.stringify(text)})`); await sleep(30); await frame(ms); };
    await page.eval(`made.id = made.agent.id`);
    await say("run", `${dim("$")} cargo watch -x test\r\n`);
    await say("run", `${green("   Compiling")} ledger-api v0.4.2\r\n`);
    await say("id", `${dim(">")} `);
    const ask = "Read the total and date from a photo of a receipt";
    for (let n = 0; n < ask.length; n += 3) await say("id", ask.slice(n, n + 3), 50);
    await say("id", "\r\n\r\n");
    await page.eval(`Object.assign(made.agent, { state: "working", since: Date.now(), title: "Receipt photos to transactions" }); scene.show()`);
    await hold(500);
    for (const line of [`${dot} I'll look at how imports create transactions first.\r\n\r\n`, `${dot} ${bold("Read")}(src/import/mod.rs)\r\n`, `${dim("  └ 212 lines")}\r\n\r\n`, `${dot} ${bold("Write")}(src/import/receipt.rs)\r\n`]) await say("id", line, 260);
    await say("run", `${green("    Finished")} test profile in 7.02s\r\n\r\ntest result: ${green("ok")}. 61 passed; 0 failed\r\n`, 500);
    await keys("cmd+shift+p", "⌘ ⇧ P");
    await typing("test", 110);
    await hold(1900);
  },

  /** A larger text that shows at once, an agent connected, and a new key. */
  async settings() {
    await fitting();
    await hold(400);
    await keys("cmd+,", "⌘ ,", () => page.until("document.querySelector('.set[open]')", "the dialog"));
    for (const size of ["14", "15", "16"]) {
      await click(await page.middle("#set-size"), 3);
      await page.eval(`document.querySelector("#set-size").select()`);
      await typing(size, 90);
      await page.press("enter");
      await sleep(150);
      await hold(300);
    }
    await hold(500);
    await click(await row("Agents"));
    await hold(500);
    await click(await page.middle("#set-codex"));
    await hold(900);
    await click(await row("Keys"));
    await hold(500);
    await click(await page.middle("[data-key=new_folder]"));
    await hold(500);
    await keys("alt+cmd+n", "⌥ ⌘ N");
    await hold(1800);
  },
};

try {
  for (const name of wanted.length ? wanted : Object.keys(scenes)) {
    [frames, clock, at] = [[], 0, { x: SIZE.width * 0.55, y: SIZE.height * 0.6 }];
    shots = mkdtempSync(join(tmpdir(), "mb-demo-"));
    await page.goto(`${vite.url}?mock&platform=macos`);
    await page.eval("localStorage.clear()"); // Which tab the last scene ended in.
    await page.goto(`${vite.url}?mock&platform=macos&again`);
    await sleep(500);
    await page.eval(STAGE);
    await scenes[name]();
    const list = frames.map(({ file, ms }) => `file '${file.replaceAll("\\", "/")}'\nduration ${ms / 1000}`).join("\n");
    writeFileSync(join(shots, "list.txt"), `ffconcat version 1.0\n${list}\nfile '${frames.at(-1).file.replaceAll("\\", "/")}'\n`);
    execFileSync("ffmpeg", ["-y", "-loglevel", "error", "-f", "concat", "-safe", "0", "-i", join(shots, "list.txt"), "-filter_complex",
      `scale=${GIF_WIDTH}:-1:flags=lanczos,split[a][b];[a]palettegen=max_colors=200[p];[b][p]paletteuse=dither=none:diff_mode=rectangle`,
      "-fps_mode", "vfr", join(out, `${name}.gif`)], { windowsHide: true });
    rmSync(shots, { recursive: true, force: true });
    console.log(`${name}.gif  ${frames.length} frames, ${(clock / 1000).toFixed(1)} s`);
  }
  if (page.complaints.length) console.log(`the page complained:\n${[...new Set(page.complaints)].join("\n")}`);
} finally {
  await page.stop();
  vite.stop();
}

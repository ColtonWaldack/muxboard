// End-to-end check of the interface against a real daemon and real shells, in a headless
// browser. Build the daemon first (cargo build -p muxboard), then:  node scripts/gate.mjs

import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import { app, sleep, startBrowser, startVite, until } from "./browser.mjs";

const windows = process.platform === "win32";
const root = mkdtempSync(join(tmpdir(), "mb-gate-"));
const data = join(root, "data");
const second = join(root, "second-folder");
const third = join(root, "third-folder");
for (const dir of [data, second, third]) mkdirSync(dir);

const muxboard = join(app, "../target/debug", windows ? "muxboard.exe" : "muxboard");
const daemon = spawn(muxboard, ["daemon"], {
  env: { ...process.env, MUXBOARD_DATA_DIR: data }, windowsHide: true, stdio: "ignore",
});
process.on("exit", () => daemon.kill());
// Several gates can run at once if each gets its own number:  node scripts/gate.mjs 2
const slot = Number(process.argv[2] ?? 0);
const [vite, page] = await Promise.all([startVite(1440 + slot, { MB_LIVE_DIR: data }), startBrowser(9440 + slot)]);

let passed = 0;
async function check(what, run) {
  try {
    await run();
    passed++;
    console.log(`ok    ${what}`);
  } catch (error) {
    await page.shot(join(tmpdir(), "mb-gate-failure.png")).catch(() => {});
    const state = await page.eval("JSON.stringify({ front: muxboard.front(), model: muxboard.model() })").catch(() => "?");
    throw new Error(`${what}: ${error.message}\n${state}`);
  }
}

const model = "muxboard.model()";
const tab = "(() => { const m = muxboard.model(); const w = m.workspaces.find((w) => String(w.id) === document.querySelector('.ws.on').dataset.ws); return w.tabs.find((t) => t.id === w.active_tab); })()";
const front = () => page.eval("muxboard.front()");
const shows = (pane, text, timeout) =>
  page.until(`muxboard.panes.term(${pane})?.text().includes(${JSON.stringify(text)})`, `${JSON.stringify(text)} in pane ${pane}`, timeout);
const paneCount = (n) => page.until(`document.querySelectorAll('.pane').length === ${n}`, `${n} panes on screen`);
const prompt = windows ? "PS " : "$";

/** Types a command whose output differs from what was typed, and waits for that output. */
async function runs(pane, a, b) {
  await page.type(windows ? `echo ('${a}'+'${b}')` : `echo ${a}''${b}`);
  await page.press("enter");
  await shows(pane, a + b);
}

/** Runs the command-line tool as if from inside `pane`. */
function tool(pane, args, input = {}) {
  const env = { ...process.env, MUXBOARD_DATA_DIR: data, MUXBOARD_PANE: String(pane) };
  const { status, stderr } = spawnSync(muxboard, args, { env, input: JSON.stringify(input), encoding: "utf8", windowsHide: true });
  if (status !== 0) throw new Error(`muxboard ${args.join(" ")} failed: ${stderr}`);
}
const hook = (pane, event, input) => tool(pane, ["hook", "claude", event], input);
const row = "document.querySelector('.ws.on')";
const stateOf = (pane) => `${model}.panes.find((p) => p.id === ${pane}).state`;

let one, two, three;
try {
  await page.goto(`${vite.url}?live`);

  await check("the first start opens a shell in the home folder", async () => {
    one = await page.until("muxboard.front()", "a focused pane");
    await shows(one, prompt, 30_000);
    await runs(one, "gate", "-one");
  });

  await check("split right by key gives a second shell that has the keyboard", async () => {
    await page.press("alt+shift+=");
    await paneCount(2);
    two = await page.until(`muxboard.front() !== ${one} && muxboard.front()`, "focus on the new pane");
    await shows(two, prompt, 30_000);
    await runs(two, "gate", "-two");
    if (await page.eval(`muxboard.panes.term(${one}).text().includes("gate-two")`)) throw new Error("typed into both panes");
  });

  await check("split down from the palette", async () => {
    await page.press("ctrl+shift+p");
    await page.until("document.activeElement.classList.contains('pin')", "the palette's text field");
    await page.type("split down");
    await page.press("enter");
    await paneCount(3);
    three = await page.until(`![${one}, ${two}].includes(muxboard.front()) && muxboard.front()`, "focus on the new pane");
    await shows(three, prompt, 30_000);
  });

  await check("focus moves by direction and by click", async () => {
    await page.press("alt+left");
    await page.until(`muxboard.front() === ${one}`, "focus on the left pane");
    await page.press("alt+right");
    await page.until(`muxboard.front() === ${two}`, "focus on the top right pane");
    await page.press("alt+down");
    await page.until(`muxboard.front() === ${three}`, "focus on the bottom right pane");
    await page.click(`[data-pane="${one}"] .host`);
    await page.until(`muxboard.front() === ${one}`, "focus on the clicked pane");
    await runs(one, "after", "-click");
    await page.until(`${tab}.focused_pane === ${one}`, "the daemon to agree");
  });

  await check("an agent's hooks show it working, then asking, and the jump key goes there", async () => {
    hook(three, "UserPromptSubmit", { prompt: "go" });
    await page.until(`${row}.classList.contains("working") && ${row}.querySelector(".spin")`, "the spinner");
    hook(three, "PermissionRequest", { tool_name: "Bash", tool_input: { command: "npm test" } });
    await page.until(`${row}.classList.contains("needs") && ${row}.querySelector(".l2").textContent === "Allow Bash? npm test"`, "the question on the row");
    await page.until(`document.querySelector('[data-pane="${three}"].need .note').textContent.startsWith("Needs permission")`, "the ring");
    await page.until("document.querySelector('.foot .n').textContent === '1 needs you'", "the footer");
    await page.press("ctrl+shift+j");
    await page.until(`muxboard.front() === ${three} && !document.querySelector(".pane.need")`, "the pane in front, without its ring");
  });

  await check("a question you leave unanswered is still open, and an answer settles it", async () => {
    await page.press("alt+left");
    await page.until(`document.querySelector('[data-pane="${three}"].need')`, "the ring again");
    await page.press("ctrl+shift+j");
    await page.until(`muxboard.front() === ${three}`, "the pane in front");
    await page.type("1");
    await page.press("alt+left");
    await page.until(`muxboard.front() === ${one} && ${stateOf(three)} === "working"`, "work going on");
    await sleep(200);
    if (await page.eval("document.querySelector('.pane.need') !== null")) throw new Error("it still asks");
    hook(three, "Stop", { last_assistant_message: "**All** tests pass.\n\nMore.", background_tasks: [] });
    await page.until(`${row}.querySelector(".l2").textContent === "All tests pass."`, "the summary on the row");
    await page.click(`[data-pane="${three}"] .host`);
    await page.until(`${stateOf(three)} === "idle" && document.querySelector(".foot").hidden`, "nothing left to do");
    await page.press("escape"); // Clears the "1" typed at the shell.
    await page.press("alt+left");
  });

  await check("the desktop is told once, and only while the window is not in use", async () => {
    tool(three, ["notify", "in the window"]);
    await page.until(`${stateOf(three)} === "needs"`, "the need");
    if (await page.eval("window.notices")) throw new Error("announced while the window has the focus");
    await page.eval("document.hasFocus = () => false, dispatchEvent(new Event('blur')), 0");
    tool(two, ["notify", "while away"]);
    await page.until("window.notices?.length > 0", "a notification");
    tool(two, ["notify", "again"]);
    await sleep(300);
    const texts = (await page.eval("window.notices")).map((n) => n.body);
    if (texts.filter((text) => text !== "in the window").join() !== "while away") throw new Error(`it announced ${JSON.stringify(texts)}`);
    await page.eval("delete document.hasFocus, dispatchEvent(new Event('focus')), 0");
    tool(three, ["status", "set", "--workspace", String(await page.eval(`Number(${row}.dataset.ws)`)), "tests", "2 failing"]);
    await page.until(`${row}.querySelector(".chip")?.textContent === "2 failing"`, "the chip");
    for (const pane of [two, three]) await page.click(`[data-pane="${pane}"] .host`);
    await page.click(`[data-pane="${one}"] .host`);
    await page.until("document.querySelector('.foot').hidden", "nothing left to do");
  });

  await check("dragging a divider resizes both panes", async () => {
    const before = await page.eval(`muxboard.panes.term(${one}).host.offsetWidth`);
    const from = await page.middle(".divider.right");
    from.y /= 2; // The middle is where the other divider meets this one.
    await page.drag(from, { x: from.x + 200, y: from.y });
    await page.until(`muxboard.panes.term(${one}).host.offsetWidth > ${before} + 150`, "a wider pane");
    await sleep(300); // The daemon's own snapshot must not undo it.
    const ratio = await page.eval(`${tab}.layout.ratio`);
    if (ratio < 0.6) throw new Error(`the ratio is ${ratio}`);
    if (windows) {
      const cols = await page.eval(`document.querySelector('[data-pane="${one}"]') && muxboard.panes.term(${one}).size.cols`);
      await page.type("echo ('cols='+$Host.UI.RawUI.WindowSize.Width)");
      await page.press("enter");
      await shows(one, `cols=${cols}`);
    }
  });

  await check("close pane by key gives its space and the keyboard to its neighbour", async () => {
    await page.press("alt+right");
    await page.press("alt+down");
    await page.until(`muxboard.front() === ${three}`, "focus on the bottom right pane");
    await page.press("ctrl+shift+w");
    await paneCount(2);
    await page.until(`muxboard.front() === ${two}`, "focus on the pane above");
    await runs(two, "still", "-here");
  });

  await check("a second tab shows the strip, can be renamed, and switches by key", async () => {
    if (await page.eval("!document.querySelector('.tabs').hidden")) throw new Error("the strip shows with one tab");
    await page.press("ctrl+shift+t");
    await page.until("!document.querySelector('.tabs').hidden && document.querySelectorAll('.tab').length === 2", "two tabs");
    await paneCount(1);
    await page.click(".tab.on .tab-name", 2);
    await page.until("document.activeElement.classList.contains('rename')", "the name field");
    await page.type("servers");
    await page.press("enter");
    await page.until(`${tab}.name === "servers"`, "the daemon to have the name");
    await page.press("ctrl+tab");
    await paneCount(2);
    await page.until(`muxboard.front() === ${two}`, "focus back where it was");
    await shows(two, "still-here");
  });

  await check("closing a tab hides the strip again", async () => {
    await page.click(".tab:not(.on)");
    await paneCount(1);
    await page.click(".tab.on button");
    await page.until("document.querySelector('.tabs').hidden", "no strip");
    await paneCount(2);
  });

  await check("opening folders adds workspaces and selects them", async () => {
    for (const dir of [second, third]) {
      await page.eval(`window.prompt = () => ${JSON.stringify(dir)}, 0`);
      await page.press("ctrl+shift+o");
      await page.until(`document.querySelector('.ws.on .name').textContent === ${JSON.stringify(basename(dir))}`, `${basename(dir)} selected`);
    }
    await page.until("document.querySelectorAll('.ws').length === 3", "three rows");
  });

  await check("workspaces reorder by dragging and switch by number", async () => {
    const [from, to] = [await page.middle(".group:nth-child(3)"), await page.middle(".group:nth-child(1)")];
    await page.drag(from, { x: to.x, y: to.y - 20 });
    const wanted = [basename(third), null, basename(second)];
    await page.until(`${JSON.stringify(wanted)}.every((n, i) => n === null || ${model}.workspaces[i].folder.endsWith(n))`, "the new order");
    await sleep(300);
    const names = await page.eval("[...document.querySelectorAll('.ws .name')].map((n) => n.textContent)");
    if (names[0] !== basename(third) || names[2] !== basename(second)) throw new Error(`rows are ${names}`);
    await page.press("ctrl+alt+2");
    await page.until(`muxboard.front() === ${two}`, "the first folder's pane");
    await page.click(".group:nth-child(3) .ws");
    await page.until(`document.querySelector('.ws.on .name').textContent === ${JSON.stringify(basename(second))}`, "a click to select");
  });

  await check("the sidebar hides and comes back", async () => {
    await page.press("ctrl+shift+b");
    await page.until("document.querySelector('.side').offsetWidth === 0", "no sidebar");
    await page.press("ctrl+shift+b");
    await page.until("document.querySelector('.side').offsetWidth > 200", "the sidebar");
  });

  await check("an ended process says so, and Enter restarts it", async () => {
    const pane = await front();
    await shows(pane, prompt, 30_000);
    await page.type("exit 3");
    await page.press("enter");
    await page.until("document.querySelector('.exit:not([hidden])')?.textContent.includes('code 3')", "the exit line");
    await page.press("enter");
    await page.until("!document.querySelector('.exit:not([hidden])')", "a running shell");
    await sleep(1500);
    await runs(pane, "back", "-again");
  });

  await check("a page reload brings back the layout and the earlier output", async () => {
    await page.press("ctrl+alt+2");
    await page.until(`muxboard.front() === ${two}`, "the first folder's pane");
    await page.goto(`${vite.url}?live`);
    await paneCount(2);
    await shows(two, "gate-two");
    await shows(one, "after-click");
    await page.until(`muxboard.front() === ${two}`, "the same pane in front");
    await runs(two, "after", "-reload");
  });

  const vim = ["C:/Program Files/Git/usr/bin/vim.exe", "/usr/bin/vim"].find(existsSync);
  if (vim) {
    await check("a full-screen program repaints after a reload", async () => {
      await page.type(`${windows ? "& " : ""}'${vim}' -u NONE -c "call setline(1, 'full'.'-screen')"`);
      await page.press("enter");
      await shows(two, "full-screen");
      // Several times, because a repaint that depends on timing would only fail now and then.
      for (let n = 1; n <= 5; n++) {
        await page.goto(`${vite.url}?live`);
        const whole = `((s) => s[0].startsWith("full-screen") && s.slice(1, 5).every((line) => line.startsWith("~")))(muxboard.panes.term(${two}).screen())`;
        await page.until(whole, `vim's whole screen after reload ${n}`, 3_000).catch(async (error) => {
          throw new Error(`${error.message}; it shows ${JSON.stringify(await page.eval(`muxboard.panes.term(${two}).screen().slice(0, 5)`))}`);
        });
      }
      await page.type(":q!");
      await page.press("enter");
      // Text typed while vim hands the console back can be lost, so wait for the prompt.
      await page.until(`muxboard.panes.term(${two}).screen().filter(Boolean).at(-1).startsWith(${JSON.stringify(prompt)})`, "the prompt after vim");
      await runs(two, "vim", "-closed");
    });
  }

  await check("with 20 panes open only the visible ones hold a WebGL context", async () => {
    for (let t = 0; t < 4; t++) {
      await page.press("ctrl+shift+t");
      await paneCount(1);
      for (const key of ["alt+shift+=", "alt+shift+-", "alt+shift+=", "alt+shift+-"]) {
        const n = await page.eval("document.querySelectorAll('.pane').length");
        await page.press(key);
        await paneCount(n + 1);
      }
    }
    const counts = await page.eval(`(() => { const all = ${model}.panes.map((p) => muxboard.panes.term(p.id)).filter(Boolean); return { all: all.length, webgl: all.filter((t) => t.renderer === "webgl").length }; })()`);
    if (counts.all < 20) throw new Error(`only ${counts.all} terminals`);
    if (counts.webgl !== 5) throw new Error(`${counts.webgl} of ${counts.all} use WebGL, expected the 5 on screen`);
  });

  await check("closing a workspace asks first", async () => {
    await page.click(".group:nth-child(1) .ws .close");
    await page.until("document.querySelector('dialog[open] h2')?.textContent.startsWith('Close third-folder')", "the question");
    await page.press("escape");
    await page.until("!document.querySelector('dialog')", "no dialog");
    if (await page.eval("document.querySelectorAll('.ws').length") !== 3) throw new Error("Escape closed it anyway");
    await page.click(".group:nth-child(1) .ws .close");
    await page.until("document.querySelector('dialog[open]')", "the question again");
    await page.press("enter");
    await page.until("document.querySelectorAll('.ws').length === 2", "two rows");
  });

  await check("closing the window can leave everything running", async () => {
    await page.eval("void dispatchEvent(new Event('mb-close-requested'))");
    await page.until("document.querySelector('dialog[open] h2')?.textContent.endsWith('are still running')", "the question");
    await page.press("enter");
    await page.until("document.documentElement.dataset.closed === 'true'", "the window to close");
    await sleep(500);
    if (daemon.exitCode !== null) throw new Error("the daemon ended");
  });

  await check("closing the window can stop everything", async () => {
    await page.goto(`${vite.url}?live`);
    await page.eval("void dispatchEvent(new Event('mb-close-requested'))");
    await page.until("document.querySelector('dialog[open]')", "the question");
    await page.click("dialog .btn:not(.pri)");
    await until(() => daemon.exitCode !== null, "the daemon to end");
  });

  await check("a lost connection offers to reconnect, whatever is pressed next", async () => {
    const offered = "document.querySelector('#notice .btn')?.textContent === 'Reconnect'";
    await page.until(offered, "the notice");
    await page.press("ctrl+shift+t");
    await page.eval("muxboard.stopAll().catch(() => {})");
    await sleep(200);
    if (!(await page.eval(offered))) throw new Error("another notice replaced it");
  });

  const complaints = [...new Set(page.complaints)].filter((text) => !text.includes("[vite]"));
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

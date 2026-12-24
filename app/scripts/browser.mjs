// Runs the interface in a headless browser for checks. Nothing here opens a window.

import { spawn } from "node:child_process";
import { existsSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

export const app = join(dirname(fileURLToPath(import.meta.url)), "..");
export const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

const BROWSERS = [
  process.env.MB_BROWSER,
  "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe",
  "C:/Program Files/Google/Chrome/Application/chrome.exe",
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
];

export async function until(check, what, timeout = 8_000) {
  const deadline = Date.now() + timeout;
  for (;;) {
    const value = await check();
    if (value) return value;
    if (Date.now() > deadline) throw new Error(`timed out waiting for ${what}`);
    await sleep(50);
  }
}

/** Starts the dev server. `env` can set MB_LIVE_DIR. */
export async function startVite(port, env = {}) {
  const args = [join(app, "node_modules/vite/bin/vite.js"), "--port", String(port)];
  const cache = { MB_VITE_CACHE: `node_modules/.vite-${port}` };
  const child = spawn(process.execPath, args, { cwd: app, env: { ...process.env, ...cache, ...env }, windowsHide: true, stdio: "ignore" });
  process.on("exit", () => child.kill());
  const up = () => fetch(`http://localhost:${port}/`).then((r) => r.ok, () => false);
  await until(up, "the dev server", 30_000);
  return { url: `http://localhost:${port}/`, stop: () => child.kill() };
}

const MODIFIER = { alt: 1, ctrl: 2, cmd: 4, shift: 8 };
const KEYS = {
  "=": ["Equal", 187], "-": ["Minus", 189], left: ["ArrowLeft", 37], up: ["ArrowUp", 38], right: ["ArrowRight", 39],
  down: ["ArrowDown", 40], ",": ["Comma", 188], tab: ["Tab", 9], enter: ["Enter", 13], escape: ["Escape", 27], backspace: ["Backspace", 8],
};

export async function startBrowser(port, scale = 1) {
  const exe = BROWSERS.find((path) => path && existsSync(path));
  if (!exe) throw new Error("No browser found. Set MB_BROWSER to a Chromium-based browser.");
  const profile = mkdtempSync(join(tmpdir(), "mb-browser-"));
  const child = spawn(exe, [
    "--headless=new", "--no-first-run", "--no-default-browser-check", "--hide-scrollbars", "--mute-audio", "--enable-unsafe-swiftshader",
    `--user-data-dir=${profile}`, `--remote-debugging-port=${port}`, "--window-size=1440,900", `--force-device-scale-factor=${scale}`, "about:blank",
  ], { windowsHide: true, stdio: "ignore" });
  process.on("exit", () => child.kill());
  const target = await until(async () => {
    try {
      return (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find((t) => t.type === "page");
    } catch {
      return null;
    }
  }, "the browser", 30_000);

  const socket = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => Object.assign(socket, { onopen: resolve, onerror: reject }));
  const waiting = new Map();
  const complaints = [];
  let next = 0;
  socket.onmessage = ({ data }) => {
    const { id, method, params, result, error } = JSON.parse(data);
    if (id) {
      const { resolve, reject } = waiting.get(id);
      waiting.delete(id);
      if (error) reject(new Error(error.message));
      else resolve(result);
    } else if (method === "Runtime.exceptionThrown") {
      complaints.push(params.exceptionDetails.exception?.description ?? params.exceptionDetails.text);
    } else if (method === "Runtime.consoleAPICalled" && ["error", "warning"].includes(params.type)) {
      complaints.push(params.args.map((arg) => arg.value ?? arg.description).join(" "));
    } else if (method === "Log.entryAdded" && params.entry.level === "error") {
      complaints.push(`${params.entry.text} ${params.entry.url ?? ""}`);
    }
  };
  // It may be gone before it has answered, above all when it was asked to close.
  socket.onclose = () => {
    for (const { reject } of waiting.values()) reject(new Error("the browser is gone"));
    waiting.clear();
  };
  const send = (method, params = {}) => new Promise((resolve, reject) => {
    waiting.set(++next, { resolve, reject });
    socket.send(JSON.stringify({ id: next, method, params }));
  });
  await Promise.all([send("Runtime.enable"), send("Page.enable"), send("Log.enable")]);

  const page = {
    /** Errors and warnings the page has logged. */
    complaints,
    send,
    /** Processor seconds used so far by each of the browser's processes, as { type, id, cpuTime }. */
    async cpuTime() {
      // Only the browser itself can say, which has a connection of its own.
      const { webSocketDebuggerUrl } = await (await fetch(`http://127.0.0.1:${port}/json/version`)).json();
      const own = new WebSocket(webSocketDebuggerUrl);
      await new Promise((resolve, reject) => Object.assign(own, { onopen: resolve, onerror: reject }));
      const answer = new Promise((resolve) => (own.onmessage = ({ data }) => resolve(JSON.parse(data))));
      own.send(JSON.stringify({ id: 1, method: "SystemInfo.getProcessInfo" }));
      const { result, error } = await answer;
      own.close();
      if (error) throw new Error(error.message);
      return result.processInfo;
    },
    async eval(expression) {
      const { result, exceptionDetails } = await send("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
      if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
      return result.value;
    },
    until: (expression, what = expression, timeout) => until(() => page.eval(expression).catch(() => false), what, timeout),
    async goto(url) {
      await send("Page.navigate", { url });
      await page.until("document.querySelector('.pane') !== null", "the first pane", 30_000).catch(async (error) => {
        const files = "performance.getEntriesByType('resource').map((file) => file.name.split('/').at(-1) + ' ' + Math.round(file.startTime) + '+' + Math.round(file.duration)).slice(-5)";
        const about = await page.eval(`JSON.stringify({ state: document.readyState, started: !!window.muxboard, now: Math.round(performance.now()), files: ${files} })`).catch(String);
        throw new Error(`${error.message}; ${about}; ${complaints.slice(-3).join(" | ")}`);
      });
    },
    theme: (value) => send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value }] }),
    /** Presses a chord such as "ctrl+shift+p". A real browser also edits, which `commands` stands for. */
    async press(chord, commands = []) {
      const parts = chord.split("+");
      const name = parts.pop();
      const modifiers = parts.reduce((bits, part) => bits | MODIFIER[part], 0);
      const letter = /^[a-z]$/.test(name);
      const [code, vk] = KEYS[name] ?? [letter ? `Key${name.toUpperCase()}` : `Digit${name}`, name.toUpperCase().charCodeAt(0)];
      const key = letter ? (parts.includes("shift") ? name.toUpperCase() : name) : name.length === 1 ? name : code;
      const event = { modifiers, key, code, windowsVirtualKeyCode: vk };
      await send("Input.dispatchKeyEvent", { type: name === "enter" ? "keyDown" : "rawKeyDown", ...(name === "enter" && { text: "\r" }), commands, ...event });
      await send("Input.dispatchKeyEvent", { type: "keyUp", ...event });
    },
    type: (text) => send("Input.insertText", { text }),
    /** The middle of an element, in page coordinates. */
    async middle(selector) {
      const box = await page.eval(`(() => { const r = document.querySelector(${JSON.stringify(selector)})?.getBoundingClientRect(); return r && { x: r.x + r.width / 2, y: r.y + r.height / 2 }; })()`);
      if (!box) throw new Error(`nothing matches ${selector}`);
      return box;
    },
    mouse: (type, { x, y }, clickCount = 1) => send("Input.dispatchMouseEvent", {
      type, x, y, button: type === "mouseMoved" ? "none" : "left", buttons: type === "mouseReleased" ? 0 : 1, clickCount,
    }),
    click: async (selector, count = 1) => page.clickAt(await page.middle(selector), { count }),
    hover: (at) => page.mouse("mouseMoved", at),
    async clickAt({ x, y }, { count = 1, button = "left", modifiers = [] } = {}) {
      const event = { x, y, modifiers: modifiers.reduce((bits, name) => bits | MODIFIER[name], 0) };
      await send("Input.dispatchMouseEvent", { type: "mouseMoved", ...event });
      for (let n = 1; n <= count; n++) {
        await send("Input.dispatchMouseEvent", { type: "mousePressed", button, buttons: button === "right" ? 2 : 1, clickCount: n, ...event });
        await send("Input.dispatchMouseEvent", { type: "mouseReleased", button, buttons: 0, clickCount: n, ...event });
      }
    },
    async drag(from, to) {
      await page.mouse("mouseMoved", from);
      await page.mouse("mousePressed", from);
      for (const t of [0.3, 0.6, 1]) await page.mouse("mouseMoved", { x: from.x + (to.x - from.x) * t, y: from.y + (to.y - from.y) * t });
      await page.mouse("mouseReleased", to);
    },
    async shot(file) {
      const { data } = await send("Page.captureScreenshot", { format: "png" });
      writeFileSync(file, Buffer.from(data, "base64"));
    },
    async stop() {
      await send("Browser.close").catch(() => {});
      await new Promise((resolve) => (child.exitCode === null ? child.once("exit", resolve) : resolve()));
      await sleep(200);
      rmSync(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
    },
  };
  return page;
}

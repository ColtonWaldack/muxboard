// Drives the running app through WebView2's remote debugging port, for checks that need the
// real window. Start the app with:
//   WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9333
//
//   node scripts/cdp.mjs wait <text> [timeout-ms]   wait until the terminal shows <text>
//   node scripts/cdp.mjs type <text>                type <text> and press Enter
//   node scripts/cdp.mjs text                       print what the terminal shows
//   node scripts/cdp.mjs shot <file.png>            save a screenshot of the window
//   node scripts/cdp.mjs eval <expression>          evaluate JavaScript in the page

import { writeFileSync } from "node:fs";

const port = process.env.MB_DEBUG_PORT ?? "9333";
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

async function page(timeoutMs = 20_000) {
  const deadline = Date.now() + timeoutMs;
  for (;;) {
    try {
      const targets = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
      const found = targets.find((t) => t.type === "page" && t.webSocketDebuggerUrl);
      if (found) return found;
    } catch {
      // The app is still starting.
    }
    if (Date.now() > deadline) throw new Error(`no page on debugging port ${port}`);
    await sleep(200);
  }
}

async function connect() {
  const socket = new WebSocket((await page()).webSocketDebuggerUrl);
  await new Promise((resolve, reject) => {
    socket.onopen = resolve;
    socket.onerror = () => reject(new Error("could not open the debugging socket"));
  });
  const waiting = new Map();
  let next = 0;
  socket.onmessage = (event) => {
    const msg = JSON.parse(event.data);
    const waiter = waiting.get(msg.id);
    if (!waiter) return;
    waiting.delete(msg.id);
    if (msg.error) waiter.reject(new Error(msg.error.message));
    else waiter.resolve(msg.result);
  };
  const send = (method, params = {}) =>
    new Promise((resolve, reject) => {
      const id = ++next;
      waiting.set(id, { resolve, reject });
      socket.send(JSON.stringify({ id, method, params }));
    });
  const evaluate = async (expression) => {
    const { result, exceptionDetails } = await send("Runtime.evaluate", { expression, returnByValue: true });
    if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
    return result.value;
  };
  return { send, evaluate, close: () => socket.close() };
}

const terminalText = `(document.querySelector(".xterm-rows")?.innerText ?? "") + "\\n" + (document.getElementById("notice")?.textContent ?? "")`;

const [command, ...args] = process.argv.slice(2);
const cdp = await connect();
try {
  if (command === "wait") {
    const [text, timeout = "20000"] = args;
    const deadline = Date.now() + Number(timeout);
    for (;;) {
      const shown = await cdp.evaluate(terminalText);
      if (shown.includes(text)) {
        console.log(`found ${JSON.stringify(text)}`);
        break;
      }
      if (Date.now() > deadline) {
        console.error(`timed out waiting for ${JSON.stringify(text)}. The terminal shows:\n${shown}`);
        process.exitCode = 1;
        break;
      }
      await sleep(150);
    }
  } else if (command === "type") {
    await cdp.evaluate(`document.querySelector(".xterm-helper-textarea").focus()`);
    await cdp.send("Input.insertText", { text: args.join(" ") });
    const enter = { key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13 };
    await cdp.send("Input.dispatchKeyEvent", { type: "keyDown", text: "\r", ...enter });
    await cdp.send("Input.dispatchKeyEvent", { type: "keyUp", ...enter });
  } else if (command === "text") {
    console.log(await cdp.evaluate(terminalText));
  } else if (command === "shot") {
    const { data } = await cdp.send("Page.captureScreenshot", { format: "png" });
    writeFileSync(args[0], Buffer.from(data, "base64"));
    console.log(`saved ${args[0]}`);
  } else if (command === "eval") {
    console.log(JSON.stringify(await cdp.evaluate(args.join(" "))));
  } else {
    console.error("usage: cdp.mjs wait|type|text|shot|eval ...");
    process.exitCode = 2;
  }
} finally {
  cdp.close();
}

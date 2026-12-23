// End-to-end check of everyday terminal use: copy, paste, find, zoom, links, dropped files,
// settings. Build the daemon first (cargo build -p muxboard), then:
//   node scripts/gate-terminal.mjs 4

import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { basename, join } from "node:path";
import { sleep, until } from "./browser.mjs";
import { check, data, front, gate, page, paneCount, prompt, root, runs, shows, url, windows } from "./live.mjs";

const work = join(root, "work place");
mkdirSync(join(work, "src"), { recursive: true });
writeFileSync(join(work, "src", "a.rs"), "");

const term = (pane) => `muxboard.panes.term(${pane})`;
/** Where some text on screen is, in page coordinates. */
async function find(pane, text) {
  const at = await page.until(`(() => {
    const view = ${term(pane)}, row = view.screen().findLastIndex((line) => line.includes(${JSON.stringify(text)}));
    if (row < 0) return null;
    const box = view.host.querySelector(".xterm-screen").getBoundingClientRect(), { cols, rows } = view.size;
    const col = view.screen()[row].indexOf(${JSON.stringify(text)});
    return { x: box.x + (col + 1.5) * box.width / cols, y: box.y + (row + 0.5) * box.height / rows };
  })()`, `${text} on screen`);
  return at;
}
const enter = async (line) => {
  await page.type(line);
  await page.press("enter");
};
const print = (text) => enter(windows ? `echo '${text}'` : `echo '${text}'`);
const clipboard = () => page.eval("navigator.clipboard.readText()");
const opened = () => page.eval("window.opened ?? []");
const config = (text) => writeFileSync(join(data, "config.json"), text);
/** What happens when you come back to the window, for example from an editor. */
const comeBack = () => page.eval("void dispatchEvent(new Event('focus'))");

await gate(async () => {
  let pane;
  await page.send("Browser.grantPermissions", { permissions: ["clipboardReadWrite", "clipboardSanitizedWrite"] });

  await check("a double click and Ctrl+Shift+C copy a word", async () => {
    await page.eval(`window.prompt = () => ${JSON.stringify(work)}, 0`);
    await page.press("ctrl+shift+o");
    await page.until(`document.querySelector('.ws.on .name')?.textContent === ${JSON.stringify(basename(work))}`, "the folder");
    pane = await front();
    await shows(pane, prompt, 30_000);
    await print("apple banana");
    await page.clickAt(await find(pane, "banana"), { count: 2 });
    await page.press("ctrl+shift+c");
    await page.until(`navigator.clipboard.readText().then((text) => text === "banana")`, "the word in the clipboard");
  });

  await check("Ctrl+C copies a selection, and without one interrupts", async () => {
    await page.clickAt(await find(pane, "apple"), { count: 2 });
    await page.press(windows ? "ctrl+c" : "ctrl+shift+c"); // On a Mac copying has a key of its own.
    await page.until(`navigator.clipboard.readText().then((text) => text === "apple")`, "the word in the clipboard");
    const running = `muxboard.model().panes.find((p) => p.id === ${pane}).running`;
    const nap = windows ? "Start-Sleep 60" : "sleep 60";
    await enter(nap);
    // While PowerShell still reads the line, Ctrl+C is a key like any other and interrupts nothing.
    await page.until(`${running} === "${nap}"`, "the command to start");
    await sleep(200);
    await page.press("ctrl+c"); // The selection is gone after a copy.
    // Windows drops what was typed ahead when it interrupts, so wait for the prompt.
    await page.until(`${running} === null`, "the prompt");
    await runs(pane, "still", "-awake");
  });

  await check("pasted text cannot press keys, and does not run a line without asking", async () => {
    const line = () => page.eval(`${term(pane)}.screen().filter(Boolean).at(-1)`);
    const pasted = async (text) => {
      await page.eval(`navigator.clipboard.writeText(${JSON.stringify(text)})`);
      await page.press("ctrl+v", ["paste"]);
    };
    await pasted("echo safe\x1b[201~\x03-text");
    await until(async () => (await line()).includes("echo safe[201~-text"), "the text without its control characters");
    await page.press("ctrl+c");
    await sleep(300);
    // A shell that can tell a paste from typing shows it and waits for Enter.
    const asks = await page.eval(`!${term(pane)}.bracketedPaste`);
    const two = "echo ('one'+'-ran')\necho ('two'+'-ran')\n";
    if (!asks) return;
    await pasted(two);
    await page.until("document.querySelector('dialog[open] p').textContent.includes(\"echo ('two'+'-ran')\")", "the question");
    await page.press("escape");
    await sleep(300);
    if (await page.eval(`${term(pane)}.text().includes("-ran")`)) throw new Error("it ran without an answer");
    await pasted(two);
    await page.until("document.querySelector('dialog[open]')", "the question");
    await page.press("enter");
    await shows(pane, "one-ran");
    await shows(pane, "two-ran");
  });

  await check("Ctrl+V and a right click paste", async () => {
    await page.eval("navigator.clipboard.writeText('echo pasted-text')");
    await page.press("ctrl+v", ["paste"]);
    await page.until(`${term(pane)}.screen().some((line) => line.includes("echo pasted-text"))`, "the pasted text");
    await page.press("enter");
    if (windows) {
      await page.eval("navigator.clipboard.writeText('echo right-click')");
      await sleep(500);
      await page.clickAt(await find(pane, "banana"), { button: "right" });
      await page.until(`${term(pane)}.screen().some((line) => line.includes("echo right-click"))`, "the pasted text");
      await page.press("enter");
    }
    if (await page.eval("document.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }))")) {
      throw new Error("the browser's own menu would open");
    }
  });

  await check("find counts the matches, steps through them, and gives the keyboard back", async () => {
    await page.press("ctrl+shift+f");
    await page.until("document.activeElement.closest('.find')", "the find field");
    await page.type("banana");
    const count = "document.querySelector('.find .count').textContent";
    await page.until(`/^(\\d+) of \\1$/.test(${count})`, "the newest match first");
    const total = Number((await page.eval(count)).split(" of ")[1]);
    if (total < 2) throw new Error(`only ${total} matches`);
    await page.press("enter");
    await page.until(`${count} === "${total - 1} of ${total}"`, "the match before it");
    await page.press("shift+enter");
    await page.until(`${count} === "${total} of ${total}"`, "the newest again");
    await page.type("xyz");
    await page.until(`${count} === "No matches"`, "that there is none");
    await page.press("escape");
    await page.until("!document.querySelector('.find:not([hidden])')", "no find field");
    await runs(pane, "typing", "-again");
  });

  await check("the text grows and shrinks, and a reload keeps its size", async () => {
    const cols = await page.eval(`${term(pane)}.size.cols`);
    await page.press("ctrl+=");
    await page.press("ctrl+=");
    await page.until(`${term(pane)}.size.cols < ${cols}`, "fewer columns");
    const larger = await page.eval(`${term(pane)}.size.cols`);
    await page.goto(url);
    await page.until(`${term(pane)}?.size.cols === ${larger}`, "the same size");
    await page.press("ctrl+0");
    await page.until(`${term(pane)}.size.cols === ${cols}`, "the normal size");
    await shows(pane, "typing-again");
    // The page is new, so what the checks put in it has to be put back.
    await page.eval(`window.prompt = () => ${JSON.stringify(work)}, 0`);
  });

  await check("Ctrl+click opens a file at its line and an address, a plain click does not", async () => {
    await print("error at src/a.rs:12:3 see https://example.com/x?y=1. and src/missing.rs:9");
    const file = await find(pane, "src/a.rs:12");
    await page.hover(file);
    await page.until(`${term(pane)}.host.querySelector(".xterm-cursor-pointer")`, "a hand over the link");
    await page.clickAt(file);
    await sleep(200);
    if ((await opened()).length > 0) throw new Error("a plain click opened something");
    await page.clickAt(file, { modifiers: ["ctrl"] });
    await page.until("window.opened?.length === 1", "the file to open");
    const [first] = await opened();
    if (first.line !== 12 || !first.path.endsWith(join("src", "a.rs"))) throw new Error(`opened ${JSON.stringify(first)}`);
    const address = await find(pane, "https://example");
    await page.hover(address);
    await sleep(200);
    await page.clickAt(address, { modifiers: ["ctrl"] });
    await page.until(`window.opened.at(-1).url === "https://example.com/x?y=1"`, "the address to open");
    const missing = await find(pane, "src/missing.rs");
    await page.hover(missing);
    await sleep(400);
    await page.clickAt(missing, { modifiers: ["ctrl"] });
    await sleep(200);
    if ((await opened()).length !== 2) throw new Error("it opened a file that is not there");
  });

  await check("a dropped file types its path into the pane it was dropped on", async () => {
    const cols = await page.eval(`${term(pane)}.size.cols`);
    await page.press("alt+shift+=");
    await paneCount(2);
    const other = await page.until(`muxboard.front() !== ${pane} && muxboard.front()`, "the new pane in front");
    await shows(other, prompt, 30_000);
    const dropped = join(work, "src", "a.rs");
    const at = await page.middle(`[data-pane="${pane}"] .host`);
    await page.eval(`void dispatchEvent(new CustomEvent("mb-drop", { detail: ${JSON.stringify({ paths: [dropped], ...at })} }))`);
    await page.until(`muxboard.front() === ${pane} && ${term(pane)}.text().replaceAll("\\n", "").includes(${JSON.stringify(basename(dropped))})`, "the path");
    await page.press(windows ? "escape" : "ctrl+c"); // What empties the line.
    await page.click(`[data-pane="${other}"] .host`);
    await page.press("ctrl+shift+w");
    await paneCount(1);
    await page.until(`${term(pane)}?.size.cols === ${cols}`, "the dropped-on pane to have all the room again");
    await sleep(200); // Until the shell knows as well.
  });

  if (windows) {
    await check("Shift+Enter gives an agent a new line, and a shell what it always got", async () => {
      await enter("function claude { $k = [Console]::ReadKey($true); \"key=$($k.Modifiers)+$($k.Key);\" }");
      await enter("claude");
      await page.until(`document.querySelector('[data-pane="${pane}"] .proc').textContent === "claude"`, "the agent to run");
      await sleep(300);
      await page.press("shift+enter");
      await shows(pane, "key=Alt+Enter;");
    });
  }

  await check("clearing the scrollback forgets it, also for a later reload", async () => {
    await enter(windows ? "1..200 | % { \"line $_ end\" }" : "seq -f 'line %g end' 200");
    await shows(pane, "line 200 end");
    if (!(await page.eval(`${term(pane)}.text().includes("line 2 end")`))) throw new Error("nothing to clear");
    await page.press("ctrl+shift+k");
    await page.until(`!${term(pane)}.text().includes("line 2 end") && ${term(pane)}.text().includes("line 200 end")`, "only the screen to be left");
    await page.goto(url);
    await shows(pane, "line 200 end");
    // The replay still has it, and right after it that it was cleared.
    await page.until(`!${term(pane)}.text().includes("line 2 end")`, "it to stay forgotten");
  });

  await check("a second replay replaces what is there", async () => {
    const count = `${term(pane)}.text().split("line 199 end").length - 1`;
    await page.eval(`${term(pane)}.write(new TextEncoder().encode("line 199 end\\r\\nfresh "), true), 0`);
    await page.until(`${count} === 1 && ${term(pane)}.text().includes("fresh") && !${term(pane)}.text().includes("line 200 end")`, "only the replay");
    await page.press("enter");
    await runs(pane, "goes", "-on");
  });

  await check("settings apply when you come back to the window", async () => {
    config(JSON.stringify({ font_size: 20, scrollback: 500, keymap: { find: "ctrl+shift+g" }, start: [{ name: "Aider", command: "aider" }] }));
    await comeBack();
    await page.until(`window.muxboard && ${term(pane)}?.look.fontSize === 20 && ${term(pane)}.look.scrollback === 500`, "the new font size");
    await shows(pane, "goes-on");
    await page.press("ctrl+shift+g");
    await page.until("document.activeElement.closest('.find')", "find on its new key");
    await page.press("escape");
  });

  await check("a mistake in the settings is shown once and changes nothing", async () => {
    config('{ "font_size": ');
    await comeBack();
    const text = "document.querySelector('#notice span')?.textContent ?? ''";
    await page.until(`${text}.includes("config.json")`, "the notice");
    if (await page.eval(`${term(pane)}.look.fontSize`) !== 20) throw new Error("the settings changed");
    await page.click("#notice .dismiss");
    await comeBack();
    await sleep(400);
    if (await page.eval(text)) throw new Error("it was shown again");
  });

  await check("the settings file opens from the palette, and is made if there is none", async () => {
    rmSync(join(data, "config.json"));
    await comeBack();
    await page.until(`window.muxboard && ${term(pane)}?.look.fontSize === 13`, "the default size");
    await page.press("ctrl+,");
    await page.until("window.opened?.at(-1)?.path.endsWith('config.json')", "the file to open");
    if (!existsSync(join(data, "config.json")) || !readFileSync(join(data, "config.json"), "utf8").includes("font_size")) throw new Error("no settings file");
    await page.press("ctrl+shift+e");
    await page.until(`window.opened.at(-1).path === ${JSON.stringify(work)}`, "the folder to open");
  });
});

// End-to-end check of everyday terminal use: copy, paste, find, zoom, links, dropped files,
// settings. Build the daemon first (cargo build -p muxboard), then:
//   node scripts/check-terminal.mjs 4

import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { basename, join } from "node:path";
import { sleep, until } from "./browser.mjs";
import { agents, check, data, front, listen, page, paneCount, prompt, root, runChecks, runs, shows, url, windows } from "./live.mjs";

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
const saved = () => JSON.parse(readFileSync(join(data, "config.json"), "utf8"));
/** Replaces what is in a field of the settings dialog. */
const fill = async (field, text) => {
  await page.eval(`document.querySelector("${field}").select()`);
  await page.type(text);
  await page.press("enter");
};
/** What happens when you come back to the window, for example from an editor. */
const comeBack = () => page.eval("void dispatchEvent(new Event('focus'))");

await runChecks(async () => {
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
    await page.until(`${term(pane)}.host.title.includes("example.com")`, "where the link leads");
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

  await check("a change in the settings dialog applies at once and is saved", async () => {
    rmSync(join(data, "config.json"));
    await comeBack();
    await page.until(`${term(pane)}?.look.fontSize === 13`, "the default size");
    await page.press("ctrl+=");
    await page.press("ctrl+,");
    await page.until("document.querySelector('.set[open]')", "the dialog");
    await fill("#set-size", "17");
    await page.until(`${term(pane)}.look.fontSize === 17`, "that very size");
    await fill("#set-size", "900");
    await page.until("document.querySelector('#set-size').value === '72'", "the largest there is");
    await fill("#set-size", "15");
    await page.until(`${term(pane)}.look.fontSize === 15`, "the size");
    await fill("#set-font", "Courier New");
    await page.until(`${term(pane)}.look.fontFamily.startsWith("Courier New")`, "the font");
    await page.click("[data-page=terminal]");
    const mistake = "document.querySelector('.set .problem').textContent";
    await fill("#set-editor", '"my editor');
    await page.until(`${mistake}.includes("quote")`, "what is wrong");
    await fill("#set-editor", '"my editor" --at {line} {file}');
    await page.until(`${mistake} === ""`, "nothing to be wrong");
    await page.click("#set-integration");
    await until(() => saved().shell_integration === false, "it to be saved");
    const { font_size, font_family, editor, ...others } = saved();
    const wanted = { font_size: 15, font_family: "Courier New", editor: ["my editor", "--at", "{line}", "{file}"] };
    if (JSON.stringify({ font_size, font_family, editor }) !== JSON.stringify(wanted) || Object.keys(others).length !== 1) {
      throw new Error(`saved ${JSON.stringify(saved())}`);
    }
  });

  await check("what a new worktree can start with is a list to edit", async () => {
    await page.click("[data-page=agents]");
    await page.click(".starts > .btn");
    await page.type("Aider");
    await page.press("tab");
    await page.type("aider --dark");
    await page.press("enter");
    await until(() => saved().start?.at(-1).command === "aider --dark", "the new line");
    await page.click(".starts .dismiss");
    await until(() => saved().start.length === 2, "one line less");
    if (saved().start.map(({ name }) => name).join() !== "Codex,Aider") throw new Error(JSON.stringify(saved().start));
  });

  await check("an agent is connected and disconnected with a switch", async () => {
    const hooks = () => readFileSync(join(agents.claude, "settings.json"), "utf8").includes("UserPromptSubmit");
    await page.click("#set-claude");
    await page.until("document.querySelector('#set-claude:checked:enabled')", "it to be on");
    if (!hooks()) throw new Error("there are no hooks");
    await page.click("#set-claude");
    await page.until("document.querySelector('#set-claude:not(:checked):enabled')", "it to be off");
    if (hooks()) throw new Error("the hooks are still there");
    if (!(await page.eval("document.querySelector('#set-codex').disabled"))) throw new Error("it offers an agent that is not there");
  });

  await check("a sound is chosen from a list and heard at once", async () => {
    await listen();
    const choose = (sound) => page.eval(`(() => {
      const list = document.querySelector("#set-sound");
      list.value = "${sound}";
      list.dispatchEvent(new Event("change", { bubbles: true }));
    })()`);
    const play = "document.querySelector('#set-sound').closest('.row').querySelector('.btn')";
    if (!(await page.eval(`document.querySelector("#set-sound").value === "none" && ${play}.disabled`))) throw new Error("there is a sound already");
    // One after the other, so that muxboard's background process is seen to know them all.
    const sounds = await page.eval("[...document.querySelector('#set-sound').options].map((option) => option.value)");
    if (sounds.length < 8) throw new Error(`only ${sounds}`);
    for (const sound of sounds.toReversed()) {
      await choose(sound);
      await until(() => saved().notification_sound === sound, `${sound} to be saved`);
    }
    const heard = await page.eval("heard.length");
    if (heard !== sounds.length - 2) throw new Error(`heard ${heard} of ${sounds.length - 2}`); // Not "none" and the system's.
    await choose("pop");
    await page.until(`!${play}.disabled`, "the button");
    await sleep(500); // The same sound twice at once is played once.
    await page.eval(`${play}.click()`);
    if ((await page.eval("heard.length")) !== heard + 2) throw new Error("the button plays nothing");
  });

  await check("every sound can be heard, does not crackle, and is short", async () => {
    const wrong = await page.eval(`import("/src/sound.ts").then(async ({ compose, NOTES }) => {
      const wrong = [];
      for (const sound of Object.keys(NOTES)) {
        const audio = new OfflineAudioContext(1, 48000 * 4, 48000);
        const seconds = compose(audio, sound);
        const wave = (await audio.startRendering()).getChannelData(0);
        const peak = wave.reduce((most, one) => Math.max(most, Math.abs(one)), 0);
        const first = wave.findIndex((one) => Math.abs(one) > 0.02) / 48000;
        const last = wave.findLastIndex((one) => Math.abs(one) > 0.002) / 48000;
        if (peak < 0.15 || peak > 0.9 || first < 0 || first > 0.05 || last > seconds || seconds > 2) wrong.push({ sound, peak, first, last, seconds });
      }
      return wrong;
    })`);
    if (wrong.length) throw new Error(JSON.stringify(wrong));
  });

  await check("a key is changed by pressing it, and taken from what had it", async () => {
    const choose = async (name, id) => { // The list is longer than what is on screen.
      await fill("#set-filter", name);
      await page.click(`[data-key=${id}]`);
    };
    await page.click("[data-page=keys]");
    await choose("find", "find");
    await page.press("ctrl+shift+g");
    await until(() => saved().keymap?.find === "ctrl+shift+g", "the new key");
    await choose("new folder", "new_folder");
    await page.press("shift+g"); // Would make it impossible to type.
    await page.until("document.querySelector('.set [role=status]').textContent.startsWith('That needs')", "why not");
    await page.press("ctrl+shift+g");
    await until(() => saved().keymap.new_folder === "ctrl+shift+g", "the key");
    if (saved().keymap.find !== null) throw new Error("two actions have the same key");
    await page.until("document.querySelector('.set [role=status]').textContent.includes('Find')", "what lost it");
    await page.click("[data-key=new_folder]");
    await page.press("escape");
    if (!(await page.eval("document.querySelector('.set[open]') !== null"))) throw new Error("Escape closed the dialog");
    await page.press("backspace"); // Nothing is waiting for a key any more.
    if (saved().keymap.new_folder !== "ctrl+shift+g") throw new Error("the key is gone");
    await fill("#set-filter", "find");
    await page.click(".keys [aria-label='Reset Find']");
    await until(() => !("find" in saved().keymap), "the default to be back");
    await page.press("escape");
    await page.until("!document.querySelector('dialog')", "no dialog");
    await page.press("ctrl+shift+f");
    await page.until("document.activeElement.closest('.find')", "find on its own key");
    await page.press("escape");
  });

  await check("two keys changed in quick succession are both saved", async () => {
    await page.press("ctrl+,");
    await page.until("document.querySelector('.set[open]')", "the dialog");
    await page.click("[data-page=keys]");
    await page.eval(`for (const [id, letter] of [["close_tab", "U"], ["rename_tab", "Y"]]) {
      const button = document.querySelector("[data-key=" + id + "]");
      button.click();
      button.dispatchEvent(new KeyboardEvent("keydown", { key: letter, code: "Key" + letter, ctrlKey: true, shiftKey: true, bubbles: true }));
    }`);
    await until(() => saved().keymap.rename_tab === "ctrl+shift+y", "the second key");
    if (saved().keymap.close_tab !== "ctrl+shift+u") throw new Error(`the first is gone: ${JSON.stringify(saved().keymap)}`);
    await page.press("escape");
    await page.until("!document.querySelector('dialog')", "no dialog");
  });

  await check("the settings file opens from the dialog, and is made if there is none", async () => {
    rmSync(join(data, "config.json"));
    await page.click(".foot .settings");
    await page.until("document.querySelector('.set[open]')", "the dialog");
    await page.click(".set .file");
    await page.until("window.opened?.at(-1)?.path.endsWith('config.json')", "the file to open");
    if (saved().font_size !== 13) throw new Error("no settings file");
    await page.press("ctrl+shift+e");
    await page.until(`window.opened.at(-1).path === ${JSON.stringify(work)}`, "the folder to open");
  });
});

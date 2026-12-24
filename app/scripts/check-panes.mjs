// End-to-end check of the interface against a real daemon and real shells, in a headless
// browser. Build the daemon first (cargo build -p muxboard), then:  node scripts/check-panes.mjs

import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { basename, join } from "node:path";
import { sleep, until } from "./browser.mjs";
import { check, daemon, data, front, listen, model, page, paneCount, prompt, root, runChecks, runs, shows, sidebar, tab, tool, url, windows } from "./live.mjs";

const second = join(root, "second-folder");
const third = join(root, "third-folder");
for (const dir of [second, third]) mkdirSync(dir);

const hook = (pane, event, input) => tool(pane, ["hook", "claude", event], input);
const row = "document.querySelector('.ws.on')";
const stateOf = (pane) => `${model}.panes.find((p) => p.id === ${pane}).state`;

let one, two, three;
await runChecks(async () => {
  await check("the first start opens a shell in the home folder", async () => {
    one = await page.until("muxboard.front()", "a focused pane");
    await shows(one, prompt, 30_000);
    await runs(one, "typed", "-one");
  });

  await check("split right by key gives a second shell that has the keyboard", async () => {
    await page.press("alt+shift+=");
    await paneCount(2);
    two = await page.until(`muxboard.front() !== ${one} && muxboard.front()`, "focus on the new pane");
    await shows(two, prompt, 30_000);
    await runs(two, "typed", "-two");
    if (await page.eval(`muxboard.panes.term(${one}).text().includes("typed-two")`)) throw new Error("typed into both panes");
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
    const motion = (value) => page.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value }] });
    const turned = `${row}.querySelector(".spin").style.transform`;
    await motion("no-preference");
    for (const at of ["rotate(90deg)", "rotate(180deg)"]) await page.until(`${turned} === "${at}"`, `the spinner at ${at}`);
    await motion("reduce");
    await page.until(`${turned} === "rotate(0deg)"`, "the spinner to stand still");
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
    await page.until(`${stateOf(three)} === "idle" && document.querySelector(".foot .n").hidden`, "nothing left to do");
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
    tool(three, ["status", "set", "tests", "2 failing"]);
    await page.until(`${row}.querySelector(".chip")?.textContent === "2 failing"`, "the chip");
    for (const pane of [two, three]) await page.click(`[data-pane="${pane}"] .host`);
    await page.click(`[data-pane="${one}"] .host`);
    await page.until("document.querySelector('.foot .n').hidden", "nothing left to do");
  });

  await check("a sound calls for an agent in another pane, once, and also while the window is in use", async () => {
    const file = join(data, "config.json");
    const choose = async (notification_sound) => {
      writeFileSync(file, JSON.stringify({ ...(existsSync(file) && JSON.parse(readFileSync(file, "utf8"))), notification_sound }));
      await page.eval("void dispatchEvent(new Event('focus'))"); // As if back from an editor.
      await sleep(300);
    };
    const settle = async (pane) => {
      for (const id of [pane, one]) await page.click(`[data-pane="${id}"] .host`);
      await page.until("document.querySelector('.foot .n').hidden", "nothing left to do");
    };
    await listen();
    tool(two, ["notify", "in silence"]);
    await page.until(`${stateOf(two)} === "needs"`, "the need");
    await settle(two);
    if (await page.eval("heard.length")) throw new Error("no sound was chosen, and there was one");
    await choose("pop");
    tool(two, ["notify", "listen"]);
    await page.until("heard.length === 1 && heard[0].currentTime > 0", "the sound");
    tool(two, ["notify", "listen again"]); // The same alarm, with other words.
    tool(one, ["notify", "right here"]); // In front of the user.
    await sleep(300);
    if (await page.eval("heard.length") !== 1) throw new Error("it was heard again");
    await page.until("heard[0].state === 'closed'", "it to let go of the speakers");
    await settle(two);
    await choose("system");
    await page.eval("window.notices = [], document.hasFocus = () => false, dispatchEvent(new Event('blur')), 0");
    tool(two, ["notify", "while away"]);
    await page.until("window.notices.length > 0", "a notification");
    if (!(await page.eval("notices.every((notice) => notice.sound) && heard.length === 1"))) throw new Error("the sound is not the notification's own");
    await page.eval("delete document.hasFocus, dispatchEvent(new Event('focus')), 0");
    await settle(two);
    await choose("none");
  });

  await check("a pane that shrinks does not cover the one beside it", async () => {
    // Its terminal follows a moment later, and only the one with the keyboard lies on top.
    await page.click(`[data-pane="${one}"] .host`);
    await page.until(`muxboard.front() === ${one}`, "focus on the left pane");
    const from = await page.middle(".divider.right");
    from.y /= 2; // The middle is where the other divider meets this one.
    await page.mouse("mouseMoved", from);
    await page.mouse("mousePressed", from);
    const to = { x: from.x - 200, y: from.y };
    await page.mouse("mouseMoved", to);
    await page.mouse("mouseReleased", to);
    const over = await page.eval(`document.elementFromPoint(${from.x - 60}, ${from.y}).closest(".pane")?.dataset.pane`);
    await page.drag(to, from);
    if (over === String(one)) throw new Error("a click there would go to the wrong pane");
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

  const home = basename(homedir());
  const rename = async (name) => {
    await page.until("document.activeElement.classList.contains('rename')", "the name field");
    await page.type(name);
    await page.press("enter");
  };
  const reads = (text) => page.until(`${sidebar} === ${JSON.stringify(text)}`, `the sidebar to read "${text}"`)
    .catch(async (error) => { throw new Error(`${error.message}; it reads "${await page.eval(sidebar)}"`); });
  const rowOf = (name) => page.eval(`(() => { const el = [...document.querySelectorAll('.ws, .folder')].find((r) => r.querySelector('.name').textContent === ${JSON.stringify(name)}); document.querySelector('[data-here]')?.removeAttribute('data-here'); el.dataset.here = ''; })()`).then(() => "[data-here]");
  const menu = async (name, choice) => {
    await page.clickAt(await page.middle(await rowOf(name)), { button: "right" });
    await page.until("document.querySelector('.menu[open]')", "the menu");
    const at = await page.eval(`(() => { const r = [...document.querySelectorAll('.menu button')].find((b) => b.textContent.startsWith(${JSON.stringify(choice)}))?.getBoundingClientRect(); return r && { x: r.x + 20, y: r.y + r.height / 2 }; })()`);
    if (!at) throw new Error(`the menu of ${name} has no "${choice}"`);
    await page.clickAt(at);
  };

  await check("a new tab gets its own row, a name of its own, and Ctrl+Tab goes there", async () => {
    await page.press("ctrl+shift+t");
    await reads(`${home}, ${home}`);
    await paneCount(1);
    await page.click(".ws.on .name", 2);
    await rename("servers");
    await reads(`${home}, servers`);
    await page.press("ctrl+tab");
    await paneCount(2);
    await page.until(`muxboard.front() === ${two}`, "focus back where it was");
    await shows(two, "still-here");
    await menu("servers", "Name it after its session");
    await reads(`${home}, ${home}`);
  });

  await check("a tab with nothing running in it closes without a question", async () => {
    await page.press("ctrl+tab");
    await paneCount(1);
    await shows(await front(), prompt, 30_000);
    await page.hover(await page.middle(".ws.on"));
    await page.click(".ws.on .close");
    await reads(home);
    await paneCount(2);
  });

  await check("opening projects adds one tab each and shows it", async () => {
    for (const dir of [second, third]) {
      await page.eval(`window.prompt = () => ${JSON.stringify(dir)}, 0`);
      await page.press("ctrl+shift+o");
      await page.until(`document.querySelector('.ws.on .name').textContent === ${JSON.stringify(basename(dir))}`, `${basename(dir)} selected`);
    }
    await reads(`${home}, second-folder, third-folder`);
  });

  await check("a new folder is named right away, and takes tabs that are dragged into it", async () => {
    await page.click('[data-do="folder"]');
    await rename("Reviews");
    await reads(`${home}, second-folder, third-folder | Reviews: `);
    await page.drag(await page.middle(await rowOf("second-folder")), await page.middle(await rowOf("Reviews")));
    await reads(`${home}, third-folder | Reviews: second-folder`);
    // Below the tab that is in there already.
    const last = await page.middle(await rowOf("second-folder"));
    const third = await page.middle(await rowOf("third-folder"));
    await page.mouse("mouseMoved", third);
    await page.mouse("mousePressed", third);
    for (const y of [last.y + 40, last.y + 16]) await page.mouse("mouseMoved", { x: last.x, y });
    const line = await page.eval("(() => { const line = document.querySelector('.drop'); return line.hidden ? 0 : line.offsetHeight; })()");
    await page.mouse("mouseReleased", { x: last.x, y: last.y + 16 });
    if (line !== 2) throw new Error(`the line where the tab would go is ${line} pixels high, not 2`);
    await reads(`${home} | Reviews: second-folder, third-folder`);
    // And within the folder.
    const first = await page.middle(await rowOf("second-folder"));
    await page.drag(await page.middle(await rowOf("third-folder")), { x: first.x, y: first.y - 16 });
    await reads(`${home} | Reviews: third-folder, second-folder`);
    await sleep(300); // The daemon's own snapshot must agree.
    await reads(`${home} | Reviews: third-folder, second-folder`);
  });

  await check("folders are renamed, reordered, collapsed, and still call for you", async () => {
    await menu(home, "Move to a new folder");
    await rename("Base");
    await reads(` | Base: ${home} | Reviews: third-folder, second-folder`);
    await page.click(`${await rowOf("Reviews")} .name`, 2);
    await rename("Code review");
    await reads(` | Base: ${home} | Code review: third-folder, second-folder`);
    const top = await page.middle(await rowOf("Base"));
    await page.drag(await page.middle(await rowOf("Code review")), { x: top.x, y: top.y - 12 });
    await reads(` | Code review: third-folder, second-folder | Base: ${home}`);
    await page.click(`${await rowOf("Base")} .name`);
    await reads(" | Code review: third-folder, second-folder | Base (1)");
    await page.click(".ws");
    tool(two, ["notify", "over here"]);
    await page.until("document.querySelector('.folder.collapsed .dot')", "a dot on the collapsed folder");
    await page.press("ctrl+shift+j");
    await page.until(`muxboard.front() === ${two} && document.querySelector('.folder.collapsed.on')`, "the pane in front, and its folder marked");
    await page.click(".folder.collapsed .name");
    await reads(` | Code review: third-folder, second-folder | Base: ${home}`);
  });

  await check("a new tab in a folder stays there, and the number keys follow the sidebar", async () => {
    await page.hover(await page.middle(await rowOf("Code review")));
    await page.click('[data-here] [data-tool="plus"]');
    await reads(` | Code review: third-folder, second-folder, second-folder | Base: ${home}`);
    await page.click(".ws.on .name", 2);
    await rename("extra");
    await page.press("ctrl+alt+4");
    await page.until(`muxboard.front() === ${two}`, "the fourth tab");
    await page.press("ctrl+alt+3");
    await page.until("document.querySelector('.ws.on .name').textContent === 'extra'", "the third tab");
    await shows(await front(), prompt, 30_000);
    await menu("extra", "Close tab");
    await reads(` | Code review: third-folder, second-folder | Base: ${home}`);
  });

  await check("deleting a folder keeps its tabs", async () => {
    await menu("Base", "Delete folder, keep its tabs");
    await reads(`${home} | Code review: third-folder, second-folder`);
  });

  await check("the sidebar hides and comes back", async () => {
    await page.press("ctrl+shift+b");
    await page.until("document.querySelector('.side').offsetWidth === 0", "no sidebar");
    await page.press("ctrl+shift+b");
    await page.until("document.querySelector('.side').offsetWidth > 200", "the sidebar");
  });

  await check("an ended process says so, and Enter restarts it", async () => {
    await page.press("ctrl+alt+3");
    await page.until("document.querySelector('.ws.on .name').textContent === 'second-folder'", "the third tab");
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
    await page.press("ctrl+alt+1");
    await page.until(`muxboard.front() === ${two}`, "the first tab's pane");
    await page.goto(url);
    await reads(`${home} | Code review: third-folder, second-folder`);
    await paneCount(2);
    await shows(two, "typed-two");
    await shows(one, "after-click");
    await page.until(`muxboard.front() === ${two}`, "the same pane in front");
    await runs(two, "after", "-reload");
  });

  const vim = ["C:/Program Files/Git/usr/bin/vim.exe", "/usr/bin/vim"].find(existsSync);
  if (vim) {
    await check("a full-screen program repaints after a reload", async () => {
      await page.type(`${windows ? "& " : ""}'${vim}' -u NONE -c "call setline(1, 'full'.'-screen')"`);
      await page.press("enter");
      await shows(two, "full-screen", 30_000); // The first start of a program can be slow on a new machine.
      // Several times, because a repaint that depends on timing would only fail now and then.
      for (let n = 1; n <= 5; n++) {
        await page.goto(url);
        const whole = `((s) => s[0].startsWith("full-screen") && s.slice(1, 5).every((line) => line.startsWith("~")))(muxboard.panes.term(${two}).screen())`;
        await page.until(whole, `vim's whole screen after reload ${n}`, 3_000).catch(async (error) => {
          throw new Error(`${error.message}; it shows ${JSON.stringify(await page.eval(`muxboard.panes.term(${two}).screen().slice(0, 5)`))}`);
        });
      }
      await page.type(":q!");
      await page.press("enter");
      // Text typed while vim hands the console back can be lost, so wait for the prompt.
      await page.until(`muxboard.panes.term(${two}).screen().filter(Boolean).at(-1).includes(${JSON.stringify(prompt)})`, "the prompt after vim");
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

  await check("closing a folder's tabs asks first, and so does a tab that is busy", async () => {
    await page.click(await rowOf("third-folder"));
    await shows(await front(), prompt, 30_000);
    await page.type(windows ? "Start-Sleep 60" : "sleep 60");
    await page.press("enter");
    await page.until(`${model}.panes.find((p) => p.id === muxboard.front()).running !== null`, "the command to run");
    await page.click(".ws.on .close");
    await page.until("document.querySelector('dialog[open] h2')?.textContent.startsWith('Close third-folder')", "the question");
    await page.press("escape");
    await menu("Code review", "Close all tabs");
    await page.until("document.querySelector('dialog[open] h2')?.textContent === 'Close all tabs in Code review?'", "the question");
    await page.press("enter");
    await page.until(`${sidebar}.endsWith("| Code review: ")`, "an empty folder");
    await menu("Code review", "Delete folder");
    await page.until("!document.querySelector('.folder')", "no folder");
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
    await page.goto(url);
    await page.eval("void dispatchEvent(new Event('mb-close-requested'))");
    await page.until("document.querySelector('dialog[open]')", "the question");
    await page.click("dialog .btn:not(.pri)");
    await until(() => daemon.exitCode !== null, "the daemon to end");
  });

  await check("when the background process ends the window offers to start it again, whatever is pressed next", async () => {
    const offered = "document.querySelector('#notice .btn')?.textContent === 'Start again' && document.documentElement.hasAttribute('data-disconnected')";
    await page.until(offered, "the notice");
    await page.press("ctrl+shift+t");
    await page.eval("muxboard.stopAll().catch(() => {})");
    await sleep(200);
    if (!(await page.eval(offered))) throw new Error("another notice replaced it");
    await page.eval("window.before = true, 0");
    await page.click("#notice .btn");
    await page.until("!window.before", "a new page after a click on the button");
  });
});

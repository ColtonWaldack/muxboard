// End-to-end check of branches, worktrees and project commands, like check-panes.mjs.
// Build the daemon first (cargo build -p muxboard), then:  node scripts/check-repos.mjs 1

import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, realpathSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { sleep, until } from "./browser.mjs";
import { check, front, model, page, paneCount, prompt, root, runChecks, runs, shows, sidebar, tab } from "./live.mjs";

const app = join(realpathSync.native(root), "app");
mkdirSync(join(app, "src"), { recursive: true });
function git(...args) {
  const { status, stdout, stderr } = spawnSync("git", ["-C", app, ...args], { encoding: "utf8", windowsHide: true });
  if (status !== 0) throw new Error(`git ${args.join(" ")}: ${stderr}`);
  return stdout.trim();
}

const names = "[...document.querySelectorAll('.ws .name')].map((n) => n.textContent)";
const header = (pane) => `document.querySelector('[data-pane="${pane}"] .cwd').textContent`;
const title = "[...document.querySelectorAll('dialog[open] h2')].at(-1)?.textContent";
const button = (label) => `[...document.querySelectorAll('dialog[open]')].at(-1).querySelectorAll('button').values().find((b) => b.textContent.startsWith(${JSON.stringify(label)}))`;
/** Clicks a button of the dialog in front with the mouse. */
async function choose(label) {
  const at = await page.until(`(() => { const r = ${button(label)}?.getBoundingClientRect(); return r && { x: r.x + r.width / 2, y: r.y + r.height / 2 }; })()`, `a button ${label}`);
  for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await page.mouse(type, at);
}
async function palette(query) {
  await page.press("ctrl+shift+p");
  await page.until("document.activeElement.classList.contains('pin')", "the palette's text field");
  await page.type(query);
}
const listed = (text) => page.until(`document.querySelector('.pi.on')?.textContent.startsWith(${JSON.stringify(text)})`, `${text} in the palette`);
const branchField = "document.querySelector('dialog[open] input:not([type=radio])')";

await runChecks(async () => {
  // Not before the page is open: the daemon waits only so long for someone, and git can be slow.
  git("init", "-q", "-b", "main");
  for (const [key, value] of [["user.name", "Test"], ["user.email", "test@example.invalid"], ["commit.gpgsign", "false"]]) git("config", key, value);
  writeFileSync(join(app, "file.txt"), "one\n");
  git("add", ".");
  git("commit", "-q", "-m", "first");

  let shell;
  await check("opening a repo makes a folder named after it, with one tab named after its branch", async () => {
    await page.eval(`window.prompt = () => ${JSON.stringify(app)}, 0`);
    await page.press("ctrl+shift+o");
    await page.until("document.querySelector('.ws.on .name').textContent === 'main'", "the row named after its branch");
    await page.until("document.querySelector('.ws.on').closest('.group').querySelector('.folder .name')?.textContent === 'app'", "a folder named after the repo");
    shell = await front();
    await shows(shell, prompt, 30_000);
  });

  await check("cd updates the header, and a new branch the row", async () => {
    await page.type("cd src");
    await page.press("enter");
    await page.until(`/app.src$/.test(${header(shell)})`, "the new folder in the header");
    await page.type("git switch -q -c side");
    await page.press("enter");
    await page.until("document.querySelector('.ws.on .name').textContent === 'side'", "the new branch on the row");
    await page.type("git switch -q main");
    await page.press("enter");
    await page.until("document.querySelector('.ws.on .name').textContent === 'main'", "the old branch on the row");
  });

  await check("the header names the command in progress", async () => {
    await page.type(process.platform === "win32" ? "Start-Sleep 1" : "sleep 1");
    await page.press("enter");
    const program = `document.querySelector('[data-pane="${shell}"] .proc').textContent`;
    await page.until(`${program}.toLowerCase().includes("sleep 1")`, "the command");
    await page.until(`!${program}.toLowerCase().includes("sleep 1")`, "its end");
  });

  await check("the dialog says what a branch name will do", async () => {
    await page.press("ctrl+shift+n");
    await page.until(`${title} === "New worktree in app"`, "the dialog", 30_000);
    await page.until(`document.activeElement === ${branchField}`, "the branch field with the keyboard");
    await page.until("document.querySelector('dialog select').value === 'main' && !document.querySelector('dialog select').disabled", "the current branch as the base");
    await page.type("side");
    await page.until("document.querySelector('dialog select').disabled && document.querySelector('dialog .help').textContent.includes('already exists')", "a hint about the existing branch");
    await page.type("/ocr v2");
    await page.until("document.querySelector('dialog .path').textContent.endsWith('side-ocr-v2')", "the folder");
    await page.press("enter");
    await page.until(`${title} === "Create a new branch named side/ocr v2?"`, "the question about a new branch");
    await page.press("enter");
    await page.until("document.querySelector('dialog .problem').textContent.includes('not a valid branch name')", "git's complaint");
    await page.press("escape");
    await page.until("!document.querySelector('dialog')", "no dialog");
  });

  const fromFolder = async () => {
    await page.hover(await page.middle(".folder"));
    await page.click('.folder [data-tool="branch"]');
    await page.until(`document.activeElement === ${branchField} && !document.querySelector('dialog select').disabled`, "the dialog", 30_000);
  };
  let worktree;
  const folder = join(root, "app.worktrees", "feat-ocr");
  await check("a worktree is created from the dialog and opens with a shell", async () => {
    await fromFolder();
    await page.type("feat/ocr");
    await page.press("enter");
    await page.until(`${title} === "Create a new branch named feat/ocr?" && document.querySelector('dialog:last-of-type p').textContent === "It starts from main."`, "the question");
    await page.press("escape");
    await page.until(`${title} === "New worktree in app" && document.activeElement === ${branchField} && ${branchField}.value === "feat/ocr"`, "the dialog again, as it was");
    if (existsSync(folder)) throw new Error("it was created without a yes");
    await page.press("enter");
    await page.until(`${title}.startsWith("Create a new branch")`, "the question again");
    await page.press("enter");
    await page.until("document.querySelector('.ws.on .name').textContent === 'feat/ocr' && !document.querySelector('dialog')", "the new row, selected", 40_000);
    worktree = await front();
    if (!existsSync(join(folder, "file.txt"))) throw new Error("no files in the worktree");
    await shows(worktree, prompt, 30_000);
    await runs(worktree, "in-the", "-worktree");
    await page.until(`/app.worktrees.feat-ocr$/.test(${header(worktree)})`, "its folder in the header");
  });

  await check("part of a branch's name finds it, Tab fills it in, and Enter goes there", async () => {
    const list = "[...document.querySelectorAll('#wt-list:not([hidden]) .pi')].map((row) => row.firstChild.textContent).join(' ')";
    const marked = "document.querySelector('#wt-list:not([hidden]) .pi.on')?.firstChild.textContent";
    const rows = await page.eval("document.querySelectorAll('.ws').length");
    await page.press("ctrl+alt+2"); // The repo's own tab.
    await page.until("document.querySelector('.ws.on .name').textContent === 'main'", "the main checkout in front");
    await page.press("ctrl+shift+n");
    await page.until("!document.querySelector('dialog select').disabled", "the branches", 30_000);
    await page.type("fcr"); // Letters in order are enough.
    await page.until(`${marked} === "feat/ocr"`, "a branch that fits");
    await page.press("tab");
    await page.until(`${branchField}.value === "feat/ocr" && document.activeElement === ${branchField} && !${list}`, "the whole name, and no list");
    await page.until("document.querySelector('dialog .help').textContent.includes('already has a worktree')", "what Enter will do");
    await page.press("enter");
    await page.until("document.querySelector('.ws.on .name').textContent === 'feat/ocr' && !document.querySelector('dialog')", "the tab it has");
    if (await page.eval("document.querySelectorAll('.ws').length") !== rows) throw new Error("it opened another tab");
    if (await front() !== worktree) throw new Error("another terminal is in front");

    await page.press("ctrl+shift+n");
    await page.until("!document.querySelector('dialog select').disabled", "the branches", 30_000);
    await page.press("down");
    await page.until(`${list}.includes("side")`, "all branches");
    await page.press("escape");
    await page.until(`!${list} && ${title} === "New worktree in app"`, "the dialog without the list");
    await page.type("m");
    await page.until(`${marked} === "main"`, "main");
    // The arrows choose, and then Enter alone is enough.
    await page.press("up");
    await page.press("down");
    await page.press("enter");
    await page.until("document.querySelector('.ws.on .name').textContent === 'main' && !document.querySelector('dialog')", "the main checkout");
    await page.press("ctrl+alt+3");
    await page.until(`muxboard.front() === ${worktree}`, "the worktree again");
  });

  await check("project commands wait for approval, then run in a tab of their own", async () => {
    const project = { commands: [{ name: "Say hello", command: "git log -1 --format=hello-%s" }, { name: "Danger", command: "git tag danger", confirm: true }], worktree: { setup: "git tag was-set-up" } };
    writeFileSync(join(folder, ".muxboard.json"), JSON.stringify(project));
    await palette("say hello");
    await sleep(300);
    if (await page.eval("document.querySelector('.pi.on') !== null")) throw new Error("offered before it was approved");
    await page.press("escape");
    await palette("review");
    await listed("Review project commands");
    await page.press("enter");
    await page.until(`${title}?.startsWith("Approve")`, "the question");
    const text = await page.eval("document.querySelector('dialog[open]').textContent");
    for (const part of ["git log -1 --format=hello-%s", "git tag danger", "git tag was-set-up"]) {
      if (!text.includes(part)) throw new Error(`the question does not show ${part}`);
    }
    await page.press("enter"); // Must not approve: Enter may have been meant for something else.
    await page.until("!document.querySelector('dialog')", "no dialog");
    await palette("review");
    await listed("Review project commands");
    await page.press("enter");
    await choose("Approve");
    await page.until("document.activeElement.classList.contains('pin')", "the palette again");
    await page.type("say hello");
    await listed("Say hello");
    await page.press("enter");
    await page.until(`${tab}.name === "Say hello"`, "a tab for the command");
    await shows(await front(), "hello-first", 30_000);
  });

  await check("a command that wants to be confirmed is", async () => {
    await palette("danger");
    await listed("Danger");
    await page.press("enter");
    await page.until(`${title} === "Run Danger?"`, "the question");
    await page.press("escape");
    await sleep(500);
    if (git("tag").includes("danger")) throw new Error("it ran anyway");
  });

  await check("a new worktree asks about a setup command that was not approved", async () => {
    // Copied to the main folder, where it counts for new worktrees, and changed.
    writeFileSync(join(app, ".muxboard.json"), JSON.stringify({ worktree: { setup: "git tag set-up-2" } }));
    await page.click(".group:nth-child(2) .ws");
    await page.until(`muxboard.front() === ${shell}`, "the main folder in front");
    await page.press("ctrl+shift+n");
    await page.until(`document.activeElement === ${branchField} && !document.querySelector('dialog select').disabled`, "the dialog", 30_000);
    await page.type("second");
    await page.press("enter");
    await page.until(`${title}.startsWith("Create a new branch")`, "the question about a new branch");
    await page.press("enter");
    await page.until(`${title}?.startsWith("Approve")`, "the question");
    await choose("Approve");
    await page.until("document.querySelector('.ws.on .name').textContent === 'second' && !document.querySelector('dialog')", "the new row", 40_000);
    await until(() => git("tag").includes("set-up-2"), "the setup to run", 30_000);
    await page.eval(`void muxboard.closeTab()`);
    await choose("Close tab");
    await page.until(`!${names}.includes("second")`, "the row to go");
    if (!existsSync(join(root, "app.worktrees", "second"))) throw new Error("closing it deleted the folder");
  });

  await check("a worktree with changes is removed only after a second question", async () => {
    await page.press("ctrl+alt+3");
    await page.until("document.querySelector('.ws.on .name').textContent === 'feat/ocr'", "the worktree in front");
    await palette("remove worktree");
    await listed("Remove worktree");
    await page.press("enter");
    await page.until(`${title} === "Remove feat/ocr?"`, "the question");
    await choose("Remove worktree");
    await page.until(`${title} === "Remove feat/ocr anyway?"`, "the second question");
    await page.press("enter"); // Keeps it.
    await page.until("!document.querySelector('dialog')", "no dialog");
    await sleep(300);
    if (!existsSync(join(folder, ".muxboard.json"))) throw new Error("it was removed anyway");
    await page.clickAt(await page.middle(".ws.on"), { button: "right" });
    await page.until("document.querySelector('.menu[open]')", "the menu");
    await choose("Remove worktree");
    await choose("Remove worktree");
    await choose("Remove anyway");
    await page.until(`!${names}.includes("feat/ocr")`, "the row to go", 15_000);
    await until(() => !existsSync(folder), "the folder to go");
    await page.until(`document.querySelector('.ws.on .name').textContent === "main" && muxboard.front() === ${shell}`, "its neighbour in front");
    if (!git("branch").includes("feat/ocr")) throw new Error("the branch is gone");
  });

  await check("opening the repo opens none of its worktrees, but offers them", async () => {
    for (let n = 1; n <= 30; n++) git("worktree", "add", "-q", "-b", `agent-${n}`, join(root, "agents", String(n)));
    await page.press("ctrl+shift+o");
    await sleep(800);
    const names = await page.eval(sidebar);
    if (!names.endsWith("| app: main")) throw new Error(`the sidebar reads ${names}`);
    await palette("open worktree");
    await listed("Open worktree");
    await page.press("enter");
    await page.until("document.querySelectorAll('.pi').length === 31", "all the worktrees");
    await page.type("agent-17");
    await listed("agent-17");
    await page.press("enter");
    await page.until(`${sidebar}.endsWith("| app: main, agent-17") && document.querySelector('.ws.on .name').textContent === "agent-17"`, "just that one");
    await shows(await front(), prompt, 30_000);
  });
});

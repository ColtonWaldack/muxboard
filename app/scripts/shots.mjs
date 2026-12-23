// Screenshots of the interface showing a sample scene:  node scripts/shots.mjs <folder>

import { mkdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { sleep, startBrowser, startVite } from "./browser.mjs";

const out = resolve(process.argv[2] ?? "shots");
mkdirSync(out, { recursive: true });
const vite = await startVite(1431);
const page = await startBrowser(9431, 2);
try {
  const shot = async (name) => {
    await sleep(400); // Let the terminals paint.
    await page.shot(join(out, `${name}.png`));
  };
  await page.theme("dark");
  await page.goto(`${vite.url}?mock`);
  await shot("main-dark");
  await page.press("ctrl+shift+p");
  await shot("palette");
  await page.press("escape");
  await page.press("ctrl+shift+n");
  await page.until("!document.querySelector('dialog select').disabled", "the branches");
  await page.type("feat/receipt-ocr");
  await shot("new-worktree");
  await page.press("enter");
  await page.until("document.querySelectorAll('dialog').length === 2", "the question about the project file");
  await shot("approve-project");
  await page.press("escape");
  await page.press("escape");
  await page.eval(`void dispatchEvent(new Event("mb-close-requested"))`);
  await shot("keep-running");
  await page.press("escape");
  await page.clickAt(await page.middle('.ws.on'), { button: "right" });
  await shot("tab-menu");
  await page.press("escape");
  await page.hover(await page.middle('.folder'));
  await page.click('.folder [data-tool="dots"]');
  await shot("folder-menu");
  await page.press("escape");
  await page.press("ctrl+,");
  await page.until("document.querySelector('.set[open]')", "the settings");
  for (const name of ["appearance", "terminal", "agents", "keys"]) {
    await page.click(`[data-page=${name}]`);
    await shot(`settings-${name}`);
  }
  await page.press("escape");
  await page.press("ctrl+shift+f");
  await page.type("test");
  await shot("find");
  await page.press("escape");
  await page.theme("light");
  await shot("main-light");
  await page.theme("dark");
  await page.goto(`${vite.url}?mock&platform=macos`);
  await shot("main-macos");
  await page.send("Page.navigate", { url: `${vite.url}?mock&old` });
  await page.until("document.querySelector('dialog[open]')", "the question about the old version");
  await shot("old-version");
  console.log(`saved to ${out}`);
  if (page.complaints.length) console.log(`the page complained:\n${[...new Set(page.complaints)].join("\n")}`);
} finally {
  await page.stop();
  vite.stop();
}

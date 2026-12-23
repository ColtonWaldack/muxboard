// Screenshots of the interface showing the mockups' scene:  node scripts/shots.mjs <folder>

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
  await page.eval(`void dispatchEvent(new Event("mb-close-requested"))`);
  await shot("keep-running");
  await page.press("escape");
  await page.theme("light");
  await shot("main-light");
  await page.theme("dark");
  await page.goto(`${vite.url}?mock&platform=macos`);
  await shot("main-macos");
  console.log(`saved to ${out}`);
  if (page.complaints.length) console.log(`the page complained:\n${[...new Set(page.complaints)].join("\n")}`);
} finally {
  await page.stop();
  vite.stop();
}

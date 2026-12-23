// Measures the spec's limits: 12 panes on screen, first idle, then with 4 of them printing as
// fast as they can while something is typed in a fifth. Takes about a minute.
//   cargo build --profile perf -p muxboard, then:  node scripts/perf.mjs 5
// That is a release build which lets the headless browser stand in for the window.
//
// The page runs in a headless browser and reaches the daemon through the dev server, which adds
// a few milliseconds to what the app needs.

import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { join } from "node:path";
import { app, sleep } from "./browser.mjs";

const windows = process.platform === "win32";
const fast = join(app, "../target/perf", windows ? "muxboard.exe" : "muxboard");
if (existsSync(fast)) process.env.MB_MUXBOARD ??= fast;
const { check, daemon, front, gate, page, paneCount, prompt, shows, tool } = await import("./live.mjs");

const mb = (bytes) => Math.round(bytes / 1024 / 1024);
const at = (sorted, share) => sorted[Math.min(sorted.length - 1, Math.floor(sorted.length * share))];

/** CPU seconds used so far and memory of the daemon. */
function daemonUse() {
  if (windows) {
    const script = `$p = Get-Process -Id ${daemon.pid}; "$($p.TotalProcessorTime.TotalSeconds) $($p.PrivateMemorySize64)"`;
    const [cpu, memory] = execFileSync("pwsh.exe", ["-NoProfile", "-Command", script], { encoding: "utf8", windowsHide: true }).trim().split(" ");
    return { cpu: Number(cpu.replace(",", ".")), memory: Number(memory) };
  }
  const [time, rss] = execFileSync("ps", ["-o", "time=,rss=", "-p", String(daemon.pid)], { encoding: "utf8" }).trim().split(/\s+/);
  return { cpu: time.split(/[:.]/).reduce((sum, part, i, all) => (i === all.length - 1 ? sum + Number(part) / 100 : (sum + Number(part)) * (i < all.length - 2 ? 60 : 1)), 0), memory: Number(rss) * 1024 };
}
/** Processor seconds by kind of process. Only those that were there both times count. */
function spent(before, after) {
  const kinds = {};
  for (const { id, type, cpuTime } of after) {
    const earlier = before.find((one) => one.id === id);
    if (earlier) kinds[type] = (kinds[type] ?? 0) + cpuTime - earlier.cpuTime;
  }
  return kinds;
}
const percent = (kinds, seconds) => Object.values(kinds).reduce((sum, one) => sum + one, 0) / seconds * 100;
const byKind = (kinds, seconds) => Object.entries(kinds).map(([kind, one]) => `${kind} ${(one / seconds * 100).toFixed(1)}%`).join(", ");
async function pageUse() {
  const { usedSize } = await page.send("Runtime.getHeapUsage");
  return { cpu: await page.cpuTime(), heap: usedSize };
}
/** Percent of one processor core that daemon and page use over a while. */
async function cpuOver(seconds) {
  const [d, p, start] = [daemonUse(), await pageUse(), performance.now()];
  await sleep(seconds * 1000);
  const [d2, p2, took] = [daemonUse(), await pageUse(), (performance.now() - start) / 1000];
  const kinds = spent(p.cpu, p2.cpu);
  return { own: (((kinds.renderer ?? 0) + (kinds.GPU ?? 0)) / took) * 100, daemon: ((d2.cpu - d.cpu) / took) * 100, page: percent(spent(p.cpu, p2.cpu), took), kinds: byKind(spent(p.cpu, p2.cpu), took) };
}

const stream = windows
  ? "$x = 'x' * 60; $i = 0; while ($true) { $i++; [Console]::Out.WriteLine(\"$([char]27)[32m$i$([char]27)[0m $x\") }"
  : "i=0; while :; do i=$((i+1)); printf '\\033[32m%d\\033[0m %060d\\n' $i 0; done";

await gate(async () => {
  let typing;
  const streaming = [];

  await check("12 panes open", async () => {
    await shows(await page.until("muxboard.front()", "a pane"), prompt, 30_000);
    // Three columns of four rows.
    const columns = [await front()];
    for (const key of ["alt+shift+=", "alt+shift+="]) {
      await page.press(key);
      await paneCount(columns.length + 1);
      columns.push(await front());
    }
    let panes = 3;
    for (const column of columns) {
      await page.click(`[data-pane="${column}"] .host`);
      for (let n = 0; n < 3; n++) {
        await page.press("alt+shift+-");
        await paneCount(++panes);
      }
    }
    for (const pane of await page.eval("muxboard.model().panes.map((p) => p.id)")) await shows(pane, prompt, 60_000);
  });

  await check("idle", async () => {
    await sleep(3000);
    const use = await cpuOver(10);
    console.log(`      daemon ${use.daemon.toFixed(2)}% of a core, page ${use.own.toFixed(2)}%`);
    console.log(`      memory: daemon ${mb(daemonUse().memory)} MB, page ${mb((await pageUse()).heap)} MB of script memory`);
    // The browser's other processes are as busy with an empty page.
    if (use.daemon + use.own > 1) throw new Error("daemon and page use more than 1%");
  });

  await check("an agent at work, with its spinner turning", async () => {
    // Also where the system is set to show no animations.
    await page.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "no-preference" }] });
    const pane = await front();
    tool(pane, ["hook", "claude", "UserPromptSubmit"], { prompt: "x" });
    await page.until("document.querySelector('.spin')?.style.transform === 'rotate(90deg)'", "the spinner");
    await sleep(1000);
    const use = await cpuOver(8);
    console.log(`      daemon ${use.daemon.toFixed(2)}% of a core, page ${use.own.toFixed(2)}%`);
    if (use.own > 5) throw new Error("the spinner costs too much");
    tool(pane, ["hook", "claude", "SessionEnd"], {});
    await page.until("!document.querySelector('.spin')", "no spinner");
  });

  await check("4 panes printing without end, typing in a fifth", async () => {
    const panes = await page.eval("muxboard.model().panes.map((p) => p.id)");
    typing = panes[0];
    for (const pane of panes.slice(-4)) {
      streaming.push(pane);
      await page.click(`[data-pane="${pane}"] .host`);
      await page.type(stream);
      await page.press("enter");
    }
    await page.click(`[data-pane="${typing}"] .host`);
    await page.until(`muxboard.front() === ${typing}`, "the typing pane in front");
    await sleep(2000);
    // From a key press to the frame that shows it, seen from inside the page.
    await page.eval(`(() => {
      const view = muxboard.panes.term(${typing});
      const count = () => view.screen().join("").split("q").length;
      let shown = count();
      window.waits = [];
      window.frames = [];
      window.long = [];
      new PerformanceObserver((list) => long.push(...list.getEntries().map((one) => one.duration))).observe({ entryTypes: ["longtask"] });
      let last = performance.now();
      (function frame(now) { frames.push(now - last); last = now; requestAnimationFrame(frame); })(last);
      addEventListener("keydown", () => {
        const pressed = performance.now();
        const look = () => (count() > shown ? (shown = count(), requestAnimationFrame(() => waits.push(performance.now() - pressed))) : setTimeout(look, 1));
        look();
      }, { capture: true });
    })()`);
    const memory = [];
    const [d, p, start] = [daemonUse(), await pageUse(), performance.now()];
    for (let n = 0; n < 100; n++) {
      await page.press("q");
      await page.send("Input.insertText", { text: "q" });
      await sleep(250);
      if (n % 20 === 0) memory.push({ daemon: mb(daemonUse().memory), page: mb((await pageUse()).heap) });
    }
    const [d2, p2, took] = [daemonUse(), await pageUse(), (performance.now() - start) / 1000];
    const waits = (await page.eval("waits")).sort((a, b) => a - b);
    const frames = (await page.eval("frames")).sort((a, b) => a - b);
    console.log(`      typing: ${waits.length} keys, half within ${at(waits, 0.5).toFixed(0)} ms, 95% within ${at(waits, 0.95).toFixed(0)} ms, slowest ${waits.at(-1).toFixed(0)} ms`);
    console.log(`      frames: 95% within ${at(frames, 0.95).toFixed(0)} ms, slowest ${frames.at(-1).toFixed(0)} ms`);
    console.log(`      processor: daemon ${(((d2.cpu - d.cpu) / took) * 100).toFixed(0)}% of a core, page ${percent(spent(p.cpu, p2.cpu), took).toFixed(0)}% (${byKind(spent(p.cpu, p2.cpu), took)})`);
    const long = await page.eval("window.long");
    console.log(`      the page was blocked for over 50 ms ${long.length} times: ${long.map((ms) => Math.round(ms)).join(", ")}`);
    console.log(`      memory over time: daemon ${memory.map((m) => m.daemon).join(", ")} MB, page ${memory.map((m) => m.page).join(", ")} MB`);
    if (waits.length < 90) throw new Error(`only ${waits.length} of 100 keys were seen`);
    if (at(waits, 0.95) > 100) throw new Error("typing lags");
  });

  await check("the panes that printed answer to Ctrl+C at once", async () => {
    for (const pane of streaming) {
      await page.click(`[data-pane="${pane}"] .host`);
      const pressed = performance.now();
      await page.press("ctrl+c");
      await page.until(`muxboard.panes.term(${pane}).screen().filter(Boolean).at(-1)?.includes(${JSON.stringify(prompt)})`, "the prompt", 10_000);
      console.log(`      pane ${pane}: ${Math.round(performance.now() - pressed)} ms`);
    }
  });
});

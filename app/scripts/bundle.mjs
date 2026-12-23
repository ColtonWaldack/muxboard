// Builds the app to install: the window together with the `muxboard` program it needs beside it.
//   npm run bundle                 an installer on Windows, muxboard.app on a Mac
//   npm run bundle -- --no-bundle  just the two programs, in target/release

import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync } from "node:fs";
import { join } from "node:path";
import { app } from "./browser.mjs";

const run = (program, ...args) => execFileSync(program, args, { cwd: app, stdio: "inherit" });
const target = /^host: (.+)$/m.exec(execFileSync("rustc", ["-vV"], { encoding: "utf8" }))[1];
const ending = target.includes("windows") ? ".exe" : "";

run("cargo", "build", "--release", "-p", "muxboard");
// Tauri wants the target in the name and takes it out again in the bundle.
const binaries = join(app, "src-tauri/binaries");
mkdirSync(binaries, { recursive: true });
copyFileSync(join(app, `../target/release/muxboard${ending}`), join(binaries, `muxboard-${target}${ending}`));
run(process.execPath, join(app, "node_modules/@tauri-apps/cli/tauri.js"), "build",
  "--config", join(app, "src-tauri/tauri.bundle.json"), ...process.argv.slice(2));

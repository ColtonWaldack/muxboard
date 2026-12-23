// Builds the app to install: the window together with the `muxboard` program it needs beside it.
//   npm run bundle                 an installer on Windows, muxboard.app on a Mac
//   npm run bundle -- --no-bundle  just the two programs, in target/release
//   npm run bundle -- --bundles dmg --target universal-apple-darwin   a disk image for every Mac

import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync } from "node:fs";
import { join } from "node:path";
import { app } from "./browser.mjs";

const run = (program, ...args) => execFileSync(program, args, { cwd: app, stdio: "inherit" });
const target = /^host: (.+)$/m.exec(execFileSync("rustc", ["-vV"], { encoding: "utf8" }))[1];
const ending = target.includes("windows") ? ".exe" : "";

// Tauri wants the target in the name and takes it out again in the bundle.
const binaries = join(app, "src-tauri/binaries");
mkdirSync(binaries, { recursive: true });
const inBinaries = (name) => join(binaries, `muxboard-${name}${ending}`);
const universal = "universal-apple-darwin";
if (process.argv.includes(universal)) {
  // Tauri wants each half as well, for building the window.
  const halves = ["aarch64-apple-darwin", "x86_64-apple-darwin"];
  for (const half of halves) {
    run("cargo", "build", "--release", "-p", "muxboard", "--target", half);
    copyFileSync(join(app, `../target/${half}/release/muxboard`), inBinaries(half));
  }
  run("lipo", "-create", "-output", inBinaries(universal), ...halves.map(inBinaries));
} else {
  run("cargo", "build", "--release", "-p", "muxboard");
  copyFileSync(join(app, `../target/release/muxboard${ending}`), inBinaries(target));
}
// The licences of what is in the app ask to be passed on with it.
run(process.execPath, join(app, "scripts/notices.mjs"), join(binaries, "THIRD-PARTY-NOTICES.txt"));
run(process.execPath, join(app, "node_modules/@tauri-apps/cli/tauri.js"), "build",
  "--config", join(app, "src-tauri/tauri.bundle.json"), ...process.argv.slice(2));

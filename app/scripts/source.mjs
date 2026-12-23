// Makes the source download: the last commit together with the code of every package it is built
// from, so that building it gets nothing from crates.io or npm. Make it on Linux, where files can
// have names that Windows and Macs take for the same. Needs git, cargo and unzip:
//   node scripts/source.mjs <folder>

import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, readdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { basename, join, resolve } from "node:path";
import { app } from "./browser.mjs";

const { version } = JSON.parse(readFileSync(join(app, "package.json"), "utf8"));
const out = resolve(process.argv[2], `muxboard-${version}-source`);
const run = (cwd, program, ...args) => execFileSync(program, args, { cwd, encoding: "utf8", stdio: ["ignore", "pipe", "inherit"], maxBuffer: 1e8 });

/** Gets a file, but only if it is the one expected. */
async function get(url, algorithm, sum, encoding) {
  const answer = await fetch(url);
  const file = Buffer.from(await answer.arrayBuffer());
  if (!answer.ok || createHash(algorithm).update(file).digest(encoding) !== sum) throw new Error(`${url} is not what it should be`);
  return file;
}

mkdirSync(out, { recursive: true });
run(join(app, ".."), "git", "archive", "--output", join(out, "all.tar"), "HEAD");
run(out, "tar", "-xf", "all.tar");
rmSync(join(out, "all.tar"));

// The Rust packages, and the setting that makes cargo use them.
run(out, "cargo", "vendor", "--locked", "--quiet", "vendor");
mkdirSync(join(out, ".cargo"));
writeFileSync(join(out, ".cargo/config.toml"), `[source.crates-io]
replace-with = "included"

[source.included]
directory = "vendor"
`);
// A package can have both README.md and Readme.md. Keep one, and let cargo not compare it with
// the checksum it had, as the other may be the one that is asked for.
for (const name of readdirSync(join(out, "vendor"))) {
  const dir = join(out, "vendor", name);
  const about = JSON.parse(readFileSync(join(dir, ".cargo-checksum.json"), "utf8"));
  const kept = new Map();
  for (const file of Object.keys(about.files)) {
    const first = kept.get(file.toLowerCase());
    if (!first) { kept.set(file.toLowerCase(), file); continue; }
    rmSync(join(dir, file));
    delete about.files[file];
    delete about.files[first];
    writeFileSync(join(dir, ".cargo-checksum.json"), JSON.stringify(about));
    console.log(`${name}: ${file} left out for ${first}`);
  }
}

// The npm packages, apart from those for systems that muxboard is not for. npm still compares
// each with the checksum in the lock file.
const file = join(out, "app/package-lock.json");
const lock = JSON.parse(readFileSync(file, "utf8"));
mkdirSync(join(out, "app/packages"));
const wanted = Object.values(lock.packages).filter(({ resolved, os = ["win32", "darwin"], cpu = ["x64", "arm64"] }) =>
  resolved && os.some((one) => ["win32", "darwin"].includes(one)) && cpu.some((one) => ["x64", "arm64"].includes(one)));
await Promise.all(wanted.map(async (one) => {
  const { pathname } = new URL(one.resolved);
  const scope = pathname.startsWith("/@") ? `${pathname.split("/")[1].slice(1)}-` : ""; // Two scopes can use the same name.
  const name = `packages/${scope}${basename(pathname)}`;
  const [algorithm, sum] = one.integrity.split(/-(.*)/);
  writeFileSync(join(out, "app", name), await get(one.resolved, algorithm, sum, "base64"));
  one.resolved = `file:${name}`;
}));
writeFileSync(file, `${JSON.stringify(lock, null, 2)}\n`);

// What Tauri makes the Windows installer with, where it looks for it. After an update of Tauri,
// take the names and checksums from its crates/tauri-bundler/src/bundle/windows/nsis/mod.rs.
const tools = join(out, "target/.tauri");
const plugin = join(tools, "NSIS-plugins/nsis_tauri_utils-0.6.1");
mkdirSync(plugin, { recursive: true });
for (const [folder, url, algorithm, sum] of [
  [tools, "https://github.com/tauri-apps/binary-releases/releases/download/nsis-3.13/nsis-3.13.zip", "sha1", "db14f8af2ea346b786c6ae19343f61aaf5e09b8e"],
  [plugin, "https://github.com/tauri-apps/nsis-tauri-utils/releases/download/nsis_tauri_utils-v0.6.1/nsis_tauri_utils.zip", "sha256", "83aede92017ac290a7f2bd606b01950cab2c0e88093d5f2dc9d2ae83bd94db96"],
]) {
  writeFileSync(join(folder, "all.zip"), await get(url, algorithm, sum, "hex"));
  run(folder, "unzip", "-q", "all.zip");
  rmSync(join(folder, "all.zip"));
}
renameSync(join(tools, "nsis-3.13"), join(tools, "NSIS-3.13"));

console.log(`${out}: ${wanted.length} npm packages`);

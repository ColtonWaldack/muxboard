// Makes the source download: the last commit together with the code of every package it is built
// from, so that building it gets nothing from crates.io. Make it on Linux, where files can have
// names that Windows and Macs take for the same. Needs Node, git, cargo and unzip:
//   node tools/source.mjs <folder>

import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dirname, "..");
const read = (file) => readFileSync(join(root, file), "utf8");
const [, version] = /^version = "(.+)"$/m.exec(read("Cargo.toml"));
const out = resolve(process.argv[2], `muxboard-${version}-source`);
const run = (cwd, program, ...args) => execFileSync(program, args, { cwd, encoding: "utf8", stdio: ["ignore", "pipe", "inherit"], maxBuffer: 1e8 });

mkdirSync(out, { recursive: true });
run(root, "git", "archive", "--output", join(out, "all.tar"), "HEAD");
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
// Files with names that Windows cannot unpack are left out, such as an issue template with an emoji
// in its name. A package can have both README.md and Readme.md. Keep one, and let cargo not compare
// it with the checksum it had, as the other may be the one that is asked for.
const packages = readdirSync(join(out, "vendor"));
for (const name of packages) {
  const dir = join(out, "vendor", name);
  const about = JSON.parse(readFileSync(join(dir, ".cargo-checksum.json"), "utf8"));
  const kept = new Map();
  for (const file of Object.keys(about.files)) {
    const first = kept.get(file.toLowerCase());
    const unreadable = /[^ -~]/.test(file);
    if (!first && !unreadable) { kept.set(file.toLowerCase(), file); continue; }
    rmSync(join(dir, file));
    delete about.files[file];
    if (first) delete about.files[first];
    writeFileSync(join(dir, ".cargo-checksum.json"), JSON.stringify(about));
    console.log(`${name}: ${file} left out${first ? ` for ${first}` : ""}`);
  }
}

// What makes the Windows installer, where crates/bundle looks for it, which also says what it has to be.
const bundle = read("crates/bundle/src/main.rs");
const [, url] = /NSIS: &str = "(.+)"/.exec(bundle);
const [, sum] = /NSIS_SHA1: &str = "(.+)"/.exec(bundle);
const tools = join(out, "target/tools");
mkdirSync(tools, { recursive: true });
const answer = await fetch(url);
const zip = Buffer.from(await answer.arrayBuffer());
if (!answer.ok || createHash("sha1").update(zip).digest("hex") !== sum) throw new Error(`${url} is not what it should be`);
writeFileSync(join(tools, "nsis.zip"), zip);
run(tools, "unzip", "-q", "nsis.zip");
rmSync(join(tools, "nsis.zip"));

console.log(`${out}: ${packages.length} packages`);

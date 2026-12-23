// Collects the licences of everything that ends up in the app, as those licences ask for:
//   node scripts/notices.mjs <file>
// Same texts are given once, with all the packages they are for.

import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { app } from "./browser.mjs";

const cargo = (...args) => execFileSync("cargo", args, { cwd: join(app, ".."), encoding: "utf8", maxBuffer: 1e9 });
const targets = ["x86_64-pc-windows-msvc", "aarch64-apple-darwin", "x86_64-apple-darwin"];
const shipped = new Set(targets.flatMap((target) =>
  cargo("tree", "-q", "-p", "muxboard-app", "-p", "muxboard", "-e", "normal", "--target", target, "--prefix", "none", "--format", "{p}").split("\n").map((line) => line.split(" ").slice(0, 2).join(" "))));
const packages = JSON.parse(cargo("metadata", "--format-version", "1")).packages
  .filter((one) => one.source && shipped.has(`${one.name} v${one.version}`))
  .map((one) => ({ name: `${one.name} ${one.version}`, license: one.license ?? "see its text", home: one.repository, dir: dirname(one.manifest_path) }));

// muxboard has no browser, no cloud and no remote access, which is why it has no policies to lock
// them on managed computers either. See "Managed Macs" in SECURITY.md before letting one of these in.
const NETWORK = /^(reqwest|hyper|ureq|curl|isahc|attohttpc|h2|h3|quinn|iroh|tungstenite|tokio-tungstenite|russh|ssh2|libssh.*|rustls|native-tls|openssl)$|^tauri-plugin-(http|websocket|updater|upload|localhost|shell|opener|deep-link)$/;
const online = packages.filter((one) => NETWORK.test(one.name.split(" ")[0]));
if (online.length > 0) throw new Error(`These can go online or start programs, and are not meant to be in the app: ${online.map((one) => one.name).join(", ")}`);

const waiting = Object.keys(JSON.parse(readFileSync(join(app, "package.json"), "utf8")).dependencies);
for (const name of waiting) {
  const dir = join(app, "node_modules", name);
  const about = JSON.parse(readFileSync(join(dir, "package.json"), "utf8"));
  for (const next of Object.keys(about.dependencies ?? {})) if (!waiting.includes(next)) waiting.push(next);
  packages.push({ name: `${name} ${about.version}`, license: about.license, home: about.repository?.url ?? about.repository, dir });
}

const texts = new Map();
const without = [];
for (const one of packages) {
  const files = existsSync(one.dir) ? readdirSync(one.dir).filter((name) => /^(licen[sc]e|copying|notice|copyright)/i.test(name)) : [];
  const read = files.flatMap((name) => { try { return [readFileSync(join(one.dir, name), "utf8").replaceAll("\r\n", "\n").trim()]; } catch { return []; } });
  if (read.length === 0) without.push(one);
  for (const text of read) texts.set(text, [...(texts.get(text) ?? []), one]);
}
const line = "=".repeat(80);
const title = (one) => `${one.name} (${one.license})${one.home ? `  ${one.home}` : ""}`;
writeFileSync(process.argv[2], [
  "muxboard contains the following open source software. Thank you to everyone who wrote it.",
  ...[...texts].map(([text, users]) => `${line}\n${users.map(title).join("\n")}\n${line}\n\n${text}`),
  `${line}\nThese came without a licence text of their own. Their licence is the one named.\n${line}\n\n${without.map(title).join("\n")}`,
].join("\n\n") + "\n");
const kinds = {};
for (const { license } of packages) kinds[license] = (kinds[license] ?? 0) + 1;
console.log(`${packages.length} packages, ${texts.size} texts, ${without.length} without one`);
console.log(Object.entries(kinds).sort((a, b) => b[1] - a[1]).map(([kind, n]) => `${n} ${kind}`).join("; "));

// What the new worktree dialog says about a branch name before anything is created.

import { search } from "./search.ts";

const DEVICE = /^(con|prn|aux|nul|com\d|lpt\d)(\.|$)/i;

/** The folder name for a branch's worktree. Must match `slug` in crates/core/src/gitx.rs. */
export function slug(branch: string): string {
  const name = [...branch].slice(0, 80).join("")
    .replace(/[^\p{Alphabetic}\p{N}\-_.]/gu, "-")
    .replace(/-{2,}/g, "-")
    .replace(/^[-.]+|[-.]+$/g, "");
  if (!name) return "worktree";
  return DEVICE.test(name) ? `${name}-` : name;
}

/**
 * Remote branches have the name of the remote in front, such as `origin/main`. The `open` ones are
 * checked out somewhere, and git does that only once.
 */
export type Branches = { local: string[]; remote: string[]; open: string[]; current: string | null };

const afterRemote = (name: string): string => name.slice(name.indexOf("/") + 1);

/** The local name for what someone typed, which may be that of a remote branch. */
export function localName({ local, remote }: Branches, name: string): string {
  return !local.includes(name) && remote.includes(name) ? afterRemote(name) : name;
}

/** Whether git will check out a branch of this local name rather than create it. */
export function isKnown({ local, remote }: Branches, name: string): boolean {
  return local.includes(name) || remote.some((branch) => afterRemote(branch) === name);
}

/** The branches that fit what was typed, by their local names. */
export function suggest({ local, remote, open }: Branches, typed: string): { title: string; note: string }[] {
  const all = new Map(local.map((title) => [title, open.includes(title) ? "has a worktree" : ""]));
  for (const name of remote) {
    const title = afterRemote(name);
    if (!all.has(title)) all.set(title, `on ${name.slice(0, name.indexOf("/"))}`);
  }
  const prefix = remote.map((name) => name.slice(0, name.indexOf("/") + 1)).find((prefix) => typed.startsWith(prefix)) ?? "";
  return search([...all].map(([title, note]) => ({ title, note })), typed.slice(prefix.length));
}

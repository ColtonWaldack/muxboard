// What the new worktree dialog says about a branch name before anything is created.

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

/** Remote branches have the name of the remote in front, such as `origin/main`. */
export type Branches = { local: string[]; remote: string[]; current: string | null };

const afterRemote = (name: string): string => name.slice(name.indexOf("/") + 1);

/** The local name for what someone typed, which may be that of a remote branch. */
export function localName({ local, remote }: Branches, name: string): string {
  return !local.includes(name) && remote.includes(name) ? afterRemote(name) : name;
}

/** Whether git will check out a branch of this local name rather than create it. */
export function isKnown({ local, remote }: Branches, name: string): boolean {
  return local.includes(name) || remote.some((branch) => afterRemote(branch) === name);
}

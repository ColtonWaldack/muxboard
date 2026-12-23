// What the sidebar and headers say about the model. Pure functions, no DOM.

import type { Id, Model, Pane, Repo, Tree, Workspace } from "./model.ts";

export type Row = {
  name: string;
  state: "idle" | "working" | "needs";
  text: string;
  /** How long it has needed you, or empty. */
  wait: string;
  chips: string[];
};

export type Group = { repo: Repo; workspaces: Workspace[] };

export function leaves(tree: Tree): Id[] {
  return tree.type === "leaf" ? [tree.pane] : [...leaves(tree.a), ...leaves(tree.b)];
}

export function panesOf(model: Model, workspace: Workspace): Pane[] {
  const ids = new Set(workspace.tabs.flatMap((tab) => leaves(tab.layout)));
  return model.panes.filter((pane) => ids.has(pane.id));
}

export function baseName(path: string): string {
  return path.split(/[\\/]+/).filter(Boolean).pop() ?? path;
}

export function workspaceName(workspace: Workspace): string {
  return workspace.branch ?? baseName(workspace.folder);
}

export const isRunning = (pane: Pane): boolean => !pane.dormant && pane.exit_code === null;

/** What a pane is running, for its header: the command in progress, else its program. */
export function programName(pane: Pane): string {
  if (pane.running) return pane.running;
  const program = pane.command[0];
  return program ? baseName(program).replace(/\.exe$/i, "") : "shell";
}

/** The program in a command line: its last command, without arguments, folder or `.exe`. */
export function commandName(line: string): string {
  // Quoted parts are kept whole, so that a separator inside one does not count.
  const words = line.match(/'[^']*'|"[^"]*"|&&|\|\||[;|&]|[^\s;|&'"]+/g) ?? [];
  let name = "";
  let first = true;
  for (const word of words) {
    if (/^(&&|\|\||[;|&])$/.test(word)) first = true;
    else if (first && !/^\w+=/.test(word)) {
      name = word;
      first = false;
    }
  }
  return baseName(name.replace(/^['"]|['"]$/g, "")).replace(/\.exe$/i, "") || line;
}

export function waitText(ms: number): string {
  const minutes = Math.floor(ms / 60_000);
  if (minutes < 1) return "now";
  if (minutes < 60) return `${minutes}m`;
  const hours = Math.floor(minutes / 60);
  return hours < 24 ? `${hours}h` : `${Math.floor(hours / 24)}d`;
}

type Needing = Extract<Pane, { state: "needs" }>;
type Working = Extract<Pane, { state: "working" }>;

const oldest = <P extends { since: number }>(panes: P[]): P | undefined =>
  panes.reduce<P | undefined>((best, pane) => (!best || pane.since < best.since ? pane : best), undefined);

export function needText(pane: Needing): string {
  return pane.text || (pane.kind === "permission" ? "Needs your permission" : "Waiting for you");
}

export function rowOf(model: Model, workspace: Workspace, now: number): Row {
  const panes = panesOf(model, workspace);
  const name = workspaceName(workspace);
  const chips = Object.keys(workspace.statuses).sort().map((key) => workspace.statuses[key]);

  const needing = oldest(panes.filter((pane): pane is Needing => pane.state === "needs"));
  if (needing) return { name, state: "needs", text: needText(needing), wait: waitText(now - needing.since), chips };

  const working = oldest(panes.filter((pane): pane is Working => pane.state === "working"));
  if (working) {
    return { name, state: "working", text: `${commandName(programName(working))} · working ${waitText(now - working.since)}`, wait: "", chips };
  }

  const tab = workspace.tabs.find((t) => t.id === workspace.active_tab);
  const front = panes.find((pane) => pane.id === tab?.focused_pane) ?? panes[0];
  const text = !front ? "" : front.dormant ? "Not started" : front.exit_code === null ? programName(front) : `exited (${front.exit_code})`;
  return { name, state: "idle", text, wait: "", chips };
}

/** The pane that has needed you longest, other than the one already in front. */
export function longestWaiting(model: Model, inFront: Id | null): Id | null {
  const needing = model.panes.filter((pane): pane is Needing => pane.state === "needs" && pane.id !== inFront);
  return oldest(needing)?.id ?? null;
}

export function needCount(model: Model): number {
  return model.workspaces.filter((w) => panesOf(model, w).some((pane) => pane.state === "needs")).length;
}

/** Sidebar groups, one per repo, in the order their first workspace appears. */
export function groups(model: Model): Group[] {
  const byRepo = new Map<Id, Workspace[]>();
  for (const workspace of model.workspaces) {
    const list = byRepo.get(workspace.repo);
    if (list) list.push(workspace);
    else byRepo.set(workspace.repo, [workspace]);
  }
  return [...byRepo].flatMap(([id, workspaces]) => {
    const repo = model.repos.find((r) => r.id === id);
    return repo ? [{ repo, workspaces }] : [];
  });
}

/** The workspace to select after a change: the same one, or if it is gone the one listed closest to it. */
export function nearest(before: Model, after: Model, selected: Id): Id {
  const left = new Set(after.workspaces.map((w) => w.id));
  const order = groups(before).flatMap((group) => group.workspaces.map((w) => w.id));
  const at = order.indexOf(selected);
  if (at < 0 || left.has(selected)) return selected;
  return order.slice(at).find((id) => left.has(id)) ?? order.slice(0, at).reverse().find((id) => left.has(id)) ?? selected;
}

/** The `move_workspace` requests that turn one order into another. */
export function moves(current: Id[], want: Id[]): { workspace: Id; index: number }[] {
  const order = [...current];
  const list: { workspace: Id; index: number }[] = [];
  // Moving one item far down looks like moving everything after it up. Take whichever is shorter.
  const lifted = want.find((id) => {
    const rest = order.filter((other) => other !== id);
    return want.filter((other) => other !== id).every((other, i) => other === rest[i]);
  });
  if (lifted !== undefined) {
    return order.indexOf(lifted) === want.indexOf(lifted) ? [] : [{ workspace: lifted, index: want.indexOf(lifted) }];
  }
  want.forEach((id, index) => {
    if (order[index] === id) return;
    order.splice(order.indexOf(id), 1);
    order.splice(index, 0, id);
    list.push({ workspace: id, index });
  });
  return list;
}

/** The order after `item` is dropped at gap `at`, counting gaps from 0 before the first item. */
export function dropAt<T>(items: T[], item: T, at: number): T[] {
  const rest = items.filter((other) => other !== item);
  rest.splice(at > items.indexOf(item) ? at - 1 : at, 0, item);
  return rest;
}

/** Applies a focus change to the local model, exactly as the daemon will. */
export function focusIn(model: Model, pane: Id): void {
  for (const workspace of model.workspaces) {
    const tab = workspace.tabs.find((t) => leaves(t.layout).includes(pane));
    if (!tab) continue;
    workspace.active_tab = tab.id;
    tab.focused_pane = pane;
  }
}

/** A folder with the home folder written as `~`. */
export function displayPath(path: string, home: string): string {
  const wsl = /^\\\\wsl\.localhost\\([^\\]+)(.*)$/.exec(path);
  if (wsl) return `${wsl[1]}:${wsl[2].replaceAll("\\", "/") || "/"}`;
  if (!home) return path;
  const windows = /^[a-z]:/i.test(home);
  const same = windows
    ? path.toLowerCase().startsWith(home.toLowerCase())
    : path.startsWith(home);
  const rest = path.slice(home.length);
  return same && (rest === "" || /^[\\/]/.test(rest)) ? `~${rest}` : path;
}

/** Longest a need can have waited and still be news worth a desktop notification. */
const FRESH_MS = 5_000;

/** Desktop notifications for panes that have just come to need you. Remembers them in `told`. */
export function announcements(model: Model, told: Set<string>, now: number): { title: string; body: string }[] {
  return model.workspaces.flatMap((workspace) =>
    panesOf(model, workspace).flatMap((pane) => {
      if (pane.state !== "needs" || now - pane.since > FRESH_MS) return [];
      const key = `${pane.id}:${pane.since}`;
      if (told.has(key)) return [];
      told.add(key);
      const repo = model.repos.find((r) => r.id === workspace.repo)?.name;
      const title = workspace.branch && repo ? `${repo} / ${workspace.branch}` : workspaceName(workspace);
      return [{ title, body: needText(pane) }];
    }));
}

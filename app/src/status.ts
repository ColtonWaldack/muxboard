// What the sidebar and headers say about the model. Pure functions, no DOM.

import type { Folder, Id, Model, Pane, Tab, Tree, Workspace } from "./model.ts";

export type Row = {
  name: string;
  state: "idle" | "working" | "needs";
  text: string;
  /** How long it has needed you, or empty. */
  wait: string;
  chips: string[];
};

/** A tab and the checkout it belongs to. */
export type Place = { tab: Tab; workspace: Workspace };

/** Part of the sidebar: a folder with its tabs, or without one the tabs outside all folders. */
export type Section = { folder: Folder | null; tabs: Place[] };

export function leaves(tree: Tree): Id[] {
  return tree.type === "leaf" ? [tree.pane] : [...leaves(tree.a), ...leaves(tree.b)];
}

/** The panes of some tabs, in reading order. */
export function panesOf(model: Model, tabs: Tab[]): Pane[] {
  const known = new Map(model.panes.map((pane) => [pane.id, pane]));
  return tabs.flatMap((tab) => leaves(tab.layout)).flatMap((id) => known.get(id) ?? []);
}

export function baseName(path: string): string {
  return path.split(/[\\/]+/).filter(Boolean).pop() ?? path;
}

/** The branch or folder a tab is in. */
export const whereOf = (workspace: Workspace): string => workspace.branch ?? baseName(workspace.folder);

/** What a tab is called: its own name, else its agent's session, else where it is. As `title` in model.rs. */
export function tabTitle(model: Model, { tab, workspace }: Place): string {
  const panes = panesOf(model, [tab]);
  const session = panes.find((pane) => pane.title)?.title ?? panes.find((pane) => pane.prompt)?.prompt;
  return tab.name || session || whereOf(workspace);
}

export const isRunning = (pane: Pane): boolean => !pane.dormant && pane.exit_code === null;

/** What a pane is running, for its header: the command in progress, else its program. */
export function programName(pane: Pane): string {
  if (pane.running) return pane.running;
  const program = pane.command[0];
  return program ? baseName(program).replace(/\.exe$/i, "") : "shell";
}

/** Whether an agent runs in the pane. */
export const isAgent = (pane: Pane): boolean => /^(claude|codex)$/i.test(commandName(pane.running ?? ""));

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

export function rowOf(model: Model, place: Place, now: number): Row {
  const { tab, workspace } = place;
  const panes = panesOf(model, [tab]);
  const name = tabTitle(model, place);
  const chips = Object.keys(tab.statuses).sort().map((key) => tab.statuses[key]);
  // Where it is, unless that is already its title.
  const and = (text: string): string => (whereOf(workspace) === name ? text : `${text} · ${whereOf(workspace)}`);

  const needing = oldest(panes.filter((pane): pane is Needing => pane.state === "needs"));
  if (needing) return { name, state: "needs", text: needText(needing), wait: waitText(now - needing.since), chips };

  const working = oldest(panes.filter((pane): pane is Working => pane.state === "working"));
  if (working) {
    return { name, state: "working", text: and(`${commandName(programName(working))} · working ${waitText(now - working.since)}`), wait: "", chips };
  }

  const front = panes.find((pane) => pane.id === tab.focused_pane) ?? panes[0];
  const program = !front ? "" : isAgent(front) ? commandName(front.running!) : programName(front);
  const text = !front ? "" : front.dormant ? "Not started" : front.exit_code === null ? program : `exited (${front.exit_code})`;
  return { name, state: "idle", text: and(text), wait: "", chips };
}

/** The pane that has needed you longest, other than the one already in front. */
export function longestWaiting(model: Model, inFront: Id | null): Id | null {
  const needing = model.panes.filter((pane): pane is Needing => pane.state === "needs" && pane.id !== inFront);
  return oldest(needing)?.id ?? null;
}

export function needCount(model: Model): number {
  return allTabs(model).filter(({ tab }) => panesOf(model, [tab]).some((pane) => pane.state === "needs")).length;
}

const allTabs = (model: Model): Place[] => model.workspaces.flatMap((workspace) => workspace.tabs.map((tab) => ({ tab, workspace })));

export const placeOf = (model: Model, tab: Id | null): Place | null => allTabs(model).find((place) => place.tab.id === tab) ?? null;

/** The tab that a pane is in. */
export const tabWith = (model: Model, pane: Id): Place | null =>
  allTabs(model).find(({ tab }) => leaves(tab.layout).includes(pane)) ?? null;

/** The sidebar from top to bottom. */
export function sections(model: Model): Section[] {
  const places = new Map(allTabs(model).map((place) => [place.tab.id, place]));
  const list = (ids: Id[]) => ids.flatMap((id) => places.get(id) ?? []);
  return [{ folder: null, tabs: list(model.loose) }, ...model.folders.map((folder) => ({ folder, tabs: list(folder.tabs) }))];
}

/** All tabs in the order of the sidebar. */
export const order = (model: Model): Place[] => sections(model).flatMap((section) => section.tabs);

/** The tab to show after a change: the same one, or if it is gone the one listed closest to it. */
export function nearest(before: Model, after: Model, selected: Id): Id {
  const left = new Set(order(after).map(({ tab }) => tab.id));
  const ids = order(before).map(({ tab }) => tab.id);
  const at = ids.indexOf(selected);
  if (at < 0 || left.has(selected)) return selected;
  return ids.slice(at).find((id) => left.has(id)) ?? ids.slice(0, at).reverse().find((id) => left.has(id)) ?? selected;
}

/** Moves a tab in the local model, exactly as the daemon will. `index` counts without the tab itself. */
export function moveTab(model: Model, tab: Id, folder: Id | null, index: number): void {
  for (const tabs of [model.loose, ...model.folders.map((f) => f.tabs)]) {
    if (tabs.includes(tab)) tabs.splice(tabs.indexOf(tab), 1);
  }
  (model.folders.find((f) => f.id === folder)?.tabs ?? model.loose).splice(index, 0, tab);
  model.folders = model.folders.filter((f) => f.own || f.tabs.length > 0);
}

/** A place where a dragged thing can be dropped: before the `index`th of a folder's tabs. */
export type Slot = { y: number; folder: Id | null; index: number };

export const closest = (slots: Slot[], y: number): Slot | undefined =>
  slots.reduce<Slot | undefined>((best, slot) => (!best || Math.abs(slot.y - y) < Math.abs(best.y - y) ? slot : best), undefined);

/** Applies a focus change to the local model, exactly as the daemon will. */
export function focusIn(model: Model, pane: Id): void {
  for (const workspace of model.workspaces) {
    const tab = workspace.tabs.find((t) => leaves(t.layout).includes(pane));
    if (!tab) continue;
    workspace.active_tab = tab.id;
    tab.focused_pane = pane;
  }
}

/** A path with the home folder written as `~`. */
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
  return sections(model).flatMap(({ folder, tabs }) => tabs.flatMap((place) =>
    panesOf(model, [place.tab]).flatMap((pane) => {
      if (pane.state !== "needs" || now - pane.since > FRESH_MS) return [];
      const key = `${pane.id}:${pane.since}`;
      if (told.has(key)) return [];
      told.add(key);
      const title = tabTitle(model, place);
      return [{ title: folder ? `${folder.name} / ${title}` : title, body: needText(pane) }];
    })));
}

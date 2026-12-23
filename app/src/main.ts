// Holds the current model and selection, and connects the parts of the window to the daemon.

import { backend } from "./backend.ts";
import { ask, dialogOpen, notice } from "./dialogs.ts";
import { h } from "./dom.ts";
import { type ActionId, chordOf, keyLabel, resolve } from "./keymap.ts";
import { neighbour, setRatio, type Side } from "./layout.ts";
import type { Dir, Id, Model, Tab, Workspace } from "./model.ts";
import { type Item, openPalette } from "./palette.ts";
import { Panes } from "./panes.ts";
import { Sidebar } from "./sidebar.ts";
import { announcements, focusIn, groups, longestWaiting, moves, panesOf, workspaceName } from "./status.ts";
import "./styles.css";
import { Tabs } from "./tabs.ts";
import type { Request } from "./wire.ts";

const settings = await backend.settings();
document.documentElement.dataset.platform = settings.platform;
const { bindings, problems } = resolve(settings.platform, settings.keymap);
const keyFor = (action: ActionId): string | undefined => {
  const chord = [...bindings].find(([, bound]) => bound === action)?.[0];
  return chord && keyLabel(chord, settings.platform);
};

let model: Model | null = null;
let selected: Id | null = Number(localStorage.getItem("selected")) || null;
/** The pane the keyboard is in, as last told to the daemon. */
let front: Id | null = null;

// Changes made here before the daemon confirms them. A snapshot that was already on its way
// would undo them for a moment, so they are applied to incoming snapshots until confirmed.
let focusesInFlight = 0;
let ratioInFlight: { tab: Id; path: number[]; ratio: number; sent: number } | null = null;

let connected = true;

function explain(error: unknown): void {
  // Once the connection is gone everything fails, and the notice offering to reconnect says why.
  if (connected) notice(error instanceof Error ? error.message : String(error));
}

function send<T = unknown>(request: Request): Promise<T | undefined> {
  return backend.request<T>(request).catch((error) => {
    explain(error);
    return undefined;
  });
}

// ---------- what is on screen ----------

function current(): { workspace: Workspace | null; tab: Tab | null } {
  const workspace = model?.workspaces.find((w) => w.id === selected) ?? model?.workspaces[0] ?? null;
  const tab = workspace?.tabs.find((t) => t.id === workspace.active_tab) ?? null;
  return { workspace, tab };
}

const panes = new Panes({
  focused: (pane) => focusPane(pane),
  split: (pane, dir) => split(pane, dir),
  close: (pane) => void send({ type: "close_pane", pane }),
  setRatio(tab, path, ratio) {
    const sent = (ratioInFlight?.sent ?? 0) + 1;
    ratioInFlight = { tab, path, ratio, sent };
    applyInFlight();
    render();
    void send({ type: "set_ratio", tab, path, ratio }).then(() => {
      if (ratioInFlight?.sent === sent) ratioInFlight = null;
    });
  },
});

const tabs = new Tabs({
  select: (tab) => focusPane(tab.focused_pane),
  add: () => run("new_tab"),
  close: (tab) => void send({ type: "close_tab", tab }),
  rename: (tab, name) => void send({ type: "rename_tab", tab, name }).then(() => front !== null && panes.focusTerm(front)),
});

const sidebar = new Sidebar({
  select,
  close: (workspace) => void closeWorkspace(workspace),
  reorder(want) {
    if (!model) return;
    const list = moves(model.workspaces.map((w) => w.id), want);
    model.workspaces.sort((a, b) => want.indexOf(a.id) - want.indexOf(b.id));
    render();
    for (const move of list) void send({ type: "move_workspace", ...move });
  },
  openFolder: () => run("open_folder"),
  jump: () => run("jump"),
}, keyFor("jump") ?? null);

const empty = h("div", { class: "empty", hidden: true },
  h("p", {}, "No folders open"),
  h("button", { class: "btn", onclick: () => run("open_folder") }, "Open folder",
    keyFor("open_folder") && h("kbd", {}, keyFor("open_folder")!)));

document.body.append(sidebar.el, h("main", { class: "main" }, tabs.el, panes.el, empty));

function render(): void {
  if (!model) return;
  const now = Date.now();
  const { workspace, tab } = current();
  sidebar.render(model, workspace?.id ?? null, now);
  tabs.render(model, workspace);
  empty.hidden = workspace !== null;
  panes.el.hidden = workspace === null;
  panes.render(model, tab, settings.home, now);

  const target = tab?.focused_pane ?? null;
  if (target === front) return;
  front = target;
  if (front !== null && !dialogOpen()) panes.focusTerm(front);
  tellFocus();
}

function tellFocus(): void {
  focusesInFlight++;
  void send({ type: "focus", pane: front, window_focused: document.hasFocus() }).then(() => focusesInFlight--);
}

function applyInFlight(): void {
  if (!model) return;
  if (focusesInFlight > 0 && front !== null) focusIn(model, front);
  const tab = model.workspaces.flatMap((w) => w.tabs).find((t) => t.id === ratioInFlight?.tab);
  if (tab && ratioInFlight) setRatio(tab.layout, ratioInFlight.path, ratioInFlight.ratio);
}

/** Needs already announced on the desktop. */
const told = new Set<string>();

function announce(): void {
  if (!model || document.hasFocus()) return;
  for (const { title, body } of announcements(model, told, Date.now())) backend.notify(title, body, settings.notification_sound);
}

// ---------- actions ----------

function focusPane(pane: Id): void {
  if (!model || pane === front) return;
  focusIn(model, pane);
  const home = model.workspaces.find((w) => panesOf(model!, w).some((p) => p.id === pane));
  if (home) remember(home.id);
  render();
}

function remember(workspace: Id): void {
  selected = workspace;
  localStorage.setItem("selected", String(workspace));
}

function select(workspace: Id): void {
  remember(workspace);
  // A workspace that was just opened may not be in the model yet. Its snapshot will draw it.
  if (!model?.workspaces.some((w) => w.id === workspace)) return;
  render();
  if (front !== null) panes.focusTerm(front);
}

async function openFolder(path: string): Promise<void> {
  const opened = await send<{ workspace: Id }>({ type: "open_folder", path });
  if (opened) select(opened.workspace);
}

function split(pane: Id, dir: Dir): void {
  void send({ type: "split", pane, dir });
}

async function closeWorkspace(id: Id): Promise<void> {
  const workspace = model?.workspaces.find((w) => w.id === id);
  if (!model || !workspace) return;
  const running = panesOf(model, workspace).filter((pane) => pane.exit_code === null).length;
  if (running > 0) {
    const terminals = running === 1 ? "Its terminal stops." : `Its ${running} terminals stop.`;
    const answer = await ask(`Close ${workspaceName(workspace)}?`, `${terminals} The folder stays as it is.`, [
      { value: "cancel", label: "Cancel" },
      { value: "close", label: "Close workspace" },
    ]);
    if (answer !== "close") return;
  }
  // Stay near the one that goes away.
  const order = groups(model).flatMap((g) => g.workspaces.map((w) => w.id));
  const at = order.indexOf(id);
  const next = order[at + 1] ?? order[at - 1];
  if (current().workspace?.id === id && next !== undefined) select(next);
  await send({ type: "close_workspace", workspace: id });
}

type Action = { title: string; run(): void; when?(): boolean };

const inTab = (): boolean => current().tab !== null;
const manyTabs = (): boolean => (current().workspace?.tabs.length ?? 0) > 1;

function step(by: number): void {
  const { workspace, tab } = current();
  if (!workspace || !tab) return;
  const list = workspace.tabs;
  focusPane(list[(list.indexOf(tab) + by + list.length) % list.length].focused_pane);
}

function focusSide(side: Side): Action {
  return {
    title: `Focus the pane ${{ left: "to the left", right: "to the right", up: "above", down: "below" }[side]}`,
    when: () => (current().tab?.layout.type === "split"),
    run() {
      const { tab } = current();
      const next = tab && neighbour(tab.layout, tab.focused_pane, side);
      if (next) focusPane(next);
    },
  };
}

function switchTo(n: number): Action {
  return {
    title: `Switch to workspace ${n}`,
    when: () => false, // The palette lists workspaces by name instead.
    run() {
      const workspace = model && groups(model).flatMap((g) => g.workspaces)[n - 1];
      if (workspace) select(workspace.id);
    },
  };
}

const actions: Record<ActionId, Action> = {
  palette: { title: "Command palette", when: () => false, run: showPalette },
  jump: {
    title: "Jump to the next agent that needs you",
    run() {
      const pane = model && longestWaiting(model, front);
      if (pane) focusPane(pane);
    },
  },
  open_folder: {
    title: "Open folder",
    run: () => void backend.pickFolder().then((path) => (path ? openFolder(path) : undefined), explain),
  },
  new_tab: {
    title: "New tab",
    when: inTab,
    run() {
      const { workspace } = current();
      if (workspace) void send({ type: "new_tab", workspace: workspace.id });
    },
  },
  split_right: { title: "Split right", when: inTab, run: () => front !== null && split(front, "right") },
  split_down: { title: "Split down", when: inTab, run: () => front !== null && split(front, "down") },
  close_pane: { title: "Close pane", when: inTab, run: () => front !== null && void send({ type: "close_pane", pane: front }) },
  focus_left: focusSide("left"),
  focus_right: focusSide("right"),
  focus_up: focusSide("up"),
  focus_down: focusSide("down"),
  next_tab: { title: "Next tab", when: manyTabs, run: () => step(1) },
  previous_tab: { title: "Previous tab", when: manyTabs, run: () => step(-1) },
  rename_tab: { title: "Rename tab", when: manyTabs, run: () => void tabs.rename(current().tab!.id) },
  close_tab: { title: "Close tab", when: manyTabs, run: () => void send({ type: "close_tab", tab: current().tab!.id }) },
  toggle_sidebar: { title: "Toggle sidebar", run: () => void document.documentElement.toggleAttribute("data-no-sidebar") },
  close_workspace: {
    title: "Close workspace",
    when: inTab,
    run: () => void closeWorkspace(current().workspace!.id),
  },
  workspace_1: switchTo(1), workspace_2: switchTo(2), workspace_3: switchTo(3),
  workspace_4: switchTo(4), workspace_5: switchTo(5), workspace_6: switchTo(6),
  workspace_7: switchTo(7), workspace_8: switchTo(8), workspace_9: switchTo(9),
};

function run(action: ActionId): void {
  actions[action].run();
}

function showPalette(): void {
  const commands: Item[] = (Object.keys(actions) as ActionId[])
    .filter((id) => actions[id].when?.() ?? true)
    .map((id) => ({ title: actions[id].title, key: keyFor(id), run: () => run(id) }));
  const workspaces: Item[] = !model ? [] : groups(model).flatMap(({ repo, workspaces }) =>
    workspaces.map((w) => ({ title: workspaceName(w), note: repo.name, run: () => select(w.id) })));
  openPalette([...commands, ...workspaces]);
}

// Capturing, so that a key bound here never reaches the terminal as well.
addEventListener("keydown", (event) => {
  if (event.isComposing || dialogOpen()) return;
  const chord = chordOf(event);
  const action = chord && bindings.get(chord);
  if (!action) return;
  event.preventDefault();
  event.stopPropagation();
  run(action);
}, { capture: true });

for (const type of ["focus", "blur"]) addEventListener(type, tellFocus);

// ---------- closing ----------

backend.onCloseRequested(async () => {
  if (dialogOpen()) return;
  const running = model?.panes.filter((pane) => pane.exit_code === null).length ?? 0;
  if (running > 0) {
    const answer = await ask(
      running === 1 ? "1 terminal is still running" : `${running} terminals are still running`,
      `${running === 1 ? "It keeps" : "They keep"} working in the background. Open muxboard again and everything is where you left it.`,
      [{ value: "stop", label: "Stop all" }, { value: "keep", label: "Keep running" }],
    );
    if (answer === null) return;
    if (answer === "stop") await backend.request({ type: "stop_all" }).catch(() => {});
  }
  backend.closeWindow();
});

// ---------- start ----------

// Wait times and working times move on even when nothing else happens.
setInterval(() => {
  if (!document.hidden && model?.panes.some((pane) => pane.state !== "idle")) render();
}, 15_000);

if (import.meta.env.DEV) {
  Object.assign(window, { muxboard: { panes, model: () => model, front: () => front, stopAll: () => backend.request({ type: "stop_all" }) } });
}

try {
  await backend.connect({
    onModel(next) {
      const first = model === null;
      model = next;
      applyInFlight();
      render();
      announce();
      // An empty window on the very first start would be a dead end, so begin with a shell at home.
      if (first && next.workspaces.length === 0) void openFolder(settings.home);
    },
    onOutput: (pane, data, replay) => panes.output(pane, data, replay),
    onDisconnected() {
      connected = false;
      notice("Lost the connection to the muxboard background process.", { label: "Reconnect", run: () => location.reload() });
    },
  });
  await backend.request({ type: "subscribe" });
} catch (error) {
  explain(error);
}
const problem = settings.notice ?? problems[0];
if (problem) notice(problem);

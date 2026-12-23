// Holds the current model and selection, and connects the parts of the window to the daemon.

import { backend } from "./backend.ts";
import type { Branches } from "./branches.ts";
import { ask, dialogOpen, notice } from "./dialogs.ts";
import { h } from "./dom.ts";
import { quotePath } from "./links.ts";
import { type ActionId, chordOf, keyLabel, resolve } from "./keymap.ts";
import { neighbour, setRatio, type Side } from "./layout.ts";
import type { Dir, Id, Model, Repo, Tab, Workspace } from "./model.ts";
import { type Item, openPalette } from "./palette.ts";
import { Panes } from "./panes.ts";
import { Sidebar } from "./sidebar.ts";
import { announcements, focusIn, groups, isRunning, longestWaiting, moves, nearest, panesOf, workspaceName } from "./status.ts";
import "./styles.css";
import { Tabs } from "./tabs.ts";
import { setFontSize, setUp, type TermView } from "./term.ts";
import { DEFAULT_CONFIG, type Handlers, type Request, type Settings } from "./wire.ts";
import { askApproval, askNewWorktree, type ProjectFile } from "./worktrees.ts";

const { home, platform } = await backend.environment();
document.documentElement.dataset.platform = platform;

// The settings come from the background process, so the connection comes first. What it calls is
// filled in at the end, once there is an interface.
const handlers: Handlers = { onModel() {}, onOutput() {}, onDisconnected() {} };
let settings: Settings = { config: DEFAULT_CONFIG, mistake: null, notice: null };
let failure: unknown = null;
try {
  await backend.connect(handlers);
  settings = await backend.request<Settings>({ type: "settings" });
} catch (error) {
  if (/version mismatch/.test(String(error))) await replaceOldDaemon();
  failure = error;
}
const { config } = settings;
backend.setZoom(config.ui_zoom);

/** Offers to end a background process of another version. Ends in a new page or no window. */
async function replaceOldDaemon(): Promise<never> {
  const answer = await ask(
    "muxboard has been updated",
    "The background process is still the other version and does not work with this window. Restarting it ends the terminals that are running. Your folders, tabs and panes come back.",
    [{ value: "quit", label: "Quit" }, { value: "restart", label: "Restart it" }],
  );
  if (answer !== "restart") backend.closeWindow();
  else await backend.stopDaemon().then(() => location.reload(), (error) => notice(`It could not be ended: ${error}`));
  return new Promise(() => {});
}

const { bindings, problems } = resolve(platform, config.keymap);
const keyFor = (action: ActionId): string | undefined => {
  const chord = [...bindings].find(([, bound]) => bound === action)?.[0];
  return chord && keyLabel(chord, platform);
};

/** Steps that the text was made larger or smaller by, on top of the size in the settings. */
let zoom = Number(localStorage.getItem("zoom")) || 0;
const fontSize = (): number => Math.min(72, Math.max(6, config.font_size + zoom));
setUp(platform, { fontFamily: config.font_family, fontSize: fontSize(), scrollback: config.scrollback });

function setZoom(steps: number): void {
  zoom = steps;
  localStorage.setItem("zoom", String(steps));
  setFontSize(fontSize());
}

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
  newWorktree,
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
  panes.render(model, tab, home, now);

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
  for (const { title, body } of announcements(model, told, Date.now())) backend.notify(title, body, config.notification_sound);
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
  const stops = whatStops(workspace);
  if (stops || workspace.is_worktree) {
    const answer = await ask(`Close ${workspaceName(workspace)}?`, `${stops}The folder stays as it is.`, [
      { value: "cancel", label: "Cancel" },
      ...(workspace.is_worktree ? [{ value: "remove", label: "Remove worktree…" }] : []),
      { value: "close", label: "Close workspace" },
    ]);
    if (answer === "remove") return removeWorktree(workspace);
    if (answer !== "close") return;
  }
  await send({ type: "close_workspace", workspace: id });
}

function whatStops(workspace: Workspace): string {
  const running = panesOf(model!, workspace).filter(isRunning).length;
  return running === 0 ? "" : running === 1 ? "Its terminal stops. " : `Its ${running} terminals stop. `;
}

async function removeWorktree(workspace: Workspace): Promise<void> {
  const name = workspaceName(workspace);
  const body = `${whatStops(workspace)}Its folder is deleted, along with files that git ignores. The branch is kept.`;
  const sure = await ask(`Remove ${name}?`, body, [{ value: "cancel", label: "Cancel" }, { value: "remove", label: "Remove worktree" }]);
  if (sure !== "remove") return;
  const remove = (force: boolean) => send<{ removed: boolean; why?: string }>({ type: "worktree_remove", workspace: workspace.id, force });
  const result = await remove(false);
  if (!result || result.removed) return;
  const anyway = await ask(`Remove ${name} anyway?`, result.why ?? "", [
    { value: "remove", label: "Remove anyway" },
    { value: "keep", label: "Keep worktree" },
  ]);
  if (anyway === "remove") await remove(true);
}

const repoOf = (workspace: Workspace | null): Repo | undefined => model?.repos.find((repo) => repo.id === workspace?.repo);

function newWorktree(repo: Repo): void {
  const { workspace } = current();
  const near = workspace?.repo === repo.id ? workspace : model?.workspaces.find((w) => w.repo === repo.id);
  if (!near) return;
  const branches = backend.request<Branches>({ type: "branches", repo: repo.id });
  askNewWorktree(repo, home, config.start, branches, async (wanted) => {
    // A mistake in the project file is worth knowing, but the worktree can do without it.
    let mistake: unknown = null;
    const found = await projectOf(near).catch((error) => void (mistake = error));
    const steps = found && (found.project.worktree.setup !== null || found.project.worktree.layout.length > 0);
    const asked = steps && !found.trusted;
    if (asked && (await approve(near, found, "Create without them")) === null) return false;
    const made = await backend.request<{ workspace: Id; setup_skipped: boolean }>({ type: "worktree_create", repo: repo.id, ...wanted });
    select(made.workspace);
    if (mistake) explain(mistake);
    else if (made.setup_skipped && !asked) {
      notice("The setup for new worktrees was skipped, because this branch has a version of .muxboard.json that you have not approved.");
    }
    return true;
  });
}

// ---------- project commands ----------

/** The project file that applies to a workspace. Undefined when there is none. */
const projectOf = (workspace: Workspace): Promise<ProjectFile | undefined> =>
  backend.request<ProjectFile | undefined>({ type: "project", workspace: workspace.id });

/** Asks the user to approve the project file as it was just read. Null if they pressed Escape. */
async function approve(workspace: Workspace, found: ProjectFile, refuse: string): Promise<boolean | null> {
  const answer = await askApproval(repoOf(workspace)?.name ?? workspaceName(workspace), found, refuse);
  if (answer) await backend.request({ type: "trust_project", workspace: workspace.id, content: found.content });
  return answer;
}

async function projectItems(workspace: Workspace): Promise<Item[]> {
  const repo = repoOf(workspace)?.name ?? workspaceName(workspace);
  let found: ProjectFile | undefined;
  try {
    found = await projectOf(workspace);
  } catch (error) {
    return [{ title: "Show the mistake in .muxboard.json", note: repo, run: () => explain(error) }];
  }
  if (!found) return [];
  const { content, trusted, project } = found;
  if (trusted) {
    return project.commands.map((command) => ({ title: command.name, note: `${repo} command`, run: () => void runCommand(workspace, command) }));
  }
  const review = () => approve(workspace, { content, trusted, project }, "Not now").then((approved) => approved && showPalette(), explain);
  return [{ title: "Review project commands", note: repo, run: () => void review() }];
}

async function runCommand(workspace: Workspace, { name, command, confirm }: ProjectFile["project"]["commands"][number]): Promise<void> {
  if (confirm) {
    const sure = await ask(`Run ${name}?`, command, [{ value: "cancel", label: "Cancel" }, { value: "run", label: "Run" }]);
    if (sure !== "run") return;
  }
  await send({ type: "run_command", workspace: workspace.id, name });
}

// ---------- files ----------

const openPath = (path: string): Promise<void> => backend.openPath(path, null).catch(explain);

backend.onDrop((paths, x, y) => {
  const target = document.elementFromPoint(x, y)?.closest<HTMLElement>(".pane")?.dataset.pane;
  const pane = model?.panes.find((p) => p.id === (target ? Number(target) : front));
  const names = pane && paths.map((path) => quotePath(path, platform === "windows", pane.cwd)).filter((name) => name !== null);
  if (!pane || !names || names.length === 0) return;
  focusPane(pane.id);
  panes.focusTerm(pane.id);
  panes.term(pane.id)?.paste(`${names.join(" ")} `);
});

let shownMistake = settings.mistake;

/** Takes in changed settings. Everything is in the background process, so a new page is enough. */
async function checkSettings(): Promise<void> {
  if (!connected || dialogOpen()) return;
  const now = await backend.request<Settings>({ type: "settings" }).catch(() => null);
  if (!now) return;
  if (now.mistake !== null && now.mistake !== shownMistake) notice(now.mistake);
  shownMistake = now.mistake;
  if (JSON.stringify(now.config) !== JSON.stringify(config)) location.reload();
}
// Settings are read again when the window is, not when the file is saved. Add a file
// watcher if editing them side by side matters.
addEventListener("focus", () => void checkSettings());

// The browser's own menu has nothing to offer here but reloading the page.
addEventListener("contextmenu", (event) => {
  if (!(event.target instanceof HTMLInputElement)) event.preventDefault();
});

type Action = { title: string; run(): void; when?(): boolean };

const inTab = (): boolean => current().tab !== null;
const frontTerm = (): TermView | undefined => (front === null ? undefined : panes.term(front));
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
  new_worktree: {
    title: "New worktree",
    when: () => repoOf(current().workspace)?.git ?? false,
    run() {
      const repo = repoOf(current().workspace);
      if (repo?.git) newWorktree(repo);
    },
  },
  remove_worktree: {
    title: "Remove worktree",
    when: () => current().workspace?.is_worktree ?? false,
    run() {
      const { workspace } = current();
      if (workspace?.is_worktree) void removeWorktree(workspace);
    },
  },
  copy: { title: "Copy", when: () => frontTerm()?.hasSelection ?? false, run: () => void frontTerm()?.copy() },
  paste: { title: "Paste", when: inTab, run: () => frontTerm()?.pasteClipboard() },
  find: { title: "Find", when: inTab, run: () => frontTerm()?.find() },
  clear: { title: "Clear scrollback", when: inTab, run: () => front !== null && void send({ type: "clear_history", pane: front }) },
  zoom_in: { title: "Larger text", when: inTab, run: () => setZoom(zoom + 1) },
  zoom_out: { title: "Smaller text", when: inTab, run: () => setZoom(zoom - 1) },
  zoom_reset: { title: "Normal text size", when: () => zoom !== 0, run: () => setZoom(0) },
  open_editor: { title: "Open folder in editor", when: inTab, run: () => void openPath(current().workspace!.folder) },
  settings: { title: "Settings", run: () => void send<{ path: string }>({ type: "settings_file" }).then((file) => file && openPath(file.path)) },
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
  const { workspace } = current();
  openPalette([...commands, ...workspaces], workspace ? projectItems(workspace) : undefined);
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
  const running = model?.panes.filter(isRunning).length ?? 0;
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
  Object.assign(window, { muxboard: { panes, model: () => model, front: () => front, closeWorkspace: () => run("close_workspace"), stopAll: () => backend.request({ type: "stop_all" }) } });
}

Object.assign(handlers, {
  onModel(next) {
    const first = model === null;
    if (model && selected !== null) remember(nearest(model, next, selected));
    model = next;
    applyInFlight();
    render();
    announce();
    // An empty window on the very first start would be a dead end, so begin with a shell at home.
    if (first && next.workspaces.length === 0) void openFolder(home);
  },
  onOutput: (pane, data, replay) => panes.output(pane, data, replay),
  async onDisconnected() {
    connected = false;
    document.documentElement.toggleAttribute("data-disconnected", true);
    // If it still answers, only the connection broke, and a new page puts that right. Not again
    // and again, though.
    const recently = Date.now() - Number(sessionStorage.getItem("reconnected")) < 10_000;
    if (!recently && (await backend.running().catch(() => false))) {
      sessionStorage.setItem("reconnected", String(Date.now()));
      location.reload();
      return;
    }
    notice("The background process has stopped, and the terminals with it.", { label: "Start again", run: () => location.reload() });
  },
} satisfies Handlers);
if (failure === null) failure = await backend.request({ type: "subscribe" }).then(() => null, (error) => error);
if (failure !== null) {
  notice(failure instanceof Error ? failure.message : String(failure), { label: "Try again", run: () => location.reload() });
} else {
  const problem = settings.notice ?? settings.mistake ?? problems[0];
  if (problem) notice(problem);
}

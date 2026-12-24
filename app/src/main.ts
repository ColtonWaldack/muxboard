// Holds the current model and selection, and connects the parts of the window to the daemon.

import { backend } from "./backend.ts";
import type { Branches } from "./branches.ts";
import { ask, dialogOpen, notice } from "./dialogs.ts";
import { h } from "./dom.ts";
import { quotePath } from "./links.ts";
import { type ActionId, chordOf, keyLabel, resolve } from "./keymap.ts";
import { neighbour, setRatio, type Side } from "./layout.ts";
import { type Choice, openMenu } from "./menu.ts";
import type { Dir, Folder, Id, Model, Repo, Tab, Workspace } from "./model.ts";
import { type Item, openPalette } from "./palette.ts";
import { Panes } from "./panes.ts";
import { showSettings } from "./settings.ts";
import { Sidebar } from "./sidebar.ts";
import { play } from "./sound.ts";
import {
  announcements, displayPath, focusIn, isRunning, longestWaiting, moveTab, nearest, order, panesOf, type Place, placeOf, tabTitle, tabWith, whereOf,
} from "./status.ts";
import "./styles.css";
import { type Look, setLook, setUp, type TermView } from "./term.ts";
import { type AgentLink, type Config, DEFAULT_CONFIG, type Handlers, type Request, type Settings } from "./wire.ts";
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
  if (/version mismatch/.test(String(error))) await replaceDaemon("muxboard has been updated", "is from another version");
  if (/another copy/.test(String(error))) await replaceDaemon("Another copy of muxboard is running", "belongs to that copy");
  failure = error;
}
let { config } = settings;
backend.setZoom(config.ui_zoom);

/** Offers to end a background process that refuses this window. Ends in a new page or no window. */
async function replaceDaemon(title: string, why: string): Promise<never> {
  const answer = await ask(
    title,
    `The background process ${why} and does not work with this window. Restarting it ends the terminals that are running. Your folders, tabs and panes come back.`,
    [{ value: "quit", label: "Quit" }, { value: "restart", label: "Restart it" }],
  );
  if (answer !== "restart") backend.closeWindow();
  else await backend.stopDaemon().then(() => location.reload(), (error) => notice(`It could not be ended: ${error}`));
  return new Promise(() => {});
}

let { bindings, problems } = resolve(platform, config.keymap);
const keyFor = (action: ActionId): string | undefined => {
  const chord = [...bindings].find(([, bound]) => bound === action)?.[0];
  return chord && keyLabel(chord, platform);
};

/** Steps that the text was made larger or smaller by, on top of the size in the settings. */
let zoom = Number(localStorage.getItem("zoom")) || 0;
const look = (): Look => ({
  fontFamily: config.font_family, fontSize: Math.min(72, Math.max(6, config.font_size + zoom)), scrollback: config.scrollback,
});
setUp(platform, look());

function setZoom(steps: number): void {
  zoom = steps;
  localStorage.setItem("zoom", String(steps));
  setLook(look());
}

/** Puts changed settings to use. */
function apply(now: Config): void {
  if (JSON.stringify(now) === JSON.stringify(config)) return;
  config = now;
  backend.setZoom(config.ui_zoom);
  ({ bindings, problems } = resolve(platform, config.keymap));
  setLook(look());
  labelEmpty();
  render();
}

let model: Model | null = null;
/** The tab on screen. */
let selected: Id | null = Number(localStorage.getItem("tab")) || null;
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

/** The tab on screen and its checkout. */
function current(): { tab: Tab | null; workspace: Workspace | null } {
  if (!model) return { tab: null, workspace: null };
  return placeOf(model, selected) ?? order(model)[0] ?? { tab: null, workspace: null };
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

const sidebar = new Sidebar({
  select,
  closeTab: (tab) => void closeTab(tab),
  renameTab: (tab, name) => void send({ type: "rename_tab", tab, name }),
  moveTab(tab, folder, index) {
    if (model) moveTab(model, tab, folder, index);
    render();
    void send({ type: "move_tab", tab, folder, index });
  },
  tabMenu,
  collapse(folder, collapsed) {
    const found = folderWith(folder);
    if (found) found.collapsed = collapsed;
    render();
    void send({ type: "collapse_folder", folder, collapsed });
  },
  renameFolder: (folder, name) => void send({ type: "rename_folder", folder, name }),
  moveFolder: (folder, index) => void send({ type: "move_folder", folder, index }),
  folderMenu,
  newTab: (folder) => void newTab(folder),
  newWorktree(folder) {
    const repo = repoFor(folderWith(folder));
    if (repo) newWorktree(repo);
  },
  newFolder: () => run("new_folder"),
  openProject: () => run("open_folder"),
  jump: () => run("jump"),
  jumpKey: () => keyFor("jump"),
  settings: () => run("settings"),
  renamed() {
    render();
    if (front !== null && !dialogOpen()) panes.focusTerm(front);
  },
});

const empty = h("div", { class: "empty", hidden: true });
function labelEmpty(): void {
  const key = keyFor("open_folder");
  empty.replaceChildren(h("p", {}, "Nothing is open"),
    h("button", { class: "btn", onclick: () => run("open_folder") }, "Open project", key ? h("kbd", {}, key) : ""));
}
labelEmpty();

document.body.append(sidebar.el, h("main", { class: "main" }, panes.el, empty));

function render(): void {
  if (!model) return;
  const now = Date.now();
  const { tab } = current();
  sidebar.render(model, tab?.id ?? null, now);
  empty.hidden = tab !== null;
  panes.el.hidden = tab === null;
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

/** Needs already announced on the desktop, and those already heard. */
const told = new Set<string>();
const heard = new Set<string>();

function announce(): void {
  if (!model) return;
  const now = Date.now();
  const sound = config.notification_sound;
  // A tab out of sight can need you while you use the window.
  if (announcements(model, heard, now).length > 0) play(sound);
  if (document.hasFocus()) return;
  for (const { title, body } of announcements(model, told, now)) backend.notify(title, body, sound === "system");
}

// ---------- actions ----------

function focusPane(pane: Id): void {
  if (!model || pane === front) return;
  focusIn(model, pane);
  const place = tabWith(model, pane);
  if (place) remember(place.tab.id);
  render();
}

function remember(tab: Id): void {
  selected = tab;
  localStorage.setItem("tab", String(tab));
}

function select(tab: Id): void {
  remember(tab);
  // A tab that was just opened may not be in the model yet. Its snapshot will draw it.
  if (!model || !placeOf(model, tab)) return;
  render();
  if (front !== null) panes.focusTerm(front);
}

/** Sends a request that opens a tab, and shows that tab. */
async function open(request: Request): Promise<void> {
  const opened = await send<{ tab: Id }>(request);
  if (opened) select(opened.tab);
}

/** Opens a tab in a folder, or next to the one on screen. It starts where the folder's last tab is. */
async function newTab(folder?: Id): Promise<void> {
  if (!model) return;
  const inFolder = folderWith(folder)?.tabs.at(-1);
  const near = placeOf(model, inFolder ?? null) ?? current();
  if (near.workspace) return open({ type: "new_tab", workspace: near.workspace.id, folder });
  // Nothing is open at all, so it can only start at home.
  const opened = await send<{ tab: Id }>({ type: "open_folder", path: home });
  if (opened && folder !== undefined) await send({ type: "move_tab", tab: opened.tab, folder, index: 0 });
  if (opened) select(opened.tab);
}

function split(pane: Id, dir: Dir): void {
  void send({ type: "split", pane, dir });
}

async function closeTab(id: Id): Promise<void> {
  const place = model && placeOf(model, id);
  if (!model || !place) return;
  const { tab, workspace } = place;
  const busy = panesOf(model, [tab]).some((pane) => isRunning(pane) && (pane.running !== null || pane.state !== "idle"));
  const lastOfWorktree = workspace.is_worktree && workspace.tabs.length === 1;
  if (busy || lastOfWorktree) {
    const answer = await ask(`Close ${tabTitle(model, place)}?`, `${whatStops([tab])}The files stay as they are.`, [
      { value: "cancel", label: "Cancel" },
      ...(lastOfWorktree ? [{ value: "remove", label: "Remove worktree…" }] : []),
      { value: "close", label: "Close tab" },
    ]);
    if (answer === "remove") return removeWorktree(workspace);
    if (answer !== "close") return;
  }
  await send({ type: "close_tab", tab: id });
}

async function closeFolder(folder: Folder): Promise<void> {
  if (!model) return;
  const tabs = folder.tabs.flatMap((id) => placeOf(model!, id)?.tab ?? []);
  const count = tabs.length === 1 ? "1 tab" : `${tabs.length} tabs`;
  const answer = await ask(`Close all tabs in ${folder.name}?`, `That is ${count}. ${whatStops(tabs)}The files stay as they are, and so do worktrees.`, [
    { value: "cancel", label: "Cancel" }, { value: "close", label: `Close ${count}` },
  ]);
  if (answer === "close") await send({ type: "close_folder", folder: folder.id });
}

function whatStops(tabs: Tab[]): string {
  const running = panesOf(model!, tabs).filter(isRunning).length;
  return running === 0 ? "" : running === 1 ? "Its terminal stops. " : `${running} terminals stop. `;
}

async function removeWorktree(workspace: Workspace): Promise<void> {
  const name = whereOf(workspace);
  const body = `${whatStops(workspace.tabs)}Its folder on disk is deleted, along with files that git ignores. The branch is kept.`;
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

/** Lets the user choose from the repo's worktrees that are not open. There can be hundreds. */
async function openWorktree(repo: Repo): Promise<void> {
  const list = await send<{ folder: string; branch: string | null }[]>({ type: "worktrees", repo: repo.id });
  if (!list) return;
  if (list.length === 0) return notice(`Every worktree of ${repo.name} is open.`);
  openPalette(list.map(({ folder, branch }) => ({
    title: branch ?? displayPath(folder, home), note: branch ? displayPath(folder, home) : undefined,
    run: () => void open({ type: "open_folder", path: folder }),
  })), undefined, `Open a worktree of ${repo.name}`);
}

// ---------- folders in the sidebar ----------

const folderWith = (id: Id | undefined): Folder | undefined => model?.folders.find((folder) => folder.id === id);

/** The git repo that a folder was made for. */
const repoFor = (folder: Folder | undefined): Repo | undefined =>
  folder?.root ? model?.repos.find((repo) => repo.git && repo.root.toLowerCase() === folder.root!.toLowerCase()) : undefined;

/** Makes a folder and lets the user type its name. */
async function newFolder(): Promise<Id | undefined> {
  const made = await send<{ folder: Id }>({ type: "new_folder", name: "New folder" });
  if (made) {
    sidebar.nameNew(made.folder);
    render();
  }
  return made?.folder;
}

function folderMenu(id: Id, x: number, y: number): void {
  const folder = folderWith(id);
  if (!folder) return;
  const repo = repoFor(folder);
  const worktrees: Choice[] = repo ? [
    { title: "New worktree…", run: () => newWorktree(repo) },
    { title: "Open worktree…", run: () => void openWorktree(repo) },
  ] : [];
  openMenu(x, y, [
    { title: "Rename", run: () => sidebar.renameFolder(id) },
    { title: "New tab", run: () => void newTab(id) },
    ...worktrees,
    null,
    ...(folder.tabs.length > 0 ? [{ title: "Close all tabs…", run: () => void closeFolder(folder) }] : []),
    { title: folder.tabs.length > 0 ? "Delete folder, keep its tabs" : "Delete folder", run: () => void send({ type: "delete_folder", folder: id }) },
  ]);
}

function tabMenu(id: Id, x: number, y: number): void {
  const place = model && placeOf(model, id);
  if (!model || !place) return;
  const { tab, workspace } = place;
  const to = (folder: Id | null) => void send({ type: "move_tab", tab: id, folder, index: folderWith(folder ?? undefined)?.tabs.length ?? model!.loose.length });
  const elsewhere = model.folders.filter((folder) => !folder.tabs.includes(id));
  openMenu(x, y, [
    { title: "Rename", run: () => sidebar.renameTab(id) },
    ...(tab.name ? [{ title: "Name it after its session", run: () => void send({ type: "rename_tab", tab: id, name: "" }) }] : []),
    null,
    ...elsewhere.map((folder) => ({ title: `Move to ${folder.name}`, run: () => to(folder.id) })),
    { title: "Move to a new folder", run: () => void newFolder().then((folder) => folder !== undefined && to(folder)) },
    ...(model.loose.includes(id) ? [] : [{ title: "Move out of the folder", run: () => to(null) }]),
    null,
    ...(workspace.is_worktree ? [{ title: "Remove worktree…", run: () => void removeWorktree(workspace) }] : []),
    { title: "Close tab", run: () => void closeTab(id) },
  ]);
}

const repoOf = (workspace: Workspace | null): Repo | undefined => model?.repos.find((repo) => repo.id === workspace?.repo);

function newWorktree(repo: Repo): void {
  const { workspace } = current();
  const near = workspace?.repo === repo.id ? workspace : model?.workspaces.find((w) => w.repo === repo.id);
  if (!near) return;
  const branches = backend.request<Branches>({ type: "branches", repo: repo.id });
  askNewWorktree(repo, home, config.start, branches, async ({ open, ...wanted }) => {
    // A mistake in the project file is worth knowing, but the worktree can do without it.
    let mistake: unknown = null;
    const found = open ? null : await projectOf(near).catch((error) => void (mistake = error));
    const steps = found && (found.project.worktree.setup !== null || found.project.worktree.layout.length > 0);
    const asked = steps && !found.trusted;
    if (asked && (await approve(near, found, "Create without them")) === null) return false;
    const made = await backend.request<{ tab: Id; setup_skipped: boolean }>({ type: "worktree_create", repo: repo.id, ...wanted });
    select(made.tab);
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
  const answer = await askApproval(repoOf(workspace)?.name ?? whereOf(workspace), found, refuse);
  if (answer) await backend.request({ type: "trust_project", workspace: workspace.id, content: found.content });
  return answer;
}

async function projectItems(workspace: Workspace): Promise<Item[]> {
  const repo = repoOf(workspace)?.name ?? whereOf(workspace);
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
  await open({ type: "run_command", workspace: workspace.id, name });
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

/** Takes in what was changed in the settings file. That happens in an editor, so coming back to the window is soon enough. */
async function checkSettings(): Promise<void> {
  if (!connected || dialogOpen()) return;
  const now = await backend.request<Settings>({ type: "settings" }).catch(() => null);
  if (!now) return;
  if (now.mistake !== null && now.mistake !== shownMistake) notice(now.mistake);
  shownMistake = now.mistake;
  const known = problems[0];
  apply(now.config);
  if (problems[0] && problems[0] !== known) notice(problems[0]);
}
addEventListener("focus", () => void checkSettings());

async function openSettings(): Promise<void> {
  const now = await send<Settings>({ type: "settings" });
  if (!now || dialogOpen()) return;
  apply(now.config);
  showSettings(now.config, now.mistake, platform, (Object.keys(actions) as ActionId[]).map((id) => ({ id, title: actions[id].title })), {
    async change(changes) {
      const changed = await backend.request<Settings>({ type: "change_settings", changes });
      if (changes.font_size !== undefined) setZoom(0); // The size that was asked for, and not some steps from it.
      apply(changed.config);
      return changed.config;
    },
    agents: () => backend.request<AgentLink[]>({ type: "agents" }),
    connect: (agent, on) => backend.request<AgentLink[]>({ type: "connect_agent", agent, on }),
    openFile: () => void send<{ path: string }>({ type: "settings_file" }).then((file) => file && openPath(file.path)),
  });
}

// The browser's own menu has nothing to offer here but reloading the page.
addEventListener("contextmenu", (event) => {
  if (!(event.target instanceof HTMLInputElement)) event.preventDefault();
});

type Action = { title: string; run(): void; when?(): boolean };

const inTab = (): boolean => current().tab !== null;
const frontTerm = (): TermView | undefined => (front === null ? undefined : panes.term(front));
const manyTabs = (): boolean => model !== null && order(model).length > 1;

function step(by: number): void {
  const { tab } = current();
  if (!model || !tab) return;
  const list = order(model).map((place) => place.tab.id);
  select(list[(list.indexOf(tab.id) + by + list.length) % list.length]);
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
    title: `Switch to tab ${n}`,
    when: () => false, // The palette lists tabs by name instead.
    run() {
      const place: Place | undefined = model ? order(model)[n - 1] : undefined;
      if (place) select(place.tab.id);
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
    title: "Open project",
    run: () => void backend.pickFolder().then((path) => (path ? open({ type: "open_folder", path }) : undefined), explain),
  },
  new_folder: { title: "New folder", run: () => void newFolder() },
  new_tab: { title: "New tab", run: () => void newTab() },
  split_right: { title: "Split right", when: inTab, run: () => front !== null && split(front, "right") },
  split_down: { title: "Split down", when: inTab, run: () => front !== null && split(front, "down") },
  close_pane: { title: "Close pane", when: inTab, run: () => front !== null && void send({ type: "close_pane", pane: front }) },
  focus_left: focusSide("left"),
  focus_right: focusSide("right"),
  focus_up: focusSide("up"),
  focus_down: focusSide("down"),
  next_tab: { title: "Next tab", when: manyTabs, run: () => step(1) },
  previous_tab: { title: "Previous tab", when: manyTabs, run: () => step(-1) },
  rename_tab: {
    title: "Rename tab",
    when: inTab,
    run() {
      const { tab } = current();
      if (!tab) return;
      const hidden = model?.folders.find((folder) => folder.collapsed && folder.tabs.includes(tab.id));
      if (hidden) hidden.collapsed = false;
      render();
      sidebar.renameTab(tab.id);
    },
  },
  close_tab: { title: "Close tab", when: inTab, run: () => void closeTab(current().tab!.id) },
  new_worktree: {
    title: "New worktree",
    when: () => repoOf(current().workspace)?.git ?? false,
    run() {
      const repo = repoOf(current().workspace);
      if (repo?.git) newWorktree(repo);
    },
  },
  open_worktree: {
    title: "Open worktree",
    when: () => repoOf(current().workspace)?.git ?? false,
    run() {
      const repo = repoOf(current().workspace);
      if (repo?.git) void openWorktree(repo);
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
  settings: { title: "Settings", run: () => void openSettings() },
  toggle_sidebar: { title: "Toggle sidebar", run: () => void document.documentElement.toggleAttribute("data-no-sidebar") },
  tab_1: switchTo(1), tab_2: switchTo(2), tab_3: switchTo(3), tab_4: switchTo(4), tab_5: switchTo(5),
  tab_6: switchTo(6), tab_7: switchTo(7), tab_8: switchTo(8), tab_9: switchTo(9),
};

function run(action: ActionId): void {
  actions[action].run();
}

function showPalette(): void {
  const commands: Item[] = (Object.keys(actions) as ActionId[])
    .filter((id) => actions[id].when?.() ?? true)
    .map((id) => ({ title: actions[id].title, key: keyFor(id), run: () => run(id) }));
  const tabs: Item[] = !model ? [] : order(model).map((place) => ({
    title: tabTitle(model!, place),
    note: model!.folders.find((folder) => folder.tabs.includes(place.tab.id))?.name,
    run: () => select(place.tab.id),
  }));
  const { workspace } = current();
  openPalette([...commands, ...tabs], workspace ? projectItems(workspace) : undefined);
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
  Object.assign(window, { muxboard: { panes, model: () => model, front: () => front, closeTab: () => run("close_tab"), stopAll: () => backend.request({ type: "stop_all" }) } });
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
    if (first && next.workspaces.length === 0) void open({ type: "open_folder", path: home });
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

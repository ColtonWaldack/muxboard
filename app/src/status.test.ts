import assert from "node:assert/strict";
import { test } from "node:test";
import type { Folder, Model, Pane, PaneState, Tab, Workspace } from "./model.ts";
import {
  announcements, closest, commandName, displayPath, focusIn, isRunning, longestWaiting, moveTab, nearest, needCount, order,
  programName, rowOf, sections, tabTitle, waitText,
} from "./status.ts";

const MIN = 60_000;
const NOW = 100 * 60 * MIN;

function pane(id: number, state: PaneState = { state: "idle" }, more: Partial<Pane> = {}): Pane {
  return { id, command: [], cwd: "/code/app", branch: null, running: null, exit_code: null, title: null, prompt: null, dormant: false, ...more, ...state } as Pane;
}

/** A tab with a pane each. Without other panes its own number is that of its one pane. */
function tab(id: number, panes: number[] = [id], more: Partial<Tab> = {}): Tab {
  const layout = panes.slice(1).reduce<Tab["layout"]>(
    (a, pane) => ({ type: "split", dir: "right", ratio: 0.5, a, b: { type: "leaf", pane } }), { type: "leaf", pane: panes[0] });
  return { id, name: "", layout, focused_pane: panes[0], statuses: {}, ...more };
}

function workspace(id: number, tabs: Tab[], more: Partial<Workspace> = {}): Workspace {
  return { id, repo: 1, folder: `/code/ws${id}`, branch: null, is_worktree: false, tabs, active_tab: tabs[0].id, ...more };
}

const folder = (id: number, name: string, tabs: number[], more: Partial<Folder> = {}): Folder =>
  ({ id, name, root: null, own: true, collapsed: false, tabs, ...more });

/** Tabs that are in none of the folders are loose. */
function model(workspaces: Workspace[], panes: Pane[], folders: Folder[] = []): Model {
  const inFolders = folders.flatMap((f) => f.tabs);
  const loose = workspaces.flatMap((w) => w.tabs.map((t) => t.id)).filter((id) => !inFolders.includes(id));
  return { repos: [{ id: 1, root: "/code/r1", name: "r1", git: false }], workspaces, panes, folders, loose, next_id: 9999 };
}

const row = (m: Model, n = 0) => rowOf(m, order(m)[n], NOW);

const needs = (since: number, text = "Claude needs you", kind: "permission" | "done" = "done"): PaneState =>
  ({ state: "needs", kind, text, since });

test("a tab is called by its own name, else its session, else its branch or folder", () => {
  const titled = pane(2, { state: "idle" }, { title: "Fixing the export", prompt: "Please fix" });
  const m = model([
    workspace(1, [tab(1)], { folder: "C:\\code\\infra\\" }),
    workspace(2, [tab(2), tab(3, [3], { name: "Mine" }), tab(4), tab(5, [5, 6])], { branch: "feat/csv" }),
  ], [pane(1), titled, pane(3, { state: "idle" }, { title: "Other" }), pane(4, { state: "idle" }, { prompt: "Please fix" }), pane(5), pane(6, { state: "idle" }, { title: "In the second pane" })]);
  assert.deepEqual(order(m).map((place) => tabTitle(m, place)), ["infra", "Fixing the export", "Mine", "Please fix", "In the second pane"]);
});

test("the most urgent pane decides the row: needs, then working, then idle", () => {
  const panes = [pane(1), pane(2, { state: "working", since: NOW - 3 * MIN }), pane(3, needs(NOW - MIN, "Allow Bash?"))];
  assert.deepEqual(row(model([workspace(1, [tab(1, [1, 2, 3])])], panes)), { name: "ws1", state: "needs", text: "Allow Bash?", wait: "1m", chips: [] });
  assert.deepEqual(row(model([workspace(1, [tab(1, [1, 2])])], panes)), { name: "ws1", state: "working", text: "shell · working 3m", wait: "", chips: [] });
  assert.equal(row(model([workspace(1, [tab(1)])], panes)).state, "idle");
  const agent = pane(1, { state: "working", since: NOW }, { running: "claude --model opus 'fix the csv export'" });
  assert.equal(row(model([workspace(1, [tab(1)])], [agent])).text, "claude · working now");
});

test("of several panes that need you, the one waiting longest speaks for the row", () => {
  const m = model([workspace(1, [tab(1, [1, 2])])], [pane(1, needs(NOW - 2 * MIN, "newer")), pane(2, needs(NOW - 12 * MIN, "older"))]);
  assert.equal(row(m).text, "older");
  assert.equal(row(m).wait, "12m");
});

test("a pane that needs you without a message still says something", () => {
  const m = model([workspace(1, [tab(1), tab(2)])], [pane(1, needs(NOW, "", "permission")), pane(2, needs(NOW, "", "done"))]);
  assert.equal(row(m).text, "Needs your permission");
  assert.equal(row(m, 1).text, "Waiting for you");
});

test("a row says where it is when its title does not", () => {
  const titled = (state: PaneState, more: Partial<Pane> = {}) =>
    row(model([workspace(1, [tab(1)], { branch: "feat/csv" })], [pane(1, state, { title: "Fixing the export", running: "claude -c", ...more })])).text;
  assert.equal(titled({ state: "idle" }), "claude · feat/csv");
  assert.equal(titled({ state: "working", since: NOW - 3 * MIN }), "claude · working 3m · feat/csv");
  assert.equal(titled(needs(NOW, "Allow Bash?")), "Allow Bash?", "a question gets the whole line");
  assert.equal(titled({ state: "idle" }, { running: null }), "shell · feat/csv");
  assert.equal(titled({ state: "idle" }, { running: "npm run dev" }), "npm run dev · feat/csv");
  assert.equal(titled({ state: "idle" }, { title: null }), "claude", "here the title is the branch");
});

test("an idle row shows what runs in the pane it would open to", () => {
  const m = model([workspace(1, [tab(1, [1, 2], { focused_pane: 2 })])], [pane(1), pane(2, { state: "idle" }, { running: "npm run dev" })]);
  assert.equal(row(m).text, "npm run dev");
});

test("an exited pane says so on an idle row", () => {
  assert.equal(row(model([workspace(1, [tab(1)])], [pane(1, { state: "idle" }, { exit_code: 3 })])).text, "exited (3)");
});

test("a pane that has not been looked at yet is not running", () => {
  assert.equal(row(model([workspace(1, [tab(1)])], [pane(1, { state: "idle" }, { dormant: true })])).text, "Not started");
  assert.deepEqual([pane(1), pane(1, { state: "idle" }, { dormant: true }), pane(1, { state: "idle" }, { exit_code: 0 })].map(isRunning), [true, false, false]);
});

test("the sidebar has the loose tabs first, then the folders, each in its own order", () => {
  const m = model([workspace(1, [tab(1), tab(2)]), workspace(2, [tab(3), tab(4)])], [], [folder(10, "Reviews", [4, 1, 99]), folder(11, "Later", [])]);
  assert.deepEqual(sections(m).map(({ folder, tabs }) => [folder?.name ?? null, tabs.map(({ tab }) => tab.id)]), [[null, [2, 3]], ["Reviews", [4, 1]], ["Later", []]]);
});

test("when the selected tab goes away, the one listed next to it takes over", () => {
  const all = [1, 2, 3, 4].map((id) => workspace(id, [tab(id)]));
  const folders = [folder(10, "a", [1, 3]), folder(11, "b", [2, 4])]; // Listed as 1, 3, 2, 4.
  const before = model(all, [], folders);
  const without = (...ids: number[]) => model(all.filter((w) => !ids.includes(w.id)), [], folders);
  assert.equal(nearest(before, without(3), 3), 2);
  assert.equal(nearest(before, without(4), 4), 2, "the last one leaves the one above");
  assert.equal(nearest(before, without(2, 4), 2), 3, "of those that are left");
  assert.equal(nearest(before, without(1), 3), 3, "one that is still there stays");
  assert.equal(nearest(before, without(), 9), 9, "one that is not listed yet stays too");
  assert.equal(nearest(before, model([], []), 1), 1);
});

test("moving a tab goes the way the daemon does it", () => {
  const make = () => model([workspace(1, [1, 2, 3, 4].map((id) => tab(id)))], [], [folder(10, "mine", [2]), folder(11, "repo", [3], { own: false })]);
  const lists = (m: Model) => [m.loose, ...m.folders.map((f) => f.tabs)];
  const after = (tab: number, to: number | null, index: number) => {
    const m = make();
    moveTab(m, tab, to, index);
    return lists(m);
  };
  assert.deepEqual(after(1, 10, 1), [[4], [2, 1], [3]]);
  assert.deepEqual(after(1, null, 1), [[4, 1], [2], [3]], "the index counts without the tab itself");
  assert.deepEqual(after(2, null, 0), [[2, 1, 4], [], [3]], "the user's folder stays when it is empty");
  assert.deepEqual(after(3, 10, 0), [[1, 4], [3, 2]], "one made for a repo does not");
});

test("a dragged tab drops at the closest gap", () => {
  const slots = [{ y: 10, folder: null, index: 0 }, { y: 50, folder: 10, index: 0 }, { y: 90, folder: 10, index: 1 }];
  assert.deepEqual([0, 29, 31, 71, 500].map((y) => closest(slots, y)?.y), [10, 10, 50, 90, 90]);
  assert.equal(closest([], 5), undefined);
});

test("status chips keep their order by key", () => {
  assert.deepEqual(row(model([workspace(1, [tab(1, [1], { statuses: { tests: "1 failing", build: "ok" } })])], [pane(1)])).chips, ["ok", "1 failing"]);
});

test("program names drop the folder and .exe", () => {
  assert.equal(programName(pane(1, { state: "idle" }, { command: ["C:\\Program Files\\PowerShell\\pwsh.exe", "-NoLogo"] })), "pwsh");
  assert.equal(programName(pane(1, { state: "idle" }, { command: ["/bin/zsh"] })), "zsh");
  assert.equal(programName(pane(1)), "shell");
});

test("a working row names just the program of a long command line", () => {
  const cases = {
    "claude --continue": "claude",
    "cd app && codex exec 'a; b'": "codex",
    "$env:X = '1'; claude": "claude",
    "FOO=1 BAR=2 /usr/local/bin/claude -p hi": "claude",
    "& 'C:\\Program Files\\x\\Claude.exe' -c": "Claude",
    "npm run dev": "npm",
    "  ": "  ",
  };
  for (const [line, name] of Object.entries(cases)) assert.equal(commandName(line), name, line);
});

test("wait times are short", () => {
  assert.equal(waitText(59_000), "now");
  assert.equal(waitText(MIN), "1m");
  assert.equal(waitText(59 * MIN), "59m");
  assert.equal(waitText(150 * MIN), "2h");
  assert.equal(waitText(50 * 60 * MIN), "2d");
  assert.equal(waitText(-5), "now", "clocks can disagree");
});

test("the jump goes to the longest wait that is not already in front", () => {
  const m = model([workspace(1, [tab(1, [1, 2]), tab(3)])], [pane(1, needs(50)), pane(2, needs(10)), pane(3, needs(30))]);
  assert.equal(longestWaiting(m, null), 2);
  assert.equal(longestWaiting(m, 2), 3);
  assert.equal(longestWaiting(model([workspace(1, [tab(1)])], [pane(1)]), null), null);
});

test("the footer counts tabs that need you, as the rows show them", () => {
  const m = model([workspace(1, [tab(1, [1, 2]), tab(3)])], [pane(1, needs(50)), pane(2, needs(10)), pane(3)]);
  assert.equal(needCount(m), 1);
});

test("focusing a pane makes its tab active, like the daemon does", () => {
  const m = model([workspace(1, [tab(1), tab(2, [2, 3])])], [pane(1), pane(2), pane(3)]);
  focusIn(m, 3);
  assert.equal(m.workspaces[0].active_tab, 2);
  assert.equal(m.workspaces[0].tabs[1].focused_pane, 3);
});

test("paths under the home folder are shortened", () => {
  assert.equal(displayPath("/Users/x/code/app", "/Users/x"), "~/code/app");
  assert.equal(displayPath("C:\\Users\\x", "C:\\Users\\x"), "~");
  assert.equal(displayPath("C:\\users\\X\\code", "C:\\Users\\x"), "~\\code");
  assert.equal(displayPath("/Users/xavier/code", "/Users/x"), "/Users/xavier/code");
  assert.equal(displayPath("/etc", ""), "/etc");
  assert.equal(displayPath("\\\\wsl.localhost\\Ubuntu\\home\\x\\code", "C:\\Users\\x"), "Ubuntu:/home/x/code");
  assert.equal(displayPath("\\\\wsl.localhost\\Ubuntu", "C:\\Users\\x"), "Ubuntu:/");
});

test("a pane that has just come to need you is announced once", () => {
  const m = model([workspace(1, [tab(1)], { branch: "feat/csv" }), workspace(2, [tab(2)])], [
    pane(1, needs(NOW - 100, "Allow Bash? npm test", "permission")),
    pane(2, needs(NOW - 200, "")),
  ], [folder(10, "Ledger", [1])]);
  const told = new Set<string>();
  assert.deepEqual(announcements(m, told, NOW), [
    { title: "ws2", body: "Waiting for you" },
    { title: "Ledger / feat/csv", body: "Allow Bash? npm test" },
  ]);
  assert.deepEqual(announcements(m, told, NOW), [], "not a second time");
  m.panes[0] = pane(1, needs(NOW + 50, "again"));
  assert.equal(announcements(m, told, NOW + 60).length, 1, "but again when it needs you anew");
});

test("old news is not announced, such as when the window opens", () => {
  const m = model([workspace(1, [tab(1)])], [pane(1, needs(NOW - MIN))]);
  assert.deepEqual(announcements(m, new Set(), NOW), []);
});

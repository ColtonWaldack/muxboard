import assert from "node:assert/strict";
import { test } from "node:test";
import type { Model, Pane, PaneState, Workspace } from "./model.ts";
import {
  announcements, commandName, displayPath, dropAt, focusIn, groups, isRunning, longestWaiting, moves, nearest, needCount,
  programName, rowOf, waitText,
} from "./status.ts";

const MIN = 60_000;
const NOW = 100 * 60 * MIN;

function pane(id: number, state: PaneState = { state: "idle" }, more: Partial<Pane> = {}): Pane {
  return { id, command: [], cwd: "/code/app", branch: null, running: null, exit_code: null, dormant: false, ...more, ...state } as Pane;
}

function workspace(id: number, repo: number, panes: number[], more: Partial<Workspace> = {}): Workspace {
  const tabs = panes.map((p) => ({
    id: 1000 + p,
    name: String(p),
    layout: { type: "leaf" as const, pane: p },
    focused_pane: p,
  }));
  return {
    id, repo, folder: `/code/ws${id}`, branch: null, is_worktree: false,
    tabs, active_tab: tabs[0].id, statuses: {}, ...more,
  };
}

function model(workspaces: Workspace[], panes: Pane[]): Model {
  const repos = [...new Set(workspaces.map((w) => w.repo))].map((id) => ({ id, root: `/code/r${id}`, name: `r${id}`, git: false }));
  return { repos, workspaces, panes, next_id: 9999 };
}

const needs = (since: number, text = "Claude needs you", kind: "permission" | "done" = "done"): PaneState =>
  ({ state: "needs", kind, text, since });

test("a row is named after its branch, or its folder without one", () => {
  const m = model([workspace(1, 1, [1], { branch: "feat/csv" }), workspace(2, 1, [2], { folder: "C:\\code\\infra\\" })], [pane(1), pane(2)]);
  assert.equal(rowOf(m, m.workspaces[0], NOW).name, "feat/csv");
  assert.equal(rowOf(m, m.workspaces[1], NOW).name, "infra");
});

test("the most urgent pane decides the row: needs, then working, then idle", () => {
  const panes = [pane(1), pane(2, { state: "working", since: NOW - 3 * MIN }), pane(3, needs(NOW - MIN, "Allow Bash?"))];
  const all = model([workspace(1, 1, [1, 2, 3])], panes);
  assert.deepEqual(rowOf(all, all.workspaces[0], NOW), { name: "ws1", state: "needs", text: "Allow Bash?", wait: "1m", chips: [] });

  const two = model([workspace(1, 1, [1, 2])], panes);
  assert.deepEqual(rowOf(two, two.workspaces[0], NOW), { name: "ws1", state: "working", text: "shell · working 3m", wait: "", chips: [] });

  const agent = model([workspace(1, 1, [1])], [pane(1, { state: "working", since: NOW }, { running: "claude --model opus 'fix the csv export'" })]);
  assert.equal(rowOf(agent, agent.workspaces[0], NOW).text, "claude · working now");

  const one = model([workspace(1, 1, [1])], panes);
  assert.equal(rowOf(one, one.workspaces[0], NOW).state, "idle");
});

test("of several panes that need you, the one waiting longest speaks for the row", () => {
  const m = model([workspace(1, 1, [1, 2])], [pane(1, needs(NOW - 2 * MIN, "newer")), pane(2, needs(NOW - 12 * MIN, "older"))]);
  const row = rowOf(m, m.workspaces[0], NOW);
  assert.equal(row.text, "older");
  assert.equal(row.wait, "12m");
});

test("a pane that needs you without a message still says something", () => {
  const m = model([workspace(1, 1, [1]), workspace(2, 1, [2])], [pane(1, needs(NOW, "", "permission")), pane(2, needs(NOW, "", "done"))]);
  assert.equal(rowOf(m, m.workspaces[0], NOW).text, "Needs your permission");
  assert.equal(rowOf(m, m.workspaces[1], NOW).text, "Waiting for you");
});

test("an idle row shows what runs in the pane it would open to", () => {
  const m = model([workspace(1, 1, [1, 2], { active_tab: 1002 })], [pane(1), pane(2, { state: "idle" }, { running: "npm run dev" })]);
  assert.equal(rowOf(m, m.workspaces[0], NOW).text, "npm run dev");
});

test("an exited pane says so on an idle row", () => {
  const m = model([workspace(1, 1, [1])], [pane(1, { state: "idle" }, { exit_code: 3 })]);
  assert.equal(rowOf(m, m.workspaces[0], NOW).text, "exited (3)");
});

test("a pane that has not been looked at yet is not running", () => {
  const m = model([workspace(1, 1, [1])], [pane(1, { state: "idle" }, { dormant: true })]);
  assert.equal(rowOf(m, m.workspaces[0], NOW).text, "Not started");
  assert.deepEqual([pane(1), pane(1, { state: "idle" }, { dormant: true }), pane(1, { state: "idle" }, { exit_code: 0 })].map(isRunning), [true, false, false]);
});

test("when the selected workspace goes away, the one listed next to it takes over", () => {
  const all = [workspace(1, 1, [1]), workspace(2, 2, [2]), workspace(3, 1, [3]), workspace(4, 2, [4])]; // Listed as 1, 3, 2, 4.
  const before = model(all, []);
  const without = (...ids: number[]) => model(all.filter((w) => !ids.includes(w.id)), []);
  assert.equal(nearest(before, without(3), 3), 2);
  assert.equal(nearest(before, without(4), 4), 2, "the last one leaves the one above");
  assert.equal(nearest(before, without(2, 4), 2), 3, "of those that are left");
  assert.equal(nearest(before, without(1), 3), 3, "one that is still there stays");
  assert.equal(nearest(before, without(), 9), 9, "one that is not listed yet stays too");
  assert.equal(nearest(before, model([], []), 1), 1);
});

test("status chips keep their order by key", () => {
  const m = model([workspace(1, 1, [1], { statuses: { tests: "1 failing", build: "ok" } })], [pane(1)]);
  assert.deepEqual(rowOf(m, m.workspaces[0], NOW).chips, ["ok", "1 failing"]);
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
  const m = model([workspace(1, 1, [1, 2]), workspace(2, 2, [3])], [pane(1, needs(50)), pane(2, needs(10)), pane(3, needs(30))]);
  assert.equal(longestWaiting(m, null), 2);
  assert.equal(longestWaiting(m, 2), 3);
  assert.equal(longestWaiting(model([workspace(1, 1, [1])], [pane(1)]), null), null);
});

test("the footer counts workspaces that need you, as the rows show them", () => {
  const m = model([workspace(1, 1, [1, 2]), workspace(2, 2, [3])], [pane(1, needs(50)), pane(2, needs(10)), pane(3)]);
  assert.equal(needCount(m), 1);
});

test("groups follow the order of the workspaces, one per repo", () => {
  const m = model([workspace(5, 2, [1]), workspace(6, 1, [2]), workspace(7, 2, [3])], [pane(1), pane(2), pane(3)]);
  assert.deepEqual(groups(m).map((g) => [g.repo.id, g.workspaces.map((w) => w.id)]), [[2, [5, 7]], [1, [6]]]);
});

test("moves turn one order into another the way the daemon applies them", () => {
  const apply = (order: number[], list: { workspace: number; index: number }[]) => {
    const out = [...order];
    for (const { workspace: id, index } of list) {
      out.splice(out.indexOf(id), 1);
      out.splice(index, 0, id);
    }
    return out;
  };
  for (const want of [[1, 2, 3, 4], [4, 1, 2, 3], [2, 3, 4, 1], [3, 4, 1, 2], [4, 3, 2, 1]]) {
    assert.deepEqual(apply([1, 2, 3, 4], moves([1, 2, 3, 4], want)), want);
  }
  assert.deepEqual(moves([1, 2, 3], [1, 2, 3]), []);
  assert.deepEqual(moves([1, 2, 3], [3, 1, 2]), [{ workspace: 3, index: 0 }]);
});

test("focusing a pane makes its tab active, like the daemon does", () => {
  const m = model([workspace(1, 1, [1, 2])], [pane(1), pane(2)]);
  focusIn(m, 2);
  assert.equal(m.workspaces[0].active_tab, 1002);
  assert.equal(m.workspaces[0].tabs[1].focused_pane, 2);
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

test("dropping an item before or after another keeps every item once", () => {
  assert.deepEqual(dropAt(["a", "b", "c"], "a", 3), ["b", "c", "a"]);
  assert.deepEqual(dropAt(["a", "b", "c"], "c", 0), ["c", "a", "b"]);
  assert.deepEqual(dropAt(["a", "b", "c"], "a", 2), ["b", "a", "c"]);
  assert.deepEqual(dropAt(["a", "b", "c"], "b", 1), ["a", "b", "c"], "dropped where it was");
  assert.deepEqual(dropAt(["a", "b", "c"], "b", 2), ["a", "b", "c"], "just below itself is also where it was");
});

test("a pane that has just come to need you is announced once", () => {
  const m = model([workspace(1, 1, [1], { branch: "feat/csv" }), workspace(2, 2, [2])], [
    pane(1, needs(NOW - 100, "Allow Bash? npm test", "permission")),
    pane(2, needs(NOW - 200, "")),
  ]);
  const told = new Set<string>();
  assert.deepEqual(announcements(m, told, NOW), [
    { title: "r1 / feat/csv", body: "Allow Bash? npm test" },
    { title: "ws2", body: "Waiting for you" },
  ]);
  assert.deepEqual(announcements(m, told, NOW), [], "not a second time");
  m.panes[0] = pane(1, needs(NOW + 50, "again"));
  assert.equal(announcements(m, told, NOW + 60).length, 1, "but again when it needs you anew");
});

test("old news is not announced, such as when the window opens", () => {
  const m = model([workspace(1, 1, [1])], [pane(1, needs(NOW - MIN))]);
  assert.deepEqual(announcements(m, new Set(), NOW), []);
});

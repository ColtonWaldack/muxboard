// The dialogs for a new worktree and for approving a project file.

import { type Branches, isKnown, localName, slug } from "./branches.ts";
import { notice, show } from "./dialogs.ts";
import { h, icon } from "./dom.ts";
import type { Dir, Repo } from "./model.ts";
import { displayPath } from "./status.ts";

export type Wanted = { branch: string; base: string; start: string | null };

/** The project file as the daemon found it. */
export type ProjectFile = {
  content: string;
  trusted: boolean;
  project: {
    commands: { name: string; command: string; confirm: boolean }[];
    worktree: { setup: string | null; layout: { split: Dir; run: string | null }[] };
  };
};

const STARTS = [
  { label: "Shell", command: null },
  { label: "Claude Code", command: "claude" },
  { label: "Codex", command: "codex" },
];

const message = (error: unknown): string => (error instanceof Error ? error.message : String(error));

/** Asks what the worktree should be. `create` makes it, or returns false to go back to the dialog. */
export function askNewWorktree(repo: Repo, home: string, branches: Promise<Branches>, create: (wanted: Wanted) => Promise<boolean>): void {
  let known: Branches = { local: [], remote: [], current: null };
  let busy = false;
  const branch = h("input", {
    class: "in", id: "wt-branch", autofocus: true, autocomplete: "off", autocapitalize: "off", spellcheck: "false", "aria-describedby": "wt-help",
  });
  const help = h("p", { class: "help", id: "wt-help" });
  const base = h("select", { class: "in", id: "wt-base", disabled: true });
  const last = localStorage.getItem("start");
  const starts = STARTS.map(({ label }, i) =>
    h("input", { type: "radio", name: "start", value: i, checked: STARTS.some((s) => s.label === last) ? label === last : i === 0 }));
  const folder = h("div", { class: "path" });
  const problem = h("p", { class: "problem", role: "alert" });
  const submit = h("button", { class: "btn pri", type: "submit" });

  const draw = () => {
    const name = localName(known, branch.value.trim());
    const exists = isKnown(known, name);
    help.textContent = exists
      ? "This branch already exists. Its worktree starts from where the branch is now."
      : "Creates the branch. Type an existing name to check that one out instead.";
    base.disabled = exists || known.current === null;
    const between = repo.root.includes("\\") ? "\\" : "/";
    folder.textContent = displayPath(`${repo.root}.worktrees${between}${name ? slug(name) : ""}`, home);
    submit.disabled = busy || !name || known.current === null;
    submit.replaceChildren(busy ? "Creating…" : "Create worktree", h("kbd", {}, "↵"));
  };

  const field = (label: string, target: string | null, ...content: (Node | string)[]) =>
    h("div", { class: "f" }, h(target ? "label" : "div", { class: "label", for: target }, label), ...content);
  const form = h("form", {},
    h("h2", { id: "wt-title" }, "New worktree ", h("span", {}, `in ${repo.name}`)),
    field("Branch", "wt-branch", branch, help),
    field("Based on", "wt-base", h("div", { class: "pick" }, icon("branch"), base, icon("caret"))),
    field("Start with", null, h("div", { class: "seg", role: "radiogroup", "aria-label": "Start with" },
      ...STARTS.map(({ label }, i) => h("label", {}, starts[i], h("span", {}, label))))),
    field("Folder", null, folder),
    problem,
    h("div", { class: "btns" }, h("button", { class: "btn", type: "button", onclick: () => dialog.close() }, "Cancel"), submit));
  const dialog = h("dialog", { class: "dlg wt", "aria-labelledby": "wt-title" }, form);

  const fail = (error: unknown) => {
    // The dialog can be closed while git is still at work.
    if (!dialog.open) return notice(message(error));
    problem.textContent = message(error);
    branch.focus();
  };
  branch.addEventListener("input", () => {
    problem.textContent = "";
    draw();
  });
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    if (submit.disabled) return;
    const start = STARTS[starts.findIndex((input) => input.checked)];
    localStorage.setItem("start", start.label);
    busy = true;
    problem.textContent = "";
    draw();
    try {
      if (await create({ branch: branch.value.trim(), base: base.value, start: start.command })) dialog.close();
    } catch (error) {
      fail(error);
    }
    busy = false;
    draw();
  });
  branches.then((found) => {
    known = found;
    for (const [label, names] of [["Local", found.local], ["Remote", found.remote]] as const) {
      if (names.length > 0) base.append(h("optgroup", { label }, ...names.map((name) => h("option", { selected: name === found.current }, name))));
    }
    if (found.current === null) problem.textContent = "This repo has no commits yet, so there is nothing to start a worktree from.";
    draw();
  }, fail);
  draw();
  show(dialog);
}

/**
 * Shows everything the project file can run and asks whether to approve it. Null for Escape.
 * The keyboard starts on the button that does not approve, since Enter may still be on its way.
 */
export function askApproval(repo: string, { project }: ProjectFile, refuse: string): Promise<boolean | null> {
  const { commands, worktree } = project;
  const rows: [string, string][] = commands.map(({ name, command }) => [name, command]);
  if (worktree.setup) rows.push(["In every new worktree", worktree.setup]);
  for (const { split, run } of worktree.layout) {
    rows.push([split === "right" ? "In a pane to the right" : "In a pane below", run ?? "a shell"]);
  }
  return new Promise((resolve) => {
    let answer: boolean | null = null;
    const button = (label: string, value: boolean, props: Record<string, unknown>) =>
      h("button", { ...props, onclick: () => {
        answer = value;
        dialog.close();
      } }, label);
    const dialog = h("dialog", { class: "dlg wt", "aria-labelledby": "approve-title" },
      h("h2", { id: "approve-title" }, `Approve the commands of ${repo}?`),
      h("p", {}, "These come from the file .muxboard.json in the repo and run on your computer. If the file changes, you are asked again."),
      h("dl", { class: "runs" }, ...rows.flatMap(([name, command]) => [h("dt", {}, name), h("dd", {}, command)])),
      h("div", { class: "btns" }, button(refuse, false, { class: "btn", autofocus: true }), button("Approve", true, { class: "btn pri" })));
    dialog.addEventListener("close", () => resolve(answer));
    show(dialog);
  });
}

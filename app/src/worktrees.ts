// The dialogs for a new worktree and for approving a project file.

import { type Branches, isKnown, localName, slug, suggest } from "./branches.ts";
import { ask, notice, show } from "./dialogs.ts";
import { h, icon } from "./dom.ts";
import type { Dir, Repo } from "./model.ts";
import { displayPath } from "./status.ts";

/** `open` is whether the branch is checked out already, so that nothing new is made. */
export type Wanted = { branch: string; base: string; start: string | null; open: boolean };

/** More than anyone reads through. Another letter finds the rest. */
const MAX_SUGGESTIONS = 50;

/** The project file as the daemon found it. */
export type ProjectFile = {
  content: string;
  trusted: boolean;
  project: {
    commands: { name: string; command: string; confirm: boolean }[];
    worktree: { setup: string | null; layout: { split: Dir; run: string | null }[] };
  };
};

const message = (error: unknown): string => (error instanceof Error ? error.message : String(error));

/**
 * Asks for a branch and goes to its worktree, which is made if there is none. While typing, the
 * branches that fit are listed: Tab takes one over, Enter goes there. A new name is asked about.
 * `create` does it, or returns false to go back to the dialog.
 */
export function askNewWorktree(
  repo: Repo, home: string, agents: { name: string; command: string }[], branches: Promise<Branches>,
  create: (wanted: Wanted) => Promise<boolean>,
): void {
  const choices = [{ name: "Shell", command: null }, ...agents];
  let known: Branches = { local: [], remote: [], open: [], current: null };
  let busy = false;
  const branch = h("input", {
    class: "in", id: "wt-branch", autofocus: true, autocomplete: "off", autocapitalize: "off", spellcheck: "false", "aria-describedby": "wt-help",
    role: "combobox", "aria-controls": "wt-list", "aria-expanded": "false",
  });
  const list = h("div", { class: "pl fits", id: "wt-list", role: "listbox", "aria-label": "Branches", hidden: true });
  let fits: ReturnType<typeof suggest> = [];
  let at = 0;
  /** Whether the arrows chose the one that is marked. Otherwise Enter is about what was typed. */
  let chosen = false;
  const help = h("p", { class: "help", id: "wt-help" });
  const base = h("select", { class: "in", id: "wt-base", disabled: true });
  const last = localStorage.getItem("start");
  const starts = choices.map(({ name }, i) =>
    h("input", { type: "radio", name: "start", value: i, checked: choices.some((choice) => choice.name === last) ? name === last : i === 0 }));
  const folder = h("div", { class: "path" });
  const problem = h("p", { class: "problem", role: "alert" });
  const submit = h("button", { class: "btn pri", type: "submit" });

  const draw = () => {
    const name = localName(known, branch.value.trim());
    const exists = isKnown(known, name);
    const open = known.open.includes(name);
    help.textContent = open
      ? "This branch already has a worktree. You go there."
      : exists
        ? "This branch already exists. Its worktree starts from where the branch is now."
        : name
          ? "A new branch. You are asked before it is created."
          : "Type part of a branch to find it, or a new name.";
    base.disabled = exists || known.current === null;
    const between = repo.root.includes("\\") ? "\\" : "/";
    folder.textContent = displayPath(`${repo.root}.worktrees${between}${name ? slug(name) : ""}`, home);
    submit.disabled = busy || !name || known.current === null;
    submit.replaceChildren(busy ? (open ? "Opening…" : "Creating…") : open ? "Go to worktree" : "Create worktree", h("kbd", {}, "↵"));
  };

  const mark = (index: number) => {
    at = index;
    list.replaceChildren(...fits.map(({ title, note }, i) =>
      h("div", {
        class: i === at ? "pi on" : "pi", id: `wt-fit-${i}`, role: "option", "aria-selected": String(i === at),
        onpointerdown: (event: Event) => event.preventDefault(), // The keyboard stays in the field.
        onclick: () => take(i),
      }, h("span", {}, title), note && h("small", {}, note), i === at && h("kbd", {}, "Tab"))));
    list.children[at]?.scrollIntoView({ block: "nearest" });
    if (list.hidden) branch.removeAttribute("aria-activedescendant");
    else branch.setAttribute("aria-activedescendant", `wt-fit-${at}`);
  };
  const offer = (on: boolean) => {
    fits = on ? suggest(known, branch.value.trim()).slice(0, MAX_SUGGESTIONS) : [];
    // A name that is complete needs no suggestion of itself.
    list.hidden = fits.length === 0 || (fits.length === 1 && fits[0].title === branch.value.trim());
    branch.setAttribute("aria-expanded", String(!list.hidden));
    chosen = false;
    mark(0);
  };
  const take = (index: number) => {
    branch.value = fits[index].title;
    problem.textContent = "";
    offer(false);
    draw();
  };

  const field = (label: string, target: string | null, ...content: (Node | string)[]) =>
    h("div", { class: "f" }, h(target ? "label" : "div", { class: "label", for: target }, label), ...content);
  const form = h("form", {},
    h("h2", { id: "wt-title" }, "New worktree ", h("span", {}, `in ${repo.name}`)),
    field("Branch", "wt-branch", h("div", { class: "find-branch" }, branch, list), help),
    field("Based on", "wt-base", h("div", { class: "pick" }, icon("branch"), base, icon("caret"))),
    field("Start with", null, h("div", { class: "seg", role: "radiogroup", "aria-label": "Start with" },
      ...choices.map(({ name }, i) => h("label", {}, starts[i], h("span", {}, name))))),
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
    offer(branch.value.trim() !== "");
    draw();
  });
  branch.addEventListener("blur", () => offer(false));
  branch.addEventListener("keydown", (event) => {
    if (event.isComposing) return;
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (step && list.hidden) offer(true);
    else if (step) {
      mark((at + step + fits.length) % fits.length);
      chosen = true;
    } else if (list.hidden) return;
    else if (event.key === "Tab" && !event.shiftKey) take(at);
    else if (event.key === "Escape") offer(false);
    else {
      if (event.key === "Enter" && chosen) take(at); // And on to going there.
      return;
    }
    event.preventDefault();
  });
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    if (submit.disabled) return;
    const name = localName(known, branch.value.trim());
    if (!isKnown(known, name)) {
      const [close] = suggest(known, name);
      offer(false);
      const instead = close ? ` To go to ${close.title} instead, cancel and press Tab while it is marked.` : "";
      const sure = await ask(`Create a new branch named ${name}?`, `It starts from ${base.value}.${instead}`,
        [{ value: "cancel", label: "Cancel" }, { value: "create", label: "Create branch" }]);
      if (sure !== "create") {
        branch.focus();
        return offer(true);
      }
    }
    offer(false);
    const start = choices[starts.findIndex((input) => input.checked)];
    localStorage.setItem("start", start.name);
    busy = true;
    problem.textContent = "";
    draw();
    try {
      if (await create({ branch: name, base: base.value, start: start.command, open: known.open.includes(name) })) dialog.close();
    } catch (error) {
      fail(error);
    }
    busy = false;
    draw();
  });
  branches.then((found) => {
    known = { ...found, open: found.open ?? [] }; // A background process from before 0.2 does not say.
    for (const [label, names] of [["Local", found.local], ["Remote", found.remote]] as const) {
      if (names.length > 0) base.append(h("optgroup", { label }, ...names.map((name) => h("option", { selected: name === found.current }, name))));
    }
    if (found.current === null) problem.textContent = "This repo has no commits yet, so there is nothing to start a worktree from.";
    if (branch.value.trim()) offer(true);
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
    show(dialog);
    dialog.addEventListener("close", () => resolve(answer)); // After "show", as in "ask".
  });
}

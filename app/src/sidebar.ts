// The list of workspaces, grouped by repo, and the "needs you" footer.

import { h, icon } from "./dom.ts";
import type { Id, Model, Repo } from "./model.ts";
import { dropAt, groups, needCount, type Row, rowOf } from "./status.ts";

export type SidebarHooks = {
  select(workspace: Id): void;
  close(workspace: Id): void;
  /** The order of all workspaces the user dragged them into. */
  reorder(want: Id[]): void;
  openFolder(): void;
  newWorktree(repo: Repo): void;
  jump(): void;
};

const SPIN_MS = 1200;
/** A press that moves further than this is a drag, not a click. */
const DRAG_PX = 4;

export class Sidebar {
  readonly el: HTMLElement;
  readonly #hooks: SidebarHooks;
  readonly #list = h("div", { class: "list" });
  readonly #drop = h("div", { class: "drop", hidden: true });
  readonly #count = h("button", { class: "n", tabindex: -1 });
  readonly #foot: HTMLElement;
  #drawn = "";
  #dragging = false;

  constructor(hooks: SidebarHooks, jumpKey: string | null) {
    this.#hooks = hooks;
    this.#count.addEventListener("click", () => hooks.jump());
    this.#foot = h("div", { class: "foot", hidden: true }, this.#count, jumpKey && h("kbd", {}, jumpKey));
    this.el = h("aside", { class: "side", "aria-label": "Workspaces" },
      h("div", { class: "lights", "data-tauri-drag-region": true }), this.#list, this.#foot);
    this.#list.addEventListener("pointerdown", (event) => this.#press(event));
    this.#list.addEventListener("keydown", (event) => {
      const row = event.target instanceof HTMLElement ? event.target.dataset.ws : undefined;
      if (row && (event.key === "Enter" || event.key === " ")) {
        event.preventDefault();
        hooks.select(Number(row));
      }
    });
  }

  render(model: Model, selected: Id | null, now: number): void {
    if (this.#dragging) return;
    const drawn = groups(model).map(({ repo, workspaces }) => ({
      repo,
      // A plain folder has one workspace of the same name, so a heading would only repeat it.
      heading: workspaces.length > 1 || workspaces[0].branch ? repo.name : null,
      rows: workspaces.map((w) => ({ id: w.id, on: w.id === selected, ...rowOf(model, w, now) })),
    }));
    const signature = JSON.stringify(drawn);
    if (signature === this.#drawn) return;
    this.#drawn = signature;

    const focused = document.activeElement instanceof HTMLElement ? document.activeElement.dataset.ws : undefined;
    this.#list.replaceChildren(
      ...drawn.map((group) =>
        h("div", { class: "group", "data-repo": group.repo.id },
          group.heading && h("div", { class: "repo" }, h("span", {}, group.heading), group.repo.git &&
            h("button", { title: "New worktree", "aria-label": `New worktree in ${group.repo.name}`, tabindex: -1,
              onclick: () => this.#hooks.newWorktree(group.repo) }, icon("plus"))),
          ...group.rows.map((row) => this.#row(row.id, row.on, row)))),
      h("button", { class: "open", tabindex: -1, onclick: () => this.#hooks.openFolder() }, icon("folder"), "Open folder"),
      this.#drop,
    );
    if (focused) this.#list.querySelector<HTMLElement>(`[data-ws="${focused}"]`)?.focus();

    const count = needCount(model);
    this.#foot.hidden = count === 0;
    this.#count.replaceChildren(h("span", { class: "dot" }), count === 1 ? "1 needs you" : `${count} need you`);
  }

  #row(id: Id, on: boolean, row: Row): HTMLElement {
    // The spinner's phase comes from the clock, so rebuilding the row does not make it jump.
    const spinner = () => h("span", { class: "spin", style: `animation-delay:-${Date.now() % SPIN_MS}ms` });
    return h("div", {
      class: `ws ${row.state}${on ? " on" : ""}`, role: "button", tabindex: 0,
      "aria-current": on ? "true" : null, "data-ws": id,
    },
      h("div", { class: "l1" },
        h("span", { class: "name" }, row.name),
        row.wait && h("span", { class: "wait" }, row.wait),
        row.state === "needs" && h("span", { class: "dot", title: "Needs you" }),
        row.state === "working" && spinner(),
        h("button", { class: "close", title: "Close workspace", "aria-label": `Close ${row.name}`, tabindex: -1,
          onclick: () => this.#hooks.close(id) }, icon("x"))),
      h("div", { class: "l2" }, row.text),
      row.chips.length > 0 && h("div", { class: "l3" }, ...row.chips.map((chip) => h("span", { class: "chip" }, chip))));
  }

  // Clicks and drags are followed with pointer events rather than HTML drag and drop, which
  // the Windows webview gives up so that files dropped on a terminal can report their path.
  #press(down: PointerEvent): void {
    const target = down.target instanceof Element ? down.target : null;
    if (down.button !== 0 || !target || target.closest("button")) return;
    const row = target.closest<HTMLElement>(".ws");
    const group = target.closest<HTMLElement>(".group");
    if (!group) return;
    down.preventDefault(); // Keep the keyboard focus in the terminal.

    // A row moves within its repo. A heading, or a row on its own, moves the whole group.
    const moving = row && group.querySelectorAll(".ws").length > 1 ? row : group;
    const siblings = [...(moving === group ? this.#list : group).querySelectorAll<HTMLElement>(moving === group ? ".group" : ".ws")];
    let at = -1;

    const move = (event: PointerEvent) => {
      if (!this.#dragging && Math.abs(event.clientY - down.clientY) < DRAG_PX) return;
      this.#dragging = true;
      moving.classList.add("moving");
      const boxes = siblings.map((el) => el.getBoundingClientRect());
      at = boxes.filter((box) => box.top + box.height / 2 < event.clientY).length;
      const top = at < boxes.length ? boxes[at].top : boxes[boxes.length - 1].bottom;
      this.#drop.style.top = `${top - this.#list.getBoundingClientRect().top + this.#list.scrollTop - 1}px`;
      this.#drop.hidden = false;
    };
    const stop = (event: PointerEvent) => {
      removeEventListener("pointermove", move);
      removeEventListener("pointerup", stop);
      removeEventListener("pointercancel", stop);
      const dragged = this.#dragging;
      this.#dragging = false;
      this.#drop.hidden = true;
      moving.classList.remove("moving");
      if (event.type === "pointercancel") return;
      if (!dragged) {
        if (row) this.#hooks.select(Number(row.dataset.ws));
        return;
      }
      const order = dropAt(siblings, moving, at);
      const ids = (el: Element) => [...el.querySelectorAll<HTMLElement>(".ws")].map((ws) => Number(ws.dataset.ws));
      const all = [...this.#list.querySelectorAll<HTMLElement>(".group")];
      this.#hooks.reorder(moving === group
        ? order.flatMap(ids)
        : all.flatMap((g) => (g === group ? order.map((ws) => Number(ws.dataset.ws)) : ids(g))));
    };
    addEventListener("pointermove", move);
    addEventListener("pointerup", stop);
    addEventListener("pointercancel", stop);
  }
}

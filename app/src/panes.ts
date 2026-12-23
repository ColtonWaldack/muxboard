// The active tab's panes, laid out from its split tree, with draggable dividers between them.

import { h, icon } from "./dom.ts";
import { clampRatio, layout, type Rect, type SplitRect } from "./layout.ts";
import type { Dir, Id, Model, Pane, Tab } from "./model.ts";
import { commandName, displayPath, isAgent, programName, waitText } from "./status.ts";
import { TermView } from "./term.ts";

export type PaneHooks = {
  focused(pane: Id): void;
  split(pane: Id, dir: Dir): void;
  close(pane: Id): void;
  setRatio(tab: Id, path: number[], ratio: number): void;
};

type View = {
  el: HTMLElement;
  term: TermView;
  dot: HTMLElement;
  program: HTMLElement;
  cwd: HTMLElement;
  note: HTMLElement;
  exit: HTMLElement;
};

const percent = (n: number): string => `${n * 100}%`;

function place(el: HTMLElement, rect: Rect): void {
  el.style.left = percent(rect.x);
  el.style.top = percent(rect.y);
  el.style.width = percent(rect.w);
  el.style.height = percent(rect.h);
}

export class Panes {
  readonly el = h("div", { class: "grid" });
  readonly #hooks: PaneHooks;
  readonly #views = new Map<Id, View>();
  readonly #dividers = h("div", { class: "dividers" });

  constructor(hooks: PaneHooks) {
    this.#hooks = hooks;
    this.el.append(this.#dividers);
  }

  render(model: Model, tab: Tab | null, home: string, now: number): void {
    const { panes, splits } = tab ? layout(tab.layout) : { panes: [], splits: [] };
    const onScreen = new Set(panes.map((p) => p.pane));
    const known = new Map(model.panes.map((pane) => [pane.id, pane]));

    for (const [id, view] of this.#views) {
      if (!known.has(id)) {
        view.term.dispose();
        view.el.remove();
        this.#views.delete(id);
      } else if (!onScreen.has(id)) {
        view.term.hide();
        view.el.remove();
      }
    }

    for (const rect of panes) {
      const pane = known.get(rect.pane);
      if (!pane) continue;
      const view = this.#view(pane.id);
      place(view.el, rect);
      view.el.classList.toggle("left-edge", rect.x > 0);
      view.el.classList.toggle("top-edge", rect.y > 0);
      this.#describe(view, pane, pane.id === tab?.focused_pane, home, now);
      if (!view.el.isConnected) this.el.insertBefore(view.el, this.#dividers);
      view.term.show();
    }

    this.#dividers.replaceChildren(...(tab ? splits.map((split) => this.#divider(tab.id, split)) : []));
  }

  output(pane: Id, data: Uint8Array, replay: boolean): void {
    this.#views.get(pane)?.term.write(data, replay);
  }

  focusTerm(pane: Id): void {
    this.#views.get(pane)?.term.focus();
  }

  term(pane: Id): TermView | undefined {
    return this.#views.get(pane)?.term;
  }

  #view(id: Id): View {
    const existing = this.#views.get(id);
    if (existing) return existing;
    const term = new TermView(id, () => this.#hooks.focused(id));
    const dot = h("span", { class: "dot" });
    const program = h("span", { class: "proc" });
    const cwd = h("bdi");
    const note = h("span", { class: "note" });
    const exit = h("div", { class: "exit", hidden: true });
    const button = (label: string, name: "split-h" | "split-v" | "x", run: () => void) =>
      h("button", { title: label, "aria-label": label, tabindex: -1, onclick: run }, icon(name));
    const header = h("header", { class: "ph" }, dot, program, h("span", { class: "cwd" }, cwd), note,
      h("span", { class: "acts" },
        button("Split right", "split-h", () => this.#hooks.split(id, "right")),
        button("Split down", "split-v", () => this.#hooks.split(id, "down")),
        button("Close pane", "x", () => this.#hooks.close(id))));
    const el = h("section", { class: "pane", "data-pane": id }, header, h("div", { class: "tb" }, term.host), exit);
    // The header does not take focus by itself, but clicking it means this pane.
    header.addEventListener("mousedown", (event) => {
      event.preventDefault();
      term.focus();
    });
    const view = { el, term, dot, program, cwd, note, exit };
    this.#views.set(id, view);
    return view;
  }

  #describe(view: View, pane: Pane, focused: boolean, home: string, now: number): void {
    const needs = pane.state === "needs";
    view.el.classList.toggle("focus", focused);
    view.el.classList.toggle("need", needs);
    view.dot.hidden = !needs;
    // With several agents side by side, only their titles tell them apart.
    view.program.textContent = isAgent(pane) ? (pane.title ?? commandName(pane.running!)) : programName(pane);
    view.cwd.textContent = displayPath(pane.cwd, home);
    view.note.hidden = !needs;
    if (pane.state === "needs") {
      view.note.textContent = `${pane.kind === "permission" ? "Needs permission" : "Waiting for you"} · ${waitText(now - pane.since)}`;
    }
    view.term.exited = pane.exit_code !== null;
    view.term.agent = isAgent(pane);
    view.exit.hidden = pane.exit_code === null;
    view.exit.textContent = `${pane.exit_code === -1 ? "Did not start" : `Exited with code ${pane.exit_code}`}. Press Enter to restart.`;
  }

  #divider(tab: Id, split: SplitRect): HTMLElement {
    const right = split.dir === "right";
    const el = h("div", { class: `divider ${split.dir}`, role: "separator", "aria-orientation": right ? "vertical" : "horizontal" });
    place(el, right
      ? { x: split.x + split.w * split.ratio, y: split.y, w: 0, h: split.h }
      : { x: split.x, y: split.y + split.h * split.ratio, w: split.w, h: 0 });
    el.style.removeProperty(right ? "width" : "height");
    el.addEventListener("pointerdown", (down) => {
      if (down.button !== 0) return;
      down.preventDefault();
      const area = this.el.getBoundingClientRect();
      document.documentElement.dataset.dragging = split.dir;
      const move = (event: PointerEvent) => {
        const at = right ? (event.clientX - area.left) / area.width : (event.clientY - area.top) / area.height;
        this.#hooks.setRatio(tab, split.path, clampRatio(right ? (at - split.x) / split.w : (at - split.y) / split.h));
      };
      const stop = () => {
        delete document.documentElement.dataset.dragging;
        removeEventListener("pointermove", move);
        removeEventListener("pointerup", stop);
        removeEventListener("pointercancel", stop);
      };
      addEventListener("pointermove", move);
      addEventListener("pointerup", stop);
      addEventListener("pointercancel", stop);
    });
    return el;
  }
}

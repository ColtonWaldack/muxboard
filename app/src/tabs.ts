// The strip of tabs above the panes. It is shown only when a workspace has two or more.

import { h, icon } from "./dom.ts";
import type { Id, Model, Tab, Workspace } from "./model.ts";
import { leaves } from "./status.ts";

export type TabHooks = {
  select(tab: Tab): void;
  add(): void;
  close(tab: Id): void;
  rename(tab: Id, name: string): void;
};

export class Tabs {
  readonly el = h("div", { class: "tabs", role: "tablist", hidden: true });
  readonly #hooks: TabHooks;
  #drawn = "";
  #renaming = false;

  constructor(hooks: TabHooks) {
    this.#hooks = hooks;
  }

  render(model: Model, workspace: Workspace | null): void {
    if (this.#renaming) return;
    const tabs = workspace?.tabs ?? [];
    const needing = new Set(model.panes.filter((pane) => pane.state === "needs").map((pane) => pane.id));
    const shown = tabs.map((tab) => ({
      id: tab.id,
      name: tab.name,
      on: tab.id === workspace?.active_tab,
      needs: leaves(tab.layout).some((pane) => needing.has(pane)),
    }));
    // Rebuilding while nothing changed could swallow a click that is half done.
    const signature = JSON.stringify(shown);
    if (signature === this.#drawn) return;
    this.#drawn = signature;
    this.el.hidden = tabs.length < 2;
    this.el.replaceChildren(
      ...shown.map(({ id, name, on, needs }) =>
        h("div", { class: on ? "tab on" : "tab", role: "tab", "aria-selected": String(on), "data-tab": id,
          onmousedown: (event: MouseEvent) => this.#press(event, id, workspace!),
          ondblclick: () => this.rename(id) },
          needs && h("span", { class: "dot" }),
          h("span", { class: "tab-name" }, name),
          h("button", { title: "Close tab", "aria-label": `Close tab ${name}`, tabindex: -1, onclick: () => this.#hooks.close(id) }, icon("x")))),
      h("button", { class: "add", title: "New tab", "aria-label": "New tab", tabindex: -1, onclick: () => this.#hooks.add() }, icon("plus")),
    );
  }

  /** Turns the tab's name into a text field. Enter keeps the new name, Escape the old one. */
  rename(id: Id): void {
    const name = this.el.querySelector(`[data-tab="${id}"] .tab-name`);
    if (!name || this.#renaming) return;
    this.#renaming = true;
    const before = name.textContent ?? "";
    const input = h("input", { class: "rename", value: before, "aria-label": "Tab name", maxlength: 40 });
    const finish = (keep: boolean) => {
      if (!this.#renaming) return;
      this.#renaming = false;
      const after = input.value.trim();
      name.textContent = keep && after ? after : before;
      input.replaceWith(name);
      if (keep && after && after !== before) this.#hooks.rename(id, after);
    };
    input.addEventListener("keydown", (event) => {
      event.stopPropagation();
      if (event.key === "Enter") finish(true);
      if (event.key === "Escape") finish(false);
    });
    input.addEventListener("blur", () => finish(true));
    name.replaceWith(input);
    input.focus();
    input.select();
  }

  #press(event: MouseEvent, id: Id, workspace: Workspace): void {
    if (event.target instanceof Element && event.target.closest("button, input")) return;
    event.preventDefault(); // Keep the keyboard focus in the terminal.
    if (event.button === 1) this.#hooks.close(id);
    const tab = workspace.tabs.find((t) => t.id === id);
    if (event.button === 0 && tab) this.#hooks.select(tab);
  }
}

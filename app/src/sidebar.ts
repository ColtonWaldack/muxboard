// The sidebar: folders with the tabs in them, and below them who needs you and the settings.

import { h, icon } from "./dom.ts";
import type { Id, Model } from "./model.ts";
import { closest, needCount, type Row, rowOf, sections, type Slot } from "./status.ts";

export type SidebarHooks = {
  select(tab: Id): void;
  closeTab(tab: Id): void;
  /** With an empty name the tab goes by its session again. */
  renameTab(tab: Id, name: string): void;
  /** `index` counts the folder's tabs without the one that moves. */
  moveTab(tab: Id, folder: Id | null, index: number): void;
  tabMenu(tab: Id, x: number, y: number): void;
  collapse(folder: Id, collapsed: boolean): void;
  renameFolder(folder: Id, name: string): void;
  moveFolder(folder: Id, index: number): void;
  folderMenu(folder: Id, x: number, y: number): void;
  newTab(folder: Id): void;
  newWorktree(folder: Id): void;
  newFolder(): void;
  openProject(): void;
  jump(): void;
  /** The key that jumps, if there is one. */
  jumpKey(): string | undefined;
  settings(): void;
  /** Renaming is over, so the keyboard can go back to the terminal. */
  renamed(): void;
};

/** The spinner takes eight steps for a turn. */
const STEP_MS = 150;
const still = matchMedia("(prefers-reduced-motion: reduce)");
/** Comes from the clock, so that rebuilding a row does not make its spinner jump. */
const angle = (): string => `rotate(${still.matches ? 0 : (Math.floor(Date.now() / STEP_MS) % 8) * 45}deg)`;
/** A press that moves further than this is a drag, not a click. */
const DRAG_PX = 4;
/** A second click on the same thing within this time renames it. */
const DOUBLE_MS = 400;

type Heading = { id: Id; name: string; collapsed: boolean; repo: boolean };

const element = (target: EventTarget | null): Element | null => (target instanceof Element ? target : null);

export class Sidebar {
  readonly el: HTMLElement;
  readonly #hooks: SidebarHooks;
  readonly #list = h("div", { class: "list" });
  readonly #drop = h("div", { class: "drop", hidden: true });
  readonly #count = h("button", { class: "n", tabindex: -1 });
  readonly #jumpKey = h("kbd");
  #drawn = "";
  #dragging = false;
  #renaming = false;
  #turning = 0;
  // The browser does not see a double click here, because the first one redraws the list.
  #clicked = { what: "", at: 0 };
  /** A folder to name as soon as it shows up. */
  #unnamed: Id | null = null;

  constructor(hooks: SidebarHooks) {
    this.#hooks = hooks;
    this.#count.addEventListener("click", () => hooks.jump());
    const settings = h("button", { class: "settings", title: "Settings", "aria-label": "Settings", tabindex: -1, onclick: () => hooks.settings() }, icon("gear"));
    this.el = h("aside", { class: "side", "aria-label": "Tabs" },
      h("div", { class: "lights", "data-tauri-drag-region": true }), this.#list, h("div", { class: "foot" }, this.#count, this.#jumpKey, settings));
    this.#list.addEventListener("pointerdown", (event) => this.#press(event));
    this.#list.addEventListener("contextmenu", (event) => {
      const tab = element(event.target)?.closest<HTMLElement>(".ws");
      const folder = element(event.target)?.closest<HTMLElement>(".folder");
      const at = tab ?? folder;
      if (!at) return;
      // From the keyboard it has no place, so it opens under what it is about.
      const box = at.getBoundingClientRect();
      const [x, y] = event.clientX || event.clientY ? [event.clientX, event.clientY] : [box.left + 24, box.bottom];
      if (tab) hooks.tabMenu(Number(tab.dataset.tab), x, y);
      else hooks.folderMenu(Number(at.dataset.id), x, y);
    });
    this.#list.addEventListener("keydown", (event) => {
      if (!(event.target instanceof HTMLElement) || !event.target.matches(".ws, .folder")) return;
      const { tab, id } = event.target.dataset;
      if (event.key === "F2") this.#renameAt(event.target);
      else if (event.key !== "Enter" && event.key !== " ") return;
      else if (tab) hooks.select(Number(tab));
      else hooks.collapse(Number(id), event.target.getAttribute("aria-expanded") === "true");
      event.preventDefault();
    });
  }

  render(model: Model, selected: Id | null, now: number): void {
    if (this.#dragging || this.#renaming) return;
    const drawn = sections(model).map(({ folder, tabs }) => ({
      folder: folder && { id: folder.id, name: folder.name, collapsed: folder.collapsed, repo: folder.root !== null },
      rows: tabs.map((place) => ({ id: place.tab.id, on: place.tab.id === selected, ...rowOf(model, place, now) })),
    }));
    const signature = JSON.stringify(drawn);
    if (signature !== this.#drawn) {
      this.#drawn = signature;
      const focused = document.activeElement instanceof HTMLElement ? document.activeElement.dataset : {};
      this.#list.replaceChildren(
        ...drawn.map(({ folder, rows }) =>
          h("div", { class: folder ? "group" : "group loose", "data-folder": folder?.id ?? "", "data-count": rows.length },
            folder && this.#heading(folder, rows),
            ...(folder?.collapsed ? [] : rows.map((row) => this.#row(row.id, row.on, row))),
            folder && !folder.collapsed && rows.length === 0 && h("div", { class: "none" }, "No tabs yet"))),
        h("button", { class: "open", tabindex: -1, "data-do": "folder", onclick: () => this.#hooks.newFolder() }, icon("folder"), "New folder"),
        h("button", { class: "open", tabindex: -1, "data-do": "project", onclick: () => this.#hooks.openProject() }, icon("plus"), "Open project"),
        this.#drop,
      );
      const again = focused.tab ? `.ws[data-tab="${focused.tab}"]` : focused.id && `.folder[data-id="${focused.id}"]`;
      if (again) this.#list.querySelector<HTMLElement>(again)?.focus();

      // A CSS animation costs half as much again, even in steps, for as long as an agent works.
      clearInterval(this.#turning);
      const spinners = this.#list.querySelectorAll<HTMLElement>(".spin");
      if (spinners.length > 0) this.#turning = window.setInterval(() => spinners.forEach((one) => { one.style.transform = angle(); }), STEP_MS);
    }
    const count = needCount(model);
    const key = this.#hooks.jumpKey();
    this.#count.hidden = count === 0;
    this.#jumpKey.hidden = count === 0 || !key;
    this.#count.replaceChildren(h("span", { class: "dot" }), count === 1 ? "1 needs you" : `${count} need you`);
    this.#jumpKey.textContent = key ?? "";
    if (this.#unnamed !== null && this.#list.querySelector(`.folder[data-id="${this.#unnamed}"]`)) {
      const folder = this.#unnamed;
      this.#unnamed = null;
      this.renameFolder(folder);
    }
  }

  #heading({ id, name, collapsed, repo }: Heading, rows: (Row & { on: boolean })[]): HTMLElement {
    const tool = (label: string, symbol: "dots" | "branch" | "plus", run: (event: MouseEvent) => void) =>
      h("button", { title: label, "aria-label": `${label} in ${name}`, tabindex: -1, "data-tool": symbol, onclick: run }, icon(symbol));
    // What a collapsed folder hides must still be able to call for you.
    const hidden = collapsed ? rows : [];
    const needs = hidden.some((row) => row.state === "needs");
    return h("div", {
      class: `folder${collapsed ? " collapsed" : ""}${hidden.some((row) => row.on) ? " on" : ""}`,
      role: "button", tabindex: 0, "aria-expanded": String(!collapsed), "data-id": id,
    },
      icon("caret"), h("span", { class: "name" }, name),
      h("span", { class: "sum" },
        needs && h("span", { class: "dot", title: "Needs you" }),
        !needs && hidden.some((row) => row.state === "working") && this.#spinner(),
        collapsed && String(rows.length)),
      h("span", { class: "tools" },
        tool("More", "dots", (event) => this.#hooks.folderMenu(id, event.clientX, event.clientY)),
        repo && tool("New worktree", "branch", () => this.#hooks.newWorktree(id)),
        tool("New tab", "plus", () => this.#hooks.newTab(id))));
  }

  #spinner = (): HTMLElement => h("span", { class: "spin", style: `transform:${angle()}` });

  #row(id: Id, on: boolean, row: Row): HTMLElement {
    return h("div", {
      class: `ws ${row.state}${on ? " on" : ""}`, role: "button", tabindex: 0,
      "aria-current": on ? "true" : null, "data-tab": id,
    },
      h("div", { class: "l1" },
        h("span", { class: "name", title: row.name }, row.name),
        row.wait && h("span", { class: "wait" }, row.wait),
        row.state === "needs" && h("span", { class: "dot", title: "Needs you" }),
        row.state === "working" && this.#spinner(),
        h("button", { class: "close", title: "Close tab", "aria-label": `Close ${row.name}`, tabindex: -1,
          onclick: () => this.#hooks.closeTab(id) }, icon("x"))),
      h("div", { class: "l2" }, row.text),
      row.chips.length > 0 && h("div", { class: "l3" }, ...row.chips.map((chip) => h("span", { class: "chip" }, chip))));
  }

  // ---------- names ----------

  renameTab(id: Id): void {
    // Clearing the name is how a tab goes back to following its agent's session.
    this.#rename(`.ws[data-tab="${id}"] .name`, "Tab name", (name) => this.#hooks.renameTab(id, name));
  }

  renameFolder(id: Id): void {
    this.#rename(`.folder[data-id="${id}"] .name`, "Folder name", (name) => name && this.#hooks.renameFolder(id, name));
  }

  /** Lets the user name a folder that was only just made, once the next model has it. */
  nameNew(folder: Id): void {
    this.#unnamed = folder;
  }

  #renameAt(target: EventTarget | null): void {
    const tab = element(target)?.closest<HTMLElement>(".ws")?.dataset.tab;
    const folder = element(target)?.closest<HTMLElement>(".folder")?.dataset.id;
    if (tab) this.renameTab(Number(tab));
    else if (folder) this.renameFolder(Number(folder));
  }

  /** Turns a name into a text field. Enter keeps what was typed, Escape does not. */
  #rename(selector: string, label: string, keep: (name: string) => void): void {
    const name = this.#list.querySelector<HTMLElement>(selector);
    if (!name || this.#renaming) return;
    this.#renaming = true;
    name.scrollIntoView({ block: "nearest" });
    const before = name.textContent ?? "";
    const input = h("input", { class: "rename", value: before, "aria-label": label, maxlength: 80, spellcheck: "false" });
    const finish = (kept: boolean) => {
      if (!this.#renaming) return;
      this.#renaming = false;
      this.#drawn = ""; // Whatever changed meanwhile was not drawn.
      const after = input.value.trim();
      input.replaceWith(name);
      if (kept && after !== before) keep(after);
      this.#hooks.renamed();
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

  // ---------- clicks and drags ----------

  // Followed with pointer events rather than HTML drag and drop, which the Windows webview gives
  // up so that files dropped on a terminal can report their path.
  // The list does not scroll while something is dragged.
  #press(down: PointerEvent): void {
    const target = element(down.target);
    if (down.button !== 0 || !target || target.closest("button, input")) return;
    const row = target.closest<HTMLElement>(".ws");
    const folder = target.closest<HTMLElement>(".folder");
    const moving = row ?? folder?.closest<HTMLElement>(".group");
    if (!moving) return;
    down.preventDefault(); // Keep the keyboard focus in the terminal.
    const id = Number(row?.dataset.tab ?? folder?.dataset.id);
    const slots = row ? this.#slotsForTab(row) : this.#slotsForFolder(moving);
    let at: Slot | undefined;

    const move = (event: PointerEvent) => {
      if (!this.#dragging && Math.abs(event.clientY - down.clientY) < DRAG_PX) return;
      this.#dragging = true;
      moving.classList.add("moving");
      at = closest(slots, event.clientY);
      if (!at) return;
      // A folder that shows no tabs is itself the target.
      const group = row && at.folder !== null ? this.#list.querySelector(`.group[data-folder="${at.folder}"]`) : null;
      const into = group && !group.querySelector(".ws") ? group.querySelector(".folder") : null;
      this.#list.querySelector(".into")?.classList.remove("into");
      into?.classList.add("into");
      this.#drop.hidden = into !== null;
      this.#drop.classList.toggle("nested", row !== null && at.folder !== null);
      this.#drop.style.top = `${at.y - this.#list.getBoundingClientRect().top + this.#list.scrollTop - 1}px`;
    };
    const stop = (event: PointerEvent) => {
      removeEventListener("pointermove", move);
      removeEventListener("pointerup", stop);
      removeEventListener("pointercancel", stop);
      const dragged = this.#dragging;
      this.#dragging = false;
      this.#drop.hidden = true;
      moving.classList.remove("moving");
      this.#list.querySelector(".into")?.classList.remove("into");
      if (event.type === "pointercancel") return;
      if (dragged && at) {
        if (row) this.#hooks.moveTab(id, at.folder, at.index);
        else this.#hooks.moveFolder(id, at.index);
      } else if (!dragged) {
        // A second click also undoes what the first did to a folder.
        if (row) this.#hooks.select(id);
        else this.#hooks.collapse(id, folder!.getAttribute("aria-expanded") === "true");
        const what = `${row ? "tab" : "folder"} ${id}`;
        const second = this.#clicked.what === what && event.timeStamp - this.#clicked.at < DOUBLE_MS;
        this.#clicked = second ? { what: "", at: 0 } : { what, at: event.timeStamp };
        if (second && row) this.renameTab(id);
        else if (second) this.renameFolder(id);
      }
    };
    addEventListener("pointermove", move);
    addEventListener("pointerup", stop);
    addEventListener("pointercancel", stop);
  }

  /** Every gap between tabs. Their indexes count without the tab that moves. */
  #slotsForTab(moving: HTMLElement): Slot[] {
    return [...this.#list.querySelectorAll<HTMLElement>(".group")].flatMap((group) => {
      const folder = group.dataset.folder ? Number(group.dataset.folder) : null;
      const rows = [...group.querySelectorAll<HTMLElement>(".ws")];
      if (rows.length === 0) {
        const box = (group.querySelector(".folder") ?? group).getBoundingClientRect();
        return [{ y: box.top + box.height / 2, folder, index: Number(group.dataset.count) }];
      }
      const own = rows.indexOf(moving);
      const boxes = rows.map((row) => row.getBoundingClientRect());
      const gaps = [...boxes.map((box) => box.top), boxes[boxes.length - 1].bottom];
      return gaps.map((y, gap) => ({ y, folder, index: own >= 0 && gap > own ? gap - 1 : gap }));
    });
  }

  #slotsForFolder(moving: HTMLElement): Slot[] {
    const groups = [...this.#list.querySelectorAll<HTMLElement>(".group:not(.loose)")];
    const own = groups.indexOf(moving);
    const boxes = groups.map((group) => group.getBoundingClientRect());
    const gaps = [...boxes.map((box) => box.top), boxes[boxes.length - 1].bottom];
    return gaps.map((y, gap) => ({ y, folder: null, index: gap > own ? gap - 1 : gap }));
  }
}

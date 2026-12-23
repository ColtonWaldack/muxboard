// The command palette: type to filter, arrows to move, Enter to run.

import { show } from "./dialogs.ts";
import { h } from "./dom.ts";
import { search } from "./search.ts";

export type Item = {
  title: string;
  /** Shown as a key cap. */
  key?: string;
  /** Shown as plain text on the right. */
  note?: string;
  run(): void;
};

/** `later` are items that take a moment to find out. They are added at the end. */
export function openPalette(items: Item[], later?: Promise<Item[]>): void {
  let shown = items;
  let at = 0;
  const input = h("input", {
    class: "pin", placeholder: "Search commands and workspaces", "aria-label": "Search commands and workspaces",
    role: "combobox", "aria-expanded": "true", "aria-controls": "palette-list", autocomplete: "off", spellcheck: "false",
  });
  const list = h("div", { class: "pl", id: "palette-list", role: "listbox" });
  const dialog = h("dialog", { class: "dlg pal", "aria-label": "Command palette" }, input, list);

  const choose = (index: number) => {
    const item = shown[index];
    if (!item) return;
    // Close first, so that focus is back in the terminal before the command moves it.
    dialog.close();
    item.run();
  };
  const draw = () => {
    list.replaceChildren(...shown.map((item, i) =>
      h("div", { class: i === at ? "pi on" : "pi", id: `palette-${i}`, role: "option", "aria-selected": String(i === at),
        onclick: () => choose(i),
        onpointermove: () => {
          if (at !== i) select(i);
        } },
        h("span", {}, item.title), item.key ? h("kbd", {}, item.key) : item.note && h("small", {}, item.note))));
    if (shown.length === 0) list.append(h("div", { class: "pi none" }, "No matches"));
    input.setAttribute("aria-activedescendant", shown.length > 0 ? `palette-${at}` : "");
  };
  const select = (index: number) => {
    list.children[at]?.classList.remove("on");
    list.children[at]?.setAttribute("aria-selected", "false");
    at = index;
    list.children[at]?.classList.add("on");
    list.children[at]?.setAttribute("aria-selected", "true");
    input.setAttribute("aria-activedescendant", `palette-${at}`);
  };

  input.addEventListener("input", () => {
    shown = search(items, input.value);
    at = 0;
    draw();
  });
  void later?.then((more) => {
    if (more.length === 0) return;
    const chosen = shown[at];
    items = [...items, ...more];
    shown = search(items, input.value);
    at = Math.max(0, shown.indexOf(chosen));
    draw();
  });
  input.addEventListener("keydown", (event) => {
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (step && shown.length > 0) {
      event.preventDefault();
      select((at + step + shown.length) % shown.length);
      list.children[at].scrollIntoView({ block: "nearest" });
    } else if (event.key === "Enter") {
      event.preventDefault();
      choose(at);
    }
  });
  dialog.addEventListener("click", (event) => {
    if (event.target === dialog) dialog.close(); // The backdrop counts as the dialog itself.
  });
  draw();
  show(dialog);
}

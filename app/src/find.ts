// The field for finding text in a terminal's scrollback. The newest match comes first.

import { type ISearchOptions, SearchAddon } from "@xterm/addon-search";
import type { Terminal } from "@xterm/xterm";
import { h, icon } from "./dom.ts";

// Neutral, because amber is kept for "needs you".
const OPTIONS: ISearchOptions = {
  decorations: {
    matchBackground: "#4a5560", activeMatchBackground: "#8fb4e3",
    matchOverviewRuler: "#4a5560", activeMatchColorOverviewRuler: "#8fb4e3",
  },
};

export class Find {
  readonly el: HTMLElement;
  readonly #term: Terminal;
  readonly #search = new SearchAddon();
  readonly #input = h("input", { "aria-label": "Find", placeholder: "Find", autocomplete: "off", spellcheck: "false" });
  readonly #count = h("span", { class: "count", role: "status" });

  constructor(term: Terminal) {
    this.#term = term;
    term.loadAddon(this.#search);
    this.#search.onDidChangeResults(({ resultIndex, resultCount }) => {
      const none = resultCount === 0;
      this.#count.textContent = !this.#input.value ? "" : none ? "No matches" : resultIndex < 0 ? `${resultCount}+` : `${resultIndex + 1} of ${resultCount}`;
    });
    const button = (label: string, name: "caret" | "x", kind: string, run: () => void) =>
      h("button", { title: label, "aria-label": label, class: kind, tabindex: -1, onclick: run }, icon(name));
    this.el = h("div", { class: "find", role: "search", hidden: true }, this.#input, this.#count,
      button("Older match", "caret", "older", () => this.#step(true)),
      button("Newer match", "caret", "newer", () => this.#step(false)),
      button("Close", "x", "", () => this.close()));
    this.#input.addEventListener("input", () => {
      // From the end again, or every letter typed would go on to an older match.
      term.clearSelection();
      if (this.#input.value) this.#step(true);
      else {
        this.#search.clearDecorations();
        this.#count.textContent = "";
      }
    });
    this.#input.addEventListener("keydown", (event) => {
      if (event.key === "Enter") this.#step(!event.shiftKey);
      else if (event.key === "Escape") this.close();
      else return;
      event.preventDefault();
    });
  }

  open(): void {
    this.el.hidden = false;
    const selected = this.#term.getSelection();
    if (selected && !selected.includes("\n")) this.#input.value = selected;
    this.#input.focus();
    this.#input.select();
    if (this.#input.value) this.#step(true);
  }

  close(): void {
    this.el.hidden = true;
    this.#search.clearDecorations();
    this.#term.focus();
  }

  #step(older: boolean): void {
    if (older) this.#search.findPrevious(this.#input.value, OPTIONS);
    else this.#search.findNext(this.#input.value, OPTIONS);
  }
}

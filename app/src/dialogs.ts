// Questions that stop everything until answered, and one-line notices that do not.

import { h, icon } from "./dom.ts";

export const dialogOpen = (): boolean => document.querySelector("dialog[open]") !== null;

/** Shows a dialog and removes it once closed. The browser gives focus back to where it was. */
export function show(dialog: HTMLDialogElement): void {
  dialog.addEventListener("close", () => dialog.remove());
  document.body.append(dialog);
  dialog.showModal();
}

/**
 * Asks a question. Resolves with the value of the chosen button, or null for Escape.
 * The last button is the main one: Enter chooses it.
 */
export function ask<T extends string>(title: string, body: string, buttons: { value: T; label: string }[]): Promise<T | null> {
  return new Promise((resolve) => {
    let answer: T | null = null;
    const dialog = h("dialog", { class: "dlg", "aria-labelledby": "ask-title" },
      h("h2", { id: "ask-title" }, title),
      h("p", {}, body),
      h("div", { class: "btns" }, ...buttons.map(({ value, label }, i) => {
        const main = i === buttons.length - 1;
        return h("button", { class: main ? "btn pri" : "btn", autofocus: main, onclick: () => {
          answer = value;
          dialog.close();
        } }, label, main && h("kbd", {}, "↵"));
      })));
    show(dialog);
    // After it is gone from the page. Until then it keeps the keyboard from going anywhere else.
    dialog.addEventListener("close", () => resolve(answer));
  });
}

/** Shows one line at the bottom of the window until it is dismissed or replaced. */
export function notice(text: string, action?: { label: string; run(): void }): void {
  document.getElementById("notice")?.remove();
  const el = h("div", { id: "notice", role: "status" }, h("span", {}, text),
    action && h("button", { class: "btn", onclick: action.run }, action.label),
    h("button", { class: "dismiss", title: "Dismiss", "aria-label": "Dismiss", onclick: () => el.remove() }, icon("x")));
  document.body.append(el);
}

// A small menu at the mouse, for what a right click offers.

import { show } from "./dialogs.ts";
import { h } from "./dom.ts";

/** Null draws a line between groups. */
export type Choice = { title: string; run(): void } | null;

export function openMenu(x: number, y: number, choices: Choice[]): void {
  const dialog = h("dialog", { class: "menu", role: "menu" }, ...choices.map((choice) =>
    choice === null ? h("hr") : h("button", { role: "menuitem", onclick: () => {
      // Close first, so that focus is back where it was before the choice moves it.
      dialog.close();
      choice.run();
    } }, choice.title)));
  const items = [...dialog.querySelectorAll("button")];
  dialog.addEventListener("keydown", (event) => {
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (!step) return;
    event.preventDefault();
    const at = items.indexOf(document.activeElement as HTMLButtonElement);
    items[(at + step + items.length) % items.length].focus();
  });
  // The backdrop counts as the dialog itself. Its own padding does too, so go by the place.
  dialog.addEventListener("pointerdown", (event) => {
    const box = dialog.getBoundingClientRect();
    const inside = event.clientX >= box.left && event.clientX <= box.right && event.clientY >= box.top && event.clientY <= box.bottom;
    if (!inside) dialog.close();
  });
  show(dialog);
  const { width, height } = dialog.getBoundingClientRect();
  dialog.style.left = `${Math.max(8, Math.min(x, innerWidth - width - 8))}px`;
  dialog.style.top = `${Math.max(8, Math.min(y, innerHeight - height - 8))}px`;
}

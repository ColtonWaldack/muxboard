// Stand-ins for the parts of a real window that a browser page does not have.

import type { Backend } from "../wire.ts";

export const browserWindow: Pick<Backend, "pickFolder" | "notify" | "onCloseRequested" | "closeWindow"> = {
  pickFolder: async () => prompt("Folder to open") || null,
  // Kept where a check can read them.
  notify: (title, body) => void (Object.assign(window, { notices: [...(window as { notices?: unknown[] }).notices ?? [], { title, body }] })),
  // Fire this event from the console to act out closing the window.
  onCloseRequested: (ask) => addEventListener("mb-close-requested", ask),
  closeWindow: () => void (document.documentElement.dataset.closed = "true"),
};

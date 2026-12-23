// Stand-ins for the parts of a real window that a browser page does not have.

import type { Backend } from "../wire.ts";

export const browserWindow: Pick<Backend, "pickFolder" | "onCloseRequested" | "closeWindow"> = {
  pickFolder: async () => prompt("Folder to open") || null,
  // Fire this event from the console to act out closing the window.
  onCloseRequested: (ask) => addEventListener("mb-close-requested", ask),
  closeWindow: () => void (document.documentElement.dataset.closed = "true"),
};

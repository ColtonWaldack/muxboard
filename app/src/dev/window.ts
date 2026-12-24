// Stand-ins for the parts of a real window that a browser page does not have.

import type { Backend } from "../wire.ts";

/** Adds to a list on `window`, where a check can read it. */
function record(list: string, entry: unknown): void {
  const lists = window as unknown as Record<string, unknown[] | undefined>;
  lists[list] = [...(lists[list] ?? []), entry];
}

type Stands = "pickFolder" | "openPath" | "openUrl" | "onDrop" | "setZoom" | "running" | "stopDaemon" | "notify" | "onCloseRequested" | "closeWindow";

export const browserWindow: Pick<Backend, Stands> = {
  pickFolder: async () => prompt("Folder to open") || null,
  openPath: async (path, line) => record("opened", { path, line }),
  openUrl: async (url) => record("opened", { url }),
  // Fire this event from the console to act out dropping files: detail { paths, x, y }.
  onDrop: (drop) => addEventListener("mb-drop", (event) => {
    const { paths, x, y } = (event as CustomEvent).detail;
    drop(paths, x, y);
  }),
  setZoom() {},
  running: async () => false,
  stopDaemon: async () => record("stopped", true),
  notify: (title, body, sound) => record("notices", { title, body, sound }),
  // Fire this event from the console to act out closing the window.
  onCloseRequested: (ask) => addEventListener("mb-close-requested", ask),
  closeWindow: () => void (document.documentElement.dataset.closed = "true"),
};

// Picks how the interface reaches the daemon. In development, `?mock` shows a fixed scene and
// `?live` drives a real daemon from an ordinary browser page (see dev/).

import type { Backend } from "./wire.ts";

async function choose(): Promise<Backend> {
  if (import.meta.env.DEV) {
    const mode = new URLSearchParams(location.search);
    if (mode.has("mock")) return (await import("./dev/mock.ts")).backend;
    if (mode.has("live")) return (await import("./dev/live.ts")).backend;
  }
  return (await import("./ipc.ts")).backend;
}

export const backend: Backend = await choose();

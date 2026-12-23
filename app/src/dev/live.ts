// Drives a real daemon from a browser page, through the dev server (see dev/bridge.ts).

import { type Backend, type Environment, type Handlers, Replies, type ServerMsg } from "../wire.ts";
import { browserWindow } from "./window.ts";

declare const __MB_LIVE__: Environment | null;

const hot = import.meta.hot!;
const replies = new Replies();
let handlers: Handlers | null = null;

hot.on("mb:control", (msg: ServerMsg) => {
  if (msg.type === "reply") replies.settle(msg);
  else if (msg.type === "model") handlers?.onModel(msg.model);
});
hot.on("mb:bytes", ({ pane, data, replay }: { pane: number; data: string; replay: boolean }) => {
  handlers?.onOutput(pane, Uint8Array.from(atob(data), (c) => c.charCodeAt(0)), replay);
});

export const backend: Backend = {
  ...browserWindow,
  environment: async () => {
    if (!__MB_LIVE__) throw new Error("Start the dev server with MB_LIVE_DIR set to a daemon's data folder.");
    return __MB_LIVE__;
  },
  connect(h) {
    handlers = h;
    return new Promise((resolve, reject) => {
      hot.on("mb:opened", () => resolve());
      hot.on("mb:closed", (why: string) => {
        reject(new Error(why));
        replies.failAll("disconnected");
        h.onDisconnected();
      });
      hot.send("mb:open");
    });
  },
  request: (request) => replies.send(request, (json) => hot.send("mb:control", json)),
  tell: (request) => hot.send("mb:control", JSON.stringify({ id: 0, ...request })),
  write: (pane, data) => hot.send("mb:input", { pane, data }),
};

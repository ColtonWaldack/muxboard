// Talks to the daemon through the Tauri shell, which bridges to the daemon's socket.

import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open } from "@tauri-apps/plugin-dialog";
import { isPermissionGranted, requestPermission, sendNotification } from "@tauri-apps/plugin-notification";
import { type Backend, Replies, type ServerMsg } from "./wire.ts";

// Binary messages from the shell: one kind byte, a little-endian u32 pane id, then the bytes.
const KIND_REPLAY = 4;

const replies = new Replies();

export const backend: Backend = {
  environment: () => invoke("environment"),

  async connect(handlers) {
    const channel = new Channel<ArrayBuffer | ServerMsg>();
    channel.onmessage = (msg) => {
      if (msg instanceof ArrayBuffer) {
        const view = new DataView(msg);
        handlers.onOutput(view.getUint32(1, true), new Uint8Array(msg, 5), view.getUint8(0) === KIND_REPLAY);
      } else if (msg.type === "reply") {
        replies.settle(msg);
      } else if (msg.type === "model") {
        handlers.onModel(msg.model);
      } else {
        replies.failAll("disconnected");
        handlers.onDisconnected();
      }
    };
    await invoke("connect", { channel });
  },

  request: (request) => replies.send(request, (json) => invoke("request", { json })),
  tell: (request) => void invoke("request", { json: JSON.stringify({ id: 0, ...request }) }).catch(() => {}),
  write: (pane, data) => void invoke("write", { pane, data }).catch(() => {}),
  pickFolder: () => open({ directory: true, title: "Open folder" }),

  openPath: (path, line) => invoke("open_path", { path, line }),
  openUrl: (url) => invoke("open_url", { url }),
  onDrop(drop) {
    void getCurrentWebview().onDragDropEvent(({ payload }) => {
      if (payload.type !== "drop") return;
      const { x, y } = payload.position; // In the screen's own pixels.
      drop(payload.paths, x / devicePixelRatio, y / devicePixelRatio);
    });
  },
  setZoom: (factor) => void getCurrentWebview().setZoom(factor).catch(() => {}),
  running: () => invoke("daemon_running"),
  stopDaemon: () => invoke("stop_daemon"),

  async notify(title, body, sound) {
    const allowed = (await isPermissionGranted()) || (await requestPermission()) === "granted";
    // Without a sound named, both platforms show it silently.
    if (allowed) sendNotification({ title, body, ...(sound && { sound: "Default" }) });
  },

  onCloseRequested(ask) {
    void getCurrentWindow().onCloseRequested((event) => {
      event.preventDefault();
      ask();
    });
    // The macOS Quit menu item.
    void listen("quit-requested", ask);
  },

  closeWindow: () => void getCurrentWindow().destroy(),
};

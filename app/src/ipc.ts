// Talks to the daemon through the Tauri shell, which bridges to the daemon's socket.

import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open } from "@tauri-apps/plugin-dialog";
import { type Backend, Replies, type ServerMsg } from "./wire.ts";

// Binary messages from the shell: one kind byte, a little-endian u32 pane id, then the bytes.
const KIND_REPLAY = 4;

const replies = new Replies();

export const backend: Backend = {
  settings: () => invoke("settings"),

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
  write: (pane, data) => void invoke("write", { pane, data }).catch(() => {}),
  pickFolder: () => open({ directory: true, title: "Open folder" }),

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

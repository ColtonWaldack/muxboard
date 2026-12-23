// Talks to the daemon through the Tauri shell, which bridges to the daemon's socket.

import { Channel, invoke } from "@tauri-apps/api/core";
import type { Id, Model } from "./model";

type Reply = { type: "reply"; id: number; ok: boolean; error?: string; data?: unknown };
type ServerMsg = Reply | { type: "model"; model: Model } | { type: "disconnected" };

export type Handlers = {
  onModel(model: Model): void;
  /** `replay` is true for a pane's earlier output, sent once after attaching. */
  onOutput(pane: Id, data: Uint8Array, replay: boolean): void;
  onDisconnected(): void;
};

// Binary messages from the shell: one kind byte, a little-endian u32 pane id, then the bytes.
const KIND_REPLAY = 4;

const pending = new Map<number, { resolve(data: unknown): void; reject(err: Error): void }>();
let nextId = 1;

export async function connect(handlers: Handlers): Promise<void> {
  const channel = new Channel<ArrayBuffer | ServerMsg>();
  channel.onmessage = (msg) => {
    if (msg instanceof ArrayBuffer) {
      const view = new DataView(msg);
      handlers.onOutput(view.getUint32(1, true), new Uint8Array(msg, 5), view.getUint8(0) === KIND_REPLAY);
    } else if (msg.type === "reply") {
      const waiter = pending.get(msg.id);
      pending.delete(msg.id);
      if (msg.ok) waiter?.resolve(msg.data);
      else waiter?.reject(new Error(msg.error ?? "request failed"));
    } else if (msg.type === "model") {
      handlers.onModel(msg.model);
    } else {
      handlers.onDisconnected();
    }
  };
  await invoke("connect", { channel });
}

/** Sends a request such as `{ type: "attach", pane: 3 }` and resolves with the reply's data. */
export function request<T = unknown>(req: { type: string } & Record<string, unknown>): Promise<T> {
  const id = nextId++;
  return new Promise<T>((resolve, reject) => {
    pending.set(id, { resolve: (data) => resolve(data as T), reject });
    invoke("request", { json: JSON.stringify({ id, ...req }) }).catch((err) => {
      pending.delete(id);
      reject(new Error(String(err)));
    });
  });
}

/** Types text into a pane. */
export function write(pane: Id, data: string): void {
  void invoke("write", { pane, data });
}

// What the interface needs from whatever carries its messages. The real one is ipc.ts;
// dev/ holds two more that run in an ordinary browser page.

import type { Id, Model } from "./model.ts";

export type Reply = { type: "reply"; id: number; ok: boolean; error?: string; data?: unknown };
export type ServerMsg = Reply | { type: "model"; model: Model } | { type: "disconnected" };

export type Settings = {
  home: string;
  platform: string;
  keymap: Record<string, string | null>;
  notification_sound: boolean;
  notice: string | null;
};

export type Handlers = {
  onModel(model: Model): void;
  /** `replay` is true for a pane's earlier output, sent once after attaching. */
  onOutput(pane: Id, data: Uint8Array, replay: boolean): void;
  onDisconnected(): void;
};

/** A request in the daemon's JSON form, such as `{ type: "attach", pane: 3 }`. */
export type Request = { type: string } & Record<string, unknown>;

export interface Backend {
  settings(): Promise<Settings>;
  connect(handlers: Handlers): Promise<void>;
  /** Resolves with the reply's data, or rejects with the daemon's error text. */
  request<T = unknown>(request: Request): Promise<T>;
  /** Types text into a pane. */
  write(pane: Id, data: string): void;
  /** Lets the user choose a folder. Null if they changed their mind. */
  pickFolder(): Promise<string | null>;
  /** Shows a desktop notification. */
  notify(title: string, body: string, sound: boolean): void;
  /** Calls `ask` when the user wants to close the window, which stays open until `closeWindow`. */
  onCloseRequested(ask: () => void): void;
  closeWindow(): void;
}

/** Matches replies to the requests that are waiting for them. */
export class Replies {
  #waiting = new Map<number, { resolve(data: unknown): void; reject(error: Error): void }>();
  #next = 1;

  send<T>(request: Request, transmit: (json: string) => unknown): Promise<T> {
    const id = this.#next++;
    return new Promise<T>((resolve, reject) => {
      this.#waiting.set(id, { resolve: (data) => resolve(data as T), reject });
      Promise.resolve(transmit(JSON.stringify({ id, ...request }))).catch((error) => {
        this.#waiting.delete(id);
        reject(new Error(String(error)));
      });
    });
  }

  settle(reply: Reply): void {
    const waiter = this.#waiting.get(reply.id);
    this.#waiting.delete(reply.id);
    if (reply.ok) waiter?.resolve(reply.data);
    else waiter?.reject(new Error(reply.error ?? "request failed"));
  }

  failAll(why: string): void {
    for (const waiter of this.#waiting.values()) waiter.reject(new Error(why));
    this.#waiting.clear();
  }
}

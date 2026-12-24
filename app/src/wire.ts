// What the interface needs from whatever carries its messages. The real one is ipc.ts;
// dev/ holds two more that run in an ordinary browser page.

import type { Id, Model } from "./model.ts";
import type { Sound } from "./sound.ts";

export type Reply = { type: "reply"; id: number; ok: boolean; error?: string; data?: unknown };
export type ServerMsg = Reply | { type: "model"; model: Model } | { type: "disconnected" };

export type Environment = { home: string; platform: string };

/** The user's settings. Mirrors `Config` in crates/core/src/config.rs, which says what they mean. */
export type Config = {
  keymap: Record<string, string | null>;
  notification_sound: Sound;
  start: { name: string; command: string }[];
  font_family: string;
  font_size: number;
  ui_zoom: number;
  scrollback: number;
  theme: "dark" | "light" | "system";
  folder_colors: boolean;
  shell: string[];
  editor: string[];
  shell_integration: boolean;
};

/** An agent that can tell muxboard what it is doing. */
export type AgentLink = {
  agent: string;
  /** Whether it does. Null if it cannot be asked to, for the reason in `note`. */
  connected: boolean | null;
  note: string | null;
};

export type Settings = {
  config: Config;
  /** What is wrong with the settings file. The settings are then the last ones that were right. */
  mistake: string | null;
  /** Something that happened when the background process started. */
  notice: string | null;
};

/** Used only when there is no background process to ask. */
export const DEFAULT_CONFIG: Config = {
  keymap: {}, notification_sound: "none", start: [], font_family: "", font_size: 13, ui_zoom: 1, scrollback: 10_000, theme: "dark", folder_colors: true,
  shell: [], editor: [], shell_integration: true,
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
  environment(): Promise<Environment>;
  /** Starts the background process if there is none. */
  connect(handlers: Handlers): Promise<void>;
  /** Resolves with the reply's data, or rejects with the daemon's error text. */
  request<T = unknown>(request: Request): Promise<T>;
  /** Sends a request that gets no reply. */
  tell(request: Request): void;
  /** Types text into a pane. */
  write(pane: Id, data: string): void;
  /** Lets the user choose a folder. Null if they changed their mind. */
  pickFolder(): Promise<string | null>;
  /** Opens a file in the user's editor, or a folder. */
  openPath(path: string, line: number | null): Promise<void>;
  /** Opens a web address in the user's browser. */
  openUrl(url: string): Promise<void>;
  /** Calls `drop` when files are dropped on the window, with the place in page coordinates. */
  onDrop(drop: (paths: string[], x: number, y: number) => void): void;
  /** Sets the size of the whole interface. */
  setZoom(factor: number): void;
  /** Whether a background process answers, without starting one. */
  running(): Promise<boolean>;
  /** Ends the background process, whatever version it is. */
  stopDaemon(): Promise<void>;
  /** Shows a desktop notification, with the system's own sound or silently. */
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

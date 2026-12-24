// Development only: lets a browser page use a real daemon by carrying frames between the dev
// server's own websocket and the daemon's socket. Off unless MB_LIVE_DIR is set, because
// whoever can open that websocket can type into the daemon's terminals.

import { connect, type Socket } from "node:net";
import { join } from "node:path";
import type { Plugin, WebSocketClient } from "vite";

const PROTOCOL_VERSION = 8;
const CONTROL = 1;
const OUTPUT = 2;
const INPUT = 3;
const REPLAY = 4;

/** Must match `pipe_name` and `socket_path` in crates/core/src/paths.rs. */
function socketFor(dir: string): string {
  if (process.platform !== "win32") return join(dir, "daemon.sock");
  let hash = 0xcbf29ce484222325n;
  for (const byte of Buffer.from(dir)) hash = ((hash ^ BigInt(byte)) * 0x100000001b3n) & 0xffffffffffffffffn;
  return `\\\\.\\pipe\\muxboard-${hash.toString(16).padStart(16, "0")}`;
}

function frame(kind: number, payload: Buffer): Buffer {
  const header = Buffer.alloc(5);
  header.writeUInt32LE(payload.length);
  header[4] = kind;
  return Buffer.concat([header, payload]);
}

export function daemonBridge(dir: string): Plugin {
  return {
    name: "muxboard-daemon-bridge",
    apply: "serve",
    configureServer(server) {
      const sockets = new WeakMap<WebSocketClient, Socket>();

      server.ws.on("mb:open", (_data, client) => {
        sockets.get(client)?.destroy();
        const socket = connect(socketFor(dir));
        sockets.set(client, socket);
        client.socket.on("close", () => socket.destroy());
        socket.on("connect", () => {
          // Only a debug build takes a client with this name for the window.
          const hello = { id: 0, type: "hello", version: PROTOCOL_VERSION, client: "dev" };
          socket.write(frame(CONTROL, Buffer.from(JSON.stringify(hello))));
          client.send("mb:opened");
        });
        socket.on("error", (error) => client.send("mb:closed", error.message));
        socket.on("close", () => client.send("mb:closed", "the daemon closed the connection"));

        let buffered = Buffer.alloc(0);
        socket.on("data", (chunk) => {
          buffered = Buffer.concat([buffered, chunk]);
          while (buffered.length >= 5) {
            const end = 5 + buffered.readUInt32LE(0);
            if (buffered.length < end) break;
            const kind = buffered[4];
            const payload = buffered.subarray(5, end);
            buffered = buffered.subarray(end);
            if (kind === CONTROL) {
              client.send("mb:control", JSON.parse(payload.toString()));
            } else if (kind === OUTPUT || kind === REPLAY) {
              const data = payload.subarray(4).toString("base64");
              client.send("mb:bytes", { pane: payload.readUInt32LE(0), data, replay: kind === REPLAY });
            }
          }
        });
      });

      server.ws.on("mb:control", (json: string, client) => {
        const socket = sockets.get(client);
        if (socket?.writable) socket.write(frame(CONTROL, Buffer.from(json)));
        else client.send("mb:control", { type: "reply", id: JSON.parse(json).id, ok: false, error: "not connected" });
      });
      server.ws.on("mb:input", ({ pane, data }: { pane: number; data: string }, client) => {
        const id = Buffer.alloc(4);
        id.writeUInt32LE(pane);
        sockets.get(client)?.write(frame(INPUT, Buffer.concat([id, Buffer.from(data)])));
      });
    },
  };
}

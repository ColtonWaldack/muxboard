// Phase 1: one terminal filling the window, attached to the first pane the daemon has.

import { homeDir } from "@tauri-apps/api/path";
import { FitAddon } from "@xterm/addon-fit";
import { Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { connect, request, write } from "./ipc";
import type { Id, Model } from "./model";
import "./styles.css";

const term = new Terminal({
  fontFamily: '"SF Mono", "Cascadia Mono", ui-monospace, Menlo, Consolas, monospace',
  fontSize: 13,
  scrollback: 10_000,
  theme: { background: "#141517", foreground: "#e7e7e4", cursor: "#e7e7e4" },
});
const fit = new FitAddon();
term.loadAddon(fit);
term.open(document.getElementById("term")!);
fit.fit();

let pane: Id | null = null;
// While a replay is being written, the terminal re-answers queries the old output contains.
// Those answers must not reach the shell a second time.
let replaying = false;

function notice(text: string): void {
  let el = document.getElementById("notice");
  if (!el) {
    el = document.createElement("div");
    el.id = "notice";
    document.body.append(el);
  }
  el.textContent = text;
}

function sendSize(cols: number, rows: number): void {
  if (pane !== null) void request({ type: "resize", pane, cols, rows });
}

async function attach(id: Id): Promise<void> {
  pane = id;
  await request({ type: "attach", pane: id });
  sendSize(term.cols, term.rows);
  term.focus();
}

async function onModel(model: Model): Promise<void> {
  if (pane !== null) return;
  const tab = model.workspaces[0]?.tabs[0];
  if (tab) {
    await attach(tab.focused_pane);
  } else {
    const opened = await request<{ pane: Id }>({ type: "open_folder", path: await homeDir() });
    await attach(opened.pane);
  }
}

term.onData((data) => {
  if (pane !== null && !replaying) write(pane, data);
});
term.onResize(({ cols, rows }) => sendSize(cols, rows));
addEventListener("resize", () => fit.fit());

connect({
  onModel: (model) => void onModel(model).catch((err) => notice(String(err))),
  onOutput(from, data, replay) {
    if (from !== pane) return;
    if (!replay) {
      term.write(data);
      return;
    }
    replaying = true;
    term.write(data, () => {
      replaying = false;
      // A full-screen program only repaints when the size changes, so change it and put it back.
      sendSize(term.cols, Math.max(1, term.rows - 1));
      sendSize(term.cols, term.rows);
    });
  },
  onDisconnected: () => notice("Lost the connection to the muxboard background process."),
})
  .then(() => request({ type: "subscribe" }))
  .catch((err) => notice(String(err)));

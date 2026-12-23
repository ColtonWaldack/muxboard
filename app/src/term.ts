// One terminal: an xterm.js instance attached to one pane for as long as the pane exists.

import { FitAddon } from "@xterm/addon-fit";
import { WebglAddon } from "@xterm/addon-webgl";
import { type ITheme, Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { backend } from "./backend.ts";
import { h } from "./dom.ts";
import type { Id } from "./model.ts";

const DARK: ITheme = {
  background: "#141517", foreground: "#e7e7e4", cursor: "#e7e7e4", cursorAccent: "#141517",
  selectionBackground: "#3a4048",
  black: "#2a2b2f", red: "#e58279", green: "#86c596", yellow: "#d9b96a",
  blue: "#8fb4e3", magenta: "#c79ad6", cyan: "#7fc4c4", white: "#c9c9c6",
  brightBlack: "#86878c", brightRed: "#f09c94", brightGreen: "#a2d8b0", brightYellow: "#e8cd8a",
  brightBlue: "#aecaf0", brightMagenta: "#d9b5e5", brightCyan: "#9fd8d8", brightWhite: "#f4f4f2",
};

const LIGHT: ITheme = {
  background: "#fcfcfb", foreground: "#1b1c1e", cursor: "#1b1c1e", cursorAccent: "#fcfcfb",
  selectionBackground: "#cfdcec",
  black: "#1b1c1e", red: "#b9382c", green: "#1c7a45", yellow: "#7d6000",
  blue: "#2a67ad", magenta: "#8a3fa0", cyan: "#17707a", white: "#6b6d71",
  brightBlack: "#6b6d71", brightRed: "#a02d22", brightGreen: "#14663a", brightYellow: "#6a5200",
  brightBlue: "#1f5596", brightMagenta: "#74308a", brightCyan: "#0f5d66", brightWhite: "#3a3b3e",
};

const prefersLight = matchMedia("(prefers-color-scheme: light)");
const open = new Set<TermView>();
prefersLight.addEventListener("change", () => open.forEach((view) => view.retheme()));

/** How long the size has to hold still before the program in the pane is told about it. */
const RESIZE_SETTLE_MS = 40;
const NUDGE_PAUSE_MS = 150;
/** The daemon keeps 2 MB per pane. A replay near that size may have lost its beginning. */
const REPLAY_MAYBE_CUT = 2 * 1024 * 1024 - 8192;

export class TermView {
  readonly host = h("div", { class: "host" });
  /** Set once the process has ended. Enter then restarts it instead of being typed. */
  exited = false;

  readonly #pane: Id;
  readonly #onFocus: () => void;
  readonly #fit = new FitAddon();
  readonly #term: Terminal;
  readonly #observer: ResizeObserver;
  #webgl: WebglAddon | null = null;
  #shown = false;
  #resizeTimer = 0;
  // While a replay is being written, the terminal answers the queries in the old output
  // again. Those answers must not reach the program.
  #replaying = false;

  constructor(pane: Id, onFocus: () => void) {
    this.#pane = pane;
    this.#onFocus = onFocus;
    this.#term = new Terminal({
      fontFamily: '"SF Mono", "Cascadia Mono", ui-monospace, Menlo, Consolas, monospace',
      fontSize: 13,
      lineHeight: 1.2,
      scrollback: 10_000,
      minimumContrastRatio: 4.5,
      theme: prefersLight.matches ? LIGHT : DARK,
    });
    this.#term.loadAddon(this.#fit);
    this.#term.onData((data) => {
      if (this.#replaying) return;
      if (!this.exited) backend.write(pane, data);
      else if (data === "\r") void backend.request({ type: "restart_pane", pane }).catch(() => {});
    });
    this.#term.onResize(() => this.#sendSize());
    this.#observer = new ResizeObserver(() => {
      clearTimeout(this.#resizeTimer);
      this.#resizeTimer = window.setTimeout(() => this.#refit(), RESIZE_SETTLE_MS);
    });
    open.add(this);
  }

  /** Call once `host` is in the page and visible. */
  show(): void {
    if (this.#shown) return;
    this.#shown = true;
    const first = !this.#term.element;
    if (first) {
      this.#term.open(this.host);
      this.#term.textarea?.addEventListener("focus", this.#onFocus);
    }
    this.#useWebgl();
    this.#refit();
    this.#observer.observe(this.host);
    if (first) {
      backend.request({ type: "attach", pane: this.#pane }).then(() => this.#sendSize(), () => {});
    }
  }

  /** Call when the pane is no longer on screen. Its output is still followed. */
  hide(): void {
    this.#shown = false;
    this.#observer.disconnect();
    clearTimeout(this.#resizeTimer);
    // Browsers allow only a limited number of WebGL contexts, so a hidden pane must not hold one.
    this.#webgl?.dispose();
    this.#webgl = null;
  }

  write(data: Uint8Array, replay: boolean): void {
    if (!replay) {
      this.#term.write(data);
      return;
    }
    this.#replaying = true;
    this.#term.write(data, () => {
      this.#replaying = false;
      const fullScreen = this.#term.buffer.active.type === "alternate";
      if (fullScreen || data.length > REPLAY_MAYBE_CUT) this.#nudge();
    });
  }

  focus(): void {
    this.#term.focus();
  }

  retheme(): void {
    this.#term.options.theme = prefersLight.matches ? LIGHT : DARK;
  }

  dispose(): void {
    open.delete(this);
    this.hide();
    this.#term.dispose();
    this.host.remove();
  }

  // The rest is for checks (scripts/gate.mjs).

  /** The text in scrollback and on screen. */
  text(): string {
    return this.#lines(0).join("\n");
  }

  /** The lines on screen. */
  screen(): string[] {
    return this.#lines(this.#term.buffer.active.baseY);
  }

  get size(): { cols: number; rows: number } {
    return { cols: this.#term.cols, rows: this.#term.rows };
  }

  #lines(from: number): string[] {
    const buffer = this.#term.buffer.active;
    return Array.from({ length: buffer.length - from }, (_, i) => buffer.getLine(from + i)?.translateToString(true) ?? "");
  }

  get renderer(): "webgl" | "dom" {
    return this.#webgl ? "webgl" : "dom";
  }

  #refit(): void {
    if (this.#shown && this.host.offsetWidth > 0 && this.host.offsetHeight > 0) this.#fit.fit();
  }

  #sendSize(extraRows = 0): void {
    const { cols, rows } = this.#term;
    const size = { cols, rows: Math.max(1, rows + extraRows) };
    void backend.request({ type: "resize", pane: this.#pane, ...size }).catch(() => {});
  }

  /**
   * Makes a full-screen program repaint, by changing its size and putting it back.
   * The pause matters: sent together, the program sees only the final size, which is the
   * one it already had, while the Windows console has shifted its screen by a line.
   */
  // A fixed pause. A very slow program could still miss the first change; the next
  // real resize repaints it.
  #nudge(): void {
    this.#sendSize(-1);
    setTimeout(() => this.#sendSize(), NUDGE_PAUSE_MS);
  }

  #useWebgl(): void {
    const webgl = new WebglAddon();
    // Without WebGL, xterm.js draws with ordinary page elements: slower, but it looks the same.
    const drop = () => {
      webgl.dispose();
      if (this.#webgl === webgl) this.#webgl = null;
    };
    try {
      webgl.onContextLoss(drop);
      this.#term.loadAddon(webgl);
      this.#webgl = webgl;
    } catch {
      drop();
    }
  }
}

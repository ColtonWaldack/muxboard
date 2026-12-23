// One terminal: an xterm.js instance attached to one pane for as long as the pane exists.

import { WebglAddon } from "@xterm/addon-webgl";
import { type ILink, type ITheme, Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { backend } from "./backend.ts";
import { ask, notice } from "./dialogs.ts";
import { h } from "./dom.ts";
import { Find } from "./find.ts";
import { type Size, textSize } from "./layout.ts";
import { cleanPaste, findLinks, type Link } from "./links.ts";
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

export type Look = { fontFamily: string; fontSize: number; scrollback: number };

const MONO = '"SF Mono", "Cascadia Mono", ui-monospace, Menlo, Consolas, monospace';
let look: Look = { fontFamily: "", fontSize: 13, scrollback: 10_000 };
let mac = false;
const fonts = (): string => (look.fontFamily ? `${look.fontFamily}, ${MONO}` : MONO);

/** Call before the first terminal is made. */
export function setUp(platform: string, wanted: Look): void {
  mac = platform === "macos";
  look = wanted;
}

/** Changes how every terminal looks, those that are open and those to come. */
export function setLook(wanted: Look): void {
  look = wanted;
  open.forEach((view) => view.relook());
}

/** Output is reported as dealt with in portions of this size. The daemon allows 1 MB to be open. */
const ACK_BYTES = 128 * 1024;
/** A logical line longer than this many rows is not searched for links. */
const LINK_ROWS = 30;
/** How long the size has to hold still before the program in the pane is told about it. */
const RESIZE_SETTLE_MS = 40;
const NUDGE_PAUSE_MS = 150;
/** What xterm.js keeps free at the right for its scrollbar, if it has any scrollback. */
const SCROLLBAR = 14;
type WithDrawing = { _core: { _renderService: { clear(): void; dimensions: { css: { cell: Size } } } } };
/** The daemon keeps 2 MB per pane. A replay near that size may have lost its beginning. */
const REPLAY_MAYBE_CUT = 2 * 1024 * 1024 - 8192;

export class TermView {
  readonly host = h("div", { class: "host" });
  /** Set once the process has ended. Enter then restarts it instead of being typed. */
  exited = false;
  /** Set while an agent runs in it, which takes Shift+Enter as a new line. */
  agent = false;

  readonly #pane: Id;
  readonly #onFocus: () => void;
  readonly #term: Terminal;
  readonly #observer: ResizeObserver;
  #webgl: WebglAddon | null = null;
  #shown = false;
  #resizeTimer = 0;
  // While a replay is being written, the terminal answers the queries in the old output
  // again. Those answers must not reach the program.
  #replaying = 0;
  #unacknowledged = 0;
  #find: Find | null = null;

  constructor(pane: Id, onFocus: () => void) {
    this.#pane = pane;
    this.#onFocus = onFocus;
    this.#term = new Terminal({
      fontFamily: fonts(),
      fontSize: look.fontSize,
      lineHeight: 1.2,
      scrollback: look.scrollback,
      allowProposedApi: true, // The search addon marks its matches with it.
      linkHandler: {
        allowNonHttpProtocols: true,
        activate: (event, address) => this.#follow(event, { address }),
        hover: (_event, address) => this.#hint(address),
        leave: () => this.#hint(null),
      },
      minimumContrastRatio: 4.5,
      theme: prefersLight.matches ? LIGHT : DARK,
    });
    this.#term.onData((data) => {
      if (this.#replaying > 0) return;
      if (!this.exited) backend.write(pane, data);
      else if (data === "\r") void backend.request({ type: "restart_pane", pane }).catch(() => {});
    });
    this.#term.onResize(() => this.#sendSize());
    this.#term.attachCustomKeyEventHandler((event) => this.#key(event));
    this.#term.registerLinkProvider({ provideLinks: (row, done) => void this.#links(row).then(done, () => done(undefined)) });
    // Before the terminal's own handler, which passes on whatever is in the text.
    this.host.addEventListener("paste", (event) => {
      event.preventDefault();
      event.stopPropagation();
      void this.paste(event.clipboardData?.getData("text/plain") ?? "");
    }, { capture: true });
    this.host.addEventListener("contextmenu", () => {
      // As in the Windows console. A program that follows the mouse gets the click instead.
      if (!mac && this.#term.modes.mouseTrackingMode === "none" && !this.copy()) this.pasteClipboard();
    });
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
      this.#term.write(data, () => this.#acknowledge(data.length));
      return;
    }
    this.#replaying++;
    // A replay is everything there is. It comes a second time after the window fell behind.
    this.#term.write("\x1bc");
    this.#term.write(data, () => {
      this.#replaying--;
      const fullScreen = this.#term.buffer.active.type === "alternate";
      if (fullScreen || data.length > REPLAY_MAYBE_CUT) this.#nudge();
    });
  }

  focus(): void {
    this.#term.focus();
  }

  get hasSelection(): boolean {
    return this.#term.hasSelection();
  }

  /** Copies the selection and ends it. Returns whether there was one. */
  copy(): boolean {
    const text = this.#term.getSelection();
    if (!text) return false;
    navigator.clipboard.writeText(text).catch(() => notice("The text could not be copied."));
    this.#term.clearSelection();
    return true;
  }

  /** Enters text as pasted, which programs can tell from typed text. */
  async paste(text: string): Promise<void> {
    const clean = cleanPaste(text);
    const lines = clean.trimEnd().split(/\r\n?|\n/);
    // A program that can tell waits for Enter. Others run every line as it arrives.
    if (/[\r\n]/.test(clean) && !this.#term.modes.bracketedPasteMode) {
      const shown = lines.slice(0, 8).map((line) => (line.length > 120 ? `${line.slice(0, 120)}…` : line));
      const more = lines.length > shown.length ? `\n… and ${lines.length - shown.length} more` : "";
      const title = lines.length === 1 ? "Paste and run this line?" : `Paste and run ${lines.length} lines?`;
      const answer = await ask(title, `This terminal runs a line as soon as it is pasted.\n\n${shown.join("\n")}${more}`,
        [{ value: "cancel", label: "Cancel" }, { value: "paste", label: "Paste" }]);
      if (answer !== "paste") return;
    }
    this.#term.paste(clean);
  }

  pasteClipboard(): void {
    navigator.clipboard.readText().then((text) => this.paste(text), () => notice("The clipboard could not be read."));
  }

  find(): void {
    if (!this.#find) {
      this.#find = new Find(this.#term);
      this.host.after(this.#find.el);
    }
    this.#find.open();
  }

  relook(): void {
    Object.assign(this.#term.options, { fontFamily: fonts(), fontSize: look.fontSize, scrollback: look.scrollback });
    this.#refit();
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

  // The rest is for checks (scripts/check-panes.mjs).

  /** The text in scrollback and on screen. */
  text(): string {
    return this.#lines(0).join("\n");
  }

  get bracketedPaste(): boolean {
    return this.#term.modes.bracketedPasteMode;
  }

  /** The lines on screen. */
  screen(): string[] {
    return this.#lines(this.#term.buffer.active.baseY);
  }

  get look(): Look {
    const { fontFamily, fontSize, scrollback } = this.#term.options;
    return { fontFamily: fontFamily!, fontSize: fontSize!, scrollback: scrollback! };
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

  #acknowledge(bytes: number): void {
    this.#unacknowledged += bytes;
    if (this.#unacknowledged < ACK_BYTES) return;
    backend.tell({ type: "ack", pane: this.#pane, bytes: this.#unacknowledged });
    this.#unacknowledged = 0;
  }

  /** Whether the terminal should handle a key itself. */
  #key(event: KeyboardEvent): boolean {
    if (event.type !== "keydown" || event.altKey || event.metaKey) return true;
    if (event.key === "Enter" && event.shiftKey && !event.ctrlKey && this.agent) {
      event.preventDefault();
      backend.write(this.#pane, "\x1b\r"); // Alt+Enter, which agents take as a new line.
      return false;
    }
    if (mac || !event.ctrlKey) return true;
    if (event.key === "c" && this.copy()) {
      event.preventDefault();
      return false;
    }
    return event.key.toLowerCase() !== "v"; // Left to the browser, which pastes.
  }

  // ---------- links ----------

  /** The line that a row belongs to, joined where it was wrapped, with the cell of every character. */
  #wholeLine(row: number): { text: string; cells: { x: number; y: number }[] } {
    const buffer = this.#term.buffer.active;
    let first = row;
    while (first > 0 && row - first < LINK_ROWS && buffer.getLine(first)?.isWrapped) first--;
    let text = "";
    const cells = [];
    for (let y = first; y < first + LINK_ROWS; y++) {
      const line = buffer.getLine(y);
      if (!line || (y > first && !line.isWrapped)) break;
      for (let x = 0; x < line.length; x++) {
        const cell = line.getCell(x);
        if (!cell || cell.getWidth() === 0) continue; // The second half of a wide character.
        const chars = cell.getChars() || " ";
        text += chars;
        for (let i = 0; i < chars.length; i++) cells.push({ x: x + 1, y: y + 1 });
      }
    }
    return { text, cells };
  }

  async #links(row: number): Promise<ILink[] | undefined> {
    const { text, cells } = this.#wholeLine(row - 1);
    const candidates = findLinks(text);
    const names = candidates.flatMap((link) => ("path" in link ? [link.path] : []));
    const found = names.length === 0 ? [] : await this.#findPaths(names);
    const taken: Link[] = [];
    let next = 0;
    return candidates.flatMap((link) => {
      const file = "path" in link ? found[next++] : null;
      if ("path" in link && !file) return [];
      if (taken.some((other) => link.start < other.end && link.end > other.start)) return [];
      taken.push(link);
      const target = "url" in link ? { address: link.url } : { path: file!.path, line: link.line };
      return [{
        range: { start: cells[link.start], end: cells[link.end - 1] },
        text: text.slice(link.start, link.end),
        activate: (event: MouseEvent) => this.#follow(event, target),
        hover: () => this.#hint("url" in link ? link.url : file!.path),
        leave: () => this.#hint(null),
      }];
    });
  }

  #findPaths = (names: string[]) => backend.request<({ path: string } | null)[]>({ type: "find_paths", pane: this.#pane, names });

  /** Opens a link, if it was clicked with the key that says so. A plain click only focuses. */
  #follow(event: MouseEvent, target: { address: string } | { path: string; line: number | null }): void {
    if (!(mac ? event.metaKey : event.ctrlKey)) return;
    const open = async () => {
      if ("path" in target) return backend.openPath(target.path, target.line);
      if (/^https?:/.test(target.address)) return backend.openUrl(target.address);
      const [file] = target.address.startsWith("file://") ? await this.#findPaths([target.address]) : [];
      if (file) await backend.openPath(file.path, null);
    };
    open().catch((error) => notice(error instanceof Error ? error.message : String(error)));
  }

  /** Says how to open a link, and where it leads, which its text may not say. */
  #hint(target: string | null): void {
    this.host.title = target === null ? "" : `${mac ? "⌘" : "Ctrl+"}click to open ${target}`;
  }

  /** Gives the terminal as many columns and rows as there is room for. */
  #refit(): void {
    const room = this.host.getBoundingClientRect();
    if (!this.#shown || !room.width || !room.height) return;
    // Not public, but xterm.js's own fit addon reads the size of a letter from here as well.
    const { _core: { _renderService: drawing } } = this.#term as unknown as WithDrawing;
    const size = textSize(room, drawing.dimensions.css.cell, this.#term.options.scrollback ? SCROLLBAR : 0);
    if (!size || (size.cols === this.#term.cols && size.rows === this.#term.rows)) return;
    drawing.clear();
    this.#term.resize(size.cols, size.rows);
  }

  #sendSize(extraRows = 0): void {
    const { cols, rows } = this.#term;
    const size = { cols, rows: Math.max(1, rows + extraRows) };
    void backend.request({ type: "resize", pane: this.#pane, ...size }).catch(() => {});
  }

  /**
   * Makes a full-screen program repaint, by changing its size and putting it back.
   * The pause matters: sent together, the program sees only the final size, which is the
   * one it already had, while the Windows console has shifted its screen by a line. A very slow
   * program can still miss the first change, and is repainted by the next real resize.
   */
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

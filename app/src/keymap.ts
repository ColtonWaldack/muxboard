// Key bindings: defaults per platform, the user's overrides, and matching key presses.

export type ActionId =
  | "palette" | "jump" | "open_folder" | "new_folder" | "toggle_sidebar"
  | "new_tab" | "next_tab" | "previous_tab" | "rename_tab" | "close_tab"
  | "split_right" | "split_down" | "close_pane"
  | "focus_left" | "focus_right" | "focus_up" | "focus_down"
  | "new_worktree" | "open_worktree" | "remove_worktree"
  | "copy" | "paste" | "find" | "clear" | "zoom_in" | "zoom_out" | "zoom_reset" | "open_editor" | "settings"
  | `tab_${1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9}`;

export type KeyPress = Pick<KeyboardEvent, "key" | "code" | "ctrlKey" | "shiftKey" | "altKey" | "metaKey">;

const MODIFIERS = ["ctrl", "alt", "shift", "cmd"];

// Keys that are not letters, by the browser's name for the physical key.
const BY_CODE: Record<string, string> = {
  Equal: "=", Minus: "-", BracketLeft: "[", BracketRight: "]", Backslash: "\\", Semicolon: ";",
  Quote: "'", Comma: ",", Period: ".", Slash: "/", Backquote: "`",
  ArrowLeft: "left", ArrowRight: "right", ArrowUp: "up", ArrowDown: "down",
  Tab: "tab", Enter: "enter", Escape: "escape", Space: "space", Backspace: "backspace", Delete: "delete",
  Home: "home", End: "end", PageUp: "pageup", PageDown: "pagedown",
};
for (let n = 0; n <= 9; n++) BY_CODE[`Digit${n}`] = String(n);
for (let n = 1; n <= 12; n++) BY_CODE[`F${n}`] = `f${n}`;

const NAMED = new Set(Object.values(BY_CODE));

/** Puts a written chord into the one form used for matching. Null if it is not a valid chord. */
export function parseChord(text: string): string | null {
  const parts = text.toLowerCase().split("+").map((part) => part.trim());
  const key = parts.pop() ?? "";
  if (!/^[a-z]$/.test(key) && !NAMED.has(key)) return null;
  if (!parts.every((part) => MODIFIERS.includes(part))) return null;
  // A bare letter as a binding would make it impossible to type.
  if (!parts.some((part) => part !== "shift") && !/^f\d+$/.test(key)) return null;
  return [...MODIFIERS.filter((modifier) => parts.includes(modifier)), key].join("+");
}

export function chordOf(event: KeyPress): string | null {
  // Letters go by what the layout types, so AZERTY and Dvorak work. Everything else, and
  // letters that Option turned into a symbol, go by the physical key.
  const key = /^[a-z]$/i.test(event.key)
    ? event.key.toLowerCase()
    : (BY_CODE[event.code] ?? /^Key([A-Z])$/.exec(event.code)?.[1].toLowerCase());
  if (!key) return null;
  const held = { ctrl: event.ctrlKey, alt: event.altKey, shift: event.shiftKey, cmd: event.metaKey };
  return [...MODIFIERS.filter((modifier) => held[modifier as keyof typeof held]), key].join("+");
}

export function defaults(platform: string): Record<ActionId, string | null> {
  const mac = platform === "macos";
  const pick = (onMac: string, elsewhere: string) => (mac ? onMac : elsewhere);
  const tab = (n: number) => pick(`cmd+${n}`, `ctrl+alt+${n}`);
  return {
    palette: pick("cmd+shift+p", "ctrl+shift+p"),
    jump: pick("cmd+j", "ctrl+shift+j"),
    open_folder: pick("cmd+o", "ctrl+shift+o"),
    new_folder: null,
    new_worktree: pick("cmd+shift+n", "ctrl+shift+n"),
    open_worktree: null,
    remove_worktree: null,
    toggle_sidebar: pick("cmd+b", "ctrl+shift+b"),
    new_tab: pick("cmd+t", "ctrl+shift+t"),
    next_tab: "ctrl+tab",
    previous_tab: "ctrl+shift+tab",
    rename_tab: null,
    close_tab: null,
    split_right: pick("cmd+d", "alt+shift+="),
    split_down: pick("cmd+shift+d", "alt+shift+-"),
    close_pane: pick("cmd+w", "ctrl+shift+w"),
    focus_left: pick("alt+cmd+left", "alt+left"),
    focus_right: pick("alt+cmd+right", "alt+right"),
    focus_up: pick("alt+cmd+up", "alt+up"),
    focus_down: pick("alt+cmd+down", "alt+down"),
    // On a Mac the Edit menu has these. Ctrl+C and Ctrl+V are in term.ts, because they depend on
    // whether text is selected.
    copy: pick("", "ctrl+shift+c") || null,
    paste: null,
    find: pick("cmd+f", "ctrl+shift+f"),
    clear: pick("cmd+k", "ctrl+shift+k"),
    zoom_in: pick("cmd+=", "ctrl+="), zoom_out: pick("cmd+-", "ctrl+-"), zoom_reset: pick("cmd+0", "ctrl+0"),
    open_editor: pick("cmd+shift+e", "ctrl+shift+e"),
    settings: pick("cmd+,", "ctrl+,"),
    tab_1: tab(1), tab_2: tab(2), tab_3: tab(3), tab_4: tab(4), tab_5: tab(5),
    tab_6: tab(6), tab_7: tab(7), tab_8: tab(8), tab_9: tab(9),
  };
}

/** The chord for every bound action, plus a sentence for each override that was not usable. */
export function resolve(
  platform: string,
  overrides: Record<string, string | null>,
): { bindings: Map<string, ActionId>; problems: string[] } {
  const base = defaults(platform);
  const own = new Map<ActionId, string>();
  const problems: string[] = [];
  for (const [action, text] of Object.entries(overrides)) {
    if (!(action in base)) {
      problems.push(`The keymap names an unknown action: ${action}`);
      continue;
    }
    const chord = text === null ? null : parseChord(text);
    if (text !== null && chord === null) {
      problems.push(`The keymap has a key that is not valid for ${action}: ${text}`);
      continue;
    }
    base[action as ActionId] = null;
    if (chord) own.set(action as ActionId, chord);
  }
  const bindings = new Map<string, ActionId>();
  for (const [action, chord] of Object.entries(base)) if (chord) bindings.set(parseChord(chord)!, action as ActionId);
  // The user's own keys go in last, so they win over a default on the same chord.
  for (const [action, chord] of own) bindings.set(chord, action);
  return { bindings, problems };
}

/**
 * The user's overrides after giving an action another chord, or none. If a second action had
 * that chord it is left without one, and named in `taken`.
 */
export function rebind(
  platform: string, overrides: Record<string, string | null>, action: ActionId, chord: string | null,
): { keymap: Record<string, string | null>; taken: ActionId | null } {
  const base = defaults(platform);
  const keymap = { ...overrides };
  const set = (id: ActionId, wanted: string | null) => {
    if (wanted === (base[id] && parseChord(base[id]))) delete keymap[id];
    else keymap[id] = wanted;
  };
  const wanted = chord && parseChord(chord);
  const had = wanted ? resolve(platform, overrides).bindings.get(wanted) : undefined;
  const taken = had && had !== action ? had : null;
  if (taken) set(taken, null);
  set(action, wanted);
  return { keymap, taken };
}

const MAC_SYMBOLS: Record<string, string> = {
  ctrl: "⌃", alt: "⌥", shift: "⇧", cmd: "⌘", left: "←", right: "→", up: "↑", down: "↓", tab: "⇥", enter: "↵",
};

export function keyLabel(chord: string, platform: string): string {
  const parts = (parseChord(chord) ?? chord).split("+");
  if (platform === "macos") return parts.map((part) => MAC_SYMBOLS[part] ?? part.toUpperCase()).join("");
  return parts.map((part) => part[0].toUpperCase() + part.slice(1)).join("+");
}

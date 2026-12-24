// The settings dialog. Every change is saved and applied at once.

import { joinArgs, splitArgs } from "./args.ts";
import { show } from "./dialogs.ts";
import { h, icon } from "./dom.ts";
import { type ActionId, chordOf, defaults, keyLabel, parseChord, rebind, resolve } from "./keymap.ts";
import { search } from "./search.ts";
import { NOTES, play, type Sound } from "./sound.ts";
import type { AgentLink, Config } from "./wire.ts";

export type SettingsHooks = {
  /** Saves some settings and resolves with all of them as they are now. */
  change(changes: Partial<Config>): Promise<Config>;
  agents(): Promise<AgentLink[]>;
  /** Adds muxboard's hooks to an agent's own settings, or takes them out. */
  connect(agent: string, on: boolean): Promise<AgentLink[]>;
  openFile(): void;
};

const AGENTS: Record<string, { name: string; help: string }> = {
  claude: { name: "Claude Code", help: "Adds hooks to Claude Code's own settings. It uses them from its next session on." },
  codex: { name: "Codex", help: "Adds hooks to Codex. It asks you to approve them first: enter /hooks in it." },
};
const EDITORS = ["code", "cursor", "windsurf", "zed", "subl"];
const SHELLS: Record<string, string[]> = {
  windows: ["pwsh.exe -NoLogo", "powershell.exe -NoLogo", "cmd.exe", "wsl.exe"],
  macos: ["/bin/zsh", "/bin/bash"],
};

export function showSettings(
  config: Config, mistake: string | null, platform: string, actions: { id: ActionId; title: string }[], hooks: SettingsHooks,
): void {
  const problem = h("p", { class: "problem", role: "alert" }, mistake);
  const fail = (error: unknown): void => {
    problem.textContent = error instanceof Error ? error.message : String(error);
  };
  let last = Promise.resolve();
  /** Saves one change after the other, so that each builds on what the one before it left. */
  const save = (changes: () => Partial<Config>): Promise<void> => {
    problem.textContent = "";
    last = last.then(() => hooks.change(changes())).then((now) => { config = now; }).catch(fail);
    return last;
  };

  const row = (target: string, label: string, help: string, ...control: Node[]) =>
    h("div", { class: "row" },
      h("div", {}, h("label", { for: target }, label), h("p", { class: "help", id: `${target}-help` }, help)),
      h("div", { class: "control" }, ...control));
  const input = (id: string, props: Record<string, unknown>) =>
    h("input", { class: "in", id, autocomplete: "off", spellcheck: "false", "aria-describedby": `${id}-help`, ...props });
  /** Saves a field once it is changed, then shows what was saved. `changes` can say what is wrong instead. */
  const bind = <T extends HTMLElement>(field: T, draw: () => void, changes: () => Partial<Config> | string): T => {
    draw();
    field.addEventListener("change", async () => {
      const wanted = changes();
      if (typeof wanted === "string") return fail(wanted);
      await save(() => wanted);
      draw();
    });
    return field;
  };
  const number = (id: string, [min, max, step]: number[], read: () => number, changes: (value: number) => Partial<Config>) => {
    const field = input(id, { type: "number", min, max, step });
    return bind(field, () => { field.value = String(read()); },
      () => (field.value === "" ? {} : changes(Math.min(max, Math.max(min, field.valueAsNumber)))));
  };
  const command = (id: string, key: "shell" | "editor", placeholder: string, known: string[]) => {
    const field = input(id, { placeholder, list: `${id}-known` });
    bind(field, () => { field.value = joinArgs(config[key]); }, () => {
      const args = splitArgs(field.value);
      return args ? { [key]: args } : "A quote in this command is not closed.";
    });
    return [field, h("datalist", { id: `${id}-known` }, ...known.map((value) => h("option", { value })))];
  };

  // ---------- appearance ----------
  const font = input("set-font", { placeholder: "System monospaced font" });
  bind(font, () => { font.value = config.font_family; }, () => ({ font_family: font.value.trim() }));
  const appearance = [
    row("set-size", "Text size", "In terminals, in pixels.",
      number("set-size", [6, 72, 1], () => Math.round(config.font_size * 10) / 10, (font_size) => ({ font_size }))),
    row("set-font", "Font", "The name of a font on this computer.", font),
    row("set-zoom", "Interface size", "Of the whole window, in percent.",
      number("set-zoom", [50, 300, 10], () => Math.round(config.ui_zoom * 100), (percent) => ({ ui_zoom: percent / 100 }))),
  ];

  // ---------- terminal ----------
  const follow = input("set-integration", { class: "switch", type: "checkbox", role: "switch" });
  bind(follow, () => { follow.checked = config.shell_integration; }, () => ({ shell_integration: follow.checked }));
  const terminal = [
    row("set-shell", "Shell", "For new terminals. Put quotes around a path with spaces.",
      ...command("set-shell", "shell", "System default", SHELLS[platform] ?? [])),
    row("set-integration", "Follow the shell", "Lets it report its folder and the command in progress. For new terminals.", follow),
    row("set-scrollback", "Scrollback", "How many lines each terminal keeps.",
      number("set-scrollback", [0, 100_000, 1000], () => config.scrollback, (lines) => ({ scrollback: Math.round(lines) }))),
    row("set-editor", "Editor", "Opens the files you click. {file} and {line} say where they go, if it needs that.",
      ...command("set-editor", "editor", "VS Code, or a plain text editor", EDITORS)),
  ];

  // ---------- agents ----------
  const links = h("div", {});
  const drawLinks = (agents: AgentLink[]): void => links.replaceChildren(...agents.map(({ agent, connected, note }) => {
    const id = `set-${agent}`;
    const { name, help } = AGENTS[agent] ?? { name: agent, help: "" };
    const field = input(id, { class: "switch", type: "checkbox", role: "switch", checked: connected === true, disabled: connected === null });
    field.addEventListener("change", () => {
      problem.textContent = "";
      field.disabled = true;
      hooks.connect(agent, field.checked).then((now) => {
        drawLinks(now);
        document.getElementById(id)?.focus();
      }, (error) => {
        field.checked = !field.checked;
        field.disabled = false;
        fail(error);
      });
    });
    return row(id, `Status from ${name}`, note ?? help, field);
  }));
  hooks.agents().then(drawLinks, fail);

  const starts = config.start.map((start) => ({ ...start }));
  const startList = h("div", { class: "starts" });
  // A line that is not complete yet stays on screen, but is not saved.
  const saveStarts = () => save(() => ({ start: starts.filter(({ name, command }) => name && command) }));
  const drawStarts = (): void => startList.replaceChildren(
    ...starts.map((start, i) => {
      const part = (key: "name" | "command", label: string) => {
        const field = h("input", { class: "in", value: start[key], placeholder: label, "aria-label": label, autocomplete: "off", spellcheck: "false" });
        field.addEventListener("change", () => {
          start[key] = field.value.trim();
          void saveStarts();
        });
        return field;
      };
      return h("div", {}, part("name", "Name"), part("command", "Command"),
        h("button", { class: "dismiss", title: "Remove", "aria-label": `Remove ${start.name}`, onclick: () => {
          starts.splice(i, 1);
          drawStarts();
          void saveStarts();
        } }, icon("x")));
    }),
    h("button", { class: "btn", onclick: () => {
      starts.push({ name: "", command: "" });
      drawStarts();
      startList.querySelector<HTMLElement>(":scope > div:last-of-type input")?.focus();
    } }, icon("plus"), "Add"));
  drawStarts();

  const named = (sound: string) => h("option", { value: sound }, sound[0].toUpperCase() + sound.slice(1));
  const sounds = h("select", { class: "in", id: "set-sound", "aria-describedby": "set-sound-help" },
    named("none"), h("option", { value: "system" }, "System default"), ...Object.keys(NOTES).map(named));
  const again = h("button", { class: "btn", onclick: () => play(sounds.value as Sound) }, "Play");
  bind(sounds, () => {
    sounds.value = config.notification_sound;
    again.disabled = !(sounds.value in NOTES);
  }, () => ({ notification_sound: sounds.value as Sound }));
  sounds.addEventListener("change", () => play(sounds.value as Sound));

  const agents = [
    links,
    row("set-sound", "Sound", "Plays when an agent in another pane needs you. The system default plays only while you use another app.",
      h("div", { class: "pick" }, sounds, icon("caret")), again),
    h("h3", {}, "New worktrees can start with"),
    startList,
  ];

  // ---------- keys ----------
  const filter = input("set-filter", { placeholder: "Search", "aria-label": "Search the keys", type: "search" });
  const said = h("p", { class: "help", role: "status" });
  const HOW = "Click a key to change it. Then press the new one, Backspace for none, or Escape to keep it.";
  said.textContent = HOW;
  const keys = h("div", { class: "keys" });
  let listening: { id: ActionId; button: HTMLElement; label: string } | null = null;
  const stopListening = (): void => {
    if (listening) listening.button.textContent = listening.label;
    listening = null;
  };
  const buttonOf = (id: ActionId) => keys.querySelector<HTMLElement>(`[data-key="${id}"]`);
  const listen = (id: ActionId): void => {
    const button = buttonOf(id);
    // First, because the button that loses the keyboard stops listening. A click alone does not move it on a Mac.
    button?.focus();
    stopListening();
    if (!button) return;
    listening = { id, button, label: button.textContent ?? "" };
    button.textContent = "Press the new key";
  };
  const drawKeys = (): void => {
    const waiting = listening?.id;
    // The row that has the keyboard. Its "Reset" may be gone afterwards.
    const here = document.activeElement?.closest(".keys > div")?.querySelector<HTMLElement>("[data-key]")?.dataset.key as ActionId | undefined;
    const chords = new Map([...resolve(platform, config.keymap).bindings].map(([chord, id]) => [id, chord]));
    keys.replaceChildren(...search(actions, filter.value).map(({ id, title }) => {
      const chord = chords.get(id);
      const label = chord ? keyLabel(chord, platform) : "None";
      return h("div", {}, h("span", {}, title),
        id in config.keymap && h("button", { class: "reset", "aria-label": `Reset ${title}`, onclick: () => void setKey(id, defaults(platform)[id]) }, "Reset"),
        h("button", { class: "btn", "data-key": id, "aria-label": `${title}: ${label}`, onclick: () => listen(id) }, label));
    }));
    if (waiting) listen(waiting);
    else if (here) buttonOf(here)?.focus();
  };
  const setKey = async (id: ActionId, chord: string | null): Promise<void> => {
    stopListening();
    let taken: ActionId | null = null;
    await save(() => {
      const next = rebind(platform, config.keymap, id, chord);
      taken = next.taken;
      return { keymap: next.keymap };
    });
    drawKeys();
    said.textContent = taken ? `“${actions.find((action) => action.id === taken)?.title}” had this key and has none now.` : HOW;
  };
  keys.addEventListener("keydown", (event) => {
    if (!listening) return;
    event.preventDefault();
    const chord = chordOf(event);
    if (chord === "escape") stopListening();
    else if (chord === "backspace" || chord === "delete") void setKey(listening.id, null);
    else if (chord && parseChord(chord)) void setKey(listening.id, chord);
    else if (chord) said.textContent = `That needs ${platform === "macos" ? "⌘, ⌃ or ⌥" : "Ctrl or Alt"} with it, or a function key.`;
  });
  keys.addEventListener("focusout", stopListening);
  filter.addEventListener("input", drawKeys);
  drawKeys();

  // ---------- the dialog ----------
  const pages: [string, Node[]][] = [["Appearance", appearance], ["Terminal", terminal], ["Agents", agents], ["Keys", [filter, said, keys]]];
  const panels = pages.map(([name, content]) => h("section", { "aria-label": name }, ...content));
  const tabs = pages.map(([name], i) => h("button", { "data-page": name.toLowerCase(), onclick: () => choose(i) }, name));
  const choose = (at: number): void => {
    panels.forEach((panel, i) => { panel.hidden = i !== at; });
    tabs.forEach((tab, i) => tab.setAttribute("aria-current", String(i === at)));
  };
  choose(0);
  const dialog = h("dialog", { class: "dlg set", "aria-labelledby": "set-title" },
    h("nav", {}, h("h2", { id: "set-title" }, "Settings"), ...tabs,
      h("button", { class: "file", onclick: () => {
        dialog.close();
        hooks.openFile();
      } }, "Open config.json")),
    h("div", { class: "page" }, ...panels, problem,
      h("div", { class: "btns" }, h("button", { class: "btn pri", onclick: () => dialog.close() }, "Done"))));
  dialog.addEventListener("click", (event) => {
    if (event.target === dialog) dialog.close(); // The backdrop counts as the dialog itself.
  });
  show(dialog);
}

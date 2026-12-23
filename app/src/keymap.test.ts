import assert from "node:assert/strict";
import { test } from "node:test";
import { type KeyPress, chordOf, defaults, keyLabel, parseChord, rebind, resolve } from "./keymap.ts";

function press(key: string, code: string, mods = ""): KeyPress {
  return {
    key, code,
    ctrlKey: mods.includes("c"), shiftKey: mods.includes("s"), altKey: mods.includes("a"), metaKey: mods.includes("m"),
  };
}

test("a chord is normalised whatever order or case it is written in", () => {
  assert.equal(parseChord("Shift+Ctrl+P"), "ctrl+shift+p");
  assert.equal(parseChord("cmd + alt + Left"), "alt+cmd+left");
  assert.equal(parseChord("alt+shift+="), "alt+shift+=");
});

test("a chord that makes no sense is refused", () => {
  for (const bad of ["", "p", "shift+p", "ctrl", "ctrl+", "hyper+p", "ctrl+pp", "p+ctrl+x"]) assert.equal(parseChord(bad), null, bad);
});

test("key presses become chords", () => {
  assert.equal(chordOf(press("P", "KeyP", "cs")), "ctrl+shift+p");
  assert.equal(chordOf(press("ArrowLeft", "ArrowLeft", "a")), "alt+left");
  assert.equal(chordOf(press("Tab", "Tab", "cs")), "ctrl+shift+tab");
});

test("a shifted symbol is matched by its key, not by what it types", () => {
  assert.equal(chordOf(press("+", "Equal", "as")), "alt+shift+=");
  assert.equal(chordOf(press("_", "Minus", "as")), "alt+shift+-");
  assert.equal(chordOf(press("¡", "Digit1", "ca")), "ctrl+alt+1");
});

test("letters follow the keyboard layout, not the key position", () => {
  assert.equal(chordOf(press("a", "KeyQ", "m")), "cmd+a", "AZERTY");
});

test("Option on a Mac changes the letter typed, so the key position is used", () => {
  assert.equal(chordOf(press("∂", "KeyD", "am")), "alt+cmd+d");
});

test("a modifier alone is not a chord", () => {
  assert.equal(chordOf(press("Shift", "ShiftLeft", "s")), null);
});

test("every default parses, and no chord is used twice", () => {
  for (const platform of ["macos", "windows"] as const) {
    const { bindings, problems } = resolve(platform, {});
    assert.deepEqual(problems, []);
    const wanted = Object.values(defaults(platform)).filter(Boolean).length;
    assert.equal(bindings.size, wanted, platform);
  }
});

test("platforms have their own defaults", () => {
  assert.equal(resolve("macos", {}).bindings.get("cmd+d"), "split_right");
  assert.equal(resolve("windows", {}).bindings.get("alt+shift+="), "split_right");
  assert.equal(resolve("linux", {}).bindings.get("alt+shift+="), "split_right", "Linux uses the Windows keys");
});

test("an override replaces the default and null removes it", () => {
  const { bindings } = resolve("windows", { split_right: "ctrl+shift+r", close_pane: null });
  assert.equal(bindings.get("ctrl+shift+r"), "split_right");
  assert.equal(bindings.get("alt+shift+="), undefined);
  assert.equal(bindings.get("ctrl+shift+w"), undefined);
});

test("an override takes a chord away from the action that had it by default", () => {
  const { bindings, problems } = resolve("windows", { split_right: "ctrl+shift+w" });
  assert.equal(bindings.get("ctrl+shift+w"), "split_right");
  assert.deepEqual(problems, []);
});

test("mistakes in the overrides are reported and the default stays", () => {
  const { bindings, problems } = resolve("windows", { split_rihgt: "ctrl+r", close_pane: "ctrl+nope" });
  assert.equal(bindings.get("ctrl+shift+w"), "close_pane");
  assert.equal(problems.length, 2);
  assert.match(problems[0], /split_rihgt/);
  assert.match(problems[1], /ctrl\+nope/);
});

test("labels look native on each platform", () => {
  assert.equal(keyLabel("cmd+shift+d", "macos"), "⇧⌘D");
  assert.equal(keyLabel("alt+cmd+left", "macos"), "⌥⌘←");
  assert.equal(keyLabel("ctrl+shift+d", "windows"), "Ctrl+Shift+D");
  assert.equal(keyLabel("alt+shift+=", "windows"), "Alt+Shift+=");
});

test("a new key for an action is taken from the one that had it, which is named", () => {
  const { keymap, taken } = rebind("windows", {}, "split_right", "ctrl+shift+f");
  assert.deepEqual(keymap, { split_right: "ctrl+shift+f", find: null });
  assert.equal(taken, "find");
  const { bindings } = resolve("windows", keymap);
  assert.equal(bindings.get("ctrl+shift+f"), "split_right");
  assert.ok(![...bindings.values()].includes("find"));
});

test("going back to the default key leaves nothing in the settings", () => {
  const { keymap, taken } = rebind("macos", { palette: "cmd+k", clear: null }, "palette", "shift+cmd+p");
  assert.deepEqual([keymap, taken], [{ clear: null }, null]);
  assert.deepEqual(rebind("windows", { new_folder: "ctrl+n" }, "new_folder", null).keymap, {}, "it has no key by default");
});

test("an action can be left without a key", () => {
  assert.deepEqual(rebind("windows", {}, "close_pane", null), { keymap: { close_pane: null }, taken: null });
});

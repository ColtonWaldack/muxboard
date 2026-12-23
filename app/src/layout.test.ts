import assert from "node:assert/strict";
import { test } from "node:test";
import { layout, neighbour, setRatio, textSize } from "./layout.ts";
import type { Tree } from "./model.ts";

const leaf = (pane: number): Tree => ({ type: "leaf", pane });
const split = (dir: "right" | "down", ratio: number, a: Tree, b: Tree): Tree => ({ type: "split", dir, ratio, a, b });

// 1 | 2
//   | 3
const tree = split("right", 0.6, leaf(1), split("down", 0.25, leaf(2), leaf(3)));

test("a single pane fills the whole area", () => {
  assert.deepEqual(layout(leaf(7)), { panes: [{ pane: 7, x: 0, y: 0, w: 1, h: 1 }], splits: [] });
});

test("nested splits become rectangles in reading order", () => {
  assert.deepEqual(layout(tree).panes, [
    { pane: 1, x: 0, y: 0, w: 0.6, h: 1 },
    { pane: 2, x: 0.6, y: 0, w: 0.4, h: 0.25 },
    { pane: 3, x: 0.6, y: 0.25, w: 0.4, h: 0.75 },
  ]);
});

test("each split reports its path, area and ratio", () => {
  assert.deepEqual(layout(tree).splits, [
    { path: [], dir: "right", ratio: 0.6, x: 0, y: 0, w: 1, h: 1 },
    { path: [1], dir: "down", ratio: 0.25, x: 0.6, y: 0, w: 0.4, h: 1 },
  ]);
});

test("neighbours are found by direction", () => {
  assert.equal(neighbour(tree, 1, "right"), 2, "the top-most of several touching panes");
  assert.equal(neighbour(tree, 2, "left"), 1);
  assert.equal(neighbour(tree, 3, "left"), 1);
  assert.equal(neighbour(tree, 2, "down"), 3);
  assert.equal(neighbour(tree, 3, "up"), 2);
});

test("there is no neighbour past the edge", () => {
  assert.equal(neighbour(tree, 1, "left"), null);
  assert.equal(neighbour(tree, 1, "up"), null);
  assert.equal(neighbour(leaf(1), 1, "right"), null);
});

test("a ratio is set by path and clamped like the daemon clamps it", () => {
  const copy = structuredClone(tree);
  setRatio(copy, [1], 0.99);
  assert.equal(layout(copy).splits[1].ratio, 0.9);
  assert.equal(layout(copy).splits[0].ratio, 0.6);
});

test("a terminal gets as many columns and rows as there is room for", () => {
  const cell = { width: 8, height: 16 };
  assert.deepEqual(textSize({ width: 654, height: 330.5 }, cell, 14), { cols: 80, rows: 20 });
  assert.deepEqual(textSize({ width: 653.9, height: 319.9 }, cell, 14), { cols: 79, rows: 19 });
  assert.deepEqual(textSize({ width: 640, height: 320 }, cell, 0), { cols: 80, rows: 20 });
});

test("a terminal is never too small to use, and waits until the size of its text is known", () => {
  assert.deepEqual(textSize({ width: 5, height: 3 }, { width: 8, height: 16 }, 14), { cols: 2, rows: 1 });
  assert.equal(textSize({ width: 640, height: 320 }, { width: 0, height: 0 }, 14), null);
});

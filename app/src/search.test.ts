import assert from "node:assert/strict";
import { test } from "node:test";
import { search } from "./search.ts";

const items = ["Split right", "Split down", "New tab", "Close pane", "feat/tab-strip", "Rename tab"].map((title) => ({ title }));
const titles = (query: string) => search(items, query).map((i) => i.title);

test("an empty query keeps every item in its order", () => {
  assert.deepEqual(titles("  "), items.map((i) => i.title));
});

test("a match at the start of a title comes first, then at the start of a word, then anywhere", () => {
  assert.deepEqual(search([{ title: "Rapid" }, { title: "Pick a pi" }, { title: "Pine" }], "pi").map((i) => i.title), ["Pick a pi", "Pine", "Rapid"]);
  assert.deepEqual(titles("tab"), ["New tab", "feat/tab-strip", "Rename tab"]);
});

test("case does not matter and every word of the query has to match", () => {
  assert.deepEqual(titles("SPLIT d"), ["Split down"]);
  assert.deepEqual(titles("split pane"), []);
});

import assert from "node:assert/strict";
import { test } from "node:test";
import { isKnown, localName, slug, suggest } from "./branches.ts";

// The same cases as in crates/core/src/gitx.rs, which decides what the folder is really called.
test("a worktree's folder is named after the whole branch", () => {
  assert.equal(slug("feat/receipt-ocr"), "feat-receipt-ocr");
  assert.equal(slug("fix_1.2"), "fix_1.2");
  assert.equal(slug("größe/日本"), "größe-日本");
  assert.equal(slug('a:b*c?"<>|\\d'), "a-b-c-d");
  assert.equal(slug("release/v1."), "release-v1");
  assert.equal(slug("con"), "con-");
  assert.equal(slug("///"), "worktree");
});

test("a branch is known by its own name, here or on a remote", () => {
  const branches = { local: ["main", "feat/csv"], remote: ["origin/theirs", "origin/feat/x"], open: [], current: "main" };
  for (const name of ["main", "feat/csv", "theirs", "feat/x"]) assert.ok(isKnown(branches, name), name);
  for (const name of ["", "csv", "x", "feat", "origin"]) assert.ok(!isKnown(branches, name), name);
  assert.equal(localName(branches, "origin/feat/x"), "feat/x");
  assert.equal(localName(branches, "feat/csv"), "feat/csv");
  assert.equal(localName({ ...branches, local: ["origin/theirs"] }, "origin/theirs"), "origin/theirs");
});

test("part of a name suggests branches by their local names, those that are here first", () => {
  const known = {
    local: ["feat/receipt-ocr", "main", "fix/receipt-total"], remote: ["origin/main", "origin/receipt-export", "fork/receipt-export"], open: ["main"], current: "main",
  };
  const titles = (typed: string) => suggest(known, typed).map(({ title }) => title);
  assert.deepEqual(titles("receipt"), ["receipt-export", "feat/receipt-ocr", "fix/receipt-total"], "a name that starts with it wins, and nothing is listed twice");
  assert.deepEqual(titles("ocr feat"), ["feat/receipt-ocr"]);
  assert.deepEqual(titles("rtotal"), ["fix/receipt-total"]);
  assert.deepEqual(titles("origin/rec"), ["receipt-export", "feat/receipt-ocr", "fix/receipt-total"], "with the remote's name in front");
  assert.deepEqual(suggest(known, "main"), [{ title: "main", note: "has a worktree" }]);
  assert.deepEqual(suggest(known, "export"), [{ title: "receipt-export", note: "on origin" }]);
});

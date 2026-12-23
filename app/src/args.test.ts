import assert from "node:assert/strict";
import { test } from "node:test";
import { joinArgs, splitArgs } from "./args.ts";

test("a command line is split at spaces, except inside quotes", () => {
  assert.deepEqual(splitArgs("  pwsh.exe   -NoLogo "), ["pwsh.exe", "-NoLogo"]);
  assert.deepEqual(splitArgs('"C:\\Program Files\\Git\\bin\\bash.exe" --login'), ["C:\\Program Files\\Git\\bin\\bash.exe", "--login"]);
  assert.deepEqual(splitArgs("idea --line {line} '{file}'"), ["idea", "--line", "{line}", "{file}"]);
  assert.deepEqual(splitArgs('--name="My shell" ""'), ["--name=My shell", ""]);
  assert.deepEqual(splitArgs("   "), []);
});

test("a quote that is not closed is a mistake", () => {
  assert.equal(splitArgs('"C:\\Program Files\\bash.exe --login'), null);
});

test("arguments written as a command line are read back the same", () => {
  for (const args of [[], ["bash"], ["C:\\my tools\\x.exe", "-a", ""], ['say "hi"', "it's", `both ' and "`], ["C:\\ends in\\"]]) {
    assert.deepEqual(splitArgs(joinArgs(args)), args, joinArgs(args));
  }
  assert.equal(joinArgs(["pwsh.exe", "-NoLogo"]), "pwsh.exe -NoLogo", "no quotes where none are needed");
});

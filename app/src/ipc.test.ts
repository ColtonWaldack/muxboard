import assert from "node:assert/strict";
import { test } from "node:test";

const calls: unknown[] = [];
Object.assign(globalThis, { window: { __TAURI_INTERNALS__: { invoke: async (command: string, args: unknown) => {
  calls.push([command, args]);
  return "C:\\work";
} } } });
const { backend } = await import("./ipc.ts");

test("a folder is picked with the system's own dialog", async () => {
  calls.length = 0;
  assert.equal(await backend.pickFolder(), "C:\\work");
  assert.deepEqual(calls, [["plugin:dialog|open", { options: { directory: true, title: "Open folder" } }]]);
});

test("a notification is silent unless a sound is wanted", async () => {
  calls.length = 0;
  await backend.notify("Claude needs you", "Run npm test?", false);
  await backend.notify("Claude is done", "", true);
  assert.deepEqual(calls, [
    ["plugin:notification|notify", { options: { title: "Claude needs you", body: "Run npm test?" } }],
    ["plugin:notification|notify", { options: { title: "Claude is done", body: "", sound: "Default" } }],
  ]);
});

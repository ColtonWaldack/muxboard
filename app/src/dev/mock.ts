// A sample scene, for looking at the interface without a daemon. Folders and tabs can
// be arranged. Other requests are accepted and ignored, apart from attaching to a pane, which
// prints that pane's text. `scripts/demo.mjs` changes the scene through `window.scene`.
// Options in the page address: &platform=macos|windows, and &old for a background process of another version

import type { Folder, Id, Model, Pane, PaneState, Tab, Tree, Workspace } from "../model.ts";
import { leaves } from "../status.ts";
import { type AgentLink, type Backend, DEFAULT_CONFIG, type Handlers, type Settings } from "../wire.ts";
import { browserWindow } from "./window.ts";

const HOME = "/Users/sam";
const LEDGER = `${HOME}/code/ledger-api.worktrees/csv-import`;
const MIN = 60_000;
const now = Date.now();

const panes: Pane[] = [];
let nextId = 100;

function pane(running: string, cwd: string, state: PaneState = { state: "idle" }, title: string | null = null): Id {
  const id = nextId++;
  panes.push({ id, command: ["zsh"], cwd, branch: null, running, exit_code: null, title, prompt: null, dormant: false, ...state } as Pane);
  return id;
}

function tab(name: string, layout: Tree, focused_pane: Id, statuses: Record<string, string> = {}): Tab {
  return { id: nextId++, name, layout, focused_pane, statuses };
}

const leaf = (id: Id): Tree => ({ type: "leaf", pane: id });

function workspace(repo: Id, branch: string, tabs: Tab[]): Workspace {
  return {
    id: nextId++, repo, folder: `${HOME}/code/${branch}`, branch,
    is_worktree: branch !== "main", tabs, active_tab: tabs[0].id,
  };
}

/** A checkout with one tab. An agent's tab goes by its session's title. */
function simple(repo: Id, branch: string, running: string, state?: PaneState, title?: string): Workspace {
  const id = pane(running, `${HOME}/code/${branch}`, state, title);
  return workspace(repo, branch, [tab("", leaf(id), id)]);
}

const agent = pane("claude", LEDGER, { state: "idle" }, "CSV import for bank statements");
const tests = pane("cargo", LEDGER);
const migration = pane("claude", `${LEDGER}/migrations`,
  { state: "needs", kind: "permission", text: "Allow Bash? sqlx migrate run", since: now - 1.2 * MIN }, "Import batches migration");
const csv = tab("", {
  type: "split", dir: "right", ratio: 0.55, a: leaf(agent),
  b: { type: "split", dir: "down", ratio: 0.5, a: leaf(tests), b: leaf(migration) },
}, agent, { tests: "1 test failing" });
const server = pane("npm run dev", LEDGER);
const servers = tab("Dev server", leaf(server), server);

const shell = simple(4, "sam", "zsh");
Object.assign(shell, { branch: null, folder: HOME, is_worktree: false });
const main = simple(1, "main", "zsh");
const ledger = workspace(1, "feat/csv-import", [csv, servers]);
const rounding = simple(1, "fix/rounding-errors", "claude", { state: "working", since: now - 14.5 * MIN }, "Rounding errors in VAT totals");
const checkout = simple(2, "feat/checkout-redesign", "claude",
  { state: "needs", kind: "done", text: "The new address form is ready to look at", since: now - 12.5 * MIN }, "Checkout address form");
const review = simple(2, "review/pr-218", "claude", { state: "idle" }, "Review of the search rewrite");
const vite = simple(2, "chore/upgrade-vite", "codex", { state: "working", since: now - 3.5 * MIN }, "Upgrade to Vite 8");
const infra = simple(3, "main", "ssh");
const ids = (...list: Workspace[]): Id[] => list.flatMap((w) => w.tabs.map((t) => t.id));
const folder = (name: string, root: string | null, tabs: Id[], collapsed = false): Folder => ({ id: nextId++, name, root, own: root === null, collapsed, tabs });

const model: Model = {
  repos: [
    { id: 1, root: `${HOME}/code/ledger-api`, name: "ledger-api", git: true },
    { id: 2, root: `${HOME}/code/storefront-web`, name: "storefront-web", git: true },
    { id: 3, root: `${HOME}/code/infra`, name: "infra", git: true },
    { id: 4, root: HOME, name: "sam", git: false },
  ],
  workspaces: [shell, main, ledger, rounding, checkout, review, vite, infra],
  folders: [
    folder("Release 2.4", null, [csv.id, ...ids(checkout)]),
    folder("Reviews", null, ids(review)),
    folder("ledger-api", `${HOME}/code/ledger-api`, [...ids(main), servers.id, ...ids(rounding)]),
    folder("storefront-web", `${HOME}/code/storefront-web`, ids(vite)),
    folder("infra", `${HOME}/code/infra`, ids(infra), true),
  ],
  loose: ids(shell),
  panes,
  next_id: nextId,
};

const E = "\x1b[";
const dim = (s: string) => `${E}90m${s}${E}0m`;
const bold = (s: string) => `${E}1m${s}${E}0m`;
const green = (s: string) => `${E}32m${s}${E}0m`;
const red = (s: string) => `${E}31m${s}${E}0m`;
const blue = (s: string) => `${E}34m${s}${E}0m`;
const added = (s: string) => `${E}48;2;36;49;42m${E}32m${s}${E}K${E}0m`;
const removed = (s: string) => `${E}48;2;51;36;36m${E}31m${s}${E}K${E}0m`;

const text: Record<Id, string[]> = {
  [agent]: [
    `${dim(">")} Add CSV import for bank statements. Dedupe on date, amount and payee.`, "",
    `${green("●")} I'll start with the row parser, then wire dedupe into the import command.`, "",
    `${green("●")} ${bold("Read")}(src/import/mod.rs)`, dim("  └ 212 lines"), "",
    `${green("●")} ${bold("Update")}(src/import/csv.rs)`, dim("  └ Added 3 lines, removed 1"),
    `${dim("     58 ")}  fn parse_row(record: &StringRecord) -> Result<Txn> {`,
    removed("     59 -     let amount = record[2].parse::<f64>()?;"),
    added("     59 +     let amount = Decimal::from_str(record[2].trim())?;"),
    added("     60 +     let payee = normalise_payee(&record[3]);"),
    `${dim("     61 ")}      Ok(Txn { date, amount, payee })`, "",
    `${green("●")} The dedupe key is (date, amount, payee). Two coffees on the same day for`,
    "  the same amount would collapse into one, so I'm adding the statement row",
    "  number as a tiebreaker.", "",
    `${blue("✻")} Wiring dedupe into the import command… ${dim("(2m 14s · esc to interrupt)")}`, "",
    `${dim(">")} `,
  ],
  [tests]: [
    `${dim("$")} cargo watch -x "test import"`, dim("[Running 'cargo test import']"),
    `${green("   Compiling")} ledger-api v0.4.2`, `${green("    Finished")} test profile in 6.41s`, "",
    "running 3 tests",
    `test import::csv::parses_quoted_fields ... ${green("ok")}`,
    `test import::dedupe::same_day_same_amount ... ${red("FAILED")}`,
    `test import::dedupe::drops_exact_repeat ... ${green("ok")}`, "",
    `test result: ${red("FAILED")}. 2 passed; 1 failed`, dim("[Watching for changes]"),
  ],
  [migration]: [
    `${green("●")} The migration is written. I need to run it against the dev`, "  database before the import tests can pass.", "",
    bold("Bash command"), "", "  sqlx migrate run --database-url $DEV_DATABASE_URL", dim("  Apply 0007_import_batches.sql"), "",
    "Do you want to proceed?", blue("❯ 1. Yes"), "  2. Yes, and don't ask again for sqlx commands in this folder",
    `  3. No, and tell Claude what to do differently ${dim("(esc)")}`,
  ],
};

const mode = new URLSearchParams(location.search);
const settings: Settings = {
  config: { ...DEFAULT_CONFIG, start: [{ name: "Claude Code", command: "claude" }, { name: "Codex", command: "codex" }] }, mistake: null, notice: null,
};
const agents: AgentLink[] = [{ agent: "claude", connected: true, note: null }, { agent: "codex", connected: false, note: null }];
const answers: Record<string, unknown> = {
  settings,
  agents,
  branches: { local: ["feat/csv-import", "main", "fix/rounding-errors"], remote: ["origin/main", "origin/feat/receipt-ocr"], open: ["main", "feat/csv-import", "fix/rounding-errors"], current: "main" },
  project: {
    content: "", trusted: false, project: {
      commands: [
        { name: "Run the tests", command: "cargo watch -x test", confirm: false },
        { name: "Reset the dev database", command: "sqlx database reset -y", confirm: true },
      ],
      worktree: { setup: "cp ../../ledger-api/.env . && cargo fetch", layout: [{ split: "right", run: "cargo watch -x test" }] },
    },
  },
  worktree_create: { tab: csv.id, setup_skipped: false },
  worktrees: [{ folder: `${HOME}/code/ledger-api.worktrees/old`, branch: "chore/old" }],
};

let handlers: Handlers | null = null;
const show = (): void => handlers?.onModel(structuredClone(model));
const print = (id: Id, data: string): void => handlers?.onOutput(id, new TextEncoder().encode(data), false);
Object.assign(window, { scene: { model, answers, text, pane, tab, leaf, workspace, show, print } });

const folderOf = (id: unknown): Folder => model.folders.find((one) => one.id === id)!;
const tabOf = (id: unknown): Tab => model.workspaces.flatMap((w) => w.tabs).find((one) => one.id === id)!;
/** What the daemon would do with the requests that arrange the sidebar. */
const changes: Record<string, (request: Record<string, unknown>) => unknown> = {
  new_folder({ name }) {
    const made = folder(String(name), null, []);
    model.folders.unshift(made);
    return { folder: made.id };
  },
  change_settings({ changes }) {
    settings.config = { ...settings.config, ...(changes as object) };
    return structuredClone(settings);
  },
  connect_agent({ agent, on }) {
    agents.find((one) => one.agent === agent)!.connected = Boolean(on);
    return agents;
  },
  rename_folder: ({ folder, name }) => void (folderOf(folder).name = String(name)),
  collapse_folder: ({ folder, collapsed }) => void (folderOf(folder).collapsed = Boolean(collapsed)),
  rename_tab: ({ tab, name }) => void (tabOf(tab).name = String(name)),
  move_tab({ tab, folder, index }) {
    for (const list of [model.loose, ...model.folders.map((one) => one.tabs)]) if (list.includes(tab as Id)) list.splice(list.indexOf(tab as Id), 1);
    (folder === null ? model.loose : folderOf(folder).tabs).splice(Number(index), 0, tab as Id);
  },
};

export const backend: Backend = {
  ...browserWindow,
  environment: async () => ({ home: HOME, platform: mode.get("platform") ?? "windows" }),
  async connect(h) {
    if (mode.has("old")) throw new Error("protocol version mismatch: the daemon speaks 3, the client 4");
    if (mode.has("copy")) throw new Error("the background process belongs to another copy of muxboard");
    handlers = h;
  },
  async request<T>(request: { type: string } & Record<string, unknown>) {
    const answer = changes[request.type]?.(request);
    if (request.type === "subscribe" || request.type in changes) show();
    if (answer !== undefined) return answer as T;
    if (request.type === "attach") {
      const id = request.pane as Id;
      handlers?.onOutput(id, new TextEncoder().encode((text[id] ?? [`${dim("$")} `]).join("\r\n")), false);
    }
    return answers[request.type] as T;
  },
  tell(request: { type: string } & Record<string, unknown>) {
    // Which pane has the keyboard is all that is kept.
    const at = request.type === "focus" && model.workspaces.flatMap((w) => w.tabs).find((one) => leaves(one.layout).includes(request.pane as Id));
    if (at) at.focused_pane = request.pane as Id;
  },
  write() {},
};
if (!localStorage.getItem("tab")) localStorage.setItem("tab", String(csv.id));

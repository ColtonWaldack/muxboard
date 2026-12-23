// The daemon's model as it arrives in JSON. Mirrors crates/core/src/model.rs.

export type Id = number;
export type Dir = "right" | "down";

export type Tree =
  | { type: "split"; dir: Dir; ratio: number; a: Tree; b: Tree }
  | { type: "leaf"; pane: Id };

/** `since` is Unix time in milliseconds. */
export type PaneState =
  | { state: "idle" }
  | { state: "working"; since: number }
  | { state: "needs"; kind: "permission" | "done"; text: string; since: number };

export type Pane = PaneState & {
  id: Id;
  command: string[];
  cwd: string;
  branch: string | null;
  running: string | null;
  exit_code: number | null;
  /** What the agent in it calls its session. */
  title: string | null;
  /** The start of the first prompt, for agents that do not name their sessions. */
  prompt: string | null;
  /** Nothing has been started in it yet. Attaching to it does that. */
  dormant: boolean;
};

/** `name` is the one the user gave it, or empty. `statuses` are short texts that scripts show. */
export type Tab = { id: Id; name: string; layout: Tree; focused_pane: Id; statuses: Record<string, string> };

/** A folder in the sidebar. `root` is the repo it was made for, if it was. */
export type Folder = { id: Id; name: string; root: string | null; own: boolean; collapsed: boolean; tabs: Id[] };

export type Workspace = {
  id: Id;
  repo: Id;
  folder: string;
  branch: string | null;
  is_worktree: boolean;
  tabs: Tab[];
  active_tab: Id;
};

/** `git` is false for a plain folder. */
export type Repo = { id: Id; root: string; name: string; git: boolean };

/** `loose` are the tabs outside any folder. The sidebar shows them first. */
export type Model = { repos: Repo[]; workspaces: Workspace[]; panes: Pane[]; folders: Folder[]; loose: Id[]; next_id: Id };

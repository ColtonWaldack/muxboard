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
  /** Nothing has been started in it yet. Attaching to it does that. */
  dormant: boolean;
};

export type Tab = { id: Id; name: string; layout: Tree; focused_pane: Id };

export type Workspace = {
  id: Id;
  repo: Id;
  folder: string;
  branch: string | null;
  is_worktree: boolean;
  tabs: Tab[];
  active_tab: Id;
  statuses: Record<string, string>;
};

/** `git` is false for a plain folder. */
export type Repo = { id: Id; root: string; name: string; git: boolean };

export type Model = { repos: Repo[]; workspaces: Workspace[]; panes: Pane[]; next_id: Id };

// The daemon's model as it arrives in JSON. Mirrors crates/core/src/model.rs.

export type Id = number;

export type Node =
  | { type: "split"; dir: "right" | "down"; ratio: number; a: Node; b: Node }
  | { type: "leaf"; pane: Id };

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
};

export type Tab = { id: Id; name: string; layout: Node; focused_pane: Id };

export type Workspace = {
  id: Id;
  repo: Id;
  folder: string;
  is_worktree: boolean;
  tabs: Tab[];
  active_tab: Id;
  statuses: Record<string, string>;
};

export type Repo = { id: Id; root: string; name: string };

export type Model = { repos: Repo[]; workspaces: Workspace[]; panes: Pane[]; next_id: Id };

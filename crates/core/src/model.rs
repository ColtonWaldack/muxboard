//! Workspaces, tabs, split trees and panes, and the operations on them.
//! Pure data: no I/O, no processes.

use crate::paths::same_path;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub type Id = u32;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Dir {
    Right,
    Down,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Node {
    Split { dir: Dir, ratio: f32, a: Box<Node>, b: Box<Node> },
    Leaf { pane: Id },
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NeedKind {
    Permission,
    Done,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum PaneState {
    #[default]
    Idle,
    /// `since` is Unix time in milliseconds, here and below.
    Working { since: u64 },
    Needs { kind: NeedKind, text: String, since: u64 },
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Pane {
    pub id: Id,
    /// What the pane runs. Empty means the default shell.
    pub command: Vec<String>,
    pub cwd: String,
    pub branch: Option<String>,
    pub running: Option<String>,
    #[serde(flatten)]
    pub state: PaneState,
    pub exit_code: Option<i32>,
    /// Nothing has been started in it yet. That happens when someone looks at it.
    #[serde(default)]
    pub dormant: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Tab {
    pub id: Id,
    pub name: String,
    pub layout: Node,
    pub focused_pane: Id,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Workspace {
    pub id: Id,
    pub repo: Id,
    pub folder: String,
    /// The branch checked out in `folder`. None when it is not a git repo or not known yet.
    #[serde(default)]
    pub branch: Option<String>,
    pub is_worktree: bool,
    pub tabs: Vec<Tab>,
    pub active_tab: Id,
    pub statuses: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Repo {
    pub id: Id,
    pub root: String,
    pub name: String,
    /// Whether it is a git repo, rather than a plain folder.
    #[serde(default)]
    pub git: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Model {
    pub repos: Vec<Repo>,
    pub workspaces: Vec<Workspace>,
    #[serde(with = "panes_as_list")]
    pub panes: BTreeMap<Id, Pane>,
    pub next_id: Id,
}

/// Panes travel as a list. A JSON object keyed by number does not survive the buffering serde
/// does for tagged enums, which every protocol message goes through.
mod panes_as_list {
    use super::{Id, Pane};
    use serde::{Deserialize, Deserializer, Serializer};
    use std::collections::BTreeMap;

    pub fn serialize<S: Serializer>(panes: &BTreeMap<Id, Pane>, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(panes.values())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<BTreeMap<Id, Pane>, D::Error> {
        let panes = Vec::<Pane>::deserialize(deserializer)?;
        Ok(panes.into_iter().map(|pane| (pane.id, pane)).collect())
    }
}

impl Node {
    /// Pane ids in reading order.
    pub fn panes(&self) -> Vec<Id> {
        match self {
            Node::Leaf { pane } => vec![*pane],
            Node::Split { a, b, .. } => {
                let mut panes = a.panes();
                panes.extend(b.panes());
                panes
            }
        }
    }

    /// Replaces the leaf holding `pane` with a split of it and `new`.
    fn split_leaf(&mut self, pane: Id, dir: Dir, new: Id) -> bool {
        match self {
            Node::Leaf { pane: p } if *p == pane => {
                *self = Node::Split {
                    dir,
                    ratio: 0.5,
                    a: Box::new(Node::Leaf { pane }),
                    b: Box::new(Node::Leaf { pane: new }),
                };
                true
            }
            Node::Leaf { .. } => false,
            Node::Split { a, b, .. } => a.split_leaf(pane, dir, new) || b.split_leaf(pane, dir, new),
        }
    }

    /// Removes the leaf holding `pane` and lets its sibling take the parent's place.
    /// Returns the pane that should take focus. None means `pane` is not a child of any
    /// split below this node (it may be this node itself).
    fn remove_leaf(&mut self, pane: Id) -> Option<Id> {
        let Node::Split { a, b, .. } = self else { return None };
        let is = |n: &Node| matches!(n, Node::Leaf { pane: p } if *p == pane);
        let keep = if is(a) {
            Some(std::mem::replace(&mut **b, Node::Leaf { pane: 0 }))
        } else if is(b) {
            Some(std::mem::replace(&mut **a, Node::Leaf { pane: 0 }))
        } else {
            None
        };
        match keep {
            Some(keep) => {
                let focus = keep.panes()[0];
                *self = keep;
                Some(focus)
            }
            None => a.remove_leaf(pane).or_else(|| b.remove_leaf(pane)),
        }
    }

    fn at_path(&mut self, path: &[u8]) -> Option<&mut Node> {
        match (path.split_first(), self) {
            (None, node) => Some(node),
            (Some((0, rest)), Node::Split { a, .. }) => a.at_path(rest),
            (Some((1, rest)), Node::Split { b, .. }) => b.at_path(rest),
            _ => None,
        }
    }
}

fn base_name(path: &str) -> String {
    let trimmed = path.trim_end_matches(['/', '\\']);
    trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed).to_string()
}

impl Model {
    /// Opens `root` as a repo with one workspace, one tab and one pane.
    /// Returns the workspace id. Opening the same folder again returns the existing workspace.
    pub fn open_folder(&mut self, root: &str, command: Vec<String>) -> Id {
        if let Some(existing) = self.workspaces.iter().find(|w| same_path(&w.folder, root)) {
            return existing.id;
        }
        let repo = self.repo_at(root);
        self.add_workspace(repo, root, false, command).expect("the repo exists")
    }

    /// The repo at `root`, which is added if it is not there yet.
    fn repo_at(&mut self, root: &str) -> Id {
        if let Some(repo) = self.repos.iter().find(|r| same_path(&r.root, root)) {
            return repo.id;
        }
        let id = self.id();
        self.repos.push(Repo { id, root: root.to_string(), name: base_name(root), git: false });
        id
    }

    fn id(&mut self) -> Id {
        self.next_id += 1;
        self.next_id
    }

    fn add_pane(&mut self, command: Vec<String>, cwd: &str) -> Id {
        let id = self.id();
        let pane = Pane {
            id,
            command,
            cwd: cwd.to_string(),
            branch: None,
            running: None,
            state: PaneState::Idle,
            exit_code: None,
            dormant: false,
        };
        self.panes.insert(id, pane);
        id
    }

    fn make_tab(&mut self, name: String, command: Vec<String>, cwd: &str) -> Tab {
        let pane = self.add_pane(command, cwd);
        Tab { id: self.id(), name, layout: Node::Leaf { pane }, focused_pane: pane }
    }

    fn tab_mut(&mut self, tab: Id) -> Option<&mut Tab> {
        self.workspaces.iter_mut().flat_map(|w| w.tabs.iter_mut()).find(|t| t.id == tab)
    }

    /// Adds a workspace (for example a worktree) under an existing repo.
    pub fn add_workspace(&mut self, repo: Id, folder: &str, is_worktree: bool, command: Vec<String>) -> Option<Id> {
        if !self.repos.iter().any(|r| r.id == repo) {
            return None;
        }
        let tab = self.make_tab("1".to_string(), command, folder);
        let id = self.id();
        self.workspaces.push(Workspace {
            id,
            repo,
            folder: folder.to_string(),
            branch: None,
            is_worktree,
            active_tab: tab.id,
            tabs: vec![tab],
            statuses: BTreeMap::new(),
        });
        Some(id)
    }

    /// Adds a tab with one pane and makes it active. Returns the new pane.
    pub fn new_tab(&mut self, workspace: Id, name: Option<String>, command: Vec<String>) -> Option<Id> {
        let w = self.workspaces.iter().find(|w| w.id == workspace)?;
        let folder = w.folder.clone();
        let default_name = (w.tabs.len() + 1).to_string();
        let tab = self.make_tab(name.unwrap_or(default_name), command, &folder);
        let pane = tab.focused_pane;
        let w = self.workspaces.iter_mut().find(|w| w.id == workspace)?;
        w.active_tab = tab.id;
        w.tabs.push(tab);
        Some(pane)
    }

    /// Splits `pane`, putting the new pane right of or below it. Returns the new pane.
    pub fn split(&mut self, pane: Id, dir: Dir, command: Option<Vec<String>>) -> Option<Id> {
        let (_, tab) = self.locate(pane)?;
        let source = self.panes.get(&pane)?;
        let cwd = source.cwd.clone();
        let command = command.unwrap_or_else(|| source.command.clone());
        let new = self.add_pane(command, &cwd);
        let tab = self.tab_mut(tab)?;
        tab.layout.split_leaf(pane, dir, new);
        tab.focused_pane = new;
        Some(new)
    }

    /// Puts a workspace under the repo at `root`, which is added if it is not there yet.
    pub fn set_repo(&mut self, workspace: Id, root: &str) {
        if !self.workspaces.iter().any(|w| w.id == workspace) {
            return;
        }
        let repo = self.repo_at(root);
        for w in self.workspaces.iter_mut().filter(|w| w.id == workspace) {
            w.repo = repo;
        }
        self.repos.retain(|r| self.workspaces.iter().any(|w| w.repo == r.id));
    }

    /// Removes a pane. An emptied tab is removed, then an emptied workspace, then an emptied repo.
    /// Returns the panes removed.
    pub fn close_pane(&mut self, pane: Id) -> Vec<Id> {
        let Some((_, tab_id)) = self.locate(pane) else { return vec![] };
        let tab = self.tab_mut(tab_id).expect("locate found this tab");
        match tab.layout.remove_leaf(pane) {
            Some(focus) => {
                if tab.focused_pane == pane {
                    tab.focused_pane = focus;
                }
                self.panes.remove(&pane);
                vec![pane]
            }
            // It was the tab's only pane.
            None => self.close_tab(tab_id),
        }
    }

    pub fn close_tab(&mut self, tab: Id) -> Vec<Id> {
        let Some(w) = self.workspaces.iter_mut().find(|w| w.tabs.iter().any(|t| t.id == tab)) else {
            return vec![];
        };
        if w.tabs.len() == 1 {
            let workspace = w.id;
            return self.close_workspace(workspace);
        }
        let index = w.tabs.iter().position(|t| t.id == tab).expect("found above");
        let removed = w.tabs.remove(index).layout.panes();
        if w.active_tab == tab {
            w.active_tab = w.tabs[index.saturating_sub(1)].id;
        }
        for pane in &removed {
            self.panes.remove(pane);
        }
        removed
    }

    pub fn close_workspace(&mut self, workspace: Id) -> Vec<Id> {
        let Some(index) = self.workspaces.iter().position(|w| w.id == workspace) else {
            return vec![];
        };
        let w = self.workspaces.remove(index);
        let removed: Vec<Id> = w.tabs.iter().flat_map(|t| t.layout.panes()).collect();
        for pane in &removed {
            self.panes.remove(pane);
        }
        if !self.workspaces.iter().any(|other| other.repo == w.repo) {
            self.repos.retain(|r| r.id != w.repo);
        }
        removed
    }

    pub fn rename_tab(&mut self, tab: Id, name: &str) -> bool {
        self.tab_mut(tab).map(|t| t.name = name.to_string()).is_some()
    }

    /// Sets the ratio of the split reached by `path` from the tab's root (0 = first child, 1 = second).
    pub fn set_ratio(&mut self, tab: Id, path: &[u8], ratio: f32) -> bool {
        match self.tab_mut(tab).and_then(|t| t.layout.at_path(path)) {
            Some(Node::Split { ratio: current, .. }) => {
                *current = ratio.clamp(0.1, 0.9);
                true
            }
            _ => false,
        }
    }

    pub fn move_workspace(&mut self, workspace: Id, index: usize) -> bool {
        let Some(from) = self.workspaces.iter().position(|w| w.id == workspace) else {
            return false;
        };
        let w = self.workspaces.remove(from);
        let to = index.min(self.workspaces.len());
        self.workspaces.insert(to, w);
        true
    }

    /// Makes `pane` its tab's focused pane and that tab its workspace's active one.
    /// Returns whether anything changed.
    pub fn focus(&mut self, pane: Id) -> bool {
        let Some((workspace, tab)) = self.locate(pane) else { return false };
        let Some(w) = self.workspaces.iter_mut().find(|w| w.id == workspace) else { return false };
        let Some(t) = w.tabs.iter_mut().find(|t| t.id == tab) else { return false };
        let changed = w.active_tab != tab || t.focused_pane != pane;
        w.active_tab = tab;
        t.focused_pane = pane;
        changed
    }

    /// The (workspace, tab) holding `pane`.
    pub fn locate(&self, pane: Id) -> Option<(Id, Id)> {
        self.workspaces.iter().find_map(|w| {
            let tab = w.tabs.iter().find(|t| t.layout.panes().contains(&pane))?;
            Some((w.id, tab.id))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one_pane() -> (Model, Id, Id) {
        let mut m = Model::default();
        let ws = m.open_folder("/code/app", vec![]);
        let pane = m.workspaces[0].tabs[0].focused_pane;
        (m, ws, pane)
    }

    fn tab(m: &Model) -> &Tab {
        &m.workspaces[0].tabs[0]
    }

    #[test]
    fn open_folder_creates_repo_workspace_tab_and_pane() {
        let (m, ws, pane) = one_pane();
        assert_eq!(m.repos.len(), 1);
        assert_eq!(m.repos[0].name, "app");
        assert_eq!(m.workspaces[0].id, ws);
        assert_eq!(m.workspaces[0].folder, "/code/app");
        assert_eq!(tab(&m).layout, Node::Leaf { pane });
        assert_eq!(m.panes[&pane].cwd, "/code/app");
    }

    #[test]
    fn repo_name_handles_windows_paths_and_trailing_separators() {
        let mut m = Model::default();
        m.open_folder(r"C:\code\ledger-api\", vec![]);
        assert_eq!(m.repos[0].name, "ledger-api");
    }

    #[test]
    fn opening_the_same_folder_again_returns_the_existing_workspace() {
        let (mut m, ws, _) = one_pane();
        assert_eq!(m.open_folder("/code/app", vec![]), ws);
        assert_eq!(m.workspaces.len(), 1);
    }

    #[test]
    fn ids_are_never_reused() {
        let (mut m, _, pane) = one_pane();
        let second = m.split(pane, Dir::Right, None).unwrap();
        m.close_pane(second);
        let third = m.split(pane, Dir::Right, None).unwrap();
        assert_ne!(second, third);
    }

    #[test]
    fn split_puts_the_new_pane_second_and_focuses_it() {
        let (mut m, _, pane) = one_pane();
        let new = m.split(pane, Dir::Right, None).unwrap();
        assert_eq!(
            tab(&m).layout,
            Node::Split {
                dir: Dir::Right,
                ratio: 0.5,
                a: Box::new(Node::Leaf { pane }),
                b: Box::new(Node::Leaf { pane: new }),
            }
        );
        assert_eq!(tab(&m).focused_pane, new);
    }

    #[test]
    fn split_inherits_folder_and_command_unless_one_is_given() {
        let mut m = Model::default();
        m.open_folder("/code/app", vec!["zsh".into()]);
        let pane = tab(&m).focused_pane;
        m.panes.get_mut(&pane).unwrap().cwd = "/code/app/src".into();
        let same = m.split(pane, Dir::Down, None).unwrap();
        let other = m.split(pane, Dir::Down, Some(vec!["htop".into()])).unwrap();
        assert_eq!(m.panes[&same].cwd, "/code/app/src");
        assert_eq!(m.panes[&same].command, vec!["zsh".to_string()]);
        assert_eq!(m.panes[&other].command, vec!["htop".to_string()]);
    }

    #[test]
    fn split_of_an_unknown_pane_does_nothing() {
        let (mut m, _, _) = one_pane();
        let before = m.clone();
        assert_eq!(m.split(999, Dir::Right, None), None);
        assert_eq!(m, before);
    }

    #[test]
    fn closing_a_pane_collapses_its_split_and_focuses_the_sibling() {
        let (mut m, _, pane) = one_pane();
        let new = m.split(pane, Dir::Right, None).unwrap();
        assert_eq!(m.close_pane(new), vec![new]);
        assert_eq!(tab(&m).layout, Node::Leaf { pane });
        assert_eq!(tab(&m).focused_pane, pane);
        assert!(!m.panes.contains_key(&new));
    }

    #[test]
    fn closing_the_last_pane_of_a_tab_closes_the_tab() {
        let (mut m, ws, pane) = one_pane();
        let second = m.new_tab(ws, None, vec![]).unwrap();
        m.close_pane(second);
        assert_eq!(m.workspaces[0].tabs.len(), 1);
        assert_eq!(m.workspaces[0].active_tab, tab(&m).id);
        assert_eq!(tab(&m).focused_pane, pane);
    }

    #[test]
    fn closing_the_last_tab_closes_the_workspace_and_its_repo() {
        let (mut m, _, pane) = one_pane();
        m.close_pane(pane);
        assert!(m.workspaces.is_empty());
        assert!(m.repos.is_empty());
        assert!(m.panes.is_empty());
    }

    #[test]
    fn workspaces_of_one_repo_come_together_under_its_root() {
        let mut m = Model::default();
        let main = m.open_folder("/code/app", vec![]);
        let fix = m.open_folder("/code/app.worktrees/fix", vec![]);
        assert_eq!(m.repos.len(), 2);
        m.set_repo(fix, "/code/app/");
        assert_eq!(m.repos.len(), 1, "the one left without workspaces is gone");
        assert_eq!(m.workspaces[1].repo, m.workspaces[0].repo);
        let before = m.clone();
        m.set_repo(main, "/code/app");
        m.set_repo(999, "/code/other");
        assert_eq!(m, before);

        m.set_repo(fix, "/code/elsewhere");
        let names: Vec<&str> = m.repos.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["app", "elsewhere"]);
    }

    #[test]
    fn a_repo_stays_while_another_workspace_uses_it() {
        let (mut m, ws, _) = one_pane();
        let repo = m.repos[0].id;
        m.add_workspace(repo, "/code/app.worktrees/fix", true, vec![]).unwrap();
        m.close_workspace(ws);
        assert_eq!(m.repos.len(), 1);
        assert_eq!(m.workspaces.len(), 1);
        assert!(m.workspaces[0].is_worktree);
    }

    #[test]
    fn new_tab_becomes_active() {
        let (mut m, ws, _) = one_pane();
        let pane = m.new_tab(ws, Some("servers".into()), vec![]).unwrap();
        let w = &m.workspaces[0];
        assert_eq!(w.tabs.len(), 2);
        assert_eq!(w.tabs[1].name, "servers");
        assert_eq!(w.active_tab, w.tabs[1].id);
        assert_eq!(w.tabs[1].focused_pane, pane);
    }

    #[test]
    fn close_tab_returns_every_pane_in_it() {
        let (mut m, ws, _) = one_pane();
        let a = m.new_tab(ws, None, vec![]).unwrap();
        let b = m.split(a, Dir::Down, None).unwrap();
        let tab_id = m.workspaces[0].tabs[1].id;
        let mut removed = m.close_tab(tab_id);
        removed.sort();
        assert_eq!(removed, vec![a, b]);
        assert_eq!(m.workspaces[0].tabs.len(), 1);
    }

    #[test]
    fn rename_tab_changes_its_name() {
        let (mut m, _, _) = one_pane();
        let id = tab(&m).id;
        assert!(m.rename_tab(id, "agents"));
        assert_eq!(tab(&m).name, "agents");
        assert!(!m.rename_tab(999, "x"));
    }

    #[test]
    fn set_ratio_is_clamped() {
        let (mut m, _, pane) = one_pane();
        m.split(pane, Dir::Right, None);
        let id = tab(&m).id;
        assert!(m.set_ratio(id, &[], 0.97));
        match &tab(&m).layout {
            Node::Split { ratio, .. } => assert_eq!(*ratio, 0.9),
            other => panic!("expected a split, got {other:?}"),
        }
    }

    #[test]
    fn set_ratio_follows_the_path_to_a_nested_split() {
        let (mut m, _, pane) = one_pane();
        let right = m.split(pane, Dir::Right, None).unwrap();
        m.split(right, Dir::Down, None);
        let id = tab(&m).id;
        assert!(m.set_ratio(id, &[1], 0.25));
        match &tab(&m).layout {
            Node::Split { ratio, b, .. } => {
                assert_eq!(*ratio, 0.5);
                assert!(matches!(**b, Node::Split { ratio, .. } if ratio == 0.25));
            }
            other => panic!("expected a split, got {other:?}"),
        }
        assert!(!m.set_ratio(id, &[0], 0.3), "a leaf has no ratio");
    }

    #[test]
    fn move_workspace_reorders_the_sidebar() {
        let mut m = Model::default();
        let a = m.open_folder("/a", vec![]);
        let b = m.open_folder("/b", vec![]);
        let c = m.open_folder("/c", vec![]);
        assert!(m.move_workspace(c, 0));
        let order: Vec<Id> = m.workspaces.iter().map(|w| w.id).collect();
        assert_eq!(order, vec![c, a, b]);
        assert!(m.move_workspace(c, 99), "an index past the end means last");
        let order: Vec<Id> = m.workspaces.iter().map(|w| w.id).collect();
        assert_eq!(order, vec![a, b, c]);
    }

    #[test]
    fn focus_makes_the_pane_and_its_tab_active() {
        let (mut m, ws, first) = one_pane();
        let right = m.split(first, Dir::Right, None).unwrap();
        m.new_tab(ws, None, vec![]).unwrap();
        assert!(m.focus(first));
        let w = &m.workspaces[0];
        assert_eq!(w.active_tab, w.tabs[0].id);
        assert_eq!(w.tabs[0].focused_pane, first);
        assert!(!m.focus(first), "nothing changes the second time");
        assert!(m.focus(right));
        assert!(!m.focus(999), "an unknown pane changes nothing");
    }

    #[test]
    fn a_state_file_from_before_branches_still_loads() {
        let (m, _, _) = one_pane();
        let mut json = serde_json::to_value(&m).unwrap();
        json["workspaces"][0].as_object_mut().unwrap().remove("branch");
        assert_eq!(serde_json::from_value::<Model>(json).unwrap(), m);
    }

    #[test]
    fn locate_names_the_workspace_and_tab_of_a_pane() {
        let (mut m, ws, pane) = one_pane();
        let other = m.new_tab(ws, None, vec![]).unwrap();
        assert_eq!(m.locate(pane), Some((ws, m.workspaces[0].tabs[0].id)));
        assert_eq!(m.locate(other), Some((ws, m.workspaces[0].tabs[1].id)));
        assert_eq!(m.locate(999), None);
    }

    #[test]
    fn model_round_trips_through_json() {
        let (mut m, ws, pane) = one_pane();
        let right = m.split(pane, Dir::Right, None).unwrap();
        m.split(right, Dir::Down, None);
        m.new_tab(ws, Some("servers".into()), vec!["npm".into(), "run".into(), "dev".into()]);
        m.workspaces[0].statuses.insert("tests".into(), "1 failing".into());
        m.panes.get_mut(&pane).unwrap().state =
            PaneState::Needs { kind: NeedKind::Permission, text: "Bash".into(), since: 42 };
        let json = serde_json::to_string(&m).unwrap();
        let back: Model = serde_json::from_str(&json).unwrap();
        assert_eq!(back, m);
    }
}

//! Workspaces, tabs, split trees and panes, and the operations on them.
//! Pure data: no I/O, no processes.

use crate::paths::same_path;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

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
    /// What the agent in it calls its session. It stays when the agent is gone.
    #[serde(default)]
    pub title: Option<String>,
    /// The start of the first prompt, for agents that do not name their sessions. Never saved.
    #[serde(default)]
    pub prompt: Option<String>,
    /// Nothing has been started in it yet. That happens when someone looks at it.
    #[serde(default)]
    pub dormant: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Tab {
    pub id: Id,
    /// The name the user gave it. Empty means that it goes by its session, branch or folder.
    pub name: String,
    pub layout: Node,
    pub focused_pane: Id,
    /// The user chose the folder it is in, so it stays there.
    #[serde(default)]
    pub placed: bool,
    /// Short texts that scripts show on its row.
    #[serde(default)]
    pub statuses: BTreeMap<String, String>,
}

/// What tells a folder apart in the sidebar. Amber is not among them: it means "needs you".
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
#[serde(rename_all = "snake_case")]
pub enum FolderColor {
    /// Nobody chose yet. `settle` picks one.
    #[default]
    Unset,
    None,
    Blue,
    Green,
    Purple,
    Teal,
    Pink,
}

impl FolderColor {
    pub const CHOICES: [FolderColor; 5] =
        [FolderColor::Blue, FolderColor::Green, FolderColor::Purple, FolderColor::Teal, FolderColor::Pink];
}

/// A folder in the sidebar. It holds tabs from anywhere, in the order they are shown.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Folder {
    pub id: Id,
    pub name: String,
    /// The repo it was made for. Tabs of that repo go in here by themselves.
    #[serde(default)]
    pub root: Option<String>,
    /// The user made or named it, so it stays when it is empty.
    #[serde(default)]
    pub own: bool,
    #[serde(default)]
    pub collapsed: bool,
    #[serde(default)]
    pub color: FolderColor,
    #[serde(default)]
    pub tabs: Vec<Id>,
}

impl Folder {
    fn new(id: Id, name: &str) -> Folder {
        let (root, color) = (None, FolderColor::Unset);
        Folder { id, name: name.trim().to_string(), root, own: true, collapsed: false, color, tabs: vec![] }
    }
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
    #[serde(default)]
    pub folders: Vec<Folder>,
    /// Tabs outside any folder. The sidebar shows them first.
    #[serde(default)]
    pub loose: Vec<Id>,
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

pub(crate) fn base_name(path: &str) -> String {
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
            title: None,
            prompt: None,
            dormant: false,
        };
        self.panes.insert(id, pane);
        id
    }

    fn make_tab(&mut self, name: String, command: Vec<String>, cwd: &str) -> Tab {
        let pane = self.add_pane(command, cwd);
        let id = self.id();
        Tab { id, name, layout: Node::Leaf { pane }, focused_pane: pane, placed: false, statuses: BTreeMap::new() }
    }

    fn tab_mut(&mut self, tab: Id) -> Option<&mut Tab> {
        self.workspaces.iter_mut().flat_map(|w| w.tabs.iter_mut()).find(|t| t.id == tab)
    }

    /// Adds a workspace (for example a worktree) under an existing repo.
    pub fn add_workspace(&mut self, repo: Id, folder: &str, is_worktree: bool, command: Vec<String>) -> Option<Id> {
        if !self.repos.iter().any(|r| r.id == repo) {
            return None;
        }
        let tab = self.make_tab(String::new(), command, folder);
        let id = self.id();
        self.workspaces.push(Workspace {
            id,
            repo,
            folder: folder.to_string(),
            branch: None,
            is_worktree,
            active_tab: tab.id,
            tabs: vec![tab],
        });
        self.settle();
        Some(id)
    }

    /// Adds a tab with one pane and makes it active. Returns the new pane. It is shown right
    /// after the tab that was active before.
    pub fn new_tab(&mut self, workspace: Id, name: Option<String>, command: Vec<String>) -> Option<Id> {
        let w = self.workspaces.iter().find(|w| w.id == workspace)?;
        let folder = w.folder.clone();
        let beside = w.active_tab;
        let mut tab = self.make_tab(name.unwrap_or_default(), command, &folder);
        let pane = tab.focused_pane;
        if let Some((folder, index)) = self.place_of(beside) {
            tab.placed = self.tab(beside).is_some_and(|beside| beside.placed);
            self.list_mut(folder)?.insert(index + 1, tab.id);
        }
        let w = self.workspaces.iter_mut().find(|w| w.id == workspace)?;
        w.active_tab = tab.id;
        w.tabs.push(tab);
        self.settle();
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

    /// Puts a workspace under the git repo at `root`, which is added if it is not there yet.
    pub fn set_repo(&mut self, workspace: Id, root: &str) {
        if !self.workspaces.iter().any(|w| w.id == workspace) {
            return;
        }
        let repo = self.repo_at(root);
        for w in self.workspaces.iter_mut().filter(|w| w.id == workspace) {
            w.repo = repo;
        }
        self.repos.retain(|r| self.workspaces.iter().any(|w| w.repo == r.id));
        for r in self.repos.iter_mut().filter(|r| r.id == repo) {
            r.git = true;
        }
        self.settle();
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
        self.settle();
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
        self.settle();
        removed
    }

    /// Names a tab. With an empty name it goes by its session again.
    pub fn rename_tab(&mut self, tab: Id, name: &str) -> bool {
        self.tab_mut(tab).map(|t| t.name = name.trim().to_string()).is_some()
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

    // ---------- folders in the sidebar ----------

    /// Makes an empty folder, at the top where it is seen.
    pub fn new_folder(&mut self, name: &str) -> Id {
        let id = self.id();
        self.folders.insert(0, Folder::new(id, name));
        self.color_folders();
        id
    }

    pub fn rename_folder(&mut self, folder: Id, name: &str) -> bool {
        let Some(folder) = self.folder_mut(folder).filter(|_| !name.trim().is_empty()) else { return false };
        folder.name = name.trim().to_string();
        folder.own = true;
        true
    }

    /// Removes a folder. Its tabs stay open, outside any folder.
    pub fn delete_folder(&mut self, folder: Id) -> bool {
        let Some(at) = self.folders.iter().position(|f| f.id == folder) else { return false };
        let tabs = self.folders.remove(at).tabs;
        for tab in &tabs {
            self.tab_mut(*tab).into_iter().for_each(|tab| tab.placed = true);
        }
        self.loose.extend(tabs);
        true
    }

    pub fn collapse_folder(&mut self, folder: Id, collapsed: bool) -> bool {
        self.folder_mut(folder).map(|folder| folder.collapsed = collapsed).is_some()
    }

    pub fn color_folder(&mut self, folder: Id, color: FolderColor) -> bool {
        self.folder_mut(folder).map(|folder| folder.color = color).is_some()
    }

    /// Gives every folder without a color the one that is used least.
    fn color_folders(&mut self) {
        while let Some(at) = self.folders.iter().position(|f| f.color == FolderColor::Unset) {
            let used = |color: &FolderColor| self.folders.iter().filter(|f| f.color == *color).count();
            self.folders[at].color = FolderColor::CHOICES.into_iter().min_by_key(used).expect("there are choices");
        }
    }

    pub fn move_folder(&mut self, folder: Id, index: usize) -> bool {
        let Some(at) = self.folders.iter().position(|f| f.id == folder) else { return false };
        let folder = self.folders.remove(at);
        self.folders.insert(index.min(self.folders.len()), folder);
        true
    }

    /// Puts a tab into a folder, or with None outside all of them.
    pub fn move_tab(&mut self, tab: Id, folder: Option<Id>, index: usize) -> bool {
        let Some((from, at)) = self.place_of(tab).filter(|_| self.list_mut(folder).is_some()) else { return false };
        self.list_mut(from).map(|tabs| tabs.remove(at));
        let Some(tabs) = self.list_mut(folder) else { return false };
        tabs.insert(index.min(tabs.len()), tab);
        self.tab_mut(tab).into_iter().for_each(|tab| tab.placed = true);
        self.settle();
        true
    }

    /// Gives every tab one place in the sidebar. A tab that nobody placed goes into the folder
    /// of its repo, which is made if there is none. Outside a repo it goes into no folder.
    pub fn settle(&mut self) {
        let wanted: Vec<(Id, bool, Option<(String, String)>)> = self
            .workspaces
            .iter()
            .flat_map(|w| {
                let repo = self.repos.iter().find(|r| r.id == w.repo && r.git).map(|r| (r.root.clone(), r.name.clone()));
                w.tabs.iter().map(move |t| (t.id, t.placed, repo.clone()))
            })
            .collect();
        let mut open: BTreeSet<Id> = wanted.iter().map(|(tab, ..)| *tab).collect();
        for tabs in std::iter::once(&mut self.loose).chain(self.folders.iter_mut().map(|f| &mut f.tabs)) {
            tabs.retain(|tab| open.remove(tab)); // Also leaves only the first of two places.
        }
        for (tab, placed, repo) in wanted {
            let place = self.place_of(tab);
            if placed && place.is_some() {
                continue;
            }
            let folder = repo.map(|(root, name)| self.folder_for(&root, name));
            if place.is_some_and(|(at, _)| at == folder) {
                continue;
            }
            if let Some((from, at)) = place {
                self.list_mut(from).map(|tabs| tabs.remove(at));
            }
            self.list_mut(folder).into_iter().for_each(|tabs| tabs.push(tab));
        }
        self.folders.retain(|f| f.own || !f.tabs.is_empty());
        self.color_folders();
    }

    /// The folder that a repo's tabs go into. It is made if there is none.
    fn folder_for(&mut self, root: &str, name: String) -> Id {
        let is_it = |f: &&Folder| f.root.as_deref().is_some_and(|of| same_path(of, root));
        if let Some(folder) = self.folders.iter().find(is_it) {
            return folder.id;
        }
        let id = self.id();
        self.folders.push(Folder { root: Some(root.to_string()), own: false, ..Folder::new(id, &name) });
        id
    }

    fn folder_mut(&mut self, folder: Id) -> Option<&mut Folder> {
        self.folders.iter_mut().find(|f| f.id == folder)
    }

    /// The tabs in a folder, or with None those outside all folders.
    fn list_mut(&mut self, folder: Option<Id>) -> Option<&mut Vec<Id>> {
        match folder {
            None => Some(&mut self.loose),
            Some(folder) => self.folder_mut(folder).map(|f| &mut f.tabs),
        }
    }

    /// The folder a tab is in, if any, and its position there.
    fn place_of(&self, tab: Id) -> Option<(Option<Id>, usize)> {
        let at = |tabs: &Vec<Id>| tabs.iter().position(|other| *other == tab);
        let loose = at(&self.loose).map(|index| (None, index));
        loose.or_else(|| self.folders.iter().find_map(|f| Some((Some(f.id), at(&f.tabs)?))))
    }

    fn tab(&self, tab: Id) -> Option<&Tab> {
        self.workspaces.iter().flat_map(|w| &w.tabs).find(|t| t.id == tab)
    }

    /// What a tab is called: the name it was given, else what its agent calls the session, else
    /// its branch or folder.
    pub fn title(&self, tab: Id) -> String {
        let Some(w) = self.workspaces.iter().find(|w| w.tabs.iter().any(|t| t.id == tab)) else { return String::new() };
        let Some(tab) = self.tab(tab) else { return String::new() };
        let panes: Vec<&Pane> = tab.layout.panes().iter().filter_map(|pane| self.panes.get(pane)).collect();
        let session = panes.iter().find_map(|p| p.title.as_ref()).or_else(|| panes.iter().find_map(|p| p.prompt.as_ref()));
        let name = Some(&tab.name).filter(|name| !name.is_empty()).or(session).or(w.branch.as_ref());
        name.cloned().unwrap_or_else(|| base_name(&w.folder))
    }

    /// Takes over a layout from before there were folders. That version numbered its tabs, and
    /// opened every worktree a repo had, so those that were left as they came are dropped.
    pub fn adopt(&mut self) {
        let untouched = |w: &Workspace| {
            let [tab] = w.tabs.as_slice() else { return false };
            let Node::Leaf { pane } = tab.layout else { return false };
            let as_it_came = |pane: &Pane| pane.command.is_empty() && same_path(&pane.cwd, &w.folder);
            w.is_worktree && tab.name == "1" && self.panes.get(&pane).is_some_and(as_it_came)
        };
        let dropped: Vec<Id> = self.workspaces.iter().filter(|w| untouched(w)).map(|w| w.id).collect();
        for workspace in dropped {
            self.close_workspace(workspace);
        }
        for tab in self.workspaces.iter_mut().flat_map(|w| &mut w.tabs) {
            if tab.name.chars().all(|c| c.is_ascii_digit()) {
                tab.name.clear();
            }
        }
        self.settle();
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
        m.set_repo(main, "/code/app");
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

    /// A model with a home tab outside git and a repo with a tab each for main and a worktree.
    fn with_repo() -> (Model, Id, Id, Id) {
        let mut m = Model::default();
        let ids = ["/home/x", "/code/app", "/code/app.worktrees/fix"].map(|folder| m.open_folder(folder, vec![]));
        m.set_repo(ids[1], "/code/app");
        m.set_repo(ids[2], "/code/app");
        let tab = |m: &Model, n: usize| m.workspaces[n].tabs[0].id;
        let (home, main, fix) = (tab(&m, 0), tab(&m, 1), tab(&m, 2));
        (m, home, main, fix)
    }

    /// The sidebar as "loose tabs | folder: its tabs | ...".
    fn sidebar(m: &Model) -> String {
        let list = |tabs: &[Id]| tabs.iter().map(|tab| m.title(*tab)).collect::<Vec<_>>().join(" ");
        let folders = m.folders.iter().map(|f| format!("{}: {}", f.name, list(&f.tabs)));
        std::iter::once(list(&m.loose)).chain(folders).collect::<Vec<_>>().join(" | ")
    }

    #[test]
    fn a_repos_tabs_share_a_folder_named_after_it_and_others_stay_outside() {
        let (m, ..) = with_repo();
        assert_eq!(sidebar(&m), "x | app: app fix");
        assert!(!m.folders[0].own);
    }

    #[test]
    fn a_folder_made_for_a_repo_goes_with_its_last_tab_but_one_of_the_users_stays() {
        let (mut m, _, main, fix) = with_repo();
        m.new_folder("Reviews");
        assert_eq!(sidebar(&m), "x | Reviews:  | app: app fix");
        m.close_tab(main);
        m.close_tab(fix);
        assert_eq!(sidebar(&m), "x | Reviews: ");
    }

    #[test]
    fn a_renamed_folder_is_the_users_and_still_gets_the_repos_tabs() {
        let (mut m, _, main, fix) = with_repo();
        let folder = m.folders[0].id;
        assert!(m.rename_folder(folder, "  Ledger  "));
        assert!(!m.rename_folder(folder, "  "), "a folder has a name");
        assert!(!m.rename_folder(999, "x"));
        m.close_tab(main);
        m.close_tab(fix);
        assert_eq!(sidebar(&m), "x | Ledger: ");
        let again = m.open_folder("/code/app.worktrees/two", vec![]);
        m.set_repo(again, "/code/app");
        assert_eq!(sidebar(&m), "x | Ledger: two");
    }

    #[test]
    fn a_tab_stays_where_the_user_put_it() {
        let (mut m, home, main, fix) = with_repo();
        let reviews = m.new_folder("Reviews");
        assert!(m.move_tab(fix, Some(reviews), 0));
        assert!(m.move_tab(home, Some(reviews), 0));
        assert!(m.move_tab(main, None, 9));
        assert_eq!(sidebar(&m), "app | Reviews: x fix");
        m.settle();
        assert_eq!(sidebar(&m), "app | Reviews: x fix");
        assert!(m.move_tab(home, Some(reviews), 2), "past itself, to the end");
        assert_eq!(sidebar(&m), "app | Reviews: fix x");
        let before = m.clone();
        assert!(!m.move_tab(999, None, 0) && !m.move_tab(home, Some(999), 0));
        assert_eq!(m, before);
    }

    #[test]
    fn a_new_tab_appears_right_after_the_one_it_was_opened_from() {
        let (mut m, _, main, _) = with_repo();
        let app = m.workspaces[1].id;
        m.new_tab(app, Some("server".into()), vec![]).unwrap();
        assert_eq!(sidebar(&m), "x | app: app server fix");
        let reviews = m.new_folder("Reviews");
        m.move_tab(main, Some(reviews), 0);
        m.focus(m.workspaces[1].tabs[0].focused_pane);
        m.new_tab(app, Some("beside".into()), vec![]).unwrap();
        assert_eq!(sidebar(&m), "x | Reviews: app beside | app: server fix");
        m.settle();
        assert_eq!(sidebar(&m), "x | Reviews: app beside | app: server fix");
    }

    #[test]
    fn deleting_a_folder_keeps_its_tabs() {
        let (mut m, ..) = with_repo();
        let folder = m.folders[0].id;
        assert!(m.delete_folder(folder));
        assert!(!m.delete_folder(folder));
        assert_eq!(sidebar(&m), "x app fix");
        m.settle();
        assert_eq!(sidebar(&m), "x app fix", "they do not go back into a folder by themselves");
    }

    #[test]
    fn folders_can_be_reordered_and_collapsed() {
        let mut m = Model::default();
        for name in ["c", "b", "a"] {
            m.new_folder(name);
        }
        let last = m.folders[2].id;
        assert!(m.move_folder(last, 0));
        assert_eq!(sidebar(&m), " | c:  | a:  | b: ");
        assert!(m.move_folder(last, 99));
        assert_eq!(sidebar(&m), " | a:  | b:  | c: ");
        assert!(m.collapse_folder(last, true) && m.folders[2].collapsed);
        assert!(!m.move_folder(999, 0) && !m.collapse_folder(999, true));
    }

    #[test]
    fn every_folder_gets_a_color_of_its_own_until_they_run_out() {
        let (mut m, ..) = with_repo();
        for name in ["d", "c", "b", "a"] {
            m.new_folder(name);
        }
        let colors: BTreeSet<FolderColor> = m.folders.iter().map(|f| f.color).collect();
        assert_eq!(colors, FolderColor::CHOICES.into());
        m.new_folder("one more");
        assert!(FolderColor::CHOICES.contains(&m.folders[0].color));
    }

    #[test]
    fn the_user_can_choose_a_folders_color_or_none() {
        let mut m = Model::default();
        let folder = m.new_folder("a");
        for color in [FolderColor::Pink, FolderColor::None] {
            assert!(m.color_folder(folder, color));
            m.settle();
            assert_eq!(m.folders[0].color, color);
        }
        assert!(!m.color_folder(999, FolderColor::Pink));
    }

    #[test]
    fn folders_from_before_colors_get_one() {
        let mut m = Model::default();
        m.new_folder("a");
        let mut json = serde_json::to_value(&m).unwrap();
        json["folders"][0].as_object_mut().unwrap().remove("color");
        let mut old: Model = serde_json::from_value(json).unwrap();
        old.settle();
        assert!(FolderColor::CHOICES.contains(&old.folders[0].color));
    }

    #[test]
    fn a_tab_goes_by_its_name_then_its_session_then_its_branch() {
        let (mut m, _, main, _) = with_repo();
        let pane = m.workspaces[1].tabs[0].focused_pane;
        m.workspaces[1].branch = Some("feat/csv".into());
        assert_eq!(m.title(main), "feat/csv");
        m.panes.get_mut(&pane).unwrap().prompt = Some("Please fix the export".into());
        assert_eq!(m.title(main), "Please fix the export");
        m.panes.get_mut(&pane).unwrap().title = Some("Fixing the export".into());
        assert_eq!(m.title(main), "Fixing the export");
        let second = m.split(pane, Dir::Right, None).unwrap();
        m.panes.get_mut(&second).unwrap().title = Some("Something else".into());
        assert_eq!(m.title(main), "Fixing the export", "the first pane speaks for the tab, whichever is in front");
        m.rename_tab(main, "  Exports ");
        assert_eq!(m.title(main), "Exports");
        m.rename_tab(main, " ");
        assert_eq!(m.title(main), "Fixing the export", "an empty name gives it back");
    }

    #[test]
    fn a_layout_from_before_folders_loses_the_worktrees_nobody_touched() {
        let (mut m, ..) = with_repo();
        for w in &mut m.workspaces {
            w.is_worktree = w.folder.contains("worktrees");
            w.tabs[0].name = "1".into();
        }
        for name in ["split", "moved", "named"] {
            let w = m.open_folder(&format!("/code/app.worktrees/{name}"), vec![]);
            m.set_repo(w, "/code/app");
            let w = m.workspaces.last_mut().unwrap();
            w.is_worktree = true;
            w.tabs[0].name = if name == "named" { "agents".into() } else { "1".into() };
        }
        let first = |m: &Model, n: usize| m.workspaces[n].tabs[0].focused_pane;
        let (split, moved) = (first(&m, 3), first(&m, 4));
        m.split(split, Dir::Right, None);
        m.panes.get_mut(&moved).unwrap().cwd = "/code/app.worktrees/moved/src".into();
        (m.folders, m.loose) = (vec![], vec![]);

        m.adopt();
        assert_eq!(sidebar(&m), "x | app: app split moved agents");
        assert_eq!(m.panes.len(), 6);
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
        m.workspaces[0].tabs[0].statuses.insert("tests".into(), "1 failing".into());
        m.new_folder("Later");
        m.set_repo(ws, "/code/app");
        m.panes.get_mut(&pane).unwrap().state =
            PaneState::Needs { kind: NeedKind::Permission, text: "Bash".into(), since: 42 };
        let json = serde_json::to_string(&m).unwrap();
        let back: Model = serde_json::from_str(&json).unwrap();
        assert_eq!(back, m);
    }
}

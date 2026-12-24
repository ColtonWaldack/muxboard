//! What the user can do: every action of the keymap, and what the menus and buttons share with them.

use crate::alerts::Effect;
use crate::board::Board;
use crate::palette::Item;
use crate::panel::Named;
use gpui::*;
use muxboard_core::keymap::{Action, ACTIONS};
use muxboard_core::layout::{neighbour, Side};
use muxboard_core::model::{Dir, Id, Node, PaneState, Repo, Workspace};
use muxboard_core::paths::same_path;
use muxboard_core::project::{Project, ProjectCommand};
use muxboard_core::protocol::Request;
use muxboard_core::status;
use serde::Deserialize;
use serde_json::Value;
use std::path::PathBuf;

/// The project file as the background process found it.
#[derive(Deserialize, Clone, Debug)]
pub struct ProjectFile {
    pub content: String,
    pub trusted: bool,
    pub project: Project,
}

#[derive(Deserialize)]
struct Checkout {
    folder: String,
    branch: Option<String>,
}

fn id(answer: &Value, name: &str) -> Option<Id> {
    answer[name].as_u64().map(|id| id as Id)
}

impl Board {
    pub fn run(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        let (front, tab) = (self.front, self.selected);
        match action {
            Action::Palette => self.show_palette(window, cx),
            Action::Jump => self.jump(window, cx),
            Action::OpenFolder => self.open_project(window, cx),
            Action::NewFolder => self.new_folder(None),
            Action::RenameFolder => {
                if let Some((id, name)) = self.current_folder().map(|folder| (folder.id, folder.name.clone())) {
                    self.rename(Named::Folder(id), &name, window, cx);
                }
            }
            Action::NewTab => self.new_terminal_here(),
            Action::SplitRight => front.into_iter().for_each(|pane| self.split(pane, Dir::Right)),
            Action::SplitDown => front.into_iter().for_each(|pane| self.split(pane, Dir::Down)),
            Action::ClosePane => front.into_iter().for_each(|pane| self.close_pane(pane, window, cx)),
            Action::FocusLeft => self.focus_side(Side::Left, window, cx),
            Action::FocusRight => self.focus_side(Side::Right, window, cx),
            Action::FocusUp => self.focus_side(Side::Up, window, cx),
            Action::FocusDown => self.focus_side(Side::Down, window, cx),
            Action::NextTab => self.step_tab(1, window, cx),
            Action::PreviousTab => self.step_tab(-1, window, cx),
            Action::RenameTab => tab.into_iter().for_each(|tab| self.rename_tab(tab, window, cx)),
            Action::CloseTab => tab.into_iter().for_each(|tab| self.close_tab(tab, window, cx)),
            Action::NewWorktree => self.current_repo().map(|repo| repo.id).into_iter().for_each(|repo| self.new_worktree(repo, window, cx)),
            Action::OpenWorktree => self.current_repo().map(|repo| repo.id).into_iter().for_each(|repo| self.open_worktree(repo)),
            Action::RemoveWorktree => {
                let worktree = self.current_workspace().filter(|workspace| workspace.is_worktree).map(|workspace| workspace.id);
                worktree.into_iter().for_each(|workspace| self.remove_worktree(workspace, window, cx));
            }
            Action::Copy => {
                front.map(|pane| self.copy(pane, cx));
            }
            Action::Paste => self.paste_clipboard(window, cx),
            Action::Find => self.open_find(window, cx),
            Action::Clear => front.into_iter().for_each(|pane| self.send(Request::ClearHistory { pane })),
            Action::ZoomIn => self.set_zoom(self.memo.zoom + 1, cx),
            Action::ZoomOut => self.set_zoom(self.memo.zoom - 1, cx),
            Action::ZoomReset => self.set_zoom(0, cx),
            Action::OpenEditor => {
                if let Some(path) = self.current_workspace().map(|workspace| PathBuf::from(&workspace.folder)) {
                    self.effect(Effect::OpenPath { path, line: None }, cx);
                }
            }
            Action::Settings => self.show_settings(window, cx),
            Action::ToggleSidebar => self.sidebar_hidden = !self.sidebar_hidden,
            Action::Tab(number) => {
                if let Some(tab) = status::order(&self.model).get(usize::from(number) - 1) {
                    self.select(*tab, window, cx);
                }
            }
        }
        cx.notify();
    }

    /// Whether the palette offers an action now.
    fn offers(&self, action: Action) -> bool {
        let tab = self.selected.and_then(|tab| status::place(&self.model, tab));
        match action {
            // The palette lists the terminals by name instead.
            Action::Palette | Action::Tab(_) => false,
            Action::Jump => status::next_waiting(&self.model, self.front).is_some(),
            Action::OpenFolder | Action::NewFolder | Action::NewTab | Action::Settings | Action::ToggleSidebar => true,
            Action::RenameFolder => self.current_folder().is_some(),
            Action::FocusLeft | Action::FocusRight | Action::FocusUp | Action::FocusDown => {
                tab.is_some_and(|(_, tab)| matches!(tab.layout, Node::Split { .. }))
            }
            Action::NextTab | Action::PreviousTab => status::order(&self.model).len() > 1,
            Action::NewWorktree | Action::OpenWorktree => self.current_repo().is_some(),
            Action::RemoveWorktree => tab.is_some_and(|(workspace, _)| workspace.is_worktree),
            Action::Copy => self.front.and_then(|pane| self.panes.get(&pane)).is_some_and(|pane| pane.screen.has_selection()),
            Action::ZoomReset => self.memo.zoom != 0,
            _ => tab.is_some(),
        }
    }

    fn show_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let offered = ACTIONS.iter().filter(|about| self.offers(about.action));
        let mut items: Vec<Item> = offered
            .map(|about| {
                let action = about.action;
                let key = self.keys.of(action).map(|chord| chord.label(crate::board::MAC));
                Item::new(about.title, move |board, window, cx| board.run(action, window, cx)).key(key)
            })
            .collect();
        items.extend(status::order(&self.model).into_iter().map(|tab| {
            let folder = status::folder_of(&self.model, tab).map(|folder| folder.name.clone());
            Item::new(self.model.title(tab), move |board, window, cx| board.select(tab, window, cx)).note(folder)
        }));
        let workspace = self.current_workspace().map(|workspace| workspace.id);
        let palette = self.open_palette("Search commands and terminals", items, window, cx);
        if let Some(workspace) = workspace {
            self.project_of(workspace, move |board, found, _, cx| {
                let more = board.project_items(workspace, found);
                board.add_to_palette(palette, more, cx);
            });
        }
    }

    // ---------- terminals ----------

    pub(crate) fn current_workspace(&self) -> Option<&Workspace> {
        status::place(&self.model, self.selected?).map(|(workspace, _)| workspace)
    }

    /// The git repo that the terminal on screen is in.
    fn current_repo(&self) -> Option<&Repo> {
        let repo = self.current_workspace()?.repo;
        self.model.repos.iter().find(|other| other.id == repo && other.git)
    }

    /// The git repo that a folder of the sidebar was made for.
    pub(crate) fn repo_for(&self, folder: Id) -> Option<Id> {
        let root = self.model.folders.iter().find(|other| other.id == folder)?.root.as_ref()?;
        self.model.repos.iter().find(|repo| repo.git && same_path(&repo.root, root)).map(|repo| repo.id)
    }

    /// Sends a request that opens a tab, and shows that tab.
    pub(crate) fn open(&mut self, request: Request) {
        self.request(request, |board, answer, window, cx| match answer {
            Ok(answer) => {
                if let Some(tab) = id(&answer, "tab") {
                    board.select(tab, window, cx);
                }
            }
            Err(why) => board.tell(why, cx),
        });
    }

    /// Opens a terminal in a folder of the sidebar. It starts where the folder's last tab is.
    pub fn new_terminal_in(&mut self, folder: Id) {
        let last = self.model.folders.iter().find(|other| other.id == folder).and_then(|folder| folder.tabs.last().copied());
        let near = last.or(self.selected).and_then(|tab| status::place(&self.model, tab));
        if let Some(workspace) = near.map(|(workspace, _)| workspace.id) {
            return self.open(Request::NewTab { workspace, name: None, command: vec![], folder: Some(folder), outside: false });
        }
        // Nothing is open at all, so it can only start at home.
        self.request(Request::OpenFolder { path: self.home.clone(), command: vec![] }, move |board, answer, window, cx| match answer {
            Ok(answer) => {
                if let Some(tab) = id(&answer, "tab") {
                    board.send(Request::MoveTab { tab, folder: Some(folder), index: 0 });
                    board.select(tab, window, cx);
                }
            }
            Err(why) => board.tell(why, cx),
        });
    }

    /// Opens a terminal in the home folder, outside every folder of the sidebar.
    pub fn new_terminal_outside(&mut self) {
        let home = self.model.workspaces.iter().find(|workspace| same_path(&workspace.folder, &self.home)).map(|workspace| workspace.id);
        self.open(match home {
            Some(workspace) => Request::NewTab { workspace, name: None, command: vec![], folder: None, outside: true },
            None => Request::OpenFolder { path: self.home.clone(), command: vec![] },
        });
    }

    /// Opens a terminal beside the one on screen.
    pub fn new_terminal_here(&mut self) {
        match self.current_folder().map(|folder| folder.id) {
            Some(folder) => self.new_terminal_in(folder),
            None => self.new_terminal_outside(),
        }
    }

    /// Lets the user pick a folder on their computer to work in.
    pub fn open_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options = PathPromptOptions { files: false, directories: true, multiple: false, prompt: None };
        let picked = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |board, cx| {
            let Ok(Ok(Some(paths))) = picked.await else { return };
            let Some(path) = paths.first().map(|path| path.to_string_lossy().into_owned()) else { return };
            let _ = board.update(cx, |board, _| board.open_folder(path));
        })
        .detach();
    }

    pub fn open_folder(&mut self, path: String) {
        self.open(Request::OpenFolder { path, command: vec![] });
    }

    pub fn split(&mut self, pane: Id, dir: Dir) {
        self.send(Request::Split { pane, dir, command: None });
    }

    fn focus_side(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        let tab = self.selected.and_then(|tab| status::place(&self.model, tab));
        if let Some(next) = tab.and_then(|(_, tab)| neighbour(&tab.layout, tab.focused_pane, side)) {
            self.focus_pane(next, window, cx);
        }
    }

    fn step_tab(&mut self, by: isize, window: &Window, cx: &mut Context<Self>) {
        let tabs = status::order(&self.model);
        let Some(at) = tabs.iter().position(|tab| Some(*tab) == self.selected) else { return };
        let next = (at as isize + by).rem_euclid(tabs.len() as isize) as usize;
        self.select(tabs[next], window, cx);
    }

    /// Goes to what has waited longest for the user.
    pub fn jump(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(pane) = status::next_waiting(&self.model, self.front) {
            self.focus_pane(pane, window, cx);
        }
    }

    fn set_zoom(&mut self, zoom: i32, cx: &mut Context<Self>) {
        self.remember(|memo| memo.zoom = zoom.clamp(-60, 60));
        self.letters = None;
        cx.notify();
    }

    // ---------- closing ----------

    fn what_stops(&self, tabs: &[Id]) -> String {
        match status::running(&self.model, tabs).len() {
            0 => String::new(),
            1 => "Its terminal stops. ".to_string(),
            several => format!("{several} terminals stop. "),
        }
    }

    /// Whether closing these would end something at work.
    fn busy(&self, tabs: &[Id]) -> bool {
        status::running(&self.model, tabs).iter().any(|pane| pane.running.is_some() || pane.state != PaneState::Idle)
    }

    /// Closes a tab. It asks first if that ends something, or if it is the last one of a worktree.
    pub fn close_tab(&mut self, tab: Id, window: &mut Window, cx: &mut Context<Self>) {
        let Some((workspace, _)) = status::place(&self.model, tab) else { return };
        let last_of = (workspace.is_worktree && workspace.tabs.len() == 1).then_some(workspace.id);
        if !self.busy(&[tab]) && last_of.is_none() {
            return self.send(Request::CloseTab { tab });
        }
        let title = format!("Close {}?", self.model.title(tab));
        let body = format!("{}The files stay as they are.", self.what_stops(&[tab]));
        let buttons: &[&str] = if last_of.is_some() { &["Cancel", "Remove worktree…", "Close"] } else { &["Cancel", "Close"] };
        let close = buttons.len() - 1;
        self.ask(title, body, buttons, window, cx, move |board, answer, window, cx| match (answer, last_of) {
            (Some(answer), _) if answer == close => board.send(Request::CloseTab { tab }),
            (Some(1), Some(workspace)) => board.remove_worktree(workspace, window, cx),
            _ => {}
        });
    }

    /// Closes a pane, and asks first if that ends something.
    pub fn close_pane(&mut self, pane: Id, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, tab)) = self.model.locate(pane) else { return };
        let alone = status::place(&self.model, tab).is_some_and(|(_, tab)| tab.layout.panes().len() == 1);
        if alone {
            return self.close_tab(tab, window, cx);
        }
        self.send(Request::ClosePane { pane });
    }

    pub fn close_folder(&mut self, folder: Id, window: &mut Window, cx: &mut Context<Self>) {
        let Some(found) = self.model.folders.iter().find(|other| other.id == folder) else { return };
        let count = if found.tabs.len() == 1 { "1 terminal".to_string() } else { format!("{} terminals", found.tabs.len()) };
        let title = format!("Close the terminals in {}?", found.name);
        let body = format!("That is {count}. {}The files stay as they are, and so do worktrees.", self.what_stops(&found.tabs));
        self.ask(title, body, &["Cancel", "Close them"], window, cx, move |board, answer, _, _| {
            if answer == Some(1) {
                board.send(Request::CloseFolder { folder });
            }
        });
    }

    /// Whether the window can close now. If something still runs it asks, and closes later.
    pub fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let running = status::running(&self.model, &status::order(&self.model)).len();
        if self.closing || self.link.is_none() || running == 0 {
            return true;
        }
        if self.question.is_some() {
            return false;
        }
        let (title, they) = match running {
            1 => ("1 terminal is still running".to_string(), "It keeps"),
            _ => (format!("{running} terminals are still running"), "They keep"),
        };
        let body = format!("{they} working in the background. Open muxboard again and everything is where you left it.");
        self.ask(title, body, &["Stop all", "Keep running"], window, cx, |board, answer, window, _| match answer {
            Some(0) => {
                board.closing = true; // The window goes once the background process has.
                board.send(Request::StopAll);
            }
            Some(_) => {
                board.closing = true;
                window.remove_window();
            }
            None => {}
        });
        false
    }

    // ---------- worktrees ----------

    /// Lets the user choose from the repo's worktrees that are not open. There can be hundreds.
    pub fn open_worktree(&mut self, repo: Id) {
        self.request(Request::Worktrees { repo }, move |board, answer, window, cx| {
            let name = board.model.repos.iter().find(|other| other.id == repo).map(|repo| repo.name.clone()).unwrap_or_default();
            let list = answer.and_then(|list| serde_json::from_value::<Vec<Checkout>>(list).map_err(|why| why.to_string()));
            let list = match list {
                Ok(list) if list.is_empty() => return board.tell(format!("Every worktree of {name} is open."), cx),
                Ok(list) => list,
                Err(why) => return board.tell(why, cx),
            };
            let items = list.into_iter().map(|Checkout { folder, branch }| {
                let shown = status::display_path(&folder, &board.home);
                let note = branch.is_some().then(|| shown.clone());
                let open = move |board: &mut Board, _: &mut Window, _: &mut Context<Board>| board.open_folder(folder.clone());
                Item::new(branch.unwrap_or(shown), open).note(note)
            });
            let items = items.collect();
            board.open_palette(format!("Open a worktree of {name}"), items, window, cx);
        });
    }

    pub fn remove_worktree(&mut self, workspace: Id, window: &mut Window, cx: &mut Context<Self>) {
        let Some(found) = self.model.workspaces.iter().find(|other| other.id == workspace) else { return };
        let name = status::place_name(found);
        let tabs: Vec<Id> = found.tabs.iter().map(|tab| tab.id).collect();
        let body = format!(
            "{}Its folder on disk is deleted, along with files that git ignores. The branch is kept.",
            self.what_stops(&tabs)
        );
        self.ask(format!("Remove {name}?"), body, &["Cancel", "Remove worktree"], window, cx, move |board, answer, _, _| {
            if answer != Some(1) {
                return;
            }
            board.request(Request::WorktreeRemove { workspace, force: false }, move |board, answer, window, cx| {
                let why = match answer {
                    Ok(answer) if answer["removed"] == false => answer["why"].as_str().unwrap_or_default().to_string(),
                    Ok(_) => return,
                    Err(why) => return board.tell(why, cx),
                };
                // The button that keeps it is the main one, as this loses work.
                board.ask(format!("Remove {name} anyway?"), why, &["Remove anyway", "Keep worktree"], window, cx, move |board, answer, _, _| {
                    if answer == Some(0) {
                        board.send(Request::WorktreeRemove { workspace, force: true });
                    }
                });
            });
        });
    }

    // ---------- project commands ----------

    /// Reads the project file that applies to a workspace. None when there is none.
    pub(crate) fn project_of(
        &mut self, workspace: Id, then: impl FnOnce(&mut Board, Result<Option<ProjectFile>, String>, &mut Window, &mut Context<Board>) + 'static,
    ) {
        self.request(Request::Project { workspace }, move |board, answer, window, cx| {
            let found = answer.and_then(|found| serde_json::from_value(found).map_err(|why| why.to_string()));
            then(board, found, window, cx);
        });
    }

    fn project_items(&self, workspace: Id, found: Result<Option<ProjectFile>, String>) -> Vec<Item> {
        let repo = self.repo_name(workspace);
        let found = match found {
            Ok(Some(found)) => found,
            Ok(None) => return vec![],
            Err(why) => {
                let show = move |board: &mut Board, _: &mut Window, cx: &mut Context<Board>| board.tell(why.clone(), cx);
                return vec![Item::new("Show the mistake in .muxboard.json", show).note(Some(repo))];
            }
        };
        if found.trusted {
            let commands = found.project.commands.into_iter().map(|command| {
                let run = command.clone();
                Item::new(command.name, move |board, window, cx| board.run_command(workspace, run.clone(), window, cx)).note(Some(format!("{repo} command")))
            });
            return commands.collect();
        }
        let review = move |board: &mut Board, window: &mut Window, cx: &mut Context<Board>| {
            board.ask_approval(workspace, found.clone(), "Not now", window, cx, |board, approved, window, cx| {
                if approved == Some(true) {
                    board.show_palette(window, cx);
                }
            });
        };
        vec![Item::new("Review project commands", review).note(Some(repo))]
    }

    pub(crate) fn repo_name(&self, workspace: Id) -> String {
        let Some(found) = self.model.workspaces.iter().find(|other| other.id == workspace) else { return String::new() };
        let repo = self.model.repos.iter().find(|repo| repo.id == found.repo);
        repo.map_or_else(|| status::place_name(found), |repo| repo.name.clone())
    }

    fn run_command(&mut self, workspace: Id, command: ProjectCommand, window: &mut Window, cx: &mut Context<Self>) {
        let request = Request::RunCommand { workspace, name: command.name.clone() };
        if !command.confirm {
            return self.open(request);
        }
        self.ask(format!("Run {}?", command.name), command.command, &["Cancel", "Run"], window, cx, move |board, answer, _, _| {
            if answer == Some(1) {
                board.open(request);
            }
        });
    }
}

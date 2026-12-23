//! Repos: following branches, worktrees and the project file. Git and the disk can take their
//! time, so that part runs on other threads and the rest follows here once they are done.

use super::{files, Answer, Daemon, Msg};
use muxboard_core::gitx::{self, Checkout};
use muxboard_core::model::{Id, Workspace};
use muxboard_core::paths::same_path;
use muxboard_core::project::{self, LayoutStep, Project, FILE};
use muxboard_core::protocol::Request;
use muxboard_core::shellint::wsl_folder;
use serde_json::json;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::mpsc::{self, Sender};

/// Something to do in a pane once its shell shows a prompt.
pub enum Step {
    Type(String),
    LayOut(Vec<LayoutStep>),
}

/// A project file as it is on disk now.
struct Found {
    text: String,
    project: Project,
    /// The folder its commands run in.
    top: String,
    /// The repo it is approved for.
    root: String,
}

/// Reads the project file for a folder: that of its own checkout, else that of the main one,
/// which has it even when it was never committed.
fn find_project(folder: &str) -> Result<Option<Found>, String> {
    let (top, root) = match gitx::checkout(folder) {
        Some(at) => (at.top, at.root),
        None => (folder.to_string(), folder.to_string()),
    };
    for dir in [top.clone(), root.clone()] {
        let file = Path::new(&dir).join(FILE);
        let Ok(about) = file.metadata() else { continue };
        if about.len() > project::MAX_SIZE {
            return Err(format!("{FILE} is too large"));
        }
        let text = std::fs::read_to_string(&file).map_err(|err| format!("{FILE} could not be read: {err}"))?;
        let project = project::parse(&text).map_err(|why| format!("{FILE}: {why}"))?;
        return Ok(Some(Found { text, project, top, root }));
    }
    Ok(None)
}

/// Reads the branches of folders, one after the other, on a thread of its own.
// One thread for all, so a WSL distribution that is starting holds up the others.
pub fn follow_branches(events: Sender<Msg>) -> Sender<Vec<String>> {
    let (ask, asked) = mpsc::channel::<Vec<String>>();
    std::thread::spawn(move || {
        for folders in asked {
            for folder in folders {
                let found = gitx::checkout(&folder);
                let _ = events.send(Msg::Then(Box::new(move |daemon| daemon.looked_up(&folder, found))));
            }
            if events.send(Msg::Then(Box::new(Daemon::look_on))).is_err() {
                return;
            }
        }
    });
    ask
}

impl Daemon {
    /// Runs `work` on a thread of its own, then `then` with its result on this one.
    fn apart<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
        then: impl FnOnce(&mut Daemon, T) + Send + 'static,
    ) {
        let events = self.events.clone();
        std::thread::spawn(move || {
            let result = work();
            let _ = events.send(Msg::Then(Box::new(move |daemon| then(daemon, result))));
        });
    }

    fn workspace(&self, id: Id) -> Result<&Workspace, String> {
        self.model.workspaces.iter().find(|w| w.id == id).ok_or_else(|| "no such workspace".to_string())
    }

    fn root_of(&self, repo: Id) -> Result<String, String> {
        self.model.repos.iter().find(|r| r.id == repo).map(|r| r.root.clone()).ok_or_else(|| "no such repo".to_string())
    }

    // ---------- branches ----------

    /// Has the branches of a pane's folder and of its workspace's folder read again.
    pub fn look_at(&mut self, pane: Id) {
        self.to_look_at.insert(pane);
        if !self.looking {
            self.look_on();
        }
    }

    /// Goes on with the panes that asked in the meantime.
    fn look_on(&mut self) {
        let folders_of = |pane: Id| {
            let workspace = self.model.locate(pane).and_then(|(workspace, _)| self.workspace(workspace).ok());
            [self.model.panes.get(&pane).map(|p| p.cwd.clone()), workspace.map(|w| w.folder.clone())]
        };
        let folders: BTreeSet<String> = self.to_look_at.iter().flat_map(|pane| folders_of(*pane)).flatten().collect();
        self.to_look_at.clear();
        self.read_branches(folders.into_iter().collect());
    }

    fn read_branches(&mut self, folders: Vec<String>) {
        self.looking = !folders.is_empty();
        if self.looking {
            let _ = self.lookups.send(folders);
        }
    }

    /// Reads the branches of all workspaces, for the start. Folders inside WSL keep the branch
    /// they had, because looking would start the distribution.
    pub fn look_at_all(&mut self) {
        let folders = self.model.workspaces.iter().map(|w| w.folder.clone());
        self.read_branches(folders.filter(|folder| wsl_folder(folder).is_none()).collect());
    }

    /// Takes in which checkout a folder is in, wherever that folder is used.
    fn looked_up(&mut self, folder: &str, found: Option<Checkout>) {
        let before = self.model.clone();
        let branch = found.as_ref().and_then(|at| at.branch.clone());
        for pane in self.model.panes.values_mut().filter(|pane| pane.cwd == folder) {
            pane.branch = branch.clone();
        }
        let here: Vec<Id> =
            self.model.workspaces.iter().filter(|w| same_path(&w.folder, folder)).map(|w| w.id).collect();
        for id in here {
            if let Some(at) = &found {
                self.model.set_repo(id, &at.root);
            }
            let Some(workspace) = self.model.workspaces.iter_mut().find(|w| w.id == id) else { continue };
            workspace.branch = branch.clone();
            workspace.is_worktree = found.as_ref().is_some_and(|at| at.linked);
            let repo = workspace.repo;
            for repo in self.model.repos.iter_mut().filter(|r| r.id == repo) {
                repo.git = found.is_some() || (repo.git && !same_path(&repo.root, folder));
            }
        }
        if self.model != before {
            self.touch();
        }
    }

    /// Brings back the row of a worktree that could not be removed. Its shell waits until it is
    /// looked at.
    fn add_row(&mut self, at: Checkout) {
        if self.model.workspaces.iter().any(|w| same_path(&w.folder, &at.top)) {
            return;
        }
        let folder = at.top.clone();
        let workspace = self.model.open_folder(&folder, vec![]);
        if let Some(pane) = self.first_pane(workspace) {
            self.model.panes.entry(pane).and_modify(|pane| pane.dormant = true);
        }
        self.looked_up(&folder, Some(at));
        self.changed();
    }

    fn first_pane(&self, workspace: Id) -> Option<Id> {
        self.workspace(workspace).ok()?.tabs.first().map(|tab| tab.focused_pane)
    }

    // ---------- requests ----------

    /// Handles the requests whose reply takes a while and is sent later. Gives back any other.
    pub fn answer_later(&mut self, client: u64, id: u64, request: Request) -> Result<Option<Request>, String> {
        match request {
            Request::Branches { repo } => {
                let root = self.root_of(repo)?;
                let work = move || {
                    let branches = gitx::branches(&root)?;
                    let current = gitx::checkout(&root).and_then(|at| at.branch).filter(|name| branches.local.contains(name));
                    let current = current.or_else(|| branches.local.first().cloned());
                    let open = gitx::checked_out(&root).into_iter().map(|(branch, _)| branch);
                    let open: Vec<String> = open.filter(|name| branches.local.contains(name)).collect();
                    Ok(Some(json!({ "local": branches.local, "remote": branches.remote, "open": open, "current": current })))
                };
                self.apart(work, move |daemon, answer: Answer| daemon.reply(client, id, answer));
            }
            Request::Worktrees { repo } => {
                let root = self.root_of(repo)?;
                let open: Vec<String> = self.model.workspaces.iter().map(|w| w.folder.clone()).collect();
                let work = move || {
                    let at = gitx::checkout(&root).ok_or("This is not a git repo")?;
                    let all = std::iter::once(at.clone()).chain(gitx::other_checkouts(&at)?);
                    let closed = all.filter(|at| !open.iter().any(|folder| same_path(folder, &at.top)));
                    let list: Vec<_> = closed.map(|at| json!({ "folder": at.top, "branch": at.branch })).collect();
                    Ok(Some(json!(list)))
                };
                self.apart(work, move |daemon, answer: Answer| daemon.reply(client, id, answer));
            }
            Request::WorktreeCreate { repo, branch, base, start } => {
                let root = self.root_of(repo)?;
                let work = move || {
                    let there = gitx::checked_out(&root).into_iter().find(|(name, _)| name == branch.trim());
                    if let Some((_, folder)) = there {
                        return Ok((gitx::checkout(&folder).ok_or("git's worktree is not there")?, None));
                    }
                    let folder = gitx::add_worktree(&root, branch.trim(), base.trim())?;
                    let at = gitx::checkout(&folder).ok_or("git made no worktree")?;
                    // A mistake in the project file is no reason to go without the worktree.
                    Ok((at, find_project(&folder).ok().flatten()))
                };
                self.apart(work, move |daemon, made: Result<(Checkout, Option<Found>), String>| {
                    let answer = made.map(|(at, project)| {
                        // Nothing is typed into a terminal that was there before.
                        let open = daemon.model.workspaces.iter().any(|w| same_path(&w.folder, &at.top));
                        daemon.open_worktree(at, project, start.filter(|_| !open))
                    });
                    daemon.reply(client, id, answer);
                });
            }
            Request::WorktreeRemove { workspace, force } => self.remove_worktree(client, id, workspace, force)?,
            Request::Project { workspace } => {
                let folder = self.workspace(workspace)?.folder.clone();
                self.apart(move || find_project(&folder), move |daemon, found| {
                    let answer = found.map(|found| {
                        found.map(|Found { text, project, root, .. }| {
                            let trusted = daemon.trust.allows(&root, &text);
                            json!({ "content": text, "trusted": trusted, "project": project })
                        })
                    });
                    daemon.reply(client, id, answer);
                });
            }
            Request::TrustProject { workspace, content } => {
                let folder = self.workspace(workspace)?.folder.clone();
                self.apart(move || find_project(&folder), move |daemon, found| {
                    let answer = found.and_then(|found| match found {
                        Some(found) if found.text == content => {
                            let saved = daemon.trust.allow(&daemon.dir, &found.root, &content);
                            saved.map(|()| None).map_err(|err| format!("The approval could not be saved: {err}"))
                        }
                        _ => Err(format!("{FILE} has changed since you looked at it")),
                    });
                    daemon.reply(client, id, answer);
                });
            }
            Request::RunCommand { workspace, name } => {
                let folder = self.workspace(workspace)?.folder.clone();
                self.apart(move || find_project(&folder), move |daemon, found| {
                    let answer = found.and_then(|found| daemon.run_command(workspace, &name, found));
                    daemon.reply(client, id, answer);
                });
            }
            Request::FindPaths { pane, names } => {
                let cwd = self.model.panes.get(&pane).ok_or("no such pane")?.cwd.clone();
                let workspace = self.model.locate(pane).and_then(|(workspace, _)| self.workspace(workspace).ok());
                let bases = [Some(cwd), workspace.map(|w| w.folder.clone())].into_iter().flatten().collect::<Vec<_>>();
                let work = move || {
                    let home = super::home_dir();
                    let found = names.iter().take(files::MAX_NAMES).map(|name| files::find(name, &bases, &home));
                    Ok(Some(found.collect()))
                };
                self.apart(work, move |daemon, answer: Answer| daemon.reply(client, id, answer));
            }
            other => return Ok(Some(other)),
        }
        Ok(None)
    }

    fn open_worktree(&mut self, at: Checkout, found: Option<Found>, start: Option<String>) -> Option<serde_json::Value> {
        let folder = at.top.clone();
        let workspace = self.model.open_folder(&folder, vec![]);
        self.looked_up(&folder, Some(at));
        self.changed();
        let mut steps = vec![];
        let mut skipped = false;
        if let Some(found) = found.filter(|found| !found.project.worktree.is_empty()) {
            if self.trust.allows(&found.root, &found.text) {
                let wanted = found.project.worktree;
                steps.extend(wanted.setup.map(Step::Type));
                steps.push(Step::LayOut(wanted.layout));
            } else {
                skipped = true;
            }
        }
        steps.extend(start.map(Step::Type));
        let pane = self.first_pane(workspace);
        if let Some(pane) = pane {
            self.do_in(pane, steps);
        }
        let mut reply = self.where_is(pane?);
        reply["setup_skipped"] = json!(skipped);
        Some(reply)
    }

    fn remove_worktree(&mut self, client: u64, id: u64, workspace: Id, force: bool) -> Result<(), String> {
        let folder = self.workspace(workspace)?.folder.clone();
        let work = move || {
            let at = gitx::checkout(&folder).filter(|at| at.linked).ok_or("This folder is not a worktree")?;
            let lost = if force { None } else { gitx::unsaved_work(&at.top)? };
            Ok((at, lost))
        };
        self.apart(work, move |daemon, checked: Result<_, String>| match checked {
            Err(why) => daemon.reply(client, id, Err(why)),
            Ok((_, Some(why))) => daemon.reply(client, id, Ok(Some(json!({ "removed": false, "why": why })))),
            Ok((at, None)) => {
                // Its terminals first: Windows does not delete a folder that a program is in.
                daemon.model.close_workspace(workspace);
                daemon.changed();
                let going = at.clone();
                let work = move || gitx::remove_worktree(&going.root, &going.top, force);
                daemon.apart(work, move |daemon, removed| {
                    if removed.is_err() {
                        daemon.add_row(at);
                    }
                    daemon.reply(client, id, removed.map(|()| Some(json!({ "removed": true }))));
                });
            }
        });
        Ok(())
    }

    fn run_command(&mut self, workspace: Id, name: &str, found: Option<Found>) -> Answer {
        let found = found.ok_or_else(|| format!("There is no {FILE} here"))?;
        if !self.trust.allows(&found.root, &found.text) {
            return Err(format!("{FILE} is new or has changed, so you have to approve it first"));
        }
        let command = found.project.commands.into_iter().find(|command| command.name == name);
        let command = command.ok_or_else(|| format!("{FILE} has no command called {name}"))?;

        // Its tab from the last time, if that is back at a prompt where it started.
        let free = |pane: &Id| {
            let at_prompt = self.panes.get(pane).is_some_and(|rt| rt.pty.is_some() && rt.at_prompt);
            at_prompt && self.model.panes.get(pane).is_some_and(|pane| same_path(&pane.cwd, &found.top))
        };
        let tabs = &self.workspace(workspace)?.tabs;
        let again = tabs.iter().filter(|tab| tab.name == name).map(|tab| tab.focused_pane).find(free);
        let pane = match again {
            Some(pane) => pane,
            None => {
                let pane = self.model.new_tab(workspace, Some(name.to_string()), vec![]).ok_or("no such workspace")?;
                self.model.panes.entry(pane).and_modify(|pane| pane.cwd = found.top.clone());
                self.changed();
                pane
            }
        };
        self.model.focus(pane);
        self.touch();
        self.do_in(pane, vec![Step::Type(command.command)]);
        Ok(Some(self.where_is(pane)))
    }

    // ---------- steps ----------

    /// Has a pane do these steps one after the other, each at the next prompt.
    fn do_in(&mut self, pane: Id, steps: Vec<Step>) {
        if let Some(rt) = self.panes.get_mut(&pane) {
            rt.steps = steps.into();
            self.next_step(pane);
        }
    }

    /// Does what a pane has left to do, as far as that is possible now.
    pub fn next_step(&mut self, pane: Id) {
        while let Some(rt) = self.panes.get_mut(&pane) {
            // A shell that does not report its prompts gets everything at once and reads it
            // line by line when it is ready.
            if rt.reports_prompts && !rt.at_prompt {
                return;
            }
            match rt.steps.pop_front() {
                None => return,
                Some(Step::Type(line)) => {
                    rt.command_started();
                    self.type_into(pane, format!("{line}\r").into_bytes());
                }
                Some(Step::LayOut(layout)) => self.lay_out(pane, layout),
            }
        }
    }

    fn lay_out(&mut self, pane: Id, layout: Vec<LayoutStep>) {
        let mut last = pane;
        for LayoutStep { split, run } in layout {
            let Some(new) = self.model.split(last, split, None) else { return };
            self.changed();
            self.do_in(new, run.map(Step::Type).into_iter().collect());
            last = new;
        }
        // A split takes the focus, but these were not asked for one by one.
        for tab in self.model.workspaces.iter_mut().flat_map(|w| w.tabs.iter_mut()) {
            if tab.focused_pane == last {
                tab.focused_pane = pane;
            }
        }
    }
}

//! The dialogs for a new worktree and for approving a project file.

use crate::actions::ProjectFile;
use crate::board::Board;
use crate::dialogs::Dialog;
use crate::field::{Field, FieldEvent};
use crate::ui::{button, control, key_cap, px, sheet, Named};
use gpui::{prelude::*, *};
use muxboard_core::branches::{Known, Suggestion};
use muxboard_core::gitx::slug;
use muxboard_core::model::{Dir, Id};
use muxboard_core::protocol::Request;
use muxboard_core::status::display_path;

/// More than anyone reads through. Another letter finds the rest.
const MOST_SUGGESTED: usize = 50;

pub struct WorktreeForm {
    repo: Id,
    repo_name: String,
    root: String,
    /// A checkout of the repo, whose project file counts.
    near: Id,
    pub branch: Entity<Field>,
    /// None while they are looked up.
    pub known: Option<Known>,
    /// The branches that are suggested, and which of them is marked.
    pub fits: Vec<Suggestion>,
    pub at: usize,
    /// Whether the arrows chose the one that is marked. Otherwise Enter is about what was typed.
    chosen: bool,
    pub base: String,
    /// What it starts with: 0 is a shell, then those of the settings.
    pub start: usize,
    busy: bool,
    pub problem: String,
    scroll: ScrollHandle,
    _typed: Subscription,
}

impl WorktreeForm {
    /// The local name of what was typed.
    fn name(&self, cx: &App) -> String {
        let typed = self.branch.read(cx).text().trim();
        self.known.as_ref().map_or(typed, |known| known.all.local_name(typed)).to_string()
    }

    fn offer(&mut self, on: bool, cx: &App) {
        let typed = self.branch.read(cx).text().trim().to_string();
        self.fits = self.known.as_ref().filter(|_| on).map(|known| known.suggest(&typed)).unwrap_or_default();
        self.fits.truncate(MOST_SUGGESTED);
        // A name that is complete needs no suggestion of itself.
        if matches!(self.fits.as_slice(), [one] if one.name == typed) {
            self.fits.clear();
        }
        (self.at, self.chosen) = (0, false);
        self.scroll.set_offset(Point::default());
    }
}

type Approved = Box<dyn FnOnce(&mut Board, Option<bool>, &mut Window, &mut Context<Board>)>;

/// Everything that a project file can run, for the user to approve.
pub struct Approval {
    workspace: Id,
    pub found: ProjectFile,
    refusal: &'static str,
    /// The keyboard starts on the button that does not approve, since Enter may still be on its way.
    pub(crate) refuse: FocusHandle,
    /// The dialog it came up from, which comes back afterwards.
    under: Option<Dialog>,
    approved: Approved,
}

impl Board {
    fn form(&mut self) -> Option<&mut WorktreeForm> {
        match &mut self.dialog {
            Some(Dialog::Worktree(form)) => Some(form),
            _ => None,
        }
    }

    /// Asks for a branch and goes to its worktree, which is made if there is none. While typing,
    /// the branches that fit are listed: Tab takes one over, Enter goes there.
    pub fn new_worktree(&mut self, repo: Id, window: &mut Window, cx: &mut Context<Self>) {
        let here = self.current_workspace().filter(|workspace| workspace.repo == repo).map(|workspace| workspace.id);
        let near = here.or_else(|| self.model.workspaces.iter().find(|workspace| workspace.repo == repo).map(|workspace| workspace.id));
        let (Some(near), Some(found)) = (near, self.model.repos.iter().find(|other| other.id == repo)) else { return };
        let (repo_name, root) = (found.name.clone(), found.root.clone());
        let branch = cx.new(|cx| Field::new("Branch", "", window, cx));
        let typed = cx.subscribe_in(&branch, window, |board, _, event, window, cx| {
            let Some(form) = board.form() else { return };
            match event {
                FieldEvent::Changed => {
                    form.problem.clear();
                    let any = !form.branch.read(cx).text().trim().is_empty();
                    form.offer(any, cx);
                }
                FieldEvent::Left => form.offer(false, cx),
                FieldEvent::Entered { .. } => {
                    if form.chosen {
                        let at = form.at;
                        board.take_branch(at, cx);
                    }
                    board.submit_worktree(window, cx);
                }
            }
            cx.notify();
        });
        let start = self.config.start.iter().position(|start| Some(&start.name) == self.memo.start.as_ref()).map_or(0, |at| at + 1);
        let form = WorktreeForm {
            repo,
            repo_name,
            root,
            near,
            branch,
            known: None,
            fits: vec![],
            at: 0,
            chosen: false,
            base: String::new(),
            start,
            busy: false,
            problem: String::new(),
            scroll: ScrollHandle::new(),
            _typed: typed,
        };
        self.show(Dialog::Worktree(Box::new(form)), window, cx);
        self.request(Request::Branches { repo }, move |board, answer, _, cx| {
            let Some(form) = board.form().filter(|form| form.repo == repo) else { return };
            match answer.and_then(|found| serde_json::from_value::<Known>(found).map_err(|why| why.to_string())) {
                Ok(known) => {
                    form.base = known.current.clone().unwrap_or_default();
                    if known.current.is_none() {
                        form.problem = "This repo has no commits yet, so there is nothing to start a worktree from.".to_string();
                    }
                    form.known = Some(known);
                    let any = !form.branch.read(cx).text().trim().is_empty();
                    form.offer(any, cx);
                }
                Err(why) => form.problem = why,
            }
            cx.notify();
        });
    }

    fn take_branch(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(form) = self.form() else { return };
        if let Some(fit) = form.fits.get(at).cloned() {
            form.branch.update(cx, |field, cx| field.set_text(&fit.name, cx));
            form.problem.clear();
            form.offer(false, cx);
        }
        cx.notify();
    }

    /// Keys for the list of branches. Returns whether it had a use for this one.
    pub(crate) fn branch_key(&mut self, stroke: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(form) = self.form() else { return false };
        if !form.branch.read(cx).focus.is_focused(window) {
            return false;
        }
        match stroke.key.as_str() {
            "up" | "down" if form.fits.is_empty() => form.offer(true, cx),
            key @ ("up" | "down") => {
                let step = if key == "up" { form.fits.len() - 1 } else { 1 };
                (form.at, form.chosen) = ((form.at + step) % form.fits.len(), true);
                form.scroll.scroll_to_item(form.at);
            }
            "tab" if !stroke.modifiers.shift && !form.fits.is_empty() => {
                let at = form.at;
                self.take_branch(at, cx);
            }
            "escape" if !form.fits.is_empty() => form.offer(false, cx),
            _ => return false,
        }
        true
    }

    /// A branch that is new is asked about first.
    pub fn submit_worktree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.form() else { return };
        let name = form.name(cx);
        let Some(known) = form.known.clone().filter(|known| known.current.is_some() && !form.busy && !name.is_empty()) else { return };
        form.offer(false, cx);
        if known.all.has(&name) {
            return self.make_worktree(cx);
        }
        let close = known.suggest(&name).first().map(|close| format!(" To go to {} instead, cancel and press Tab while it is marked.", close.name));
        let body = format!("It starts from {}.{}", form.base, close.unwrap_or_default());
        self.ask(format!("Create a new branch named {name}?"), body, &["Cancel", "Create branch"], window, cx, |board, answer, _, cx| {
            if answer == Some(1) {
                board.make_worktree(cx);
            } else if let Some(form) = board.form() {
                form.offer(true, cx);
            }
        });
    }

    fn make_worktree(&mut self, cx: &mut Context<Self>) {
        let starts = self.config.start.clone();
        let Some(form) = self.form() else { return };
        let (branch, base, near, repo) = (form.name(cx), form.base.clone(), form.near, form.repo);
        let start = form.start.checked_sub(1).and_then(|at| starts.get(at).cloned());
        let open = form.known.as_ref().is_some_and(|known| known.is_open(&branch));
        form.busy = true;
        form.problem.clear();
        cx.notify();
        let shown = start.as_ref().map_or("Shell".to_string(), |start| start.name.clone());
        self.remember(|memo| memo.start = Some(shown));
        let request = Request::WorktreeCreate { repo, branch, base, start: start.map(|start| start.command) };
        if open {
            return self.create_worktree(request, false, None);
        }
        self.project_of(near, move |board, found, window, cx| {
            // The form stays open while the project file is asked about.
            // A mistake in the project file is worth knowing, but the worktree can do without it.
            let (found, mistake) = match found {
                Ok(found) => (found, None),
                Err(why) => (None, Some(why)),
            };
            match found.filter(|found| !found.trusted && !found.project.worktree.is_empty()) {
                None => board.create_worktree(request, false, mistake),
                Some(found) => board.ask_approval(near, found, "Create without them", window, cx, |board, approved, _, cx| match approved {
                    Some(_) => board.create_worktree(request, true, None),
                    None => {
                        board.form().into_iter().for_each(|form| form.busy = false);
                        cx.notify();
                    }
                }),
            }
        });
    }

    /// `asked` is whether the user has just said what they want of the project file.
    fn create_worktree(&mut self, request: Request, asked: bool, mistake: Option<String>) {
        self.request(request, move |board, answer, window, cx| {
            // The dialog can be closed while git is still at work.
            match (answer, board.form()) {
                (Ok(made), form) => {
                    if form.is_some() {
                        board.close_dialog(window, cx);
                    }
                    if let Some(tab) = made["tab"].as_u64() {
                        board.select(tab as Id, window, cx);
                    }
                    let skipped = made["setup_skipped"] == true && !asked;
                    let skipped = skipped.then(|| {
                        "The setup for new worktrees was skipped, because this branch has a version of .muxboard.json that you have not approved.".to_string()
                    });
                    mistake.or(skipped).into_iter().for_each(|text| board.tell(text, cx));
                }
                (Err(why), Some(form)) => {
                    form.busy = false;
                    form.problem = why;
                    board.settle_focus(window, cx);
                }
                (Err(why), None) => board.tell(why, cx),
            }
            cx.notify();
        });
    }

    /// Shows everything the project file can run and asks whether to approve it. None for Escape.
    pub(crate) fn ask_approval(
        &mut self, workspace: Id, found: ProjectFile, refusal: &'static str, window: &mut Window, cx: &mut Context<Self>,
        approved: impl FnOnce(&mut Board, Option<bool>, &mut Window, &mut Context<Board>) + 'static,
    ) {
        let refuse = cx.focus_handle().tab_stop(true).tab_index(0);
        let under = self.dialog.take();
        let approval = Approval { workspace, found, refusal, refuse, under, approved: Box::new(approved) };
        self.show(Dialog::Approval(Box::new(approval)), window, cx);
    }

    pub(crate) fn approved(&mut self, approval: Approval, answer: Option<bool>, window: &mut Window, cx: &mut Context<Self>) {
        let Approval { workspace, found, under, approved, .. } = approval;
        self.dialog = under;
        self.settle_focus(window, cx);
        if answer != Some(true) {
            return approved(self, answer, window, cx);
        }
        // As it was just read: if it has changed since, it is not approved.
        self.request(Request::TrustProject { workspace, content: found.content }, move |board, trusted, window, cx| match trusted {
            Ok(_) => approved(board, Some(true), window, cx),
            Err(why) => {
                board.tell(why, cx);
                approved(board, None, window, cx);
            }
        });
    }

    pub fn answer_approval(&mut self, answer: bool, window: &mut Window, cx: &mut Context<Self>) {
        match self.dialog.take() {
            Some(Dialog::Approval(approval)) => self.approved(*approval, Some(answer), window, cx),
            other => self.dialog = other,
        }
    }

    // ---------- drawing ----------

    fn form_part(&self, label: &'static str, content: impl IntoElement) -> Div {
        div().flex_none().mt(px(14.0)).flex().flex_col().gap(px(5.0)).child(div().text_size(px(12.0)).text_color(self.look.soft_text).child(label)).child(content)
    }

    pub(crate) fn draw_worktree(&self, form: &WorktreeForm, cx: &mut Context<Self>) -> AnyElement {
        let look = &self.look;
        let name = form.name(cx);
        let none = Known::default();
        let known = form.known.as_ref().unwrap_or(&none);
        let (exists, open, ready) = (known.all.has(&name), known.is_open(&name), known.current.is_some());
        let help = match () {
            _ if open => "This branch already has a worktree. You go there.",
            _ if exists => "This branch already exists. Its worktree starts from where the branch is now.",
            _ if !name.is_empty() => "A new branch. You are asked before it is created.",
            _ => "Type part of a branch to find it, or a new name.",
        };
        let between = if form.root.contains('\\') { '\\' } else { '/' };
        let folder = format!("{}.worktrees{between}{}", form.root, if name.is_empty() { String::new() } else { slug(&name) });

        let bases: Vec<SharedString> = known.all.local.iter().chain(&known.all.remote).map(|name| name.clone().into()).collect();
        let chosen = bases.iter().position(|base| *base == form.base);
        let names = bases.clone();
        let base = match exists || !ready {
            true => div().h(px(30.0)).flex().items_center().text_color(look.faint_text).child(if exists { "Itself" } else { "" }).into_any_element(),
            false => self.choice_of("base", "Based on", bases, chosen, cx, move |board, at, _, _| {
                board.form().into_iter().for_each(|form| form.base = names[at].to_string());
            }),
        };

        let starts = std::iter::once("Shell").chain(self.config.start.iter().map(|start| start.name.as_str())).enumerate();
        let starts: Vec<_> = starts
            .map(|(at, name)| {
                let on = at == form.start;
                control(("start", at), Role::RadioButton, look)
                    .named(name.to_string())
                    .aria_toggled(if on { Toggled::True } else { Toggled::False })
                    .flex_1()
                    .h(px(26.0))
                    .px(px(8.0))
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .map(|part| if on { part.bg(look.selected) } else { part.text_color(look.soft_text) })
                    .on_click(cx.listener(move |board, _, _, cx| {
                        board.form().into_iter().for_each(|form| form.start = at);
                        cx.notify();
                    }))
                    .child(div().truncate().child(name.to_string()))
            })
            .collect();

        let label = match (form.busy, open) {
            (true, true) => "Opening…",
            (true, false) => "Creating…",
            (false, true) => "Go to worktree",
            (false, false) => "Create worktree",
        };
        let usable = ready && !form.busy && !name.is_empty();
        let submit = button("create", label, true, look)
            .when(!usable, |button| button.opacity(0.5))
            .on_click(cx.listener(|board, _, window, cx| board.submit_worktree(window, cx)));
        let cancel = button("cancel", "Cancel", false, look).on_click(cx.listener(|board, _, window, cx| board.close_dialog(window, cx)));

        self.dialog_frame(480.0)
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(6.0))
                    .child(self.dialog_title("New worktree"))
                    .child(div().min_w_0().truncate().text_color(look.soft_text).child(format!("in {}", form.repo_name))),
            )
            .child(self.form_part("Branch", div().child(form.branch.clone()).children(self.suggestions(form, cx))))
            .child(div().mt(px(5.0)).text_size(px(12.0)).text_color(look.faint_text).child(help))
            .child(self.form_part("Based on", base))
            .child(self.form_part("Start with", div().p(px(2.0)).rounded(px(8.0)).bg(look.ground).border_1().border_color(look.strong_line).flex().gap(px(2.0)).children(starts)))
            .child(self.form_part("Folder", div().text_size(px(12.0)).text_color(look.soft_text).child(display_path(&folder, &self.home))))
            .children((!form.problem.is_empty()).then(|| {
                div().id("worktree-problem").role(Role::Alert).mt(px(14.0)).p(px(9.0)).rounded(px(8.0)).border_1().border_color(look.strong_line).child(form.problem.clone())
            }))
            .child(div().flex_none().mt(px(20.0)).flex().justify_end().gap(px(8.0)).child(cancel).child(submit))
            .into_any_element()
    }

    fn suggestions(&self, form: &WorktreeForm, cx: &mut Context<Self>) -> Option<AnyElement> {
        let look = &self.look;
        if form.fits.is_empty() {
            return None;
        }
        let lines: Vec<_> = form
            .fits
            .iter()
            .enumerate()
            .map(|(at, fit)| {
                let on = at == form.at;
                div()
                    .id(("fit", at))
                    .role(Role::ListBoxOption)
                    .named(fit.name.clone())
                    .aria_selected(on)
                    .flex_none()
                    .h(px(28.0))
                    .px(px(8.0))
                    .rounded(px(7.0))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .when(on, |line| line.bg(look.selected))
                    // When it is pressed, as the field loses the keyboard right after and the list goes.
                    .on_mouse_down(MouseButton::Left, cx.listener(move |board, _, window, cx| {
                        board.take_branch(at, cx);
                        window.prevent_default();
                        cx.stop_propagation();
                    }))
                    .child(div().flex_1().min_w_0().truncate().child(fit.name.clone()))
                    .child(div().flex_none().text_size(px(12.0)).text_color(look.faint_text).child(fit.note.clone()))
                    .when(on, |line| line.child(key_cap("Tab", look)))
            })
            .collect();
        let list = sheet(look)
            .id("fits")
            .role(Role::ListBox)
            .occlude()
            .w(px(438.0))
            .max_h(px(190.0))
            .overflow_y_scroll()
            .track_scroll(&form.scroll)
            .p(px(5.0))
            .rounded(px(11.0))
            .flex()
            .flex_col()
            .children(lines);
        let list = deferred(anchored().snap_to_window_with_margin(px(8.0)).child(div().pt(px(4.0)).child(list))).priority(3);
        Some(div().h(Pixels::ZERO).child(list).into_any_element())
    }

    pub(crate) fn draw_approval(&self, approval: &Approval, cx: &mut Context<Self>) -> AnyElement {
        let look = &self.look;
        let project = &approval.found.project;
        let mut runs: Vec<(String, String)> = project.commands.iter().map(|command| (command.name.clone(), command.command.clone())).collect();
        runs.extend(project.worktree.setup.iter().map(|setup| ("In every new worktree".to_string(), setup.clone())));
        runs.extend(project.worktree.layout.iter().map(|step| {
            let place = if step.split == Dir::Right { "In a pane to the right" } else { "In a pane below" };
            (place.to_string(), step.run.clone().unwrap_or_else(|| "a shell".to_string()))
        }));
        let mono = if crate::board::MAC { "Menlo" } else { "Cascadia Mono" };
        let runs = runs.into_iter().map(|(name, command)| {
            div()
                .flex_none()
                .py(px(7.0))
                .border_b_1()
                .border_color(look.line)
                .child(div().text_size(px(12.0)).text_color(look.soft_text).child(name))
                .child(div().font_family(mono).text_size(px(12.0)).child(command))
        });
        let refuse = button("refuse", approval.refusal, false, look)
            .track_focus(&approval.refuse)
            .on_click(cx.listener(|board, _, window, cx| board.answer_approval(false, window, cx)));
        let approve = button("approve", "Approve", true, look).on_click(cx.listener(|board, _, window, cx| board.answer_approval(true, window, cx)));
        let says = "These come from the file .muxboard.json in the repo and run on your computer. If the file changes, you are asked again.";
        self.dialog_frame(480.0)
            .child(self.dialog_title(format!("Approve the commands of {}?", self.repo_name(approval.workspace))))
            .child(div().flex_none().mt(px(8.0)).text_color(look.soft_text).child(says))
            .child(div().id("runs").mt(px(12.0)).min_h_0().max_h(px(300.0)).overflow_y_scroll().flex().flex_col().children(runs))
            .child(div().flex_none().mt(px(20.0)).flex().justify_end().gap(px(8.0)).child(refuse).child(approve))
            .into_any_element()
    }
}

//! The panel at the left: an outline of the folders with their terminals, then those in no folder.

use crate::board::{Board, MAC};
use crate::field::{Field, FieldEvent};
use crate::ui::{hint, icon, key_cap, px, sheet, Named as _, Slip};
use gpui::{prelude::*, *};
use muxboard_core::keymap::Action;
use muxboard_core::model::{Folder, FolderColor, Id};
use muxboard_core::protocol::Request;
use muxboard_core::status::{self, Row, RowState, Section};
use serde_json::json;

const WIDTH: f32 = 296.0;
const ROW: f32 = 28.0;
const GAP: f32 = 1.0;
/// The longest name anything can have.
const NAME: usize = 80;

#[derive(Clone, Copy, PartialEq)]
pub enum Menu {
    Folder(Id),
    Tab(Id),
    Add,
    Settings,
}

/// What is being given another name.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Named {
    Folder(Id),
    Tab(Id),
}

pub struct Renaming {
    pub what: Named,
    pub field: Entity<Field>,
    before: String,
    _typed: Subscription,
}

/// A tab on its way to another place.
#[derive(Clone)]
struct DraggedTab {
    id: Id,
    name: SharedString,
}

/// A folder on its way to another place.
#[derive(Clone)]
struct DraggedFolder {
    id: Id,
    name: SharedString,
}

/// Before which of a folder's rows a dragged tab lands, for how far down it is held.
fn landing(below_heading: f32, rows: usize) -> usize {
    ((below_heading / f32::from(px(ROW + GAP))).max(0.0) as usize).min(rows)
}

/// The same without the dragged tab, which is how the daemon counts. `own` is the row it comes from,
/// if that is in the same folder.
fn without_own(at: usize, own: Option<usize>) -> usize {
    if own.is_some_and(|own| own < at) { at - 1 } else { at }
}

impl Board {
    pub(crate) fn folder_tint(&self, folder: &Folder) -> Option<Hsla> {
        self.look.folder(folder.color).filter(|_| self.config.folder_colors)
    }

    pub(crate) fn panel(&self, _: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = &self.look;
        let sections = status::sections(&self.model, self.time());
        let empty = self.model.folders.is_empty() && self.model.loose.is_empty();
        div()
            .relative()
            .flex_none()
            .w(px(WIDTH))
            .my(px(8.0))
            .ml(px(8.0))
            .flex()
            .flex_col()
            .rounded(px(16.0))
            .bg(look.panel)
            .border_1()
            .border_color(look.line)
            // Room for the buttons that a Mac draws over the window.
            .child(div().flex_none().h(px(if cfg!(target_os = "macos") { 38.0 } else { 10.0 })).window_control_area(WindowControlArea::Drag))
            .child(
                div()
                    .id("folders")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(8.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .map(|list| match empty {
                        true => list.child(self.first_start(cx)),
                        false => list.children(sections.into_iter().map(|section| self.section(section, cx))),
                    }),
            )
            .children(self.waiting(cx))
            .child(self.foot(empty, cx))
    }

    /// Offered while there is nothing at all.
    fn first_start(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = &self.look;
        let choice = |id: &'static str, symbol: Svg, label: &'static str, help: &'static str| {
            div()
                .id(id)
                .role(Role::Button)
                .named(label)
                .w_full()
                .px(px(11.0))
                .py(px(10.0))
                .rounded(px(11.0))
                .bg(look.hover)
                .hover(|style| style.bg(look.selected))
                .flex()
                .gap(px(11.0))
                .child(div().pt(px(1.0)).child(symbol))
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
                        .child(div().text_size(px(12.0)).line_height(px(17.0)).text_color(look.soft_text).child(help)),
                )
        };
        let blue = look.folder(FolderColor::Blue).filter(|_| self.config.folder_colors).unwrap_or(look.soft_text);
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(div().px(px(8.0)).py(px(4.0)).text_color(look.soft_text).child("Where should your first terminal go?"))
            .child(
                choice(
                    "first-project",
                    icon("project", 17.0, blue),
                    "Open a project",
                    "Pick a folder on your computer. Its terminals stay together in a folder here.",
                )
                .on_click(cx.listener(|board, _, window, cx| board.open_project(window, cx))),
            )
            .child(
                choice(
                    "first-terminal",
                    icon("terminal", 17.0, look.soft_text),
                    "Just a terminal",
                    "Starts in your home folder and sits outside any folder.",
                )
                .on_click(cx.listener(|board, _, _, _| board.new_terminal_outside())),
            )
    }

    fn section(&self, section: Section, cx: &mut Context<Self>) -> impl IntoElement {
        let look = &self.look;
        let folder = section.folder;
        let place = folder.map(|folder| folder.id);
        let tint = folder.and_then(|folder| self.folder_tint(folder));
        let closed = folder.is_some_and(|folder| folder.collapsed);
        let landing_at = self.landing.filter(|(over, _)| *over == place).map(|(_, at)| at);
        let count = if closed { 0 } else { section.rows.len() };
        let heading = f32::from(px(ROW));

        let mut rows: Vec<AnyElement> = match closed {
            true => vec![],
            false => section.rows.iter().map(|row| self.row(row, tint, cx).into_any_element()).collect(),
        };
        if rows.is_empty() && !closed {
            let nothing = div().h(px(ROW)).px(px(8.0)).flex().items_center().text_size(px(12.0)).text_color(look.faint_text);
            rows.push(nothing.child("No terminals").into_any_element());
        }
        if let Some(at) = landing_at.filter(|_| !closed) {
            let slot = div().h(px(ROW)).rounded(px(7.0)).border_1().border_dashed().border_color(tint.unwrap_or(look.soft_text));
            rows.insert(at.min(rows.len()), slot.into_any_element());
        }
        let list = div().flex().flex_col().gap(px(GAP)).children(rows);

        let tabs: Vec<Id> = section.rows.iter().map(|row| row.tab).collect();
        let own = move |tab: Id| tabs.iter().position(|other| *other == tab);
        div()
            .id(("section", place.unwrap_or(0) as usize))
            .rounded(px(9.0))
            .when(landing_at.is_some(), |section| section.bg(tint.unwrap_or(look.text).opacity(0.10)))
            .on_drag_move(cx.listener(move |board, held: &DragMoveEvent<DraggedTab>, _, cx| {
                let inside = held.bounds.contains(&held.event.position);
                let below = f32::from(held.event.position.y - held.bounds.top()) - heading;
                let landing = inside.then(|| (place, landing(below, count)));
                if inside && board.landing != landing || !inside && board.landing.is_some_and(|(over, _)| over == place) {
                    board.landing = landing;
                    cx.notify();
                }
            }))
            .on_drop(cx.listener(move |board, tab: &DraggedTab, _, cx| {
                let index = board.landing.take().filter(|_| !closed).map_or(usize::MAX, |(_, at)| without_own(at, own(tab.id)));
                board.model.move_tab(tab.id, place, index);
                board.send(Request::MoveTab { tab: tab.id, folder: place, index });
                cx.notify();
            }))
            .map(|section_el| match folder {
                Some(folder) => section_el
                    .child(self.heading(folder, &section.rows, tint, cx))
                    .when(!closed || landing_at.is_some(), |el| {
                        el.child(div().ml(px(28.0)).pl(px(8.0)).border_l_2().border_color(tint.unwrap_or(look.strong_line).opacity(0.65)).child(list))
                    }),
                None => section_el
                    .border_t_1()
                    .border_color(look.line)
                    .rounded_none()
                    .child(
                        div()
                            .h(px(ROW))
                            .pl(px(7.0))
                            .pr(px(2.0))
                            .flex()
                            .items_center()
                            .child(div().flex_1().text_size(px(11.5)).font_weight(FontWeight::SEMIBOLD).text_color(look.faint_text).child("Not in a folder"))
                            .child(self.plus("plus-outside", "New terminal outside any folder".into()).on_click(cx.listener(|board, _, _, cx| {
                                board.new_terminal_outside();
                                cx.stop_propagation();
                            }))),
                    )
                    .child(list),
            })
    }

    fn heading(&self, folder: &Folder, rows: &[Row], tint: Option<Hsla>, cx: &mut Context<Self>) -> impl IntoElement {
        let look = &self.look;
        let (id, closed) = (folder.id, folder.collapsed);
        // What a closed folder hides must still be able to call for the user.
        let hidden = if closed { rows } else { &[] };
        let has = |state| hidden.iter().any(|row| row.state == state);
        let calls = [RowState::Needs, RowState::Finished, RowState::Working].into_iter().find(|state| has(*state));
        let on = hidden.iter().any(|row| Some(row.tab) == self.selected);
        let dragged = DraggedFolder { id, name: folder.name.clone().into() };
        let at = self.model.folders.iter().position(|other| other.id == id).unwrap_or_default();
        let renaming = self.renaming.as_ref().filter(|renaming| renaming.what == Named::Folder(id));
        div()
            .id(("folder", id as usize))
            .role(Role::Button)
            .named(folder.name.clone())
            .aria_expanded(!closed)
            .h(px(ROW))
            .pl(px(6.0))
            .pr(px(2.0))
            .flex()
            .items_center()
            .gap(px(7.0))
            .rounded(px(7.0))
            .hover(|style| style.bg(look.hover))
            .when(on, |heading| heading.bg(tint.map_or(look.selected, |tint| tint.opacity(look.tint))))
            .drag_over::<DraggedFolder>(|style, _, _, _| style.bg(look_over()))
            .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| Slip(dragged.name.clone())))
            .on_drop(cx.listener(move |board, dragged: &DraggedFolder, _, cx| {
                board.model.move_folder(dragged.id, at);
                board.send(Request::MoveFolder { folder: dragged.id, index: at });
                cx.notify();
            }))
            .on_click(cx.listener(move |board, event: &ClickEvent, window, cx| {
                if board.renaming.as_ref().is_some_and(|renaming| renaming.what == Named::Folder(id)) {
                    return;
                }
                let Some(folder) = board.model.folders.iter().find(|folder| folder.id == id) else { return };
                let (name, collapsed) = (folder.name.clone(), !folder.collapsed);
                if event.click_count() == 2 {
                    board.rename(Named::Folder(id), &name, window, cx);
                }
                // The second click also undoes what the first one did.
                board.model.collapse_folder(id, collapsed);
                board.send(Request::CollapseFolder { folder: id, collapsed });
                cx.notify();
            }))
            .on_mouse_down(MouseButton::Right, cx.listener(move |board, event: &MouseDownEvent, _, cx| {
                board.menu = Some((Menu::Folder(id), event.position));
                cx.notify();
            }))
            .child(icon("caret", 9.0, look.faint_text).when(closed, |caret| caret.with_transformation(Transformation::rotate(percentage(0.75)))))
            .child(icon("folder", 16.0, tint.unwrap_or(look.soft_text)))
            .child(match renaming {
                Some(renaming) => self.name_field(renaming, cx).into_any_element(),
                None => div().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(folder.name.clone()).into_any_element(),
            })
            .when(closed, |heading| heading.child(div().text_size(px(11.5)).text_color(look.faint_text).child(rows.len().to_string())))
            .child(div().flex_1())
            .children(calls.map(|state| self.mark(state)))
            .child(self.plus(("plus", id as usize), format!("New terminal in {}", folder.name).into()).on_click(cx.listener(move |board, _, _, cx| {
                board.new_terminal_in(id);
                cx.stop_propagation();
            })))
    }

    fn row(&self, row: &Row, tint: Option<Hsla>, cx: &mut Context<Self>) -> impl IntoElement {
        let look = &self.look;
        let (tab, on) = (row.tab, Some(row.tab) == self.selected);
        let fill = tint.map_or(look.selected, |tint| tint.opacity(look.tint));
        let strong = on || row.state == RowState::Needs;
        let group = SharedString::from(format!("row-{tab}"));
        let dragged = DraggedTab { id: tab, name: row.name.clone().into() };
        let renaming = self.renaming.as_ref().filter(|renaming| renaming.what == Named::Tab(tab));
        let says = std::iter::once(row.text.as_str()).chain(row.chips.iter().map(String::as_str)).filter(|text| !text.is_empty());
        let says = SharedString::from(says.collect::<Vec<_>>().join(", "));
        div()
            .id(("tab", tab as usize))
            .role(Role::Tab)
            .named(row.name.clone())
            .aria_description(says.clone())
            .aria_selected(on)
            .group(group.clone())
            .h(px(ROW))
            .px(px(8.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .rounded(px(7.0))
            .map(|line| if on { line.bg(fill) } else { line.hover(|style| style.bg(look.hover)) })
            .when(!says.is_empty(), |line| line.tooltip(hint(says)))
            .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| Slip(dragged.name.clone())))
            .on_click(cx.listener(move |board, event: &ClickEvent, window, cx| {
                if board.renaming.as_ref().is_some_and(|renaming| renaming.what == Named::Tab(tab)) {
                    return;
                }
                board.select(tab, window, cx);
                if event.click_count() == 2 {
                    board.rename_tab(tab, window, cx);
                }
            }))
            .on_mouse_down(MouseButton::Right, cx.listener(move |board, event: &MouseDownEvent, _, cx| {
                board.menu = Some((Menu::Tab(tab), event.position));
                cx.notify();
            }))
            .child(self.mark(row.state))
            .child(match renaming {
                Some(renaming) => self.name_field(renaming, cx).into_any_element(),
                None => {
                    let weight = if strong { FontWeight::SEMIBOLD } else { FontWeight::NORMAL };
                    div().flex_1().min_w_0().truncate().font_weight(weight).child(row.name.clone()).into_any_element()
                }
            })
            .when(!row.wait.is_empty(), |line| {
                let color = if row.state == RowState::Needs { look.amber } else { look.faint_text };
                let wait = div().text_size(px(11.5)).text_color(color).child(row.wait.clone());
                line.child(wait.group_hover(group.clone(), |style| style.invisible()))
            })
            .child(
                div()
                    .id(("close", tab as usize))
                    .absolute()
                    .right(px(4.0))
                    .size(px(20.0))
                    .rounded(px(5.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .invisible()
                    .group_hover(group, |style| style.visible())
                    .hover(|style| style.bg(look.selected))
                    .role(Role::Button)
                    .named(format!("Close {}", row.name))
                    .on_click(cx.listener(move |board, _, window, cx| {
                        board.close_tab(tab, window, cx);
                        cx.stop_propagation();
                    }))
                    .child(icon("x", 11.0, look.soft_text)),
            )
            .relative()
    }

    /// The sign in front of a row that says how its terminal is doing.
    fn mark(&self, state: RowState) -> impl IntoElement {
        let look = &self.look;
        let place = div().size(px(14.0)).flex_none().flex().items_center().justify_center();
        match state {
            RowState::Needs => place
                .rounded_full()
                .bg(look.amber)
                .text_color(look.on_amber)
                .text_size(px(10.5))
                .line_height(px(14.0))
                .font_weight(FontWeight::BOLD)
                .child("!"),
            RowState::Working => {
                let turned = Transformation::rotate(percentage(f32::from(self.spinner_step) / 8.0));
                place.child(icon("spinner", 12.0, look.text).with_transformation(turned))
            }
            RowState::Finished => place.child(icon("check", 12.0, look.text)),
            RowState::Idle => place.child(div().size(px(5.0)).rounded_full().bg(look.faint_text.opacity(0.7))),
        }
    }

    fn plus(&self, id: impl Into<ElementId>, does: SharedString) -> Stateful<Div> {
        let look = &self.look;
        div()
            .id(id)
            .size(px(24.0))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(7.0))
            .hover(|style| style.bg(look.selected))
            .role(Role::Button)
            .named(does.clone())
            .tooltip(hint(does))
            .child(icon("plus", 12.0, look.soft_text))
    }

    /// How many need the user. If none does, how many have finished.
    fn waiting(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let look = &self.look;
        let (state, color, text) = match status::counts(&self.model) {
            (0, 0) => return None,
            (0, finished) => (RowState::Finished, look.soft_text, format!("{finished} finished")),
            (1, _) => (RowState::Needs, look.amber, "1 needs you".to_string()),
            (needing, _) => (RowState::Needs, look.amber, format!("{needing} need you")),
        };
        Some(
            div()
                .id("waiting")
                .flex_none()
                .mx(px(8.0))
                .mb(px(6.0))
                .h(px(28.0))
                .px(px(6.0))
                .rounded(px(7.0))
                .hover(|style| style.bg(look.hover))
                .flex()
                .items_center()
                .gap(px(7.0))
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color)
                .on_click(cx.listener(|board, _, window, cx| board.jump(window, cx)))
                .child(self.mark(state))
                .child(text),
        )
    }

    fn foot(&self, empty: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let look = &self.look;
        let button = |id: &'static str| {
            div().id(id).h(px(28.0)).px(px(8.0)).rounded(px(7.0)).flex().items_center().gap(px(7.0)).hover(|style| style.bg(look.hover))
        };
        let key = |action: Action| self.keys.of(action).map(|chord| format!("  {}", chord.label(MAC))).unwrap_or_default();
        let goes = match self.current_folder() {
            Some(folder) => format!("Opens in {}{}", folder.name, key(Action::NewTab)),
            None => format!("Opens outside any folder{}", key(Action::NewTab)),
        };
        div()
            .flex_none()
            .h(px(44.0))
            .px(px(8.0))
            .flex()
            .items_center()
            .border_t_1()
            .border_color(look.line)
            // The first start has its own two buttons for these.
            .when(!empty, |foot| {
                foot.child(
                    button("new-terminal")
                        .font_weight(FontWeight::MEDIUM)
                        .role(Role::Button)
                        .named("New terminal")
                        .tooltip(hint(goes))
                        .on_click(cx.listener(|board, _, _, _| board.new_terminal_here()))
                        .child(icon("plus", 13.0, look.text))
                        .child("New terminal"),
                )
                .child(div().flex_1())
                .child(button("add-folder").role(Role::Button).named("Add folder").text_color(look.soft_text).child("Add folder").on_click(cx.listener(
                    |board, event: &ClickEvent, _, cx| {
                        board.menu = Some((Menu::Add, event.position()));
                        cx.notify();
                    },
                )))
            })
            .when(empty, |foot| foot.child(div().flex_1()))
            .child(button("settings").role(Role::Button).named("Settings").child(icon("gear", 16.0, look.soft_text)).on_click(cx.listener(
                |board, event: &ClickEvent, _, cx| {
                    board.menu = Some((Menu::Settings, event.position()));
                    cx.notify();
                },
            )))
    }

    // ---------- names ----------

    fn name_field(&self, renaming: &Renaming, _: &mut Context<Self>) -> impl IntoElement {
        let look = &self.look;
        div()
            .flex_1()
            .min_w_0()
            .h(px(22.0))
            .px(px(4.0))
            .ml(px(-5.0))
            .flex()
            .items_center()
            .rounded(px(4.0))
            .border_1()
            .border_color(look.soft_text)
            .bg(look.ground)
            .child(renaming.field.clone())
    }

    /// Lets the user type another name in place of the one that is shown.
    pub fn rename(&mut self, what: Named, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.sidebar_hidden = false;
        let field = cx.new(|cx| Field::new("Name", name, window, cx).bare());
        let typed = cx.subscribe_in(&field, window, |board, _, event, window, cx| {
            if *event != FieldEvent::Changed {
                board.finish_renaming(window, cx);
            }
        });
        field.update(cx, |field, cx| field.take_focus(window, cx));
        self.renaming = Some(Renaming { what, field, before: name.to_string(), _typed: typed });
        cx.notify();
    }

    pub fn rename_tab(&mut self, tab: Id, window: &mut Window, cx: &mut Context<Self>) {
        let closed = status::folder_of(&self.model, tab).filter(|folder| folder.collapsed).map(|folder| folder.id);
        if let Some(folder) = closed {
            self.model.collapse_folder(folder, false);
            self.send(Request::CollapseFolder { folder, collapsed: false });
        }
        let name = self.model.title(tab);
        self.rename(Named::Tab(tab), &name, window, cx);
    }

    fn finish_renaming(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(renaming) = self.renaming.take() else { return };
        let name: String = renaming.field.read(cx).text().trim().chars().take(NAME).collect();
        if renaming.field.read(cx).focus.is_focused(window) {
            self.settle_focus(window, cx);
        }
        cx.notify();
        if name == renaming.before {
            return;
        }
        match renaming.what {
            Named::Folder(_) if name.is_empty() => {}
            Named::Folder(folder) => {
                self.model.rename_folder(folder, &name);
                self.send(Request::RenameFolder { folder, name });
            }
            Named::Tab(tab) => {
                // Without a name it goes by its agent's session again.
                self.model.rename_tab(tab, &name);
                self.send(Request::RenameTab { tab, name });
            }
        }
    }

    /// Makes a folder and lets the user type its name. `tab` goes into it.
    pub fn new_folder(&mut self, tab: Option<Id>) {
        self.request(Request::NewFolder { name: "New folder".to_string() }, move |board, answer, window, cx| match answer {
            Ok(made) => {
                let Some(folder) = made["folder"].as_u64().map(|id| id as Id) else { return };
                if let Some(tab) = tab {
                    board.send(Request::MoveTab { tab, folder: Some(folder), index: 0 });
                }
                board.rename(Named::Folder(folder), "New folder", window, cx);
            }
            Err(why) => board.tell(why, cx),
        });
    }

    // ---------- menus ----------

    pub(crate) fn open_menu(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let look = &self.look;
        let (menu, at) = self.menu?;
        let items: Vec<AnyElement> = match menu {
            Menu::Folder(id) => {
                let folder = self.model.folders.iter().find(|folder| folder.id == id)?;
                let (name, empty) = (folder.name.clone(), folder.tabs.is_empty());
                let mut items = vec![
                    self.item("here", "New terminal here", cx, move |board, _, _| board.new_terminal_in(id)),
                    self.item("rename", "Rename", cx, move |board, window, cx| board.rename(Named::Folder(id), &name, window, cx)),
                ];
                if let Some(repo) = self.repo_for(id) {
                    items.push(self.item("new-worktree", "New worktree…", cx, move |board, window, cx| board.new_worktree(repo, window, cx)));
                    items.push(self.item("open-worktree", "Open worktree…", cx, move |board, _, _| board.open_worktree(repo)));
                }
                items.extend([self.rule(), self.swatches(folder, cx), self.rule()]);
                let remove = if empty { "Remove folder" } else { "Remove folder, keep terminals" };
                items.push(self.item("remove", remove, cx, move |board, _, _| board.send(Request::DeleteFolder { folder: id })));
                if !empty {
                    items.push(self.item("close-all", "Close its terminals…", cx, move |board, window, cx| board.close_folder(id, window, cx)));
                }
                items
            }
            Menu::Tab(tab) => {
                let (workspace, found) = status::place(&self.model, tab)?;
                let inside = status::folder_of(&self.model, tab).map(|folder| folder.id);
                let mut items = vec![self.item("rename", "Rename", cx, move |board, window, cx| board.rename_tab(tab, window, cx))];
                if !found.name.is_empty() {
                    let forget = move |board: &mut Board, _: &mut Window, _: &mut Context<Board>| board.send(Request::RenameTab { tab, name: String::new() });
                    items.push(self.item("unname", "Name it after its session", cx, forget));
                }
                items.push(self.rule());
                for folder in self.model.folders.iter().filter(|folder| Some(folder.id) != inside) {
                    let (id, index) = (folder.id, folder.tabs.len());
                    items.push(self.item(("move-to", id as usize), format!("Move to {}", folder.name), cx, move |board, _, _| {
                        board.send(Request::MoveTab { tab, folder: Some(id), index });
                    }));
                }
                items.push(self.item("move-to-new", "Move to a new folder", cx, move |board, _, _| board.new_folder(Some(tab))));
                if inside.is_some() {
                    items.push(self.item("out", "Move out of folder", cx, move |board, _, _| {
                        board.send(Request::MoveTab { tab, folder: None, index: usize::MAX });
                    }));
                }
                items.push(self.rule());
                if workspace.is_worktree {
                    let id = workspace.id;
                    items.push(self.item("remove-worktree", "Remove worktree…", cx, move |board, window, cx| board.remove_worktree(id, window, cx)));
                }
                items.push(self.item("close", "Close", cx, move |board, window, cx| board.close_tab(tab, window, cx)));
                items
            }
            Menu::Add => vec![
                self.explained("new-folder", "folder", "New folder", "An empty folder to sort terminals into", cx, |board, _, _| board.new_folder(None)),
                self.explained("open-project", "project", "Open project", "Pick a folder on your computer to work in", cx, Board::open_project),
            ],
            Menu::Settings => {
                use muxboard_core::config::Theme;
                let theme = |id: &'static str, label: &'static str, theme: Theme, cx: &mut Context<Self>| {
                    self.choice(id, label, self.config.theme == theme, cx, move |board, window, cx| board.change_setting("theme", json!(theme), window, cx))
                };
                let colored = self.config.folder_colors;
                let key = self.keys.of(Action::Settings).map(|chord| key_cap(chord.label(MAC), look));
                let all = self.line("all-settings", cx, |board, window, cx| board.show_settings(window, cx));
                vec![
                    theme("dark", "Dark", Theme::Dark, cx),
                    theme("light", "Light", Theme::Light, cx),
                    theme("system", "Same as the system", Theme::System, cx),
                    self.rule(),
                    self.choice("colors", "Folder colors", colored, cx, move |board, window, cx| {
                        board.change_setting("folder_colors", json!(!colored), window, cx);
                    }),
                    self.rule(),
                    all.named("All settings…").h(px(ROW)).items_center().gap(px(8.0)).pl(px(29.0)).child(div().flex_1().child("All settings…")).children(key).into_any_element(),
                ]
            }
        };
        let width = if menu == Menu::Add { px(286.0) } else { px(240.0) };
        let low = matches!(menu, Menu::Add | Menu::Settings);
        let sheet = sheet(look)
            .id("menu")
            .role(Role::Menu)
            .occlude()
            .w(width)
            .max_h(px(520.0))
            .overflow_y_scroll()
            .p(px(6.0))
            .rounded(px(13.0))
            .flex()
            .flex_col()
            .on_mouse_down_out(cx.listener(|board, _, _, cx| {
                board.menu = None;
                cx.notify();
            }))
            .children(items);
        let anchor = if low { Anchor::BottomLeft } else { Anchor::TopLeft };
        Some(deferred(anchored().position(at).anchor(anchor).snap_to_window_with_margin(px(8.0)).child(sheet)).priority(1))
    }

    fn rule(&self) -> AnyElement {
        div().flex_none().h(px(1.0)).mx(px(9.0)).my(px(5.0)).bg(self.look.line).into_any_element()
    }

    /// A line of a menu, which closes when it is chosen.
    fn line(&self, id: impl Into<ElementId>, cx: &mut Context<Self>, act: impl Fn(&mut Board, &mut Window, &mut Context<Board>) + 'static) -> Stateful<Div> {
        let hover = self.look.selected;
        let line = div().id(id).role(Role::MenuItem).flex_none().px(px(9.0)).rounded(px(7.0)).flex().hover(move |style| style.bg(hover));
        line.on_click(cx.listener(move |board, _, window, cx| {
            board.menu = None;
            act(board, window, cx);
            cx.notify();
        }))
    }

    fn item(
        &self, id: impl Into<ElementId>, label: impl Into<SharedString>, cx: &mut Context<Self>,
        act: impl Fn(&mut Board, &mut Window, &mut Context<Board>) + 'static,
    ) -> AnyElement {
        let label = label.into();
        self.line(id, cx, act).named(label.clone()).h(px(ROW)).items_center().child(div().min_w_0().truncate().child(label)).into_any_element()
    }

    fn choice(
        &self, id: &'static str, label: &'static str, on: bool, cx: &mut Context<Self>,
        act: impl Fn(&mut Board, &mut Window, &mut Context<Board>) + 'static,
    ) -> AnyElement {
        let check = div().size(px(12.0)).children(on.then(|| icon("check", 12.0, self.look.text)));
        self.line(id, cx, act).named(label).h(px(ROW)).items_center().gap(px(8.0)).child(check).child(label).into_any_element()
    }

    fn explained(
        &self, id: &'static str, symbol: &'static str, label: &'static str, help: &'static str, cx: &mut Context<Self>,
        act: impl Fn(&mut Board, &mut Window, &mut Context<Board>) + 'static,
    ) -> AnyElement {
        let look = &self.look;
        self.line(id, cx, act)
            .named(label)
            .py(px(7.0))
            .gap(px(10.0))
            .child(div().pt(px(1.0)).child(icon(symbol, 16.0, look.soft_text)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(div().font_weight(FontWeight::MEDIUM).child(label))
                    .child(div().text_size(px(11.5)).line_height(px(16.0)).text_color(look.soft_text).child(help)),
            )
            .into_any_element()
    }

    /// The colors a folder can have, and none.
    fn swatches(&self, folder: &Folder, cx: &mut Context<Self>) -> AnyElement {
        let look = &self.look;
        let id = folder.id;
        let current = folder.color;
        let choices = FolderColor::CHOICES.into_iter().chain([FolderColor::None]).enumerate();
        let swatches = choices.map(|(at, color)| {
            div()
                .id(("color", at))
                .size(px(24.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .border_2()
                .border_color(if color == current { look.text } else { look.raised })
                .on_click(cx.listener(move |board, _, _, cx| {
                    board.model.color_folder(id, color);
                    board.send(Request::ColorFolder { folder: id, color });
                    cx.notify();
                }))
                .child(match look.folder(color) {
                    Some(fill) => div().size(px(16.0)).rounded_full().bg(fill),
                    None => div().size(px(16.0)).rounded_full().border_1().border_color(look.faint_text).flex().items_center().justify_center().child(icon("x", 8.0, look.faint_text)),
                })
        });
        div()
            .px(px(9.0))
            .py(px(3.0))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(div().text_size(px(11.5)).text_color(look.soft_text).child("Color"))
            .child(div().ml(px(-3.0)).flex().gap(px(5.0)).children(swatches))
            .into_any_element()
    }
}

/// Behind the folder that another one would be put in front of.
fn look_over() -> Hsla {
    rgba(0x8080804d).into()
}

#[cfg(test)]
mod tests {
    use super::{landing, without_own};

    #[test]
    fn a_dragged_tab_lands_on_the_row_it_is_held_over() {
        assert_eq!([-20.0, 0.0, 28.0, 30.0, 500.0].map(|y| landing(y, 3)), [0, 0, 0, 1, 3]);
        assert_eq!([0, 1, 2, 3].map(|at| without_own(at, Some(1))), [0, 1, 1, 2]);
        assert_eq!(landing(40.0, 0), 0);
    }
}

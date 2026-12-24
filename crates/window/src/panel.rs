//! The panel at the left: an outline of the folders with their terminals, then those in no folder.

use crate::board::Board;
use crate::look::Look;
use anyhow::Result;
use gpui::{prelude::*, *};
use muxboard_core::model::{Folder, FolderColor, Id};
use muxboard_core::protocol::Request;
use muxboard_core::status::{self, Row, RowState, Section};
use serde_json::json;

const WIDTH: Pixels = px(296.0);
const ROW: Pixels = px(28.0);
const GAP: Pixels = px(1.0);
/// The longest name anything can have.
const NAME: usize = 80;

pub struct Icons;

macro_rules! icons {
    ($($name:literal)*) => { &[$(($name, include_bytes!(concat!("../icons/", $name, ".svg")).as_slice())),*] };
}
const ICONS: &[(&str, &[u8])] = icons!("caret" "check" "folder" "gear" "plus" "project" "spinner" "terminal" "x");

impl AssetSource for Icons {
    fn load(&self, path: &str) -> Result<Option<std::borrow::Cow<'static, [u8]>>> {
        Ok(ICONS.iter().find(|(name, _)| *name == path).map(|(_, svg)| (*svg).into()))
    }

    fn list(&self, _: &str) -> Result<Vec<SharedString>> {
        Ok(ICONS.iter().map(|(name, _)| (*name).into()).collect())
    }
}

pub(crate) fn icon(name: &'static str, size: f32, color: Hsla) -> Svg {
    svg().path(name).size(px(size)).flex_none().text_color(color)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Menu {
    Folder(Id),
    Tab(Id),
    Add,
    Settings,
}

/// A name that is being typed. It has no selection and no cursor to move yet.
pub struct Renaming {
    folder: Option<Id>,
    tab: Option<Id>,
    text: String,
    /// Nothing was typed yet, so the first letter replaces the name.
    whole: bool,
}

impl Renaming {
    pub(crate) fn folder(id: Id, name: &str) -> Renaming {
        Renaming { folder: Some(id), tab: None, text: name.to_string(), whole: true }
    }

    fn tab(id: Id, name: &str) -> Renaming {
        Renaming { folder: None, tab: Some(id), text: name.to_string(), whole: true }
    }

    fn press(&mut self, key: &str, text: Option<&str>) {
        if key == "backspace" {
            if self.whole {
                self.text.clear();
            }
            self.text.pop();
        } else if let Some(typed) = text.filter(|text| !text.chars().any(char::is_control)) {
            if self.whole {
                self.text.clear();
            }
            self.text.extend(typed.chars().take(NAME.saturating_sub(self.text.chars().count())));
        } else {
            return;
        }
        self.whole = false;
    }
}

/// A tab on its way to another place.
#[derive(Clone)]
struct DraggedTab {
    id: Id,
    name: SharedString,
    look: Look,
}

/// A folder on its way to another place.
#[derive(Clone)]
struct DraggedFolder {
    id: Id,
    name: SharedString,
    look: Look,
}

/// A small sheet with a line of text: what is dragged, or what a button does.
struct Slip {
    text: SharedString,
    look: Look,
}

impl Render for Slip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let look = &self.look;
        sheet(look).px(px(9.0)).py(px(4.0)).rounded(px(7.0)).font_family(".SystemUIFont").text_size(px(12.0)).child(self.text.clone())
    }
}

fn sheet(look: &Look) -> Div {
    div().bg(look.raised).text_color(look.text).border_1().border_color(look.strong_line).shadow_lg()
}

/// Before which of a folder's rows a dragged tab lands, for how far down it is held. `own` is the
/// row it comes from, if that is in the same folder: the daemon counts without it.
fn landing(below_heading: f32, rows: usize, own: Option<usize>) -> usize {
    let at = ((below_heading / f32::from(ROW + GAP)).max(0.0) as usize).min(rows);
    if own.is_some_and(|own| own < at) { at - 1 } else { at }
}

impl Board {
    pub(crate) fn folder_tint(&self, folder: &Folder) -> Option<Hsla> {
        self.look.folder(folder.color).filter(|_| self.config.folder_colors)
    }

    pub(crate) fn panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = &self.look;
        let sections = status::sections(&self.model, self.time());
        let empty = self.model.folders.is_empty() && self.model.loose.is_empty();
        div()
            .relative()
            .flex_none()
            .w(WIDTH)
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
                .on_click(cx.listener(|board, _, _, cx| board.open_project(cx))),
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
        let heading = f32::from(ROW);

        let mut rows: Vec<AnyElement> = match closed {
            true => vec![],
            false => section.rows.iter().map(|row| self.row(row, tint, cx).into_any_element()).collect(),
        };
        if rows.is_empty() && !closed {
            let nothing = div().h(ROW).px(px(8.0)).flex().items_center().text_size(px(12.0)).text_color(look.faint_text);
            rows.push(nothing.child("No terminals").into_any_element());
        }
        if let Some(at) = landing_at.filter(|_| !closed) {
            let slot = div().h(ROW).rounded(px(7.0)).border_1().border_dashed().border_color(tint.unwrap_or(look.soft_text));
            rows.insert(at.min(rows.len()), slot.into_any_element());
        }
        let list = div().flex().flex_col().gap(GAP).children(rows);

        let tabs: Vec<Id> = section.rows.iter().map(|row| row.tab).collect();
        let own = move |tab: Id| tabs.iter().position(|other| *other == tab);
        div()
            .id(("section", place.unwrap_or(0) as usize))
            .rounded(px(9.0))
            .when(landing_at.is_some(), |section| section.bg(tint.unwrap_or(look.text).opacity(0.10)))
            .on_drag_move(cx.listener(move |board, held: &DragMoveEvent<DraggedTab>, _, cx| {
                let inside = held.bounds.contains(&held.event.position);
                let below = f32::from(held.event.position.y - held.bounds.top()) - heading;
                let landing = inside.then(|| (place, landing(below, count, own(held.drag(cx).id))));
                if inside && board.landing != landing || !inside && board.landing.is_some_and(|(over, _)| over == place) {
                    board.landing = landing;
                    cx.notify();
                }
            }))
            .on_drop(cx.listener(move |board, tab: &DraggedTab, _, cx| {
                let index = board.landing.take().filter(|_| !closed).map_or(usize::MAX, |(_, at)| at);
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
                            .h(ROW)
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
        let dragged = DraggedFolder { id, name: folder.name.clone().into(), look: look.clone() };
        let at = self.model.folders.iter().position(|other| other.id == id).unwrap_or_default();
        let renaming = self.renaming.as_ref().filter(|name| name.folder == Some(id));
        div()
            .id(("folder", id as usize))
            .h(ROW)
            .pl(px(6.0))
            .pr(px(2.0))
            .flex()
            .items_center()
            .gap(px(7.0))
            .rounded(px(7.0))
            .hover(|style| style.bg(look.hover))
            .when(on, |heading| heading.bg(tint.map_or(look.selected, |tint| tint.opacity(look.tint))))
            .drag_over::<DraggedFolder>(|style, _, _, _| style.bg(look_over()))
            .on_drag(dragged, |dragged, _, _, cx| {
                cx.new(|_| Slip { text: dragged.name.clone(), look: dragged.look.clone() })
            })
            .on_drop(cx.listener(move |board, dragged: &DraggedFolder, _, cx| {
                board.model.move_folder(dragged.id, at);
                board.send(Request::MoveFolder { folder: dragged.id, index: at });
                cx.notify();
            }))
            .on_click(cx.listener(move |board, event: &ClickEvent, _, cx| {
                let Some(folder) = board.model.folders.iter().find(|folder| folder.id == id) else { return };
                let (name, collapsed) = (folder.name.clone(), !folder.collapsed);
                if event.click_count() == 2 {
                    board.renaming = Some(Renaming::folder(id, &name));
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
                Some(renaming) => self.name_field(renaming).into_any_element(),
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
        let dragged = DraggedTab { id: tab, name: row.name.clone().into(), look: look.clone() };
        let renaming = self.renaming.as_ref().filter(|name| name.tab == Some(tab));
        let says = std::iter::once(row.text.as_str()).chain(row.chips.iter().map(String::as_str)).filter(|text| !text.is_empty());
        let says = SharedString::from(says.collect::<Vec<_>>().join(", "));
        let name = row.name.clone();
        div()
            .id(("tab", tab as usize))
            .group(group.clone())
            .h(ROW)
            .px(px(8.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .rounded(px(7.0))
            .map(|line| if on { line.bg(fill) } else { line.hover(|style| style.bg(look.hover)) })
            .when(!says.is_empty(), |line| line.tooltip(hint(says, look)))
            .on_drag(dragged, |dragged, _, _, cx| {
                cx.new(|_| Slip { text: dragged.name.clone(), look: dragged.look.clone() })
            })
            .on_click(cx.listener(move |board, event: &ClickEvent, window, cx| {
                if event.click_count() == 2 {
                    board.renaming = Some(Renaming::tab(tab, &board.model.title(tab)));
                }
                board.select(tab, window, cx);
            }))
            .on_mouse_down(MouseButton::Right, cx.listener(move |board, event: &MouseDownEvent, _, cx| {
                board.menu = Some((Menu::Tab(tab), event.position));
                cx.notify();
            }))
            .child(self.mark(row.state))
            .child(match renaming {
                Some(renaming) => self.name_field(renaming).into_any_element(),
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
                    .on_click(cx.listener(move |board, _, window, cx| {
                        board.close(&name, &[tab], Request::CloseTab { tab }, window, cx);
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
            .tooltip(hint(does, look))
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
        let goes = match self.current_folder() {
            Some(folder) => format!("Opens in {}", folder.name),
            None => "Opens outside any folder".to_string(),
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
                        .tooltip(hint(goes.into(), look))
                        .on_click(cx.listener(|board, _, _, _| board.new_terminal_here()))
                        .child(icon("plus", 13.0, look.text))
                        .child("New terminal"),
                )
                .child(div().flex_1())
                .child(button("add-folder").text_color(look.soft_text).child("Add folder").on_click(cx.listener(
                    |board, event: &ClickEvent, _, cx| {
                        board.menu = Some((Menu::Add, event.position()));
                        cx.notify();
                    },
                )))
            })
            .when(empty, |foot| foot.child(div().flex_1()))
            .child(button("settings").child(icon("gear", 16.0, look.soft_text)).on_click(cx.listener(|board, event: &ClickEvent, _, cx| {
                board.menu = Some((Menu::Settings, event.position()));
                cx.notify();
            })))
    }

    // ---------- names ----------

    fn name_field(&self, renaming: &Renaming) -> impl IntoElement {
        let look = &self.look;
        div()
            .flex_1()
            .min_w_0()
            .h(px(20.0))
            .px(px(4.0))
            .ml(px(-5.0))
            .flex()
            .items_center()
            .rounded(px(4.0))
            .border_1()
            .border_color(look.soft_text)
            .bg(look.ground)
            .overflow_hidden()
            .child(div().when(renaming.whole, |name| name.bg(look.selected)).child(renaming.text.clone()))
            .child(div().w(px(1.0)).h(px(13.0)).bg(look.text))
    }

    pub(crate) fn rename_key(&mut self, stroke: &Keystroke, cx: &mut Context<Self>) {
        cx.notify();
        match stroke.key.as_str() {
            "escape" => self.renaming = None,
            "enter" => self.finish_renaming(),
            key => {
                if let Some(renaming) = &mut self.renaming {
                    renaming.press(key, stroke.key_char.as_deref().filter(|_| !stroke.modifiers.control || stroke.modifiers.alt));
                }
            }
        }
    }

    fn finish_renaming(&mut self) {
        let Some(Renaming { folder, tab, text, whole }) = self.renaming.take() else { return };
        let name = text.trim().to_string();
        if whole {
            return; // It is the name it had.
        }
        if let Some(folder) = folder.filter(|_| !name.is_empty()) {
            self.model.rename_folder(folder, &name);
            self.send(Request::RenameFolder { folder, name });
        } else if let Some(tab) = tab {
            // Without a name it goes by its agent's session again.
            self.model.rename_tab(tab, &name);
            self.send(Request::RenameTab { tab, name });
        }
    }

    // ---------- menus ----------

    pub(crate) fn open_menu(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let look = &self.look;
        let (menu, at) = self.menu?;
        let items: Vec<AnyElement> = match menu {
            Menu::Folder(id) => {
                let folder = self.model.folders.iter().find(|folder| folder.id == id)?;
                let (name, tabs) = (folder.name.clone(), folder.tabs.clone());
                let closing = name.clone();
                let mut items = vec![
                    self.item("here", "New terminal here", cx, move |board, _, _| board.new_terminal_in(id)),
                    self.item("rename", "Rename", cx, move |board, _, _| board.renaming = Some(Renaming::folder(id, &name))),
                    self.rule(),
                    self.swatches(folder, cx),
                    self.rule(),
                    self.item("remove", "Remove folder, keep terminals", cx, move |board, _, _| board.send(Request::DeleteFolder { folder: id })),
                ];
                if !tabs.is_empty() {
                    items.push(self.item("close-all", "Close its terminals", cx, move |board, window, cx| {
                        board.close(&format!("the terminals in {closing}"), &tabs, Request::CloseFolder { folder: id }, window, cx);
                    }));
                }
                items
            }
            Menu::Tab(tab) => {
                let (name, closing) = (self.model.title(tab), self.model.title(tab));
                let mut items = vec![
                    self.item("rename", "Rename", cx, move |board, _, _| board.renaming = Some(Renaming::tab(tab, &name))),
                    self.item("close", "Close", cx, move |board, window, cx| {
                        board.close(&closing, &[tab], Request::CloseTab { tab }, window, cx);
                    }),
                ];
                if status::folder_of(&self.model, tab).is_some() {
                    items.insert(1, self.item("out", "Move out of folder", cx, move |board, _, _| {
                        board.send(Request::MoveTab { tab, folder: None, index: usize::MAX });
                    }));
                }
                items
            }
            Menu::Add => vec![
                self.explained("new-folder", "folder", "New folder", "An empty folder to sort terminals into", cx, |board, _| board.new_folder()),
                self.explained("open-project", "project", "Open project", "Pick a folder on your computer to work in", cx, Board::open_project),
            ],
            Menu::Settings => {
                use muxboard_core::config::Theme;
                let theme = |id: &'static str, label: &'static str, name: &'static str, theme: Theme, cx: &mut Context<Self>| {
                    self.choice(id, label, self.config.theme == theme, cx, move |board| board.dark_or_light(name))
                };
                let colored = self.config.folder_colors;
                vec![
                    theme("dark", "Dark", "dark", Theme::Dark, cx),
                    theme("light", "Light", "light", Theme::Light, cx),
                    theme("system", "Same as the system", "system", Theme::System, cx),
                    self.rule(),
                    self.choice("colors", "Folder colors", colored, cx, move |board| board.change_setting("folder_colors", json!(!colored))),
                ]
            }
        };
        let width = if menu == Menu::Add { px(286.0) } else { px(222.0) };
        let low = matches!(menu, Menu::Add | Menu::Settings);
        let sheet = sheet(look)
            .id("menu")
            .occlude()
            .w(width)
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
        div().h(px(1.0)).mx(px(9.0)).my(px(5.0)).bg(self.look.line).into_any_element()
    }

    /// A line of a menu, which closes when it is chosen.
    fn line(&self, id: &'static str, cx: &mut Context<Self>, act: impl Fn(&mut Board, &mut Window, &mut Context<Board>) + 'static) -> Stateful<Div> {
        let hover = self.look.selected;
        div().id(id).px(px(9.0)).rounded(px(7.0)).flex().hover(move |style| style.bg(hover)).on_click(cx.listener(move |board, _, window, cx| {
            board.menu = None;
            act(board, window, cx);
            cx.notify();
        }))
    }

    fn item(&self, id: &'static str, label: &'static str, cx: &mut Context<Self>, act: impl Fn(&mut Board, &mut Window, &mut Context<Board>) + 'static) -> AnyElement {
        self.line(id, cx, act).h(ROW).items_center().child(label).into_any_element()
    }

    fn choice(&self, id: &'static str, label: &'static str, on: bool, cx: &mut Context<Self>, act: impl Fn(&mut Board) + 'static) -> AnyElement {
        let check = div().size(px(12.0)).children(on.then(|| icon("check", 12.0, self.look.text)));
        self.line(id, cx, move |board, _, _| act(board)).h(ROW).items_center().gap(px(8.0)).child(check).child(label).into_any_element()
    }

    fn explained(&self, id: &'static str, symbol: &'static str, label: &'static str, help: &'static str, cx: &mut Context<Self>, act: impl Fn(&mut Board, &mut Context<Board>) + 'static) -> AnyElement {
        let look = &self.look;
        self.line(id, cx, move |board, _, cx| act(board, cx))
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

/// Says what something does while the pointer rests on it.
fn hint(text: SharedString, look: &Look) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let look = look.clone();
    move |_, cx| cx.new(|_| Slip { text: text.clone(), look: look.clone() }).into()
}

#[cfg(test)]
mod tests {
    use super::{landing, Renaming, NAME};

    #[test]
    fn a_dragged_tab_lands_on_the_row_it_is_held_over() {
        assert_eq!([-20.0, 0.0, 28.0, 30.0, 500.0].map(|y| landing(y, 3, None)), [0, 0, 0, 1, 3]);
        assert_eq!([0.0, 30.0, 60.0, 500.0].map(|y| landing(y, 3, Some(1))), [0, 1, 1, 2], "counted without itself");
        assert_eq!(landing(40.0, 0, None), 0);
    }

    #[test]
    fn typing_replaces_a_name_and_then_adds_to_it() {
        let mut name = Renaming::folder(1, "old");
        for key in ["n", "e", "x"] {
            name.press(key, Some(key));
        }
        name.press("backspace", None);
        name.press("shift", None);
        name.press("w", Some("w"));
        assert_eq!(name.text, "new");
        let mut name = Renaming::folder(1, "old");
        name.press("backspace", None);
        assert_eq!(name.text, "");
        name.press("a", Some(&"a".repeat(200)));
        assert_eq!(name.text.len(), NAME);
    }
}

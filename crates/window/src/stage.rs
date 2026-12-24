//! The terminals of the tab on screen, under a line that says which one it is.

use crate::board::{Board, MAC};
use crate::pointer::Dragging;
use crate::ui::{button, icon, key_cap, px, sheet, sign, Named};
use gpui::{prelude::*, *};
use muxboard_core::keymap::Action;
use muxboard_core::layout::{places, Rect, Split};
use muxboard_core::model::{Dir, Id, NeedKind, PaneState};
use muxboard_core::status;

/// How wide the part of a line between two panes is that can be taken hold of.
const GRIP: f32 = 7.0;

impl Board {
    pub(crate) fn stage(&self, lost: bool, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = &self.look;
        let tab = self.selected.and_then(|tab| status::place(&self.model, tab));
        let mut inside: Vec<AnyElement> = vec![];
        if let Some((_, tab)) = tab {
            let (panes, splits) = places(&tab.layout);
            let several = panes.len() > 1;
            inside.extend(panes.into_iter().map(|(pane, area)| self.pane(pane, area, several, cx).into_any_element()));
            inside.extend(splits.into_iter().enumerate().map(|(at, split)| self.divider(at, tab.id, split, cx).into_any_element()));
        } else {
            inside.push(self.nothing_open(cx).into_any_element());
        }
        let board = cx.entity();
        let watch = canvas(
            |_, _, _| (),
            // Here and not on an element, to go on when a drag leaves the window.
            move |area, (), window, cx| {
                board.update(cx, |board, _| board.stage = area);
                let (moved, released) = (board.clone(), board);
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase.bubble() {
                        moved.update(cx, |board, cx| board.moved(event, window, cx));
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase.bubble() {
                        released.update(cx, |board, cx| board.released(event, window, cx));
                    }
                });
            },
        );
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(self.header(window, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .child(watch.absolute().size_full())
                    .children(inside)
                    .when(lost, |stage| stage.child(div().absolute().size_full().occlude().bg(look.ground.opacity(0.5)))),
            )
    }

    fn header(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = &self.look;
        let folder = self.current_folder();
        let place = self.selected.and_then(|tab| status::place(&self.model, tab));
        let title = self.selected.map(|tab| self.model.title(tab)).unwrap_or_default();
        // With several panes each says for itself where it is.
        let alone = place.filter(|(_, tab)| tab.layout.panes().len() == 1).map(|(_, tab)| tab.focused_pane);
        let at = alone.and_then(|pane| self.model.panes.get(&pane)).map(|pane| status::display_path(&pane.cwd, &self.home));
        let note = alone.and_then(|pane| self.need_note(pane));
        // Room for the buttons that a Mac draws over the window.
        let start = if MAC && self.sidebar_hidden { 84.0 } else { 20.0 };
        div()
            .h(px(48.0))
            .flex_none()
            .flex()
            .items_center()
            .child(
                div()
                    .id("title")
                    .window_control_area(WindowControlArea::Drag)
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .pl(px(start))
                    .pr(px(12.0))
                    .flex()
                    .items_center()
                    .gap(px(7.0))
                    .text_size(px(12.5))
                    .children(folder.map(|folder| {
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(px(7.0))
                            .text_color(look.soft_text)
                            .child(icon("folder", 14.0, self.folder_tint(folder).unwrap_or(look.soft_text)))
                            .child(folder.name.clone())
                            .child(div().text_color(look.faint_text).child("/"))
                    }))
                    .child(div().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(title.clone()))
                    .children(at.filter(|at| *at != title).map(|at| div().flex_1().min_w_0().truncate().pl(px(6.0)).text_color(look.faint_text).child(at)))
                    .children(note.map(|note| div().flex_none().text_color(look.amber).child(note))),
            )
            .children(alone.map(|pane| self.pane_buttons(pane, cx).pr(px(8.0))))
            .children(cfg!(windows).then(|| self.window_buttons(window)))
    }

    fn pane_buttons(&self, pane: Id, cx: &mut Context<Self>) -> Div {
        let look = &self.look;
        let says = |action: Action, does: &str| match self.keys.of(action) {
            Some(chord) => format!("{does}  {}", chord.label(MAC)),
            None => does.to_string(),
        };
        let id = |name: &'static str| (name, pane as usize);
        div()
            .flex_none()
            .flex()
            .gap(px(2.0))
            // They are pressed without the keyboard or a selection going there.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(sign(id("split-right"), "split-right", says(Action::SplitRight, "Split right"), look).on_click(cx.listener(move |board, _, _, _| board.split(pane, Dir::Right))))
            .child(sign(id("split-down"), "split-down", says(Action::SplitDown, "Split down"), look).on_click(cx.listener(move |board, _, _, _| board.split(pane, Dir::Down))))
            .child(sign(id("close-pane"), "x", says(Action::ClosePane, "Close"), look).on_click(cx.listener(move |board, _, window, cx| board.close_pane(pane, window, cx))))
    }

    /// What is said beside a pane whose agent is blocked on the user.
    fn need_note(&self, pane: Id) -> Option<String> {
        match &self.model.panes.get(&pane)?.state {
            PaneState::Needs { kind: NeedKind::Permission, since, .. } => Some(format!("Needs permission · {}", status::wait_text(self.time(), *since))),
            _ => None,
        }
    }

    fn pane(&self, id: Id, Rect { x, y, w, h }: Rect, several: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let look = &self.look;
        let front = self.front == Some(id);
        let state = self.model.panes.get(&id);
        let ended = state.and_then(|pane| pane.exit_code);
        let note = self.need_note(id);
        let asks = note.is_some();
        let hovered = self.hovered.as_ref().filter(|hovered| hovered.pane == id);
        let group = SharedString::from(format!("pane-{id}"));
        let faded = several && !front && !asks;
        div()
            .id(("pane", id as usize))
            .group(group.clone())
            .absolute()
            .left(relative(x))
            .top(relative(y))
            .w(relative(w))
            .h(relative(h))
            .flex()
            .flex_col()
            .border_color(look.line)
            .when(x > 0.0, |pane| pane.border_l_1())
            .when(y > 0.0, |pane| pane.border_t_1())
            .on_mouse_down(MouseButton::Left, cx.listener(move |board, event, window, cx| board.pressed(id, event, window, cx)))
            .on_mouse_down(MouseButton::Right, cx.listener(move |board, event, window, cx| board.pressed(id, event, window, cx)))
            .on_mouse_down(MouseButton::Middle, cx.listener(move |board, event, window, cx| board.pressed(id, event, window, cx)))
            .on_scroll(cx.listener(move |board, event, window, cx| board.scroll(id, event, window, cx)))
            .on_drop(cx.listener(move |board, files: &ExternalPaths, window, cx| board.drop_files(id, files.paths(), window, cx)))
            .drag_over::<ExternalPaths>({
                let over = look.hover;
                move |style, _, _, _| style.bg(over)
            })
            .when(several, |pane| pane.child(self.pane_header(id, front, note, group.clone(), cx)))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .pl(px(20.0))
                    .pr(px(14.0))
                    .py(px(4.0))
                    .map(|text| if hovered.is_some() { text.cursor_pointer() } else { text.cursor_text() })
                    .when(faded, |text| text.opacity(0.7))
                    .child(self.terminal(id, cx))
                    .child(self.scrollbar(id, cx)),
            )
            .children(ended.map(|code| {
                let what = if code == -1 { "Did not start".to_string() } else { format!("Ended with exit code {code}") };
                div()
                    .flex_none()
                    .px(px(20.0))
                    .py(px(7.0))
                    .text_size(px(12.0))
                    .text_color(look.soft_text)
                    .border_t_1()
                    .border_color(look.line)
                    .child(format!("{what}. Press Enter to start it again."))
            }))
            .children(self.find.as_ref().filter(|find| find.pane == id).map(|find| self.find_bar(find, cx)))
            .children(hovered.map(|hovered| {
                let says = self.link_hint(hovered);
                sheet(look).absolute().bottom(px(6.0)).left(px(14.0)).max_w(relative(0.9)).px(px(9.0)).py(px(3.0)).rounded(px(7.0)).text_size(px(12.0)).truncate().child(says)
            }))
            .when(asks, |pane| pane.child(div().absolute().top_0().left_0().size_full().border_2().border_color(look.amber)))
    }

    fn pane_header(&self, id: Id, front: bool, note: Option<String>, group: SharedString, cx: &mut Context<Self>) -> impl IntoElement {
        let look = &self.look;
        let state = self.model.panes.get(&id);
        // With several agents side by side, only their titles tell them apart.
        let name = state.map(|pane| match &pane.title {
            Some(title) if status::is_agent(pane) => title.clone(),
            _ if status::is_agent(pane) => status::command_name(&status::program_name(pane)),
            _ => status::program_name(pane),
        });
        let at = state.map(|pane| status::display_path(&pane.cwd, &self.home));
        let asks = note.is_some();
        div()
            .flex_none()
            .h(px(30.0))
            .pl(px(20.0))
            .pr(px(6.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .text_size(px(12.0))
            .when(asks, |line| line.bg(look.amber.opacity(0.12)))
            .child(div().flex_none().max_w(relative(0.6)).truncate().text_color(if front || asks { look.text } else { look.faint_text }).child(name.unwrap_or_default()))
            .child(div().flex_1().min_w_0().truncate().text_size(px(11.5)).text_color(look.faint_text).child(at.unwrap_or_default()))
            .children(note.map(|note| div().flex_none().pr(px(6.0)).text_color(look.amber).child(note)))
            // Over what is said there, and only while the mouse is in the pane.
            .child(self.pane_buttons(id, cx).absolute().right(px(6.0)).rounded(px(7.0)).bg(look.ground).invisible().group_hover(group, |style| style.visible()))
            .relative()
    }

    /// The line between two panes, which can be dragged.
    fn divider(&self, at: usize, tab: Id, split: Split, cx: &mut Context<Self>) -> impl IntoElement {
        let Rect { x, y, w, h } = split.area;
        let right = split.dir == Dir::Right;
        let held = matches!(&self.dragging, Some(Dragging::Line { split: other, .. }) if other.path == split.path);
        let (hover, half) = (self.look.selected, px(-GRIP / 2.0));
        div()
            .id(("line", at))
            .role(Role::Splitter)
            .named(if right { "Line between left and right" } else { "Line between top and bottom" })
            .absolute()
            .map(|line| match right {
                true => line.left(relative(x + w * split.ratio)).ml(half).w(px(GRIP)).top(relative(y)).h(relative(h)).cursor_col_resize(),
                false => line.top(relative(y + h * split.ratio)).mt(half).h(px(GRIP)).left(relative(x)).w(relative(w)).cursor_row_resize(),
            })
            .occlude()
            .when(held, |line| line.bg(hover))
            .hover(move |style| style.bg(hover))
            .on_mouse_down(MouseButton::Left, cx.listener(move |board, _, _, cx| {
                board.dragging = Some(Dragging::Line { tab, split: split.clone() });
                cx.stop_propagation();
                cx.notify();
            }))
    }

    /// Shows how far a terminal is scrolled back. While it is not, only with the mouse over it.
    fn scrollbar(&self, id: Id, cx: &mut Context<Self>) -> impl IntoElement {
        let (offset, history) = self.panes.get(&id).map_or((0, 0), |pane| pane.screen.scrolled());
        let rows = self.panes.get(&id).map_or(1, |pane| pane.screen.size().1);
        let all = (history + rows) as f32;
        let (top, height) = ((history - offset) as f32 / all, rows as f32 / all);
        let held = matches!(self.dragging, Some(Dragging::Scrollbar(pane)) if pane == id);
        let group = SharedString::from(format!("scrollbar-{id}"));
        let color = self.look.faint_text.opacity(0.6);
        div()
            .id(("scrollbar", id as usize))
            .group(group.clone())
            .absolute()
            .top(px(4.0))
            .bottom(px(4.0))
            .right_0()
            .w(px(12.0))
            .cursor_default()
            .when(history > 0, |bar| {
                bar.occlude()
                    .on_mouse_down(MouseButton::Left, cx.listener(move |board, event: &MouseDownEvent, _, cx| {
                        board.dragging = Some(Dragging::Scrollbar(id));
                        board.scroll_to(id, event.position, cx);
                        cx.stop_propagation();
                    }))
                    .on_scroll(cx.listener(move |board, event, window, cx| board.scroll(id, event, window, cx)))
                    .child(
                        div()
                            .absolute()
                            .right(px(3.0))
                            .w(px(5.0))
                            .top(relative(top))
                            .h(relative(height))
                            .min_h(px(18.0))
                            .rounded_full()
                            .bg(color)
                            .when(offset == 0 && !held, |thumb| thumb.invisible().group_hover(group, |style| style.visible())),
                    )
            })
    }

    fn nothing_open(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = &self.look;
        let key = self.keys.of(Action::OpenFolder).map(|chord| key_cap(chord.label(MAC), look));
        let open = button("open-project", "Open project", false, look).children(key).on_click(cx.listener(|board, _, window, cx| board.open_project(window, cx)));
        div().size_full().flex().flex_col().items_center().justify_center().gap(px(14.0)).text_color(look.faint_text).child("Nothing is open").child(open)
    }

    /// Windows draws none of its own once the title bar is ours.
    fn window_buttons(&self, window: &Window) -> impl IntoElement {
        let look = &self.look;
        let full = if window.is_maximized() { "\u{e923}" } else { "\u{e922}" };
        let buttons = [
            ("minimize", "\u{e921}", WindowControlArea::Min),
            ("maximize", full, WindowControlArea::Max),
            ("close", "\u{e8bb}", WindowControlArea::Close),
        ];
        let (hover, red, white) = (look.hover, rgb(0xc42b1c), rgb(0xffffff));
        div().flex().h_full().flex_none().items_start().children(buttons.map(|(id, glyph, area)| {
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(id)
                .window_control_area(area)
                .w(px(46.0))
                .h(px(32.0))
                .flex()
                .items_center()
                .justify_center()
                .font_family("Segoe MDL2 Assets")
                .text_size(px(10.0))
                .hover(move |style| if id == "close" { style.bg(red).text_color(white) } else { style.bg(hover) })
                .child(glyph)
        }))
    }
}

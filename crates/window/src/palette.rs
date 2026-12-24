//! The command palette: type to filter, arrows to move, Enter to run.

use crate::board::Board;
use crate::dialogs::Dialog;
use crate::field::{Field, FieldEvent};
use crate::ui::{key_cap, px, sheet, Named};
use gpui::{prelude::*, *};
use muxboard_core::search::search;
use std::rc::Rc;

type Run = Rc<dyn Fn(&mut Board, &mut Window, &mut Context<Board>)>;

pub struct Item {
    pub title: SharedString,
    key: Option<String>,
    /// Shown as plain text at the right.
    note: Option<String>,
    run: Run,
}

impl Item {
    pub fn new(title: impl Into<SharedString>, run: impl Fn(&mut Board, &mut Window, &mut Context<Board>) + 'static) -> Item {
        Item { title: title.into(), key: None, note: None, run: Rc::new(run) }
    }

    pub fn key(self, key: Option<String>) -> Item {
        Item { key, ..self }
    }

    pub fn note(self, note: Option<String>) -> Item {
        Item { note, ..self }
    }
}

pub struct Palette {
    pub field: Entity<Field>,
    items: Vec<Item>,
    /// Which of the items fit what was typed, best first.
    shown: Vec<usize>,
    at: usize,
    scroll: ScrollHandle,
    _typed: Subscription,
}

impl Palette {
    /// The titles that are listed, and which of them is marked.
    pub fn listed(&self) -> (Vec<SharedString>, usize) {
        (self.shown.iter().map(|at| self.items[*at].title.clone()).collect(), self.at)
    }

    fn filter(&mut self, typed: &str) {
        let titles: Vec<&str> = self.items.iter().map(|item| item.title.as_ref()).collect();
        self.shown = search(&titles, typed);
        self.at = 0;
        self.scroll.set_offset(Point::default());
    }

    pub(crate) fn step(&mut self, by: isize) {
        if !self.shown.is_empty() {
            self.at = (self.at as isize + by).rem_euclid(self.shown.len() as isize) as usize;
            self.scroll.scroll_to_item(self.at);
        }
    }
}

impl Board {
    /// Opens a palette. What it returns is for adding to it, which does nothing once it is closed.
    pub(crate) fn open_palette(&mut self, label: impl Into<SharedString>, items: Vec<Item>, window: &mut Window, cx: &mut Context<Self>) -> EntityId {
        let label = label.into();
        let field = cx.new(|cx| Field::new(label.clone(), "", window, cx).placeholder(label).bare());
        let typed = cx.subscribe_in(&field, window, |board, field, event, window, cx| {
            let Some(Dialog::Palette(palette)) = &mut board.dialog else { return };
            match event {
                FieldEvent::Changed => palette.filter(field.read(cx).text()),
                FieldEvent::Entered { .. } => {
                    let at = palette.at;
                    board.choose(at, window, cx);
                }
                FieldEvent::Left => {}
            }
            cx.notify();
        });
        let id = field.entity_id();
        let shown = (0..items.len()).collect();
        let palette = Palette { field, items, shown, at: 0, scroll: ScrollHandle::new(), _typed: typed };
        self.show(Dialog::Palette(palette), window, cx);
        id
    }

    /// Adds items that took a moment to find out. The one that is marked stays marked.
    pub(crate) fn add_to_palette(&mut self, palette: EntityId, more: Vec<Item>, cx: &mut Context<Self>) {
        let Some(Dialog::Palette(open)) = &mut self.dialog else { return };
        if open.field.entity_id() != palette || more.is_empty() {
            return;
        }
        let marked = open.shown.get(open.at).copied();
        open.items.extend(more);
        let typed = open.field.read(cx).text().to_string();
        open.filter(&typed);
        open.at = open.shown.iter().position(|at| Some(*at) == marked).unwrap_or(0);
        cx.notify();
    }

    fn choose(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Dialog::Palette(palette)) = &self.dialog else { return };
        let Some(run) = palette.shown.get(at).map(|item| palette.items[*item].run.clone()) else { return };
        // Closed first, so that the keyboard is back in the terminal before the command moves it.
        self.close_dialog(window, cx);
        run(self, window, cx);
    }

    pub(crate) fn draw_palette(&self, palette: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let look = &self.look;
        let lines = palette.shown.iter().enumerate().map(|(at, item)| {
            let item = &palette.items[*item];
            let on = at == palette.at;
            div()
                .id(at)
                .role(Role::ListBoxOption)
                .named(item.title.clone())
                .aria_selected(on)
                .flex_none()
                .h(px(30.0))
                .px(px(10.0))
                .rounded(px(7.0))
                .flex()
                .items_center()
                .gap(px(10.0))
                .when(on, |line| line.bg(look.selected))
                .on_mouse_move(cx.listener(move |board, _, _, cx| {
                    if let Some(Dialog::Palette(palette)) = board.dialog.as_mut().filter(|dialog| matches!(dialog, Dialog::Palette(open) if open.at != at)) {
                        palette.at = at;
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |board, _, window, cx| board.choose(at, window, cx)))
                .child(div().flex_1().min_w_0().truncate().child(item.title.clone()))
                .children(item.key.clone().map(|key| key_cap(key, look)))
                .children(item.note.clone().map(|note| {
                    div().flex_none().max_w(px(220.0)).truncate().text_size(px(12.0)).text_color(look.faint_text).child(note)
                }))
        });
        let nothing = palette.shown.is_empty().then(|| div().h(px(30.0)).px(px(10.0)).flex().items_center().text_color(look.faint_text).child("No matches"));
        sheet(look)
            .id("palette")
            .w(px(560.0))
            .max_w_full()
            .rounded(px(14.0))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(div().flex_none().h(px(46.0)).px(px(16.0)).flex().items_center().border_b_1().border_color(look.line).text_size(px(14.0)).child(palette.field.clone()))
            .child(
                div()
                    .id("palette-list")
                    .role(Role::ListBox)
                    .max_h(px(340.0))
                    .overflow_y_scroll()
                    .track_scroll(&palette.scroll)
                    .p(px(6.0))
                    .flex()
                    .flex_col()
                    .children(lines)
                    .children(nothing),
            )
            .into_any_element()
    }
}

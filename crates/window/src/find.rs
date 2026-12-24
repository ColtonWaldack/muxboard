//! The field for finding text in a terminal's scrollback. The newest match comes first.

use crate::board::Board;
use crate::field::{Field, FieldEvent};
use crate::ui::{icon, px, sheet, sign};
use gpui::{prelude::*, *};
use muxboard_core::model::Id;
use muxboard_term::{Place, MOST_FOUND};
use std::time::{Duration, Instant};

/// Output that goes on and on is not looked through more often than this.
const AGAIN: Duration = Duration::from_millis(250);

pub struct Find {
    pub pane: Id,
    pub field: Entity<Field>,
    /// From the oldest to the newest.
    pub found: Vec<Place>,
    pub at: usize,
    /// There is new output, and with it everything has moved.
    pub(crate) stale: bool,
    searched: Instant,
    _typed: Subscription,
}

impl Find {
    pub fn count(&self, typed: &str) -> String {
        match self.found.len() {
            _ if typed.is_empty() => String::new(),
            0 => "No matches".to_string(),
            MOST_FOUND => format!("{MOST_FOUND}+"),
            count => format!("{} of {count}", self.at + 1),
        }
    }
}

impl Board {
    pub fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = self.front else { return };
        let selected = self.panes.get(&pane).and_then(|pane| pane.screen.selected_text()).filter(|text| !text.contains('\n'));
        if self.find.as_ref().is_none_or(|find| find.pane != pane) {
            let field = cx.new(|cx| Field::new("Find", "", window, cx).placeholder("Find").bare());
            let typed = cx.subscribe_in(&field, window, |board, _, event, _, cx| match event {
                FieldEvent::Changed => board.search(true, cx),
                FieldEvent::Entered { shift } => board.step_find(if *shift { 1 } else { -1 }, cx),
                FieldEvent::Left => {}
            });
            self.find = Some(Find { pane, field, found: vec![], at: 0, stale: false, searched: Instant::now(), _typed: typed });
        }
        let Some(field) = self.find.as_ref().map(|find| find.field.clone()) else { return };
        field.update(cx, |field, cx| {
            if let Some(text) = &selected {
                field.set_text(text, cx);
            }
            field.take_focus(window, cx);
        });
        self.search(true, cx);
    }

    pub fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.take().is_some() && !self.covered() {
            self.settle_focus(window, cx);
        }
    }

    /// Going to another pane ends finding in this one.
    pub(crate) fn close_find_elsewhere(&mut self, pane: Id, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.as_ref().is_some_and(|find| find.pane != pane) {
            self.close_find(window, cx);
        }
    }

    /// Looks for what was typed. `anew` starts at the newest match, else it stays where it was,
    /// counted from the newest.
    fn search(&mut self, anew: bool, cx: &mut Context<Self>) {
        let Some(find) = &mut self.find else { return };
        let Some(pane) = self.panes.get_mut(&find.pane) else { return };
        let behind = find.found.len().saturating_sub(find.at + 1);
        find.found = pane.screen.find(find.field.read(cx).text());
        (find.stale, find.searched) = (false, Instant::now());
        find.at = find.found.len().saturating_sub(1 + if anew { 0 } else { behind });
        if anew {
            pane.screen.unselect();
            match find.found.get(find.at) {
                Some(place) => pane.screen.show(place),
                None => pane.screen.scroll_to_end(),
            }
        }
        cx.notify();
    }

    /// Finds everything again if output has come since. Called when the pane is drawn.
    pub(crate) fn refresh_find(&mut self, pane: Id, cx: &mut Context<Self>) {
        if self.find.as_ref().is_some_and(|find| find.pane == pane && find.stale && find.searched.elapsed() > AGAIN) {
            self.search(false, cx);
        }
    }

    pub fn step_find(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(find) = self.find.as_mut().filter(|find| !find.found.is_empty()) else { return };
        find.at = (find.at as isize + by).rem_euclid(find.found.len() as isize) as usize;
        if let Some(pane) = self.panes.get_mut(&find.pane) {
            pane.screen.show(&find.found[find.at]);
        }
        cx.notify();
    }

    pub(crate) fn find_bar(&self, find: &Find, cx: &mut Context<Self>) -> impl IntoElement {
        let look = &self.look;
        let count = find.count(find.field.read(cx).text());
        let older = sign("older", "caret", "Older match", look).on_click(cx.listener(|board, _, _, cx| board.step_find(-1, cx)));
        let newer = sign("newer", "caret", "Newer match", look).on_click(cx.listener(|board, _, _, cx| board.step_find(1, cx)));
        // The sign points down, so the one for what is further up is turned around.
        let up = icon("caret", 12.0, look.soft_text).with_transformation(Transformation::rotate(percentage(0.5)));
        sheet(look)
            .id("find")
            .role(Role::Search)
            .occlude()
            .absolute()
            .top(px(4.0))
            .right(px(16.0))
            .h(px(34.0))
            .pl(px(11.0))
            .pr(px(5.0))
            .rounded(px(10.0))
            .flex()
            .items_center()
            .gap(px(2.0))
            .child(div().w(px(180.0)).child(find.field.clone()))
            .child(div().id("find-count").role(Role::Status).w(px(76.0)).pr(px(6.0)).text_right().text_size(px(12.0)).text_color(look.faint_text).child(count))
            .child(older.child(div().absolute().size_full().flex().items_center().justify_center().bg(look.raised).rounded(px(7.0)).child(up)).relative())
            .child(newer)
            .child(sign("close-find", "x", "Close", look).on_click(cx.listener(|board, _, window, cx| board.close_find(window, cx))))
    }
}

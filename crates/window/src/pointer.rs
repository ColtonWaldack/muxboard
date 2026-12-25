//! What the mouse does over the terminals: selecting, dragging the lines between them, scrolling,
//! links, dropped files, and what programs are told about it.

use crate::alerts::Effect;
use crate::board::{Board, MAC};
use crate::pane::mods;
use gpui::*;
use muxboard_core::layout::Split;
use muxboard_core::links::{self, quote_path, Target};
use muxboard_core::model::Id;
use muxboard_core::protocol::Request;
use muxboard_term::{Button, Mods, Mouse, Pick, Place};
use serde_json::Value;
use std::ops::Range;
use std::path::PathBuf;
use std::time::Duration;

/// Between two steps of scrolling while a selection is held beyond the edge.
const SCROLL_ON: Duration = Duration::from_millis(50);

/// What goes on for as long as a button is held.
#[derive(Clone, Debug)]
pub(crate) enum Dragging {
    /// The line between two panes of a tab.
    Line { tab: Id, split: Split },
    Selecting(Id),
    Scrollbar(Id),
    /// The program in a pane follows the mouse.
    Program(Id, Button),
}

/// Where a link leads.
#[derive(Clone, Debug, PartialEq)]
pub enum Goal {
    Address(String),
    File { path: PathBuf, line: Option<u32> },
}

/// The link under the mouse.
#[derive(Clone, Debug, PartialEq)]
pub struct Hovered {
    pub pane: Id,
    pub place: Place,
    pub goal: Goal,
}

/// The links of the line that was last looked at, once it is known which of them exist.
pub(crate) struct LineLinks {
    pane: Id,
    text: String,
    links: Vec<(Range<usize>, Goal)>,
}

fn wanted_button(button: MouseButton) -> Option<Button> {
    match button {
        MouseButton::Left => Some(Button::Left),
        MouseButton::Middle => Some(Button::Middle),
        MouseButton::Right => Some(Button::Right),
        _ => None,
    }
}

/// Whether the key is held that opens links.
fn opens(modifiers: Modifiers) -> bool {
    if MAC { modifiers.platform } else { modifiers.control }
}

impl Board {
    /// The pane on screen at a place.
    fn pane_at(&self, position: Point<Pixels>) -> Option<Id> {
        let (_, tab) = muxboard_core::status::place(&self.model, self.selected?)?;
        tab.layout.panes().into_iter().find(|pane| self.panes.get(pane).is_some_and(|pane| pane.area.contains(&position)))
    }

    /// Tells the program in a pane about the mouse. Returns whether it wants to know. Shift keeps
    /// the mouse for the window.
    fn tell_mouse(&mut self, pane: Id, mouse: Mouse, position: Point<Pixels>, held: Mods, window: &Window) -> bool {
        let Some((column, row)) = self.text_at(pane, position, window) else { return false };
        let Some(screen) = self.panes.get(&pane).map(|pane| &pane.screen).filter(|screen| screen.follows_mouse() && !held.shift) else { return false };
        let (columns, rows) = screen.size();
        let sent = screen.mouse(mouse, (column.max(0.0) as usize).min(columns - 1), row.min(rows - 1), held);
        self.type_into(pane, sent.unwrap_or_default());
        true
    }

    pub(crate) fn pressed(&mut self, pane: Id, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_pane(pane, window, cx);
        self.settle_focus(window, cx);
        if event.button == MouseButton::Left && opens(event.modifiers) && self.follow_link(cx) {
            return;
        }
        let Some(button) = wanted_button(event.button) else { return };
        if self.tell_mouse(pane, Mouse::Press(button), event.position, mods(event.modifiers), window) {
            self.dragging = Some(Dragging::Program(pane, button));
            return;
        }
        match button {
            Button::Left => {
                let Some((column, row)) = self.text_at(pane, event.position, window) else { return };
                let pick = match event.click_count {
                    1 => Pick::Letters,
                    2 => Pick::Word,
                    _ => Pick::Line,
                };
                self.dragging = Some(Dragging::Selecting(pane));
                self.panes.get_mut(&pane).into_iter().for_each(|pane| pane.screen.select(pick, column, row));
            }
            // As in the Windows console.
            Button::Right if !MAC && !self.copy(pane, cx) => self.paste_clipboard(window, cx),
            _ => {}
        }
        cx.notify();
    }

    /// The mouse moved, anywhere in the window or with a button held also beyond it.
    pub(crate) fn moved(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.dragging.is_some() && event.pressed_button.is_none() {
            self.dragging = None; // It was let go where nobody saw it.
        }
        let position = event.position;
        match self.dragging.clone() {
            Some(Dragging::Line { tab, split }) => {
                let from = position - self.stage.origin;
                let ratio = split.ratio_at(from.x / self.stage.size.width, from.y / self.stage.size.height);
                self.divide(tab, split.path, ratio, cx);
            }
            Some(Dragging::Selecting(pane)) => self.go_on_selecting(pane, position, window, cx),
            Some(Dragging::Scrollbar(pane)) => self.scroll_to(pane, position, cx),
            Some(Dragging::Program(pane, button)) => {
                if self.entered_cell(pane, position, window) {
                    self.tell_mouse(pane, Mouse::Move(Some(button)), position, mods(event.modifiers), window);
                }
            }
            None => {
                let pane = self.pane_at(position).filter(|_| !self.covered() && self.menu.is_none() && !cx.has_active_drag());
                let Some(pane) = pane else {
                    self.cell = None;
                    if self.hovered.take().is_some() {
                        cx.notify();
                    }
                    return;
                };
                if self.entered_cell(pane, position, window) {
                    self.tell_mouse(pane, Mouse::Move(None), position, mods(event.modifiers), window);
                    self.look_for_link(pane, cx);
                }
            }
        }
    }

    pub(crate) fn released(&mut self, event: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dragging) = self.dragging.take() else { return };
        if let Dragging::Program(pane, button) = dragging {
            self.tell_mouse(pane, Mouse::Release(button), event.position, mods(event.modifiers), window);
        }
        cx.notify();
    }

    /// Whether the mouse is in another cell than before.
    pub(crate) fn entered_cell(&mut self, pane: Id, position: Point<Pixels>, window: &Window) -> bool {
        let cell = self.text_at(pane, position, window).map(|(column, row)| (pane, column.max(0.0) as usize, row));
        cell != std::mem::replace(&mut self.cell, cell)
    }

    fn divide(&mut self, tab: Id, path: Vec<u8>, ratio: f32, cx: &mut Context<Self>) {
        if self.link.is_none() {
            return;
        }
        self.model.set_ratio(tab, &path, ratio);
        let sent = self.dividing.as_ref().map_or(0, |(.., sent)| *sent) + 1;
        self.dividing = Some((tab, path.clone(), ratio, sent));
        self.request(Request::SetRatio { tab, path, ratio }, move |board, _, _, _| {
            if board.dividing.as_ref().is_some_and(|(.., last)| *last == sent) {
                board.dividing = None;
            }
        });
        cx.notify();
    }

    fn go_on_selecting(&mut self, pane: Id, position: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let Some((column, row)) = self.text_at(pane, position, window) else { return };
        let height = self.letters(window).cell.height;
        let id = pane;
        let Some(pane) = self.panes.get_mut(&pane) else { return };
        // Beyond the top or the bottom it scrolls, faster the further away it is.
        let beyond = if position.y < pane.area.top() {
            ((pane.area.top() - position.y) / height).ceil() as i32
        } else if position.y > pane.area.bottom() {
            -((position.y - pane.area.bottom()) / height).ceil() as i32
        } else {
            0
        };
        let scrolls = beyond != 0 && !pane.screen.full_screen();
        if scrolls {
            pane.screen.scroll(beyond);
        }
        pane.screen.select_to(column, row);
        // It goes on while the mouse is held still there.
        self.selecting = scrolls.then(|| {
            cx.spawn_in(window, async move |board, cx| {
                cx.background_executor().timer(SCROLL_ON).await;
                let _ = board.update_in(cx, |board, window, cx| {
                    if matches!(board.dragging, Some(Dragging::Selecting(selecting)) if selecting == id) {
                        board.go_on_selecting(id, position, window, cx);
                    }
                });
            })
        });
        cx.notify();
    }

    /// Scrolls to where the mouse is along the edge of a pane.
    pub(crate) fn scroll_to(&mut self, id: Id, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(pane) = self.panes.get_mut(&id) else { return };
        let (offset, history) = pane.screen.scrolled();
        let rows = pane.screen.size().1;
        let part = ((position.y - pane.area.top()) / pane.area.size.height).clamp(0.0, 1.0);
        // The middle of the part that is seen goes to the mouse.
        let above = (part * (history + rows) as f32 - rows as f32 / 2.0).clamp(0.0, history as f32);
        pane.screen.scroll(history as i32 - above.round() as i32 - offset as i32);
        self.scrolled(id);
        cx.notify();
    }

    // ---------- links ----------

    pub(crate) fn look_for_link(&mut self, pane: Id, cx: &mut Context<Self>) {
        let before = self.hovered.clone();
        self.hovered = self.link_at_mouse(pane);
        if self.hovered != before {
            cx.notify();
        }
    }

    fn link_at_mouse(&mut self, id: Id) -> Option<Hovered> {
        let (_, column, row) = self.cell?;
        let screen = &self.panes.get(&id)?.screen;
        if let Some((address, place)) = screen.address_at(column, row) {
            return Some(Hovered { pane: id, place, goal: Goal::Address(address) });
        }
        let line = screen.line_at(column, row)?;
        if let Some(known) = self.line_links.as_ref().filter(|known| known.pane == id && known.text == line.text) {
            let (part, goal) = known.links.iter().find(|(part, _)| part.contains(&line.at))?;
            return Some(Hovered { pane: id, place: line.part(part)?, goal: goal.clone() });
        }
        let candidates = links::find(&line.text);
        self.line_links = Some(LineLinks { pane: id, text: line.text.clone(), links: vec![] });
        if candidates.is_empty() {
            return None;
        }
        let names: Vec<String> = candidates.iter().filter_map(|link| if let Target::File { name, .. } = &link.target { Some(name.clone()) } else { None }).collect();
        self.request(Request::FindPaths { pane: id, names }, move |board, answer, _, cx| {
            let found: Vec<Value> = answer.ok().and_then(|found| serde_json::from_value(found).ok()).unwrap_or_default();
            let mut found = found.into_iter();
            // They can overlap: the first that exists counts.
            let mut links: Vec<(Range<usize>, Goal)> = vec![];
            for link in candidates {
                let goal = match link.target {
                    Target::Web(address) => Some(Goal::Address(address)),
                    Target::File { line, .. } => found.next().and_then(|file| Some(Goal::File { path: file["path"].as_str()?.into(), line })),
                };
                let free = links.iter().all(|(other, _)| link.place.start >= other.end || link.place.end <= other.start);
                links.extend(goal.filter(|_| free).map(|goal| (link.place, goal)));
            }
            if let Some(known) = board.line_links.as_mut().filter(|known| known.pane == id && known.text == line.text) {
                known.links = links;
                board.look_for_link(id, cx);
            }
        });
        None
    }

    /// Opens the link under the mouse. Returns whether there is one.
    pub fn follow_link(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(Hovered { pane, goal, .. }) = self.hovered.clone() else { return false };
        match goal {
            Goal::File { path, line } => self.effect(Effect::OpenPath { path, line }, cx),
            Goal::Address(address) if address.starts_with("https://") || address.starts_with("http://") => self.effect(Effect::OpenUrl(address), cx),
            Goal::Address(address) if address.starts_with("file://") => {
                self.request(Request::FindPaths { pane, names: vec![address] }, |board, answer, _, cx| {
                    let path = answer.ok().and_then(|found| Some(PathBuf::from(found[0]["path"].as_str()?)));
                    path.into_iter().for_each(|path| board.effect(Effect::OpenPath { path, line: None }, cx));
                });
            }
            Goal::Address(address) => self.tell(format!("muxboard does not open this kind of address: {}", links::shown(&address)), cx),
        }
        true
    }

    /// Says how to open a link, and where it leads, which its text may not say.
    pub(crate) fn link_hint(&self, hovered: &Hovered) -> String {
        let goal = match &hovered.goal {
            Goal::Address(address) => links::shown(address),
            Goal::File { path, line } => {
                let line = line.map(|line| format!(":{line}")).unwrap_or_default();
                links::shown(&format!("{}{line}", muxboard_core::status::display_path(&path.to_string_lossy(), &self.home)))
            }
        };
        format!("{}click to open {goal}", if MAC { "⌘" } else { "Ctrl+" })
    }

    // ---------- files ----------

    /// Types the names of dropped files into a pane.
    pub fn drop_files(&mut self, id: Id, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = self.model.panes.get(&id) else { return };
        let prompt = muxboard_core::status::is_command_prompt(pane, &self.config.shell);
        let names: Vec<String> = paths.iter().filter_map(|path| quote_path(&path.to_string_lossy(), cfg!(windows), &pane.cwd, prompt)).collect();
        self.focus_pane(id, window, cx);
        self.settle_focus(window, cx);
        if !names.is_empty() {
            self.paste(&format!("{} ", names.join(" ")), window, cx);
        }
    }
}

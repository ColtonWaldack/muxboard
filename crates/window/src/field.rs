//! A line of text that can be edited.

use crate::look::Look;
use crate::ui::{px, Named};
use gpui::{prelude::*, *};
use std::ops::Range;

/// The longest text a field takes.
const LONGEST: usize = 2000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FieldEvent {
    Changed,
    /// Enter was pressed.
    Entered { shift: bool },
    /// The keyboard went elsewhere.
    Left,
}

/// The text and what of it is selected, apart from any window. Places are counted in bytes.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Line {
    text: String,
    cursor: usize,
    /// The other end of the selection.
    anchor: usize,
}

impl Line {
    pub fn new(text: &str) -> Line {
        Line { text: text.to_string(), cursor: text.len(), anchor: text.len() }
    }

    pub fn selected(&self) -> Range<usize> {
        self.cursor.min(self.anchor)..self.cursor.max(self.anchor)
    }

    fn put(&mut self, text: &str) {
        let place = self.selected();
        let room = LONGEST.saturating_sub(self.text.len() - place.len());
        // In one line, whatever is pasted.
        let text: String = text.trim_end_matches(['\r', '\n']).chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        let end = (0..=room.min(text.len())).rev().find(|at| text.is_char_boundary(*at)).unwrap_or(0);
        self.text.replace_range(place.clone(), &text[..end]);
        self.go(place.start + end, false);
    }

    fn go(&mut self, to: usize, selecting: bool) {
        self.cursor = to;
        if !selecting {
            self.anchor = to;
        }
    }

    /// The next place in a direction, or the end of the word.
    fn next(&self, back: bool, word: bool) -> usize {
        let letter = |c: char| c.is_alphanumeric() || c == '_';
        let length = |chars: &mut dyn Iterator<Item = char>| {
            let (mut length, mut inside) = (0, false);
            for c in chars {
                if length > 0 && (!word || inside && !letter(c)) {
                    break;
                }
                inside |= letter(c);
                length += c.len_utf8();
            }
            length
        };
        match back {
            true => self.cursor - length(&mut self.text[..self.cursor].chars().rev()),
            false => self.cursor + length(&mut self.text[self.cursor..].chars()),
        }
    }

    /// What a key does to it. Returns None if it does nothing, else whether the text changed.
    /// `main` is Ctrl, or Command on a Mac, and `word` is Ctrl or Option.
    fn key(&mut self, key: &str, shift: bool, main: bool, word: bool) -> Option<bool> {
        let mac = cfg!(target_os = "macos");
        let selection = self.selected();
        match key {
            "left" | "right" => {
                let back = key == "left";
                let to = match () {
                    _ if mac && main => if back { 0 } else { self.text.len() },
                    _ if !selection.is_empty() && !shift && !word => if back { selection.start } else { selection.end },
                    _ => self.next(back, word),
                };
                self.go(to, shift);
            }
            "home" => self.go(0, shift),
            "end" => self.go(self.text.len(), shift),
            "backspace" | "delete" => {
                if selection.is_empty() {
                    let back = key == "backspace";
                    let to = if mac && main && back { 0 } else { self.next(back, word) };
                    self.go(to, true);
                }
                let changed = !self.selected().is_empty();
                self.put("");
                return Some(changed);
            }
            "a" if main => {
                self.anchor = 0;
                self.cursor = self.text.len();
            }
            _ => return None,
        }
        Some(false)
    }
}

pub struct Field {
    pub focus: FocusHandle,
    line: Line,
    label: SharedString,
    placeholder: SharedString,
    mono: bool,
    /// Without a frame of its own.
    bare: bool,
    shaped: Option<ShapedLine>,
    area: Bounds<Pixels>,
    /// How far a text that is too long is moved to the left.
    moved: Pixels,
    selecting: bool,
    _left: Subscription,
}

impl EventEmitter<FieldEvent> for Field {}

impl Field {
    pub fn new(label: impl Into<SharedString>, text: &str, window: &mut Window, cx: &mut Context<Self>) -> Field {
        let focus = cx.focus_handle().tab_stop(true).tab_index(0);
        let left = cx.on_blur(&focus, window, |field, _, cx| {
            field.selecting = false;
            cx.emit(FieldEvent::Left);
            cx.notify();
        });
        Field {
            focus,
            line: Line::new(text),
            label: label.into(),
            placeholder: SharedString::default(),
            mono: false,
            bare: false,
            shaped: None,
            area: Bounds::default(),
            moved: Pixels::ZERO,
            selecting: false,
            _left: left,
        }
    }

    pub fn placeholder(mut self, text: impl Into<SharedString>) -> Field {
        self.placeholder = text.into();
        self
    }

    pub fn bare(mut self) -> Field {
        self.bare = true;
        self
    }

    pub fn mono(mut self) -> Field {
        self.mono = true;
        self
    }

    pub fn text(&self) -> &str {
        &self.line.text
    }

    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.line.text != text {
            self.line = Line::new(text);
            self.moved = Pixels::ZERO;
            cx.notify();
        }
    }

    /// Puts the keyboard here, with everything selected.
    pub fn take_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.line.anchor = 0;
        self.line.cursor = self.line.text.len();
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let stroke = &event.keystroke;
        let held = stroke.modifiers;
        let mac = cfg!(target_os = "macos");
        let main = if mac { held.platform } else { held.control && !held.alt };
        let word = if mac { held.alt } else { held.control };
        let before = self.line.text.clone();
        let done = match stroke.key.as_str() {
            "enter" => {
                cx.emit(FieldEvent::Entered { shift: held.shift });
                true
            }
            // With Shift as well, as that is how terminals copy and paste.
            "c" | "x" if main => {
                let selected = self.line.text[self.line.selected()].to_string();
                if !selected.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(selected));
                    if stroke.key == "x" {
                        self.line.put("");
                    }
                }
                true
            }
            "v" if main => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.line.put(&text);
                }
                true
            }
            key => match self.line.key(key, held.shift, main, word) {
                Some(_) => true,
                // Alt Gr is Ctrl and Alt together, and types.
                None if held.platform || held.control != held.alt && !mac => false,
                None => match stroke.key_char.as_deref().filter(|text| !text.is_empty() && !text.contains(char::is_control)) {
                    Some(typed) => {
                        self.line.put(typed);
                        true
                    }
                    None => false,
                },
            },
        };
        if self.line.text != before {
            cx.emit(FieldEvent::Changed);
        }
        if done {
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn at(&self, position: Point<Pixels>) -> usize {
        self.shaped.as_ref().map_or(0, |line| line.closest_index_for_x(position.x - self.area.left() + self.moved)).min(self.line.text.len())
    }

    fn pressed(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        self.selecting = true;
        match event.click_count {
            1 => self.line.go(self.at(event.position), event.modifiers.shift),
            2 => {
                self.line.go(self.at(event.position), false);
                let (start, end) = (self.line.next(true, true), self.line.next(false, true));
                (self.line.anchor, self.line.cursor) = (start, end);
            }
            _ => (self.line.anchor, self.line.cursor) = (0, self.line.text.len()),
        }
        cx.stop_propagation();
        cx.notify();
    }
}

impl Render for Field {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = cx.global::<Look>().clone();
        let focused = self.focus.is_focused(window);
        let field = cx.entity();
        let paint = {
            let look = look.clone();
            move |area: Bounds<Pixels>, line: ShapedLine, window: &mut Window, cx: &mut App| {
                let (selected, cursor, moved) = field.update(cx, |field, _| {
                    let cursor = line.x_for_index(field.line.cursor.min(line.len()));
                    // The cursor stays in sight, and no room is left empty at the end.
                    let most = (line.width + px(2.0) - area.size.width).max(Pixels::ZERO);
                    field.moved = field.moved.clamp((cursor + px(2.0) - area.size.width).max(Pixels::ZERO), cursor.max(Pixels::ZERO)).min(most);
                    field.area = area;
                    field.shaped = Some(line.clone());
                    (field.line.selected(), cursor, field.moved)
                });
                let at = |x: Pixels| point(area.left() + x - moved, area.top());
                window.with_content_mask(Some(ContentMask { bounds: area }), |window| {
                    if !selected.is_empty() && line.len() >= selected.end && focused {
                        let (from, to) = (line.x_for_index(selected.start), line.x_for_index(selected.end));
                        window.paint_quad(fill(Bounds::new(at(from), size(to - from, area.size.height)), look.selection));
                    }
                    let _ = line.paint(at(Pixels::ZERO), area.size.height, TextAlign::Left, None, window, cx);
                    if focused {
                        window.paint_quad(fill(Bounds::new(at(cursor), size(px(1.0), area.size.height)), look.text));
                    }
                });
            }
        };
        let (shown, color) = match self.line.text.is_empty() {
            true => (self.placeholder.clone(), look.faint_text),
            false => (SharedString::from(self.line.text.clone()), look.text),
        };
        let ring = if focused { look.soft_text } else { look.strong_line };
        div()
            .id("field")
            .role(Role::TextInput)
            .named(self.label.clone())
            .aria_value(self.line.text.clone())
            .aria_placeholder(self.placeholder.clone())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::pressed))
            .on_mouse_move(cx.listener(|field, event: &MouseMoveEvent, _, cx| {
                if field.selecting && event.pressed_button == Some(MouseButton::Left) {
                    let to = field.at(event.position);
                    field.line.go(to, true);
                    cx.notify();
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|field, _, _, _| field.selecting = false))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|field, _, _, _| field.selecting = false))
            .cursor_text()
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .when(!self.bare, |field| {
                field.h(px(30.0)).px(px(9.0)).rounded(px(8.0)).bg(look.ground).border_1().border_color(ring)
            })
            .when(self.mono, |field| field.font_family(if cfg!(target_os = "macos") { "Menlo" } else { "Cascadia Mono" }).text_size(px(12.0)))
            .child(
                canvas(
                    move |_, window, _| {
                        let style = window.text_style();
                        let run = TextRun {
                            len: shown.len(),
                            font: style.font(),
                            color,
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        window.text_system().shape_line(shown.clone(), style.font_size.to_pixels(window.rem_size()), &[run], None)
                    },
                    paint,
                )
                .w_full()
                .h(px(18.0)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{Line, LONGEST};

    fn pressed(line: &mut Line, keys: &str) {
        for key in keys.split(' ') {
            let (shift, word) = (key.starts_with("S-"), key.starts_with("C-"));
            line.key(key.trim_start_matches(['S', 'C']).trim_start_matches('-'), shift, word, word);
        }
    }

    #[test]
    fn typing_goes_where_the_cursor_is_and_replaces_what_is_selected() {
        let mut line = Line::new("old name");
        line.anchor = 0;
        line.put("n");
        line.put("ew");
        assert_eq!(line, Line::new("new"));
        pressed(&mut line, "left left");
        line.put("o w, n");
        assert_eq!((line.text.as_str(), line.cursor), ("no w, new", 7));
        pressed(&mut line, "home S-right S-right backspace");
        assert_eq!((line.text.as_str(), line.cursor), (" w, new", 0));
        pressed(&mut line, "backspace delete");
        assert_eq!(line.text, "w, new");
    }

    #[test]
    fn the_cursor_moves_by_letters_and_by_words() {
        let mut line = Line::new("a größe/日本 b");
        pressed(&mut line, "left left");
        assert_eq!(&line.text[line.cursor..], " b");
        pressed(&mut line, "left");
        assert_eq!(&line.text[line.cursor..], "本 b");
        pressed(&mut line, "end");
        if !cfg!(target_os = "macos") {
            pressed(&mut line, "C-left C-left");
            assert_eq!(&line.text[line.cursor..], "日本 b");
            pressed(&mut line, "C-backspace");
            assert_eq!(line.text, "a 日本 b");
        }
        pressed(&mut line, "end S-home");
        assert_eq!(line.selected(), 0..line.text.len());
        pressed(&mut line, "left");
        assert_eq!((line.cursor, line.selected().len()), (0, 0), "an arrow ends the selection where it points");
    }

    #[test]
    fn what_is_pasted_becomes_one_line_of_a_sensible_length() {
        let mut line = Line::new("");
        line.put("one\ntwo\r\n");
        assert_eq!(line.text, "one two");
        line.put(&"ä".repeat(LONGEST));
        assert!(line.text.len() <= LONGEST && line.text.len() > LONGEST - 3);
    }
}

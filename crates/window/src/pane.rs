//! One terminal on screen: its size, its drawing, and what is typed into it.

use crate::alerts::Effect;
use crate::board::{now, Board, MAC};
use crate::look::{hsla, Look};
use crate::ui::px;
use gpui::{prelude::*, *};
use muxboard_core::links::shorten;
use muxboard_core::model::Id;
use muxboard_core::project::is_invisible;
use muxboard_core::protocol::Request;
use muxboard_term::{Button, CursorShape, Mods, Mouse, Screen, Style as CellStyle};
use std::time::{Duration, Instant};

/// Output is reported as dealt with in portions of this size. The daemon allows 1 MB to be open.
const ACK_BYTES: usize = 128 * 1024;
/// How long the size has to hold still before the program in the pane is told about it.
const SETTLE: Duration = Duration::from_millis(40);
/// Between the two sizes that make a full-screen program repaint. Sent together, it sees only the
/// last one, which is the one it already had.
const NUDGE: Duration = Duration::from_millis(150);
/// The daemon keeps 2 MB per pane. A replay near that size may have lost its beginning.
const REPLAY_MAYBE_CUT: usize = 2 * 1024 * 1024 - 8192;
/// Rows for what the system reports as a line of a wheel. Windows reports as many as the user has set
/// for a notch, and a Mac one for each.
const WHEEL_ROWS: f32 = if MAC { 3.0 } else { 1.0 };

pub struct Pane {
    pub screen: Screen,
    attached: bool,
    unacknowledged: usize,
    /// Where its text was last drawn.
    pub area: Bounds<Pixels>,
    /// Parts of a line that a touchpad has scrolled.
    scrolled: f32,
    settling: Option<Task<()>>,
    holding: Option<Task<()>>,
}

impl Pane {
    pub fn new(scrollback: usize, look: &Look) -> Pane {
        let screen = Screen::new(80, 24, scrollback, look.terminal.clone());
        Pane { screen, attached: false, unacknowledged: 0, area: Bounds::default(), scrolled: 0.0, settling: None, holding: None }
    }
}

pub(crate) fn mods(held: Modifiers) -> Mods {
    Mods { shift: held.shift, alt: held.alt, ctrl: held.control }
}

fn is_invisible_in_line(c: char) -> bool {
    !matches!(c, '\r' | '\t') && is_invisible(c)
}

/// The font of terminals and the size of its letters.
#[derive(Clone)]
pub struct Letters {
    font: Font,
    size: Pixels,
    pub cell: Size<Pixels>,
}

impl Letters {
    pub fn new(family: &str, size: f32, window: &Window) -> Letters {
        let family = match family {
            "" if MAC => "Menlo",
            "" => "Cascadia Mono",
            own => own,
        };
        let mut font = font(SharedString::from(family.to_string()));
        font.features = FontFeatures::disable_ligatures();
        // Signs such as check marks are plain text in a terminal, not colored pictures.
        let (plain, symbols) = if MAC { ("Menlo", "Apple Symbols") } else { ("Consolas", "Segoe UI Symbol") };
        font.fallbacks = Some(FontFallbacks::from_fonts(vec![plain.into(), symbols.into()]));
        let size = px(size);
        let text = window.text_system();
        let width = text.advance(text.resolve_font(&font), size, 'm').map_or(size * 0.6, |advance| advance.width);
        Letters { font, size, cell: gpui::size(width, (size * 1.4).round()) }
    }

    fn shape(&self, text: &str, style: &CellStyle, color: Hsla, window: &Window) -> ShapedLine {
        let mut font = self.font.clone();
        if style.bold {
            font.weight = FontWeight::BOLD;
        }
        if style.italic {
            font.style = FontStyle::Italic;
        }
        let run = TextRun {
            len: text.len(),
            font,
            color,
            background_color: None,
            underline: style.underline.then(|| UnderlineStyle { thickness: px(1.0), color: Some(color), wavy: false }),
            strikethrough: style.strike.then(|| StrikethroughStyle { thickness: px(1.0), color: Some(color) }),
        };
        window.text_system().shape_line(text.to_string().into(), self.size, &[run], Some(self.cell.width))
    }
}

/// What is painted of a pane in one frame, from the back to the front.
#[derive(Default)]
struct Frame {
    fills: Vec<PaintQuad>,
    lines: Vec<(Point<Pixels>, ShapedLine)>,
    under_links: Vec<PaintQuad>,
    cursor: Option<PaintQuad>,
    under_cursor: Option<(Point<Pixels>, ShapedLine)>,
    line_height: Pixels,
}

impl Frame {
    fn paint(self, window: &mut Window, cx: &mut App) {
        let height = self.line_height;
        let line = |(origin, line): (Point<Pixels>, ShapedLine), window: &mut Window, cx: &mut App| {
            let _ = line.paint(origin, height, TextAlign::Left, None, window, cx);
        };
        self.fills.into_iter().for_each(|quad| window.paint_quad(quad));
        self.lines.into_iter().for_each(|text| line(text, window, cx));
        self.under_links.into_iter().for_each(|quad| window.paint_quad(quad));
        self.cursor.into_iter().for_each(|quad| window.paint_quad(quad));
        self.under_cursor.into_iter().for_each(|text| line(text, window, cx));
    }
}

impl Board {
    /// The element that shows a pane's screen and takes the room it is given.
    pub(crate) fn terminal(&self, pane: Id, cx: &mut Context<Self>) -> impl IntoElement {
        let board = cx.entity();
        canvas(
            move |bounds, window, cx| board.update(cx, |board, cx| board.frame(pane, bounds, window, cx)),
            |_, frame, window, cx| frame.paint(window, cx),
        )
        .size_full()
    }

    fn frame(&mut self, id: Id, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> Frame {
        let letters = self.letters(window);
        let cell = letters.cell;
        let columns = ((bounds.size.width / cell.width) as usize).max(2);
        let rows = ((bounds.size.height / cell.height) as usize).max(1);
        self.fit(id, columns, rows, cx);
        self.refresh_find(id, cx);

        self.panes.get_mut(&id).into_iter().for_each(|pane| pane.area = bounds);
        let focused = self.front == Some(id) && self.is_in_use(window);
        let mut frame = Frame { line_height: cell.height, ..Frame::default() };
        let Some(pane) = self.panes.get(&id) else { return frame };
        let at = |column: usize, row: usize| bounds.origin + point(cell.width * column as f32, cell.height * row as f32);
        let drawn = pane.screen.rows();
        for (row, runs) in drawn.iter().enumerate() {
            for run in runs {
                let origin = at(run.column, row);
                if let Some(color) = run.style.background {
                    let area = size(cell.width * run.cells as f32, cell.height);
                    frame.fills.push(fill(Bounds::new(origin, area), hsla(color)));
                }
                if !run.text.trim().is_empty() || run.style.underline || run.style.strike {
                    let line = letters.shape(&run.text, &run.style, hsla(run.style.foreground), window);
                    frame.lines.push((origin, line));
                }
            }
        }
        let mut mark = |place: Vec<(usize, std::ops::Range<usize>)>, color: Hsla| {
            for (row, columns) in place {
                let area = size(cell.width * columns.len() as f32, cell.height);
                frame.fills.push(fill(Bounds::new(at(columns.start, row), area), color));
            }
        };
        if let Some(find) = self.find.as_ref().filter(|find| find.pane == id) {
            for (n, place) in find.found.iter().enumerate() {
                mark(pane.screen.shown(place), if n == find.at { self.look.found_here } else { self.look.found });
            }
        }
        mark(pane.screen.selected(), self.look.selection);
        if let Some(hovered) = self.hovered.as_ref().filter(|hovered| hovered.pane == id) {
            for (row, columns) in pane.screen.shown(&hovered.place) {
                let place = at(columns.start, row) + point(Pixels::ZERO, cell.height - px(2.0));
                let line = Bounds::new(place, size(cell.width * columns.len() as f32, px(1.0)));
                frame.under_links.push(fill(line, hsla(self.look.terminal.foreground)));
            }
        }
        if let Some(cursor) = pane.screen.cursor() {
            let color = hsla(self.look.terminal.cursor);
            let origin = at(cursor.column, cursor.row);
            let cells = |count: usize| Bounds::new(origin, size(cell.width * count as f32, cell.height));
            frame.cursor = Some(match cursor.shape {
                CursorShape::Beam => fill(Bounds::new(origin, size(px(2.0), cell.height)), color),
                CursorShape::Underline => {
                    fill(Bounds::new(origin + point(px(0.0), cell.height - px(2.0)), size(cell.width, px(2.0))), color)
                }
                _ if !focused => outline(cells(1), color, BorderStyle::Solid),
                _ => {
                    // The letter under a block shows through it.
                    let run = drawn[cursor.row].iter().find(|run| {
                        (run.column..run.column + run.cells).contains(&cursor.column)
                    });
                    let wide = run.is_some_and(|run| run.cells == 2 && run.text.chars().count() == 1);
                    let letter = run.and_then(|run| match wide {
                        true => Some(run.text.clone()),
                        false => run.text.chars().nth(cursor.column - run.column).map(String::from),
                    });
                    if let (Some(letter), Some(run)) = (letter, run) {
                        let line = letters.shape(&letter, &run.style, self.look.ground, window);
                        frame.under_cursor = Some((origin, line));
                    }
                    fill(cells(if wide { 2 } else { 1 }), color)
                }
            });
        }
        frame
    }

    /// Gives a pane's terminal this many columns and rows. The first time, it also asks for the
    /// pane's output, which only then has the width to be laid out in.
    fn fit(&mut self, id: Id, columns: usize, rows: usize, cx: &mut Context<Self>) {
        let Some(pane) = self.panes.get_mut(&id) else { return };
        let first = !std::mem::replace(&mut pane.attached, true);
        if !first && pane.screen.size() == (columns, rows) {
            return;
        }
        if cfg!(windows) {
            pane.screen.resize_as_console(columns, rows);
        } else {
            pane.screen.resize(columns, rows);
        }
        if first {
            self.send(Request::Attach { pane: id });
            self.tell_size(id, 0);
            return;
        }
        pane.settling = Some(cx.spawn(async move |board, cx| {
            cx.background_executor().timer(SETTLE).await;
            let _ = board.update(cx, |board, _| board.tell_size(id, 0));
        }));
    }

    fn tell_size(&mut self, id: Id, fewer_rows: usize) {
        let Some((columns, rows)) = self.panes.get(&id).map(|pane| pane.screen.size()) else { return };
        let (cols, rows) = (columns as u16, rows.saturating_sub(fewer_rows).max(1) as u16);
        self.send(Request::Resize { pane: id, cols, rows });
    }

    /// New output of a pane.
    pub(crate) fn output(&mut self, id: Id, data: &[u8], cx: &mut Context<Self>) {
        let Some(pane) = self.panes.get_mut(&id) else { return };
        let answers = pane.screen.feed(data);
        pane.unacknowledged += data.len();
        if pane.unacknowledged >= ACK_BYTES {
            let bytes = std::mem::take(&mut pane.unacknowledged);
            // There is no reply to this one.
            self.link.as_mut().map(|link| link.send(Request::Ack { pane: id, bytes }));
        }
        self.type_into(id, answers);
        self.moved_text(id);
        self.release_later(id, cx);
    }

    /// The text of a pane is not where it was.
    fn moved_text(&mut self, id: Id) {
        if let Some(find) = self.find.as_mut().filter(|find| find.pane == id) {
            find.stale = true;
        }
        self.scrolled(id);
    }

    /// Something else is under the mouse now.
    pub(crate) fn scrolled(&mut self, id: Id) {
        if self.hovered.as_ref().is_some_and(|hovered| hovered.pane == id) {
            self.hovered = None;
            self.cell = None;
        }
    }

    /// Everything there is of a pane's output. It comes again after the window fell behind.
    pub(crate) fn replay(&mut self, id: Id, data: &[u8], cx: &mut Context<Self>) {
        self.moved_text(id);
        let Some(pane) = self.panes.get_mut(&id) else { return };
        pane.screen.replay(data);
        if pane.screen.full_screen() || data.len() > REPLAY_MAYBE_CUT {
            self.tell_size(id, 1);
            cx.spawn(async move |board, cx| {
                cx.background_executor().timer(NUDGE).await;
                let _ = board.update(cx, |board, _| board.tell_size(id, 0));
            })
            .detach();
        }
        self.release_later(id, cx);
    }

    /// A program can hold back what it prints until it is complete, but not for ever.
    fn release_later(&mut self, id: Id, cx: &mut Context<Self>) {
        let Some(pane) = self.panes.get_mut(&id) else { return };
        pane.holding = pane.screen.held_until().map(|until| {
            cx.spawn(async move |board, cx| {
                cx.background_executor().timer(until.saturating_duration_since(Instant::now())).await;
                let _ = board.update(cx, |board, cx| {
                    let answers = board.panes.get_mut(&id).map(|pane| pane.screen.release()).unwrap_or_default();
                    board.type_into(id, answers);
                    cx.notify();
                });
            })
        });
    }

    pub(crate) fn type_into(&mut self, id: Id, data: Vec<u8>) {
        if let (false, Some(link)) = (data.is_empty(), &self.link) {
            link.write(id, data);
        }
    }

    /// Passes a key on to the program in front. Returns whether it means anything there.
    pub(crate) fn press(&mut self, stroke: &Keystroke, cx: &mut Context<Self>) -> bool {
        let Some(id) = self.front else { return false };
        let Some(state) = self.model.panes.get(&id) else { return false };
        let held = stroke.modifiers;
        if state.exit_code.is_some() {
            if stroke.key == "enter" {
                self.send(Request::RestartPane { pane: id });
                self.tell_size(id, 0); // It would start with a size of its own.
            }
            return true;
        }
        let agent = muxboard_core::status::is_agent(state);
        let Some(pane) = self.panes.get_mut(&id) else { return false };
        let mods = mods(held);
        let only_shift = mods == (Mods { shift: true, ..Mods::default() });
        if only_shift && matches!(stroke.key.as_str(), "pageup" | "pagedown") && !pane.screen.full_screen() {
            let page = pane.screen.size().1.saturating_sub(1).max(1) as i32;
            pane.screen.scroll(if stroke.key == "pageup" { page } else { -page });
            self.scrolled(id);
            cx.notify();
            return true;
        }
        let data = if agent && stroke.key == "enter" && only_shift {
            Some(b"\x1b\r".to_vec()) // Alt+Enter, which agents take as a new line.
        } else {
            pane.screen.key(&stroke.key, stroke.key_char.as_deref(), mods)
        };
        let Some(data) = data.filter(|_| !held.platform) else { return false };
        let back = pane.screen.scrolled().0 > 0;
        pane.screen.scroll_to_end();
        pane.screen.unselect(); // So that the next Ctrl+C is for the program again.
        if back {
            self.scrolled(id);
        }
        self.type_into(id, data);
        cx.notify();
        true
    }

    pub(crate) fn paste_clipboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.paste(&text, window, cx);
        }
    }

    /// Enters text as pasted. With a program that would run every line of it at once, the user is
    /// asked first.
    pub fn paste(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.front else { return };
        let Some(pane) = self.panes.get(&id) else { return };
        let data = pane.screen.paste(text);
        if !pane.screen.runs_when_pasted(text) {
            return self.type_into(id, data);
        }
        // What is shown is what would be sent, with nothing hidden behind a lot of blank space.
        let sent = String::from_utf8_lossy(&data).replace(is_invisible_in_line, "");
        let lines: Vec<&str> = sent.trim_end().split('\r').collect();
        let count = lines.len();
        let title = if count == 1 { "Paste and run this line?".into() } else { format!("Paste and run {count} lines?") };
        let short = |line: &&str| shorten(&line.split_whitespace().collect::<Vec<_>>().join(" "), 240);
        let shown: Vec<String> = lines.iter().take(8).map(short).collect();
        let more = if count > shown.len() { format!("\n… and {} more", count - shown.len()) } else { String::new() };
        let body = format!("This terminal runs a line as soon as it is pasted.\n\n{}{more}", shown.join("\n"));
        self.ask(title, body, &["Cancel", "Paste"], window, cx, move |board, answer, _, _| {
            if answer == Some(1) {
                board.type_into(id, data);
            }
        });
    }

    /// Where in a pane's text the pointer is, in columns and rows.
    pub(crate) fn text_at(&mut self, id: Id, position: Point<Pixels>, window: &Window) -> Option<(f32, usize)> {
        let cell = self.letters(window).cell;
        let from = position - self.panes.get(&id)?.area.origin;
        Some((from.x / cell.width, (from.y / cell.height).max(0.0) as usize))
    }

    /// Copies what is selected in a pane and ends the selection. Returns whether there was any.
    pub fn copy(&mut self, id: Id, cx: &mut Context<Self>) -> bool {
        let Some(pane) = self.panes.get_mut(&id) else { return false };
        let Some(text) = pane.screen.selected_text() else { return false };
        pane.screen.unselect();
        self.effect(Effect::Copy(text), cx);
        cx.notify();
        true
    }

    pub(crate) fn scroll(&mut self, id: Id, event: &ScrollEvent, window: &Window, cx: &mut Context<Self>) {
        let height = self.letters(window).cell.height;
        let place = self.text_at(id, event.position, window);
        let held = mods(event.modifiers);
        let Some(pane) = self.panes.get_mut(&id) else { return };
        // Windows and Macs turn the wheel sideways while Shift is held.
        let sideways = |x: f32, y: f32| if held.shift && y == 0.0 { x } else { y };
        pane.scrolled += match event.delta {
            ScrollDelta::Lines(lines) => sideways(lines.x, lines.y) * WHEEL_ROWS,
            ScrollDelta::Pixels(pixels) => sideways(pixels.x / height, pixels.y / height),
        };
        // Windows can be set to a screen for each notch, and reports a huge number for that.
        let screen = pane.screen.size().1 as f32;
        pane.scrolled = pane.scrolled.clamp(-screen, screen);
        let lines = pane.scrolled.trunc();
        pane.scrolled -= lines;
        if lines == 0.0 {
            return;
        }
        if let (true, false, Some((column, row))) = (pane.screen.follows_mouse(), held.shift, place) {
            let wheel = Mouse::Press(if lines > 0.0 { Button::WheelUp } else { Button::WheelDown });
            let notch = pane.screen.mouse(wheel, column.max(0.0) as usize, row, held).unwrap_or_default();
            self.type_into(id, notch.repeat(lines.abs() as usize));
        } else if pane.screen.full_screen() {
            // There is nothing to scroll back to, so the program is asked to scroll itself.
            let key = if lines > 0.0 { "up" } else { "down" };
            let press = pane.screen.key(key, None, Mods::default()).unwrap_or_default();
            self.type_into(id, press.repeat(lines.abs() as usize));
        } else {
            pane.screen.scroll(lines as i32);
            self.scrolled(id);
            if self.entered_cell(id, event.position, window) {
                self.look_for_link(id, cx);
            }
        }
        cx.notify();
    }

    /// The letters terminals are drawn with, measured once.
    pub(crate) fn letters(&mut self, window: &Window) -> Letters {
        let size = self.text_size();
        self.letters.get_or_insert_with(|| Letters::new(&self.config.font_family, size, window)).clone()
    }

    /// The size of the text in terminals, with the steps that it was made larger or smaller by.
    pub fn text_size(&self) -> f32 {
        (self.config.font_size + self.memo.zoom as f32).clamp(6.0, 72.0)
    }

    /// The time that waits are counted up to.
    pub(crate) fn time(&self) -> u64 {
        self.clock.unwrap_or_else(now)
    }
}

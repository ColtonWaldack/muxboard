//! One pane's screen and what has scrolled off it.

use crate::color::{mix, readable, Theme};
use crate::keys::{self, Mods};
use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::test::TermSize; // A plain size. It is public, whatever its place says.
use alacritty_terminal::term::{Config, Osc52, Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Processor, Rgb};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Instant;

/// How much of dim text gives way to what is behind it.
const DIM: f64 = 0.4;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Style {
    pub foreground: Rgb,
    /// None where the pane's own background shows.
    pub background: Option<Rgb>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
}

/// Neighbouring cells of one style. A character that is not simply one cell has a run of its own,
/// so that whatever width a font gives it, what follows still starts in its column.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub column: usize,
    pub cells: usize,
    pub text: String,
    pub style: Style,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cursor {
    pub row: usize,
    pub column: usize,
    pub shape: CursorShape,
}

/// How much a click takes at once.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pick {
    Letters,
    Word,
    Line,
}

/// Passes on what the terminal has to say while it takes in output.
struct Outbox(Sender<Event>);

impl EventListener for Outbox {
    fn send_event(&self, event: Event) {
        let _ = self.0.send(event);
    }
}

pub struct Screen {
    term: Term<Outbox>,
    parser: Processor,
    events: Receiver<Event>,
    scrollback: usize,
    theme: Theme,
}

impl Screen {
    pub fn new(columns: usize, rows: usize, scrollback: usize, theme: Theme) -> Screen {
        let (outbox, events) = channel();
        // A program must not get at the clipboard: what it prints can come from anywhere.
        let config = Config { scrolling_history: scrollback, osc52: Osc52::Disabled, ..Config::default() };
        let term = Term::new(config, &TermSize::new(columns, rows), Outbox(outbox));
        Screen { term, parser: Processor::new(), events, scrollback, theme }
    }

    /// Takes in output. Returns the terminal's answers to what the program asked in it.
    pub fn feed(&mut self, output: &[u8]) -> Vec<u8> {
        self.parser.advance(&mut self.term, output);
        self.answers()
    }

    /// Starts over with a pane's earlier output. What was asked in it was answered at the time.
    pub fn replay(&mut self, output: &[u8]) {
        let (columns, rows) = self.size();
        *self = Screen::new(columns, rows, self.scrollback, self.theme.clone());
        self.feed(output);
    }

    fn answers(&mut self) -> Vec<u8> {
        let mut answers = String::new();
        for event in self.events.try_iter() {
            match event {
                Event::PtyWrite(text) => answers += &text,
                Event::ColorRequest(number, answer) => {
                    answers += &answer(self.term.colors()[number].unwrap_or_else(|| self.theme.numbered(number)));
                }
                // The background process reads titles and bells from the output itself.
                _ => {}
            }
        }
        answers.into_bytes()
    }

    /// Until when the program holds back what it has printed, if it does. Call `release` then.
    pub fn held_until(&self) -> Option<Instant> {
        self.parser.sync_timeout().sync_timeout()
    }

    /// Shows what the program held back for longer than it may. Answers like `feed`.
    pub fn release(&mut self) -> Vec<u8> {
        self.parser.stop_sync(&mut self.term);
        self.answers()
    }

    pub fn size(&self) -> (usize, usize) {
        (self.term.columns(), self.term.screen_lines())
    }

    pub fn resize(&mut self, columns: usize, rows: usize) {
        self.term.resize(TermSize::new(columns, rows));
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
    }

    /// Whether a program has taken over the whole screen, as an editor does.
    pub fn full_screen(&self) -> bool {
        self.term.mode().contains(TermMode::ALT_SCREEN)
    }

    /// Shows earlier output, or with a negative number later output.
    pub fn scroll(&mut self, rows: i32) {
        self.term.scroll_display(Scroll::Delta(rows));
    }

    pub fn scroll_to_end(&mut self) {
        self.term.scroll_display(Scroll::Bottom);
    }

    /// What is on screen, row by row, without the blank space at the end of each.
    pub fn rows(&self) -> Vec<Vec<Run>> {
        let grid = self.term.grid();
        let mut rows: Vec<Vec<Run>> = vec![Vec::new(); grid.screen_lines()];
        let mut joinable = false;
        for cell in grid.display_iter() {
            if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            let row = &mut rows[(cell.point.line.0 + grid.display_offset() as i32) as usize];
            let style = self.style(&cell);
            // Alacritty keeps a tab in the cell it started from.
            let shown = if cell.c == '\t' || cell.flags.contains(Flags::HIDDEN) { ' ' } else { cell.c };
            let marks = cell.zerowidth().unwrap_or_default();
            let cells = if cell.flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 };
            let single = cells == 1 && marks.is_empty();
            match row.last_mut() {
                Some(run) if joinable && single && run.style == style => {
                    run.text.push(shown);
                    run.cells += 1;
                }
                _ => {
                    let text = std::iter::once(shown).chain(marks.iter().copied()).collect();
                    row.push(Run { column: cell.point.column.0, cells, text, style });
                }
            }
            joinable = single;
        }
        rows.iter_mut().for_each(trim);
        rows
    }

    fn style(&self, cell: &Cell) -> Style {
        let colors = self.term.colors();
        let has = |flags| cell.flags.intersects(flags);
        let bright = |color| match color {
            Color::Named(name) if has(Flags::BOLD) && (name as usize) < 8 => Color::Indexed(name as u8 + 8),
            Color::Indexed(index @ 0..=7) if has(Flags::BOLD) => Color::Indexed(index + 8),
            other => other,
        };
        let mut text = self.theme.color(bright(cell.fg), colors);
        let mut behind = self.theme.color(cell.bg, colors);
        let inverse = has(Flags::INVERSE);
        if inverse {
            std::mem::swap(&mut text, &mut behind);
        }
        text = readable(text, behind);
        if has(Flags::DIM) {
            text = mix(text, behind, DIM);
        }
        let own = inverse || cell.bg != Color::Named(NamedColor::Background);
        Style {
            foreground: text,
            background: own.then_some(behind),
            bold: has(Flags::BOLD),
            italic: has(Flags::ITALIC),
            underline: has(Flags::ALL_UNDERLINES),
            strike: has(Flags::STRIKEOUT),
        }
    }

    /// The text of each row, without the blank space at its end.
    pub fn text(&self) -> Vec<String> {
        self.rows().iter().map(|row| row.iter().map(|run| run.text.as_str()).collect()).collect()
    }

    /// Where the cursor is, if it is to be seen.
    pub fn cursor(&self) -> Option<Cursor> {
        let content = self.term.renderable_content();
        let row = (content.cursor.point.line.0 + content.display_offset as i32) as usize;
        let seen = content.cursor.shape != CursorShape::Hidden && row < self.term.screen_lines();
        seen.then_some(Cursor { row, column: content.cursor.point.column.0, shape: content.cursor.shape })
    }

    /// What to send the program for pasted text.
    pub fn paste(&self, text: &str) -> Vec<u8> {
        // Without control characters, which a terminal takes for keys. One of them ends the paste,
        // and what follows would then run as if it was typed.
        let clean: String = text.replace("\r\n", "\r").replace('\n', "\r");
        let clean: String = clean.chars().filter(|c| matches!(c, '\r' | '\t') || !c.is_control()).collect();
        match self.term.mode().contains(TermMode::BRACKETED_PASTE) {
            true => format!("\x1b[200~{clean}\x1b[201~").into_bytes(),
            false => clean.into_bytes(),
        }
    }

    /// Whether the program would run this right away, because it cannot tell pasted from typed.
    pub fn runs_when_pasted(&self, text: &str) -> bool {
        text.contains(['\r', '\n']) && !self.term.mode().contains(TermMode::BRACKETED_PASTE)
    }

    /// The cell at a place on screen, and which half of it.
    fn cell_at(&self, column: f32, row: usize) -> (Point, Side) {
        let last = self.term.last_column();
        let row = row.min(self.term.screen_lines() - 1);
        let line = Line(row as i32 - self.term.grid().display_offset() as i32);
        let column = column.max(0.0);
        if column as usize > last.0 {
            return (Point::new(line, last), Side::Right);
        }
        let side = if column.fract() < 0.5 { Side::Left } else { Side::Right };
        (Point::new(line, Column(column as usize)), side)
    }

    /// Starts a selection at a place on screen, counted in columns and rows.
    pub fn select(&mut self, pick: Pick, column: f32, row: usize) {
        let kind = match pick {
            Pick::Letters => SelectionType::Simple,
            Pick::Word => SelectionType::Semantic,
            Pick::Line => SelectionType::Lines,
        };
        let (point, side) = self.cell_at(column, row);
        self.term.selection = Some(Selection::new(kind, point, side));
    }

    pub fn select_to(&mut self, column: f32, row: usize) {
        let (point, side) = self.cell_at(column, row);
        if let Some(selection) = &mut self.term.selection {
            selection.update(point, side);
        }
    }

    pub fn unselect(&mut self) {
        self.term.selection = None;
    }

    pub fn selected_text(&self) -> Option<String> {
        self.term.selection_to_string().filter(|text| !text.is_empty())
    }

    /// The selected columns of each row on screen that has any.
    pub fn selected(&self) -> Vec<(usize, std::ops::Range<usize>)> {
        let Some(range) = self.term.selection.as_ref().and_then(|selection| selection.to_range(&self.term)) else {
            return vec![];
        };
        let offset = self.term.grid().display_offset() as i32;
        let columns = self.term.columns();
        let rows = 0..self.term.screen_lines() as i32;
        rows.filter(|row| (range.start.line.0..=range.end.line.0).contains(&(row - offset)))
            .map(|row| {
                let first = if row - offset == range.start.line.0 { range.start.column.0 } else { 0 };
                let end = if row - offset == range.end.line.0 { range.end.column.0 + 1 } else { columns };
                (row as usize, first..end)
            })
            .collect()
    }

    /// What to send the program for a key. `text` is what the key types, if anything.
    pub fn key(&self, key: &str, text: Option<&str>, mods: Mods) -> Option<Vec<u8>> {
        keys::bytes(key, text, mods, self.term.mode().contains(TermMode::APP_CURSOR))
    }
}

/// Takes the blank space off the end of a row, where there is nothing to see of it.
fn trim(row: &mut Vec<Run>) {
    while let Some(run) = row.last_mut() {
        if run.style.background.is_some() || run.style.underline || run.style.strike {
            return;
        }
        let kept = run.text.trim_end_matches(' ').len();
        run.cells -= run.text.len() - kept;
        run.text.truncate(kept);
        if kept > 0 {
            return;
        }
        row.pop();
    }
}

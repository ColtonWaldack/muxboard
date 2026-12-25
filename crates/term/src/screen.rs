//! One pane's screen and what has scrolled off it.

use crate::color::{mix, readable, Theme};
use crate::keys::{self, Mods};
use crate::mouse::{self, Mouse};
use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Direction, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::search::{RegexIter, RegexSearch};
use alacritty_terminal::term::test::TermSize; // A plain size. It is public, whatever its place says.
use alacritty_terminal::term::{Config, Osc52, Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Processor, Rgb};
use std::ops::Range;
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

/// Text that was found, from its first to its last cell.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    first: Point,
    last: Point,
}

/// A line as the program printed it, joined where it was wrapped.
#[derive(Debug, Clone, PartialEq)]
pub struct WholeLine {
    pub text: String,
    /// Which of its characters was asked for.
    pub at: usize,
    /// The cell of every character.
    cells: Vec<Point>,
}

impl WholeLine {
    pub fn part(&self, characters: &Range<usize>) -> Option<Place> {
        Some(Place { first: *self.cells.get(characters.start)?, last: *self.cells.get(characters.end.checked_sub(1)?)? })
    }
}

/// More matches than this are not counted.
pub const MOST_FOUND: usize = 1000;
/// A line that was wrapped is not read further than this many rows up and down.
const WRAPPED_ROWS: i32 = 30;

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

/// The longest title, link or the like that is taken in. The parser would keep any length.
const LONGEST_TEXT: usize = 4096;
/// More accents than this on one letter are not shown. The terminal would keep any number.
const MOST_MARKS: usize = 16;
/// How much text beyond ASCII comes in before letters with too many accents are looked for.
const SWEEP: usize = 4 * 1024 * 1024;

/// Where in a sequence the output is.
#[derive(Clone, Copy)]
enum Within {
    Text,
    Escape,
    /// In a title, a link or the like (an OSC), and how far.
    Long(usize),
}

impl Within {
    /// Goes on by one byte. Returns whether to take it in.
    fn takes(&mut self, byte: u8) -> bool {
        *self = match (*self, byte) {
            (_, 0x1b) => Within::Escape,
            (_, 0x18 | 0x1a) => Within::Text,
            (Within::Escape, b']') => Within::Long(0),
            (Within::Escape, 0x00..=0x1f | 0x7f..) => Within::Escape,
            (Within::Long(length), byte) if byte != 0x07 => Within::Long(length + 1),
            _ => Within::Text,
        };
        !matches!(self, Within::Long(length) if *length > LONGEST_TEXT)
    }
}

pub struct Screen {
    term: Term<Outbox>,
    within: Within,
    unswept: usize,
    parser: Processor,
    events: Receiver<Event>,
    scrollback: usize,
    theme: Theme,
}

impl Screen {
    pub fn new(columns: usize, rows: usize, scrollback: usize, theme: Theme) -> Screen {
        let (outbox, events) = channel();
        // `config` keeps programs from the clipboard: what they print can come from anywhere.
        let term = Term::new(Screen::config(scrollback), &TermSize::new(columns, rows), Outbox(outbox));
        Screen { term, within: Within::Text, unswept: 0, parser: Processor::new(), events, scrollback, theme }
    }

    fn config(scrollback: usize) -> Config {
        Config { scrolling_history: scrollback, osc52: Osc52::Disabled, ..Config::default() }
    }

    /// Changes how many lines are kept.
    pub fn set_scrollback(&mut self, scrollback: usize) {
        if self.scrollback != scrollback {
            self.scrollback = scrollback;
            self.term.set_options(Screen::config(scrollback));
        }
    }

    /// Takes in output. Returns the terminal's answers to what the program asked in it.
    pub fn feed(&mut self, output: &[u8]) -> Vec<u8> {
        let output: Vec<u8> = output.iter().copied().filter(|byte| self.within.takes(*byte)).collect();
        self.parser.advance(&mut self.term, &output);
        self.unswept += output.iter().filter(|byte| !byte.is_ascii()).count();
        if self.unswept > SWEEP {
            self.unswept = 0;
            self.sweep();
        }
        self.answers()
    }

    /// Takes accents off the letters that have too many, which would otherwise fill the memory.
    fn sweep(&mut self) {
        let (first, last, columns) = (self.term.topmost_line().0, self.term.bottommost_line().0, self.term.columns());
        let grid = self.term.grid_mut();
        for line in first..=last {
            for column in 0..columns {
                let cell = &mut grid[Line(line)][Column(column)];
                let Some(marks) = cell.zerowidth().filter(|marks| marks.len() > MOST_MARKS) else { continue };
                let kept = marks[..MOST_MARKS].to_vec();
                let (link, underline) = (cell.hyperlink(), cell.underline_color());
                cell.extra = None;
                kept.into_iter().for_each(|mark| cell.push_zerowidth(mark));
                cell.set_hyperlink(link);
                cell.set_underline_color(underline);
            }
        }
    }

    /// Starts over with a pane's earlier output. What was asked in it was answered at the time.
    pub fn replay(&mut self, output: &[u8]) {
        let (columns, rows) = self.size();
        *self = Screen::new(columns, rows, self.scrollback, self.theme.clone());
        self.feed(output);
        self.release(); // Else what was held back at its end would be answered later.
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

    /// Changes the size as the console of Windows does. What is on screen stays at its top, and
    /// goes off there only if it does not fit. Without this, what the console prints next would end
    /// up in the wrong rows.
    pub fn resize_as_console(&mut self, columns: usize, rows: usize) {
        if self.full_screen() {
            return self.resize(columns, rows);
        }
        // How many lines are on screen, and how much of the first one has scrolled off already.
        let last = self.last_row();
        let lines = (0..=last).filter(|row| *row == last || !self.goes_on(*row)).count();
        let first = self.start_of(0);
        let off = first.unsigned_abs() as usize * self.term.columns();

        self.resize(columns, rows);
        let last = self.last_row();
        let mut top = self.start_of(last);
        for _ in 1..lines {
            top = self.start_of((top - 1).max(self.term.topmost_line().0));
        }
        let top = (top + (off / columns) as i32).min(last);
        let rows = rows as i32;
        let down = if last - top < rows { -top } else { rows - 1 - last };
        if down > 0 {
            // More rows come from the scrollback, and those that go again are the empty ones.
            self.resize(columns, (rows + down) as usize);
            self.resize(columns, rows as usize);
        } else if down < 0 {
            let grid = self.term.grid_mut();
            grid.scroll_up(&(Line(0)..Line(rows)), -down as usize);
            grid.cursor.point.line += down;
        }
    }

    /// The last row with something in it, or that of the cursor.
    fn last_row(&self) -> i32 {
        let grid = self.term.grid();
        let filled = |row: &i32| (0..self.term.columns()).any(|column| !matches!(grid[Line(*row)][Column(column)].c, ' ' | '\t'));
        let below = (grid.cursor.point.line.0 + 1..self.term.screen_lines() as i32).rev().find(filled);
        below.unwrap_or(grid.cursor.point.line.0)
    }

    /// Whether the line in a row goes on in the next.
    fn goes_on(&self, row: i32) -> bool {
        self.term.grid()[Line(row)][self.term.last_column()].flags.contains(Flags::WRAPLINE)
    }

    /// The row in which the line starts that a row belongs to.
    fn start_of(&self, mut row: i32) -> i32 {
        while row > self.term.topmost_line().0 && self.goes_on(row - 1) {
            row -= 1;
        }
        row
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

    /// How many rows it is scrolled back, and how many there are to scroll back.
    pub fn scrolled(&self) -> (usize, usize) {
        (self.term.grid().display_offset(), self.term.grid().history_size())
    }

    /// Whether the program wants to be told about the mouse.
    pub fn follows_mouse(&self) -> bool {
        self.term.mode().intersects(TermMode::MOUSE_MODE)
    }

    /// What to send the program about the mouse, if it asked for that.
    pub fn mouse(&self, mouse: Mouse, column: usize, row: usize, mods: Mods) -> Option<Vec<u8>> {
        mouse::bytes(mouse, column, row, mods, *self.term.mode())
    }

    /// What to send the program when the keyboard comes to it or leaves it, if it asked for that.
    pub fn focused(&self, on: bool) -> Option<Vec<u8>> {
        let sent: &[u8] = if on { b"\x1b[I" } else { b"\x1b[O" };
        self.term.mode().contains(TermMode::FOCUS_IN_OUT).then(|| sent.to_vec())
    }

    // ---------- finding ----------

    /// Finds text in everything there is, from the oldest to the newest. Case does not matter.
    pub fn find(&self, text: &str) -> Vec<Place> {
        if text.is_empty() {
            return vec![];
        }
        let special = |c: char| r"\.+*?()|[]{}^$#&-~".contains(c);
        let plain: String = text.chars().flat_map(|c| special(c).then_some('\\').into_iter().chain([c])).collect();
        let Ok(mut pattern) = RegexSearch::new(&format!("(?i){plain}")) else { return vec![] };
        let first = Point::new(self.term.topmost_line(), Column(0));
        let last = Point::new(self.term.bottommost_line(), self.term.last_column());
        // From the end, as with very many the newest are the ones to have.
        let found = RegexIter::new(last, first, Direction::Left, &self.term, &mut pattern);
        let mut found: Vec<Place> = found.take(MOST_FOUND).map(|found| Place { first: *found.start(), last: *found.end() }).collect();
        found.reverse();
        found
    }

    /// Scrolls to where a place is seen.
    pub fn show(&mut self, place: &Place) {
        self.term.scroll_to_point(place.first);
    }

    /// The columns that a place takes in each row on screen.
    pub fn shown(&self, place: &Place) -> Vec<(usize, Range<usize>)> {
        let offset = self.term.grid().display_offset() as i32;
        let rows = (place.first.line.0 + offset).max(0)..=(place.last.line.0 + offset).min(self.term.screen_lines() as i32 - 1);
        rows.map(|row| {
            let line = row - offset;
            let from = if line == place.first.line.0 { place.first.column.0 } else { 0 };
            let to = if line == place.last.line.0 { place.last.column.0 + 1 } else { self.term.columns() };
            (row as usize, from..to)
        })
        .collect()
    }

    fn point(&self, column: usize, row: usize) -> Option<Point> {
        let inside = column < self.term.columns() && row < self.term.screen_lines();
        inside.then(|| Point::new(Line(row as i32 - self.term.grid().display_offset() as i32), Column(column)))
    }

    /// The line at a place on screen.
    pub fn line_at(&self, column: usize, row: usize) -> Option<WholeLine> {
        let point = self.point(column, row)?;
        let grid = self.term.grid();
        let first = self.term.line_search_left(point).line.max(point.line - WRAPPED_ROWS);
        let last = self.term.line_search_right(point).line.min(point.line + WRAPPED_ROWS);
        let mut whole = WholeLine { text: String::new(), at: 0, cells: vec![] };
        for line in first.0..=last.0 {
            for column in 0..self.term.columns() {
                let at = Point::new(Line(line), Column(column));
                let cell = &grid[at];
                if at == point {
                    whole.at = whole.cells.len();
                }
                if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                    continue;
                }
                whole.text.push(if cell.c == '\t' { ' ' } else { cell.c });
                whole.cells.push(at);
            }
        }
        Some(whole)
    }

    /// Where a link that the program made leads, and all of the text that belongs to it.
    pub fn address_at(&self, column: usize, row: usize) -> Option<(String, Place)> {
        let link = self.term.grid()[self.point(column, row)?].hyperlink()?;
        let line = self.line_at(column, row)?;
        let same = |cell: &&Point| self.term.grid()[**cell].hyperlink().as_ref() == Some(&link);
        let at = line.at.min(line.cells.len() - 1);
        let first = line.cells[..=at].iter().rev().take_while(same).last()?;
        let last = line.cells[at..].iter().take_while(same).last()?;
        Some((link.uri().to_string(), Place { first: *first, last: *last }))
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
            let marks = &marks[..marks.len().min(MOST_MARKS)];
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

    /// Everything there is, from the oldest line on, joined where lines were wrapped.
    pub fn all_text(&self) -> String {
        self.term.bounds_to_string(Point::new(self.term.topmost_line(), Column(0)), Point::new(self.term.bottommost_line(), self.term.last_column()))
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
    pub fn selected(&self) -> Vec<(usize, Range<usize>)> {
        let range = self.term.selection.as_ref().and_then(|selection| selection.to_range(&self.term));
        range.map(|range| self.shown(&Place { first: range.start, last: range.end })).unwrap_or_default()
    }

    pub fn has_selection(&self) -> bool {
        self.term.selection.as_ref().is_some_and(|selection| !selection.is_empty())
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

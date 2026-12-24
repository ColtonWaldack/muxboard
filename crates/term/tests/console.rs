//! Changing the size as the console of Windows does. It keeps no lines that have scrolled off, and
//! what it prints next is for where it takes the text to be.

use muxboard_term::{Screen, Theme};

fn screen(columns: usize, rows: usize, output: &str) -> Screen {
    let mut screen = Screen::new(columns, rows, 100, Theme::default());
    screen.feed(output.as_bytes());
    screen
}

/// The rows on screen that have text, the row and column of the cursor, and how much has scrolled off.
fn seen(screen: &Screen) -> (Vec<String>, (usize, usize), usize) {
    let mut rows = screen.text();
    rows.truncate(rows.iter().rposition(|row| !row.is_empty()).map_or(0, |last| last + 1));
    let cursor = screen.cursor().unwrap();
    (rows, (cursor.row, cursor.column), screen.scrolled().1)
}

fn rows(rows: &[&str]) -> Vec<String> {
    rows.iter().map(|row| row.to_string()).collect()
}

#[test]
fn a_line_that_no_longer_fits_wraps_below_and_not_into_the_scrollback() {
    let mut screen = screen(20, 5, "folder/project> ");
    screen.resize_as_console(10, 5);
    assert_eq!(seen(&screen), (rows(&["folder/pro", "ject>"]), (1, 6), 0));
    screen.resize_as_console(20, 5);
    assert_eq!(seen(&screen), (rows(&["folder/project>"]), (0, 16), 0));
}

#[test]
fn what_has_scrolled_off_stays_there_when_lines_get_shorter() {
    let mut screen = screen(10, 4, "1\r\n2\r\n3\r\n4\r\n12345678901234567890> ");
    assert_eq!(seen(&screen), (rows(&["4", "1234567890", "1234567890", ">"]), (3, 2), 3));
    screen.resize_as_console(30, 4);
    assert_eq!(seen(&screen), (rows(&["4", "12345678901234567890>"]), (1, 22), 3));
    screen.resize_as_console(10, 4);
    assert_eq!(seen(&screen), (rows(&["4", "1234567890", "1234567890", ">"]), (3, 2), 3));
}

#[test]
fn what_does_not_fit_goes_off_at_the_top() {
    let mut screen = screen(20, 3, "one\r\ntwo\r\nfolder/project> ");
    screen.resize_as_console(10, 3);
    assert_eq!(seen(&screen), (rows(&["two", "folder/pro", "ject>"]), (2, 6), 1));
}

#[test]
fn a_higher_screen_gets_its_room_at_the_bottom() {
    let mut screen = screen(10, 3, "1\r\n2\r\n3\r\n4\r\n> ");
    assert_eq!(seen(&screen), (rows(&["3", "4", ">"]), (2, 2), 2));
    screen.resize_as_console(10, 5);
    assert_eq!(seen(&screen), (rows(&["3", "4", ">"]), (2, 2), 2));
    screen.resize_as_console(10, 2);
    assert_eq!(seen(&screen), (rows(&["4", ">"]), (1, 2), 3));
}

#[test]
fn a_program_that_has_the_whole_screen_is_left_alone() {
    let mut screen = screen(10, 3, "shell\r\n\x1b[?1049h\x1b[Hfull");
    screen.resize_as_console(5, 2);
    assert_eq!(seen(&screen).0, rows(&["full"]));
}

//! Finding text and links, on screen and in what has scrolled off it.

use muxboard_term::{Screen, Theme};

fn screen(columns: usize, rows: usize, output: &str) -> Screen {
    let mut screen = Screen::new(columns, rows, 100, Theme::default());
    screen.feed(output.as_bytes());
    screen
}

#[test]
fn text_is_found_in_the_scrollback_too_whatever_its_case() {
    let mut screen = screen(20, 3, "Error one\r\n2\r\n3\r\nan error, ERROR\r\n5\r\n6");
    let found = screen.find("error");
    assert_eq!(found.len(), 3);
    assert_eq!(screen.shown(&found[0]), [], "it has scrolled off");
    screen.show(&found[0]);
    assert_eq!(screen.shown(&found[0]), [(0, 0..5)]);
    assert_eq!(screen.scrolled(), (3, 3));
    screen.scroll_to_end();
    assert_eq!(screen.scrolled(), (0, 3));
    assert_eq!(screen.shown(&found[1]), [(0, 3..8)]);
    assert_eq!(screen.shown(&found[2]), [(0, 10..15)]);
}

#[test]
fn what_is_looked_for_is_plain_text() {
    let screen = screen(30, 3, "a.b (x) [y] $1 C:\\dir");
    for text in ["a.b", "(x)", "[y]", "$1", "\\d", "C:\\dir"] {
        assert_eq!(screen.find(text).len(), 1, "{text}");
    }
    assert!(screen.find("a.x").is_empty() && screen.find(".*").is_empty() && screen.find("").is_empty());
}

#[test]
fn a_match_that_was_wrapped_covers_both_rows() {
    let screen = screen(10, 3, "12345678needle");
    let found = screen.find("needle");
    assert_eq!(screen.shown(&found[0]), [(0, 8..10), (1, 0..4)]);
}

#[test]
fn a_line_that_was_wrapped_is_read_whole() {
    let screen = screen(10, 4, "first\r\nsee 漢 src/main.rs:12 ok");
    let line = screen.line_at(1, 2).unwrap();
    assert_eq!(line.text.trim_end(), "see 漢 src/main.rs:12 ok");
    let start = line.text.chars().take_while(|c| *c != 's' || line.text.is_empty()).count();
    assert_eq!(start, 0, "the line starts with an s");
    let at = line.text.chars().collect::<Vec<_>>().windows(4).position(|four| four == ['s', 'r', 'c', '/']).unwrap();
    assert!((at..at + 14).contains(&line.at), "the pointer is in the name");
    assert_eq!(screen.shown(&line.part(&(at..at + 14)).unwrap()), [(1, 7..10), (2, 0..10), (3, 0..1)]);
    assert!(screen.line_at(5, 9).is_none(), "there is no such row");
}

#[test]
fn a_link_that_a_program_makes_says_where_it_leads() {
    let screen = screen(40, 3, "go \x1b]8;;https://example.com/x\x1b\\here\x1b]8;;\x1b\\ now");
    let (address, place) = screen.address_at(5, 0).unwrap();
    assert_eq!(address, "https://example.com/x");
    assert_eq!(screen.shown(&place), [(0, 3..7)]);
    assert!(screen.address_at(1, 0).is_none() && screen.address_at(8, 0).is_none());
}

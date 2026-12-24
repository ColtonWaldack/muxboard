//! Selecting text with the mouse and copying it.

use muxboard_term::{Pick, Rgb, Screen, Theme};

fn screen(output: &str) -> Screen {
    let black = Rgb { r: 0, g: 0, b: 0 };
    let theme = Theme { foreground: black, background: black, cursor: black, ansi: [black; 16] };
    let mut screen = Screen::new(10, 4, 100, theme);
    screen.feed(output.as_bytes());
    screen
}

#[test]
fn a_drag_selects_the_letters_it_goes_over() {
    let mut screen = screen("one two\r\nthree");
    screen.select(Pick::Letters, 4.2, 0);
    assert_eq!((screen.selected_text(), screen.selected()), (None, vec![]), "a click alone selects nothing");
    screen.select_to(1.8, 1);
    assert_eq!(screen.selected_text().as_deref(), Some("two\nth"));
    assert_eq!(screen.selected(), [(0, 4..10), (1, 0..2)]);
    screen.select_to(4.4, 0);
    assert_eq!(screen.selected_text(), None, "it did not get past the half of a letter");
}

#[test]
fn two_clicks_take_the_word_and_three_the_line() {
    let mut screen = screen("cd src/app now");
    screen.select(Pick::Word, 5.0, 0);
    assert_eq!(screen.selected_text().as_deref(), Some("src/app"), "a path is one word, also where it wraps");
    screen.select(Pick::Line, 1.0, 1);
    assert_eq!(screen.selected_text().as_deref(), Some("cd src/app now\n"));
    screen.unselect();
    assert_eq!(screen.selected_text(), None);
}

#[test]
fn a_selection_stays_on_its_text_when_that_moves() {
    let mut screen = screen("a\r\nb\r\nc\r\nd");
    screen.select(Pick::Line, 0.0, 1);
    screen.feed(b"\r\ne");
    assert_eq!(screen.selected_text().as_deref(), Some("b\n"));
    assert_eq!(screen.selected(), [(0, 0..10)]);
    screen.feed(b"\r\nf");
    assert_eq!(screen.selected(), [], "it is above what is shown");
    screen.scroll(1);
    assert_eq!(screen.selected(), [(0, 0..10)]);
}

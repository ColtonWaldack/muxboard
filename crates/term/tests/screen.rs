//! What a pane's output looks like once the terminal has taken it in.

use muxboard_term::{Cursor, CursorShape, Rgb, Run, Screen, Style, Theme};

const fn rgb(hex: u32) -> Rgb {
    Rgb { r: (hex >> 16) as u8, g: (hex >> 8) as u8, b: hex as u8 }
}

/// Plain colors that are easy to tell apart, all of them readable on black.
#[rustfmt::skip]
const THEME: Theme = Theme {
    foreground: rgb(0xeeeeee),
    background: rgb(0x000000),
    cursor: rgb(0xffffff),
    ansi: [
        rgb(0x999999), rgb(0xff8080), rgb(0x80ff80), rgb(0xffff80), rgb(0x8080ff), rgb(0xff80ff), rgb(0x80ffff), rgb(0xcccccc),
        rgb(0xaaaaaa), rgb(0xffa0a0), rgb(0xa0ffa0), rgb(0xffffa0), rgb(0xa0a0ff), rgb(0xffa0ff), rgb(0xa0ffff), rgb(0xffffff),
    ],
};
const PLAIN: Style =
    Style { foreground: THEME.foreground, background: None, bold: false, italic: false, underline: false, strike: false };

fn screen(output: &str) -> Screen {
    let mut screen = Screen::new(20, 4, 100, THEME);
    screen.feed(output.as_bytes());
    screen
}

fn run(column: usize, cells: usize, text: &str, style: Style) -> Run {
    Run { column, cells, text: text.to_string(), style }
}

fn first_row(output: &str) -> Vec<Run> {
    screen(output).rows().remove(0)
}

#[test]
fn text_lands_in_rows_and_blank_space_is_not_drawn() {
    let rows = screen("one\r\n\r\n  two").rows();
    assert_eq!(rows, [vec![run(0, 3, "one", PLAIN)], vec![], vec![run(0, 5, "  two", PLAIN)], vec![]]);
}

#[test]
fn a_change_of_style_starts_a_new_run() {
    let red = Style { foreground: THEME.ansi[1], ..PLAIN };
    let styled = Style { italic: true, underline: true, strike: true, ..PLAIN };
    assert_eq!(first_row("a\x1b[31mbc\x1b[0md"), [run(0, 1, "a", PLAIN), run(1, 2, "bc", red), run(3, 1, "d", PLAIN)]);
    assert_eq!(first_row("\x1b[3;4;9mx"), [run(0, 1, "x", styled)]);
}

#[test]
fn colors_come_from_the_theme_the_palette_or_the_program() {
    let color = |output| first_row(output)[0].style.foreground;
    assert_eq!(color("\x1b[94mx"), THEME.ansi[12]);
    assert_eq!(color("\x1b[38;5;2mx"), THEME.ansi[2]);
    assert_eq!(color("\x1b[38;5;214mx"), rgb(0xffaf00));
    assert_eq!(color("\x1b[38;5;250mx"), rgb(0xbcbcbc));
    assert_eq!(color("\x1b[38;2;200;150;100mx"), rgb(0xc89664));
}

#[test]
fn bold_text_takes_the_bright_color() {
    let style = first_row("\x1b[1;32mx")[0].style;
    assert_eq!(style, Style { foreground: THEME.ansi[10], bold: true, ..PLAIN });
}

#[test]
fn inverse_swaps_the_colors_and_shows_blank_space() {
    let bar = Style { foreground: THEME.background, background: Some(THEME.foreground), ..PLAIN };
    assert_eq!(first_row("\x1b[7m ok "), [run(0, 4, " ok ", bar)]);
}

#[test]
fn dim_text_is_nearer_to_its_background() {
    let dim = first_row("\x1b[2mx")[0].style.foreground;
    assert!(dim.r < THEME.foreground.r && dim.r > THEME.background.r, "{dim:?}");
}

#[test]
fn hidden_text_is_not_drawn() {
    assert_eq!(first_row("a\x1b[8msecret"), [run(0, 1, "a", PLAIN)]);
}

#[test]
fn text_too_close_to_its_background_is_made_readable() {
    let style = first_row("\x1b[38;2;30;30;30mx")[0].style;
    assert!(style.foreground.contrast(THEME.background) >= 4.5, "{:?}", style.foreground);
    let style = first_row("\x1b[38;2;250;250;250;48;2;255;255;255mx")[0].style;
    assert!(style.foreground.contrast(rgb(0xffffff)) >= 4.5, "{:?}", style.foreground);
}

#[test]
fn wide_and_combined_characters_keep_to_their_cells() {
    assert_eq!(first_row("a漢b"), [run(0, 1, "a", PLAIN), run(1, 2, "漢", PLAIN), run(3, 1, "b", PLAIN)]);
    assert_eq!(first_row("ae\u{301}b"), [run(0, 1, "a", PLAIN), run(1, 1, "e\u{301}", PLAIN), run(2, 1, "b", PLAIN)]);
}

#[test]
fn the_cursor_is_where_the_program_left_it_unless_hidden() {
    let at = |column, shape| Some(Cursor { row: 0, column, shape });
    assert_eq!(screen("ab").cursor(), at(2, CursorShape::Block));
    assert_eq!(screen("ab\x1b[?25l").cursor(), None);
    assert_eq!(screen("ab\x1b[5 q").cursor(), at(2, CursorShape::Beam));
}

#[test]
fn scrolling_shows_earlier_output_and_output_does_not_move_it() {
    let mut screen = screen("1\r\n2\r\n3\r\n4\r\n5\r\n6");
    assert_eq!(screen.text(), ["3", "4", "5", "6"]);
    screen.scroll(1);
    assert_eq!(screen.text(), ["2", "3", "4", "5"]);
    assert_eq!(screen.cursor(), None, "it is below what is shown");
    screen.feed(b"\r\n7");
    assert_eq!(screen.text(), ["2", "3", "4", "5"]);
    screen.scroll(-100);
    assert_eq!(screen.text(), ["4", "5", "6", "7"]);
}

#[test]
fn a_new_width_wraps_the_text_again() {
    let mut screen = screen("abcdefghij");
    screen.resize(5, 4);
    screen.scroll(1); // Alacritty keeps the cursor's row in place, so what comes before it moves up.
    assert_eq!(screen.text(), ["abcde", "fghij", "", ""]);
    screen.resize(20, 4);
    assert_eq!(screen.text(), ["abcdefghij", "", "", ""]);
}

#[test]
fn questions_are_answered() {
    let mut screen = screen("ab");
    assert_eq!(screen.feed(b"\x1b[6n"), b"\x1b[1;3R");
    assert_eq!(screen.feed(b"\x1b]11;?\x07"), b"\x1b]11;rgb:0000/0000/0000\x07");
}

#[test]
fn a_replay_starts_over_and_answers_nothing() {
    let mut screen = screen("old\x1b[?1049h\x1b[31m");
    screen.replay(b"new\x1b[6n");
    assert_eq!(screen.rows()[0], [run(0, 3, "new", PLAIN)]);
    assert_eq!(screen.feed(b""), b"");
}

#[test]
fn a_program_cannot_reach_the_clipboard() {
    let mut screen = screen("");
    assert_eq!(screen.feed(b"\x1b]52;c;aGk=\x07\x1b]52;c;?\x07"), b"");
}

#[test]
fn an_update_the_program_never_finishes_is_shown_in_the_end() {
    let mut screen = screen("\x1b[?2026hhalf");
    assert_eq!(screen.text()[0], "");
    assert!(screen.held_until().is_some());
    screen.release();
    assert_eq!(screen.text()[0], "half");
    assert_eq!(screen.held_until(), None);
}

#[test]
fn an_endless_title_or_link_is_cut_short() {
    let mut screen = screen("");
    screen.feed(b"\x1b]8;;https://a.example/");
    for _ in 0..100 {
        screen.feed(&[b'x'; 1000]);
    }
    screen.feed(b"\x1b\\link\x1b]8;;\x07 text");
    assert_eq!(screen.text()[0], "link text");
    let (address, _) = screen.address_at(0, 0).unwrap();
    assert!((4000..5000).contains(&address.len()), "{} long", address.len());
    screen.feed(b"\r\n\x1b]0;never ended\r\nstill the title\x18gone on");
    assert_eq!(screen.text()[1], "gone on", "what ends one is still seen");
}

#[test]
fn a_letter_does_not_collect_accents_without_end() {
    let mut screen = screen("");
    screen.feed(b"a");
    let marks = "\u{301}".repeat(100_000);
    for _ in 0..22 {
        screen.feed(marks.as_bytes());
    }
    screen.feed(b"b");
    let rows = screen.rows();
    assert!(rows[0][0].text.chars().count() < 20, "{} characters in one cell", rows[0][0].text.chars().count());
    assert!(screen.all_text().chars().count() < 250_000, "they are kept all the same");
}

#[test]
fn a_question_that_was_held_back_in_earlier_output_is_not_answered() {
    let mut screen = screen("");
    screen.replay(b"before\x1b[?2026h\x1b[c\x1b[6n after");
    assert_eq!(screen.held_until(), None);
    assert!(screen.release().is_empty());
    assert_eq!(screen.text()[0], "before after");
}

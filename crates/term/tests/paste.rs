//! What a program is sent for pasted text.

use muxboard_term::{Rgb, Screen, Theme};

fn screen(output: &str) -> Screen {
    let black = Rgb { r: 0, g: 0, b: 0 };
    let theme = Theme { foreground: black, background: black, cursor: black, ansi: [black; 16] };
    let mut screen = Screen::new(20, 4, 100, theme);
    screen.feed(output.as_bytes());
    screen
}

#[test]
fn a_program_that_can_tell_is_told_what_was_pasted() {
    let screen = screen("\x1b[?2004h");
    assert_eq!(screen.paste("a\r\nb\nc"), b"\x1b[200~a\rb\rc\x1b[201~");
    assert!(!screen.runs_when_pasted("a\nb"));
}

#[test]
fn pasted_text_cannot_end_the_paste_or_press_keys() {
    let screen = screen("\x1b[?2004h");
    assert_eq!(screen.paste("x\x1b[201~\x03rm\ty\u{9b}"), b"\x1b[200~x[201~rm\ty\x1b[201~");
}

#[test]
fn other_programs_run_each_line_as_it_arrives() {
    let screen = screen("");
    assert_eq!(screen.paste("a\nb"), b"a\rb");
    assert!(screen.runs_when_pasted("a\nb") && screen.runs_when_pasted("a\r"));
    assert!(!screen.runs_when_pasted("a b"));
}

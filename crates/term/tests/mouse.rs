//! What a program that follows the mouse is sent.

use muxboard_term::{Button, Mods, Mouse, Screen, Theme};

fn screen(asked: &str) -> Screen {
    let mut screen = Screen::new(300, 24, 100, Theme::default());
    screen.feed(asked.as_bytes());
    screen
}

fn sent(screen: &Screen, mouse: Mouse, column: usize, row: usize) -> Option<String> {
    screen.mouse(mouse, column, row, Mods::default()).map(|bytes| bytes.escape_ascii().to_string())
}

const CLICK: Mouse = Mouse::Press(Button::Left);

#[test]
fn a_program_that_did_not_ask_is_told_nothing() {
    let screen = screen("");
    assert!(!screen.follows_mouse());
    assert_eq!(sent(&screen, CLICK, 0, 0), None);
    assert_eq!(screen.focused(true), None);
}

#[test]
fn clicks_and_the_wheel_are_sent_in_the_form_that_was_asked_for() {
    let new = screen("\x1b[?1000h\x1b[?1006h");
    assert!(new.follows_mouse());
    assert_eq!(sent(&new, CLICK, 4, 2).as_deref(), Some(r"\x1b[<0;5;3M"));
    assert_eq!(sent(&new, Mouse::Release(Button::Right), 4, 2).as_deref(), Some(r"\x1b[<2;5;3m"));
    assert_eq!(sent(&new, Mouse::Press(Button::WheelDown), 299, 2).as_deref(), Some(r"\x1b[<65;300;3M"));
    let held = Mods { ctrl: true, alt: true, ..Mods::default() };
    assert_eq!(new.mouse(CLICK, 0, 0, held).unwrap(), b"\x1b[<24;1;1M");

    let old = screen("\x1b[?1000h");
    assert_eq!(old.mouse(CLICK, 0, 0, Mods::default()).unwrap(), b"\x1b[M !!");
    assert_eq!(old.mouse(Mouse::Release(Button::Left), 0, 0, Mods::default()).unwrap(), b"\x1b[M#!!");
    assert_eq!(sent(&old, CLICK, 250, 0), None, "a place that the old form cannot name");
}

#[test]
fn moving_is_only_sent_to_programs_that_want_it() {
    let (moved, dragged) = (Mouse::Move(None), Mouse::Move(Some(Button::Left)));
    let says = |asked: &str| {
        let screen = screen(asked);
        (sent(&screen, moved, 0, 0).is_some(), sent(&screen, dragged, 0, 0).is_some())
    };
    assert_eq!(says("\x1b[?1000h"), (false, false));
    assert_eq!(says("\x1b[?1002h"), (false, true));
    assert_eq!(says("\x1b[?1003h"), (true, true));
    let screen = screen("\x1b[?1003h\x1b[?1006h");
    assert_eq!(sent(&screen, moved, 0, 0).as_deref(), Some(r"\x1b[<35;1;1M"));
    assert_eq!(sent(&screen, dragged, 0, 0).as_deref(), Some(r"\x1b[<32;1;1M"));
}

#[test]
fn a_program_can_ask_to_be_told_when_the_keyboard_comes_and_goes() {
    let screen = screen("\x1b[?1004h");
    assert_eq!(screen.focused(true).unwrap(), b"\x1b[I");
    assert_eq!(screen.focused(false).unwrap(), b"\x1b[O");
}

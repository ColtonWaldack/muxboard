//! What a program is sent for a key.

use muxboard_term::{Mods, Rgb, Screen, Theme};

const NONE: Mods = Mods { shift: false, alt: false, ctrl: false };
const SHIFT: Mods = Mods { shift: true, ..NONE };
const ALT: Mods = Mods { alt: true, ..NONE };
const CTRL: Mods = Mods { ctrl: true, ..NONE };

fn screen(output: &str) -> Screen {
    let black = Rgb { r: 0, g: 0, b: 0 };
    let theme = Theme { foreground: black, background: black, cursor: black, ansi: [black; 16] };
    let mut screen = Screen::new(20, 4, 100, theme);
    screen.feed(output.as_bytes());
    screen
}

fn sent(key: &str, text: Option<&str>, mods: Mods) -> Option<String> {
    screen("").key(key, text, mods).map(|bytes| String::from_utf8(bytes).unwrap())
}

#[test]
fn letters_are_sent_as_typed() {
    assert_eq!(sent("a", Some("a"), NONE).as_deref(), Some("a"));
    assert_eq!(sent("a", Some("A"), SHIFT).as_deref(), Some("A"));
    assert_eq!(sent("e", Some("é"), NONE).as_deref(), Some("é"));
    assert_eq!(sent("shift", None, SHIFT), None);
}

#[test]
fn control_and_alt_change_a_letter() {
    assert_eq!(sent("c", None, CTRL).as_deref(), Some("\x03"));
    assert_eq!(sent("space", Some(" "), CTRL).as_deref(), Some("\0"));
    assert_eq!(sent("[", None, CTRL).as_deref(), Some("\x1b"));
    assert_eq!(sent("b", Some("b"), ALT).as_deref(), Some("\x1bb"));
}

#[test]
fn alt_gr_types_its_character() {
    // Windows reports it as Ctrl+Alt, together with the character.
    assert_eq!(sent("q", Some("@"), Mods { ctrl: true, ..ALT }).as_deref(), Some("@"));
}

#[test]
fn named_keys_have_their_sequences() {
    for (key, mods, want) in [
        ("enter", NONE, "\r"),
        ("tab", NONE, "\t"),
        ("tab", SHIFT, "\x1b[Z"),
        ("escape", NONE, "\x1b"),
        ("backspace", NONE, "\x7f"),
        ("backspace", CTRL, "\x08"),
        ("backspace", ALT, "\x1b\x7f"),
        ("enter", ALT, "\x1b\r"),
        ("up", NONE, "\x1b[A"),
        ("left", CTRL, "\x1b[1;5D"),
        ("end", SHIFT, "\x1b[1;2F"),
        ("delete", NONE, "\x1b[3~"),
        ("pageup", CTRL, "\x1b[5;5~"),
        ("f1", NONE, "\x1bOP"),
        ("f1", SHIFT, "\x1b[1;2P"),
        ("f5", NONE, "\x1b[15~"),
        ("f12", NONE, "\x1b[24~"),
    ] {
        assert_eq!(sent(key, None, mods).as_deref(), Some(want), "{key} {mods:?}");
    }
}

#[test]
fn a_full_screen_program_can_ask_for_other_arrows() {
    let screen = screen("\x1b[?1h");
    assert_eq!(screen.key("up", None, NONE).unwrap(), b"\x1bOA");
    assert_eq!(screen.key("home", None, NONE).unwrap(), b"\x1bOH");
    assert_eq!(screen.key("up", None, CTRL).unwrap(), b"\x1b[1;5A");
}

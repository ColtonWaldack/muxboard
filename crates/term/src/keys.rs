//! What a program is sent for a key.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Mods {
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
}

/// `text` is what the key types on the user's keyboard, if anything. `application` is the mode in
/// which arrows, Home and End have another form.
pub(crate) fn bytes(key: &str, text: Option<&str>, mods: Mods, application: bool) -> Option<Vec<u8>> {
    let held = 1 + u8::from(mods.shift) + 2 * u8::from(mods.alt) + 4 * u8::from(mods.ctrl);
    let escape = if mods.alt { "\x1b" } else { "" };
    let letter = |letter: char, alone: &str| if held > 1 { format!("\x1b[1;{held}{letter}") } else { format!("{alone}{letter}") };
    let arrow = |name| letter(name, if application { "\x1bO" } else { "\x1b[" });
    let number = |number: u8| if held > 1 { format!("\x1b[{number};{held}~") } else { format!("\x1b[{number}~") };
    let sent = match key {
        "enter" => format!("{escape}\r"),
        "tab" if mods.shift => "\x1b[Z".to_string(),
        "tab" => "\t".to_string(),
        "escape" => format!("{escape}\x1b"),
        "backspace" => format!("{escape}{}", if mods.ctrl { '\x08' } else { '\x7f' }),
        "up" => arrow('A'),
        "down" => arrow('B'),
        "right" => arrow('C'),
        "left" => arrow('D'),
        "home" => arrow('H'),
        "end" => arrow('F'),
        "insert" => number(2),
        "delete" => number(3),
        "pageup" => number(5),
        "pagedown" => number(6),
        "f1" => letter('P', "\x1bO"),
        "f2" => letter('Q', "\x1bO"),
        "f3" => letter('R', "\x1bO"),
        "f4" => letter('S', "\x1bO"),
        "f5" => number(15),
        "f6" => number(17),
        "f7" => number(18),
        "f8" => number(19),
        "f9" => number(20),
        "f10" => number(21),
        "f11" => number(23),
        "f12" => number(24),
        _ => typed(key, text, mods)?,
    };
    Some(sent.into_bytes())
}

fn typed(key: &str, text: Option<&str>, mods: Mods) -> Option<String> {
    let text = text.filter(|text| !text.is_empty());
    let key = if key == "space" { " " } else { key };
    let one = Some(key).filter(|key| key.chars().count() == 1);
    // A character that is not on the key itself comes from Alt Gr, or from Option on a Mac.
    let other = text.filter(|text| !text.eq_ignore_ascii_case(key));
    match (mods.ctrl, mods.alt) {
        (_, true) if other.is_some() => other.map(str::to_string),
        (true, alt) => Some(format!("{}{}", if alt { "\x1b" } else { "" }, control(one?)?)),
        (false, true) => Some(format!("\x1b{}", text.or(one)?)),
        (false, false) => text.map(str::to_string),
    }
}

/// The control character that Ctrl makes of a key.
fn control(key: &str) -> Option<char> {
    let code = match key.chars().next()? {
        letter if letter.is_ascii_alphabetic() => letter.to_ascii_uppercase() as u8 - b'@',
        ' ' | '@' | '2' => 0x00,
        '[' | '3' => 0x1b,
        '\\' | '4' => 0x1c,
        ']' | '5' => 0x1d,
        '^' | '6' => 0x1e,
        '_' | '-' | '/' | '7' => 0x1f,
        '?' | '8' => 0x7f,
        _ => return None,
    };
    Some(code.into())
}

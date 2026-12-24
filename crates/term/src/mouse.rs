//! What a program is told about the mouse, if it asked to be.

use crate::keys::Mods;
use alacritty_terminal::term::TermMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mouse {
    Press(Button),
    Release(Button),
    /// It moved, with this button held.
    Move(Option<Button>),
}

/// Columns and rows are counted from 0.
pub(crate) fn bytes(mouse: Mouse, column: usize, row: usize, mods: Mods, mode: TermMode) -> Option<Vec<u8>> {
    let wanted = match mouse {
        Mouse::Move(None) => mode.contains(TermMode::MOUSE_MOTION),
        Mouse::Move(Some(_)) => mode.intersects(TermMode::MOUSE_MOTION | TermMode::MOUSE_DRAG),
        _ => mode.intersects(TermMode::MOUSE_MODE),
    };
    if !wanted {
        return None;
    }
    let number = |button| match button {
        Button::Left => 0,
        Button::Middle => 1,
        Button::Right => 2,
        Button::WheelUp => 64,
        Button::WheelDown => 65,
    };
    let sgr = mode.contains(TermMode::SGR_MOUSE);
    let button = match mouse {
        Mouse::Press(button) => number(button),
        Mouse::Release(button) if sgr => number(button),
        Mouse::Move(Some(button)) => 32 + number(button),
        Mouse::Release(_) => 3, // The old form does not say which.
        Mouse::Move(None) => 35,
    };
    let code = button + 4 * u32::from(mods.shift) + 8 * u32::from(mods.alt) + 16 * u32::from(mods.ctrl);
    let (column, row) = (column as u32 + 1, row as u32 + 1);
    if sgr {
        let end = if matches!(mouse, Mouse::Release(_)) { 'm' } else { 'M' };
        return Some(format!("\x1b[<{code};{column};{row}{end}").into_bytes());
    }
    let mut sent = b"\x1b[M".to_vec();
    for number in [code, column, row] {
        if mode.contains(TermMode::UTF8_MOUSE) {
            sent.extend(char::from_u32(32 + number)?.to_string().into_bytes());
        } else {
            sent.push(u8::try_from(32 + number).ok()?); // There is no way to name a place further out.
        }
    }
    Some(sent)
}

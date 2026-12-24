//! Which color a cell has.

use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb};

/// As WCAG asks for text of this size.
const READABLE: f64 = 4.5;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Theme {
    pub foreground: Rgb,
    pub background: Rgb,
    pub cursor: Rgb,
    /// Black, red, green, yellow, blue, magenta, cyan and white, then the bright ones.
    pub ansi: [Rgb; 16],
}

impl Theme {
    /// The color with this number: the 256 of the palette, then the ones with a purpose.
    pub(crate) fn numbered(&self, number: usize) -> Rgb {
        match number {
            0..=15 => self.ansi[number],
            16..=231 => {
                let step = |value: usize| if value == 0 { 0 } else { (55 + 40 * value) as u8 };
                let cube = number - 16;
                Rgb { r: step(cube / 36), g: step(cube / 6 % 6), b: step(cube % 6) }
            }
            232..=255 => {
                let gray = (8 + 10 * (number - 232)) as u8;
                Rgb { r: gray, g: gray, b: gray }
            }
            _ if number == NamedColor::Background as usize => self.background,
            _ if number == NamedColor::Cursor as usize => self.cursor,
            _ => self.foreground,
        }
    }

    /// A color as the program named it, unless the program has given that name another one.
    pub(crate) fn color(&self, color: Color, changed: &Colors) -> Rgb {
        let number = match color {
            Color::Spec(rgb) => return rgb,
            Color::Named(name) => name as usize,
            Color::Indexed(index) => index.into(),
        };
        changed[number].unwrap_or_else(|| self.numbered(number))
    }
}

/// Goes `part` of the way from one color to another.
pub(crate) fn mix(from: Rgb, to: Rgb, part: f64) -> Rgb {
    let channel = |from: u8, to: u8| (f64::from(from) + (f64::from(to) - f64::from(from)) * part).round() as u8;
    Rgb { r: channel(from.r, to.r), g: channel(from.g, to.g), b: channel(from.b, to.b) }
}

/// Moves `text` away from `behind` until it can be read.
pub(crate) fn readable(text: Rgb, behind: Rgb) -> Rgb {
    if text.contrast(behind) >= READABLE {
        return text;
    }
    // One of these two is always far enough.
    let (black, white) = (Rgb { r: 0, g: 0, b: 0 }, Rgb { r: 255, g: 255, b: 255 });
    let away = if behind.contrast(white) > behind.contrast(black) { white } else { black };
    let steps = (1..=10).map(|step| mix(text, away, f64::from(step) / 10.0));
    steps.into_iter().find(|color| color.contrast(behind) >= READABLE).unwrap_or(away)
}

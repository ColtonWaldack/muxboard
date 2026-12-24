//! What is on a pane's screen, worked out from its output by Alacritty's terminal. It draws
//! nothing and knows no window, so all of it can be tested by itself.

mod color;
mod keys;
mod mouse;
mod screen;

pub use alacritty_terminal::vte::ansi::{CursorShape, Rgb};
pub use color::Theme;
pub use keys::Mods;
pub use mouse::{Button, Mouse};
pub use screen::{Cursor, Pick, Place, Run, Screen, Style, WholeLine, MOST_FOUND};

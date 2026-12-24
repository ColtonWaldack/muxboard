//! The colors of the window, dark and light. Amber means "needs you" and nothing else.

use gpui::{rgb, rgba, Global, Hsla, WindowAppearance};
use muxboard_core::config::Theme;
use muxboard_core::model::FolderColor;
use muxboard_term::Rgb;

#[derive(Clone)]
pub struct Look {
    pub terminal: muxboard_term::Theme,
    pub ground: Hsla,
    pub panel: Hsla,
    pub raised: Hsla,
    pub line: Hsla,
    pub strong_line: Hsla,
    pub text: Hsla,
    pub soft_text: Hsla,
    pub faint_text: Hsla,
    /// Behind selected text of a terminal.
    pub selection: Hsla,
    /// Behind text that was found, and behind the match that is looked at.
    pub found: Hsla,
    pub found_here: Hsla,
    /// Over the window while a dialog is open.
    pub scrim: Hsla,
    /// A switch that is on.
    pub accent: Hsla,
    pub on_accent: Hsla,
    pub hover: Hsla,
    pub selected: Hsla,
    pub amber: Hsla,
    pub on_amber: Hsla,
    /// Blue, green, purple, teal and pink, as in `FolderColor::CHOICES`.
    folders: [Hsla; 5],
    /// How strongly the row on screen takes the color of its folder.
    pub tint: f32,
}

impl Global for Look {}

const fn plain(hex: u32) -> Rgb {
    Rgb { r: (hex >> 16) as u8, g: (hex >> 8) as u8, b: hex as u8 }
}

const fn sixteen(hex: [u32; 16]) -> [Rgb; 16] {
    let mut colors = [plain(0); 16];
    let mut at = 0;
    while at < 16 {
        colors[at] = plain(hex[at]);
        at += 1;
    }
    colors
}

const DARK: muxboard_term::Theme = muxboard_term::Theme {
    foreground: plain(0xe7e7e4),
    background: plain(0x141517),
    cursor: plain(0xe7e7e4),
    ansi: sixteen([
        0x2a2b2f, 0xe58279, 0x86c596, 0xd9b96a, 0x8fb4e3, 0xc79ad6, 0x7fc4c4, 0xc9c9c6, //
        0x86878c, 0xf09c94, 0xa2d8b0, 0xe8cd8a, 0xaecaf0, 0xd9b5e5, 0x9fd8d8, 0xf4f4f2,
    ]),
};

const LIGHT: muxboard_term::Theme = muxboard_term::Theme {
    foreground: plain(0x1b1c1e),
    background: plain(0xfcfcfb),
    cursor: plain(0x1b1c1e),
    ansi: sixteen([
        0x1b1c1e, 0xb9382c, 0x1c7a45, 0x7d6000, 0x2a67ad, 0x8a3fa0, 0x17707a, 0x6b6d71, //
        0x6b6d71, 0xa02d22, 0x14663a, 0x6a5200, 0x1f5596, 0x74308a, 0x0f5d66, 0x3a3b3e,
    ]),
};

impl Look {
    pub fn new(theme: Theme, system: WindowAppearance) -> Look {
        let light = match theme {
            Theme::Dark => false,
            Theme::Light => true,
            Theme::System => matches!(system, WindowAppearance::Light | WindowAppearance::VibrantLight),
        };
        if light { Look::light() } else { Look::dark() }
    }

    fn dark() -> Look {
        Look {
            terminal: DARK,
            ground: rgb(0x141517).into(),
            panel: rgb(0x1f2024).into(),
            raised: rgb(0x2b2c31).into(),
            line: rgba(0xffffff14).into(),
            strong_line: rgba(0xffffff26).into(),
            text: rgb(0xededea).into(),
            soft_text: rgb(0xb0b1b6).into(),
            faint_text: rgb(0x9a9ba1).into(),
            selection: rgb(0x3a4048).into(),
            found: rgba(0x8fb4e340).into(),
            found_here: rgba(0x8fb4e3a0).into(),
            scrim: rgba(0x00000080).into(),
            accent: rgb(0x3f7fe0).into(),
            on_accent: rgb(0xffffff).into(),
            hover: rgba(0xffffff12).into(),
            selected: rgba(0xffffff1f).into(),
            amber: rgb(0xf0ac42).into(),
            on_amber: rgb(0x1d1403).into(),
            folders: [0x6aa7f8, 0x6fc381, 0xb096f0, 0x55c3b6, 0xea8fbc].map(|hex| rgb(hex).into()),
            tint: 0.26,
        }
    }

    fn light() -> Look {
        Look {
            terminal: LIGHT,
            ground: rgb(0xfcfcfb).into(),
            panel: rgb(0xf1f1ef).into(),
            raised: rgb(0xffffff).into(),
            line: rgba(0x00000017).into(),
            strong_line: rgba(0x0000002b).into(),
            text: rgb(0x1b1c1e).into(),
            soft_text: rgb(0x4f5156).into(),
            faint_text: rgb(0x62646a).into(),
            selection: rgb(0xcfdcec).into(),
            found: rgba(0x2a67ad30).into(),
            found_here: rgba(0x2a67ad80).into(),
            scrim: rgba(0x00000040).into(),
            accent: rgb(0x2467c4).into(),
            on_accent: rgb(0xffffff).into(),
            hover: rgba(0x0000000d).into(),
            selected: rgba(0x00000016).into(),
            amber: rgb(0x8f5000).into(),
            on_amber: rgb(0xffffff).into(),
            folders: [0x2467c4, 0x1f7a41, 0x6f4cc4, 0x0f746a, 0xb03a78].map(|hex| rgb(hex).into()),
            tint: 0.20,
        }
    }

    /// The color of a folder. None if it has none.
    pub fn folder(&self, color: FolderColor) -> Option<Hsla> {
        FolderColor::CHOICES.iter().position(|choice| *choice == color).map(|at| self.folders[at])
    }
}

pub fn hsla(color: Rgb) -> Hsla {
    rgb(u32::from(color.r) << 16 | u32::from(color.g) << 8 | u32::from(color.b)).into()
}

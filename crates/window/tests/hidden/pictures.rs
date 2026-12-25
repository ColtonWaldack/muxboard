//! Pictures of the window with sample folders and terminals, and what can be told from them.

use crate::hidden::*;
use anyhow::{ensure, Result};
use gpui::*;
use muxboard_core::config::{Config, Theme};
use muxboard_core::model::{Id, Model, NeedKind, PaneState};
use muxboard_window::board::Board;
use muxboard_window::link::Arrived;
use muxboard_window::panel::Menu;

const NOW: u64 = 1_000_000_000;
const MIN: u64 = 60_000;

/// How many pixels have about this color.
pub fn count(picture: &image::RgbaImage, hex: u32) -> usize {
    let wanted = [hex >> 16 & 255, hex >> 8 & 255, hex & 255].map(|channel| channel as i32);
    picture.pixels().filter(|pixel| (0..3).all(|at| (i32::from(pixel[at]) - wanted[at]).abs() <= 6)).count()
}

/// The same folders and terminals as in the design.
pub fn sample() -> (Model, Id) {
    let mut m = Model::default();
    let mut selected = 0;
    let mut tab = |m: &mut Model, folder: &str, name: &str, running: &str, state: PaneState| {
        let workspace = match m.workspaces.iter().find(|w| w.folder == folder) {
            Some(w) => (w.id, true),
            None => (m.open_folder(folder, vec![]), false),
        };
        let pane = match workspace {
            (id, true) => m.new_tab(id, None, vec![]).unwrap(),
            (id, false) => m.workspaces.iter().find(|w| w.id == id).unwrap().tabs[0].focused_pane,
        };
        let id = m.locate(pane).unwrap().1;
        m.rename_tab(id, name);
        let pane = m.panes.get_mut(&pane).unwrap();
        pane.state = state;
        pane.running = Some(running.to_string()).filter(|running| !running.is_empty());
        if name == "Retry failed webhooks" {
            selected = id;
        }
    };
    let needs = |kind, text: &str, minutes: u64| PaneState::Needs { kind, text: text.into(), since: NOW - minutes * MIN };
    let working = PaneState::Working { since: NOW - 3 * MIN };
    tab(&mut m, "/code/storefront", "Fix checkout rounding", "claude", needs(NeedKind::Permission, "Wants to run npm test", 2));
    tab(&mut m, "/code/storefront", "Cart page redesign", "claude", working.clone());
    tab(&mut m, "/code/storefront", "Dev server", "npm run dev", PaneState::Idle);
    tab(&mut m, "/code/payments-api", "Retry failed webhooks", "claude", working);
    tab(&mut m, "/code/payments-api", "Write refund tests", "codex", needs(NeedKind::Done, "", 4));
    for name in ["Try sqlite", "Load test", "Notes"] {
        tab(&mut m, "/code/experiments", name, "", PaneState::Idle);
    }
    for folder in ["/code/storefront", "/code/payments-api", "/code/experiments"] {
        let workspace = m.workspaces.iter().find(|w| w.folder == folder).unwrap().id;
        m.set_repo(workspace, folder);
    }
    tab(&mut m, "/home/me", "PowerShell", "", PaneState::Idle);
    let last = m.folders[2].id;
    m.collapse_folder(last, true);
    (m, selected)
}

const OUTPUT: &str = concat!(
    "\x1b[1m> make failed webhooks retry with a delay\x1b[0m\r\n\r\n",
    "I'll start with how the queue stores a failed delivery.\r\n\r\n",
    "  \x1b[36mRead\x1b[0m   src/queue.rs\r\n",
    "  \x1b[36mRead\x1b[0m   src/webhooks/send.rs\r\n",
    "  \x1b[36mSearch\x1b[0m \"max_attempts\"  \x1b[2m3 matches\x1b[0m\r\n\r\n",
    "Failures are dropped after the first try. I'll add a retry time to\r\n",
    "each row and pick up due rows in the worker.\r\n\r\n",
    "  \x1b[36mEdit\x1b[0m   src/queue.rs  \x1b[32m+18\x1b[0m \x1b[31m-4\x1b[0m\r\n",
    "  \x1b[48;2;28;58;38m + due_at: Option<Instant>,                       \x1b[0m\r\n",
    "  \x1b[48;2;66;32;34m - dropped: bool,                                 \x1b[0m\r\n\r\n",
    "  \u{256d}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{256e}  \u{6f22}\u{5b57}\u{ff01}|\r\n",
    "  \u{2502} \u{2714} e\u{301}  \u{2502}  123456|\r\n",
    "  \u{2570}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{256f}\r\n\r\n> ",
);

pub async fn run(hidden: &mut Hidden) -> Result<()> {
    const BLUE: u32 = 0x6aa7f8;
    const AMBER: u32 = 0xf0ac42;
    let look = |board: &mut Board, theme, folder_colors, window: &mut Window, cx: &mut Context<Board>| {
        board.apply(Config { theme, folder_colors, ..Config::default() }, window, cx);
    };
    hidden.shoot("1-first-start")?;

    let (model, selected) = sample();
    let folder = model.folders[0].id;
    let pane = model.workspaces.iter().flat_map(|w| &w.tabs).find(|tab| tab.id == selected).unwrap().focused_pane;
    hidden.with(|board, window, cx| {
        board.clock = Some(NOW);
        board.take(Arrived::Model(model), window, cx);
        board.select(selected, window, cx);
    })?;
    hidden.draw()?; // Gives the terminal its size, which comes before its output.
    hidden.with(|board, window, cx| board.take(Arrived::Output { pane, data: OUTPUT.as_bytes().to_vec() }, window, cx))?;
    let dark = hidden.shoot("2-dark")?;
    ensure!(count(&dark, 0x141517) > 100_000, "it is dark unless told otherwise");
    ensure!(count(&dark, BLUE) > 20, "folders have their colors unless told otherwise");
    ensure!(count(&dark, AMBER) > 20, "a question is amber");

    hidden.with(|board, window, cx| look(board, Theme::Dark, false, window, cx))?;
    let plain = hidden.shoot("3-colors-off")?;
    ensure!(count(&plain, BLUE) == 0, "without colors no folder is blue");
    ensure!(count(&plain, AMBER) > 20, "but a question is still amber");

    hidden.with(|board, window, cx| look(board, Theme::Light, true, window, cx))?;
    let light = hidden.shoot("4-light")?;
    ensure!(count(&light, 0xfcfcfb) > 100_000, "it is light when told so");
    hidden.with(|board, window, cx| look(board, Theme::Dark, true, window, cx))?;

    for (name, menu, x, y) in [
        ("5-folder-menu", Menu::Folder(folder), 150.0, 40.0),
        ("6-add-menu", Menu::Add, 190.0, 640.0),
        ("7-settings-menu", Menu::Settings, 280.0, 640.0),
    ] {
        hidden.with(|board, _, _| board.menu = Some((menu, point(px(x), px(y)))))?;
        hidden.shoot(name)?;
    }
    hidden.with(|board, _, _| board.menu = None)?;

    // Held over the second row of the second folder, a terminal lands before that row.
    let listed = |board: &Board, at: usize| board.model.folders[at].tabs.iter().map(|tab| board.model.title(*tab)).collect::<Vec<_>>();
    let (from, to) = (hidden.place("PowerShell")?, hidden.place("Write refund tests")?);
    hidden.mouse(Mouse::Down, from, PLAIN)?;
    for part in [0.1, 0.8, 1.0] {
        hidden.mouse(Mouse::Drag, from + (to - from) * part, PLAIN)?;
        hidden.draw()?;
    }
    hidden.shoot("9-dragging")?;
    hidden.mouse(Mouse::Up, to, PLAIN)?;
    let (into, loose) = hidden.with(|board, _, _| (listed(board, 1), board.model.loose.len()))?;
    ensure!(into == ["Retry failed webhooks", "PowerShell", "Write refund tests"] && loose == 0, "it was dropped in: {into:?}");

    let plus = hidden.place("New terminal in payments-api")?;
    hidden.mouse(Mouse::Move, plus, PLAIN)?;
    sleep(1200, &hidden.cx).await;
    hidden.shoot("10-hint")?;
    hidden.mouse(Mouse::Move, point(px(700.0), px(600.0)), PLAIN)?;

    // A click on a folder closes it, and a second one opens it again.
    let first = hidden.place("storefront")?;
    for closed in [true, false] {
        hidden.mouse(Mouse::Down, first, PLAIN)?;
        hidden.mouse(Mouse::Up, first, PLAIN)?;
        ensure!(hidden.with(|board, _, _| board.model.folders[0].collapsed)? == closed, "a click opens and closes a folder");
        hidden.draw()?;
    }

    // Selecting with the mouse. Nothing is copied, as the clipboard is the user's own.
    let cell = hidden.with(|board, _, _| board.letters.as_ref().map(|letters| letters.cell))?.unwrap_or_default();
    let from = hidden.text_place(pane, "I'll start")? - point(cell.width, px(0.0));
    let to = from + point(cell.width * 4.3, px(0.0));
    hidden.mouse(Mouse::Down, from - point(cell.width * 0.4, px(0.0)), PLAIN)?;
    hidden.mouse(Mouse::Drag, to, PLAIN)?;
    hidden.mouse(Mouse::Up, to, PLAIN)?;
    let selected_text = hidden.with(|board, _, _| board.panes[&pane].screen.selected_text())?;
    ensure!(selected_text.as_deref() == Some("I'll "), "it selected {selected_text:?}");

    hidden.with(|board, window, cx| {
        let mut split = board.model.clone();
        split.split(pane, muxboard_core::model::Dir::Right, None);
        board.take(Arrived::Model(split), window, cx);
    })?;
    hidden.shoot("11-split")?;
    Ok(()) // It stays open, because the program ends with its last window.
}

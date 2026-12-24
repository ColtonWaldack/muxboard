//! Draws the real window without ever showing it, checks what it did and keeps pictures of it.
//!
//!     cargo test -p muxboard-window --test hidden
//!
//! `MB_MUXBOARD` is the program to run as the background process. Without it only the pictures are
//! made, in `MB_SHOTS` or the system's folder for temporary files. The window system wants the main
//! thread, so this is a program of its own instead of a list of tests.

use anyhow::{ensure, Context as _, Result};
use gpui::{prelude::*, *};
use muxboard_core::config::{Config, Theme};
use muxboard_core::model::{Id, Model, NeedKind, PaneState};
use muxboard_window::board::Board;
use muxboard_window::link::{Arrived, Link};
use muxboard_window::panel::{Icons, Menu};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const NOW: u64 = 1_000_000_000;
const MIN: u64 = 60_000;

fn main() {
    let shots = std::env::var_os("MB_SHOTS").map_or_else(|| std::env::temp_dir().join("muxboard-window"), PathBuf::from);
    std::fs::create_dir_all(&shots).expect("create the folder for pictures");
    let (tell, told) = std::sync::mpsc::channel();
    gpui_platform::application().with_assets(Icons).run(move |cx| {
        cx.spawn(async move |cx| {
            let mut result = pictures(&shots, cx).await;
            if let (Ok(()), Some(muxboard)) = (&result, std::env::var_os("MB_MUXBOARD")) {
                result = live(Path::new(&muxboard), &shots, cx).await;
            }
            let _ = tell.send(result);
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    if let Err(why) = told.try_recv().expect("it ran to its end") {
        eprintln!("{why:?}");
        std::process::exit(1);
    }
}

struct Hidden {
    window: WindowHandle<Board>,
}

impl Hidden {
    async fn open(home: &str, cx: &mut AsyncApp) -> Result<Hidden> {
        let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(1100.0), px(680.0)));
        let home = home.to_string();
        let window = cx
            .update(|cx| cx.open_window(muxboard_window::options(bounds, false), |window, cx| cx.new(|cx| Board::new(home, window, cx))))
            .await?;
        // A window that is not shown has not taken the size it was opened with.
        window.update(cx, |_, window, _| window.resize(size(px(1100.0), px(680.0))))?;
        cx.background_executor().timer(Duration::from_millis(200)).await;
        Ok(Hidden { window })
    }

    fn with<R>(&self, cx: &mut AsyncApp, act: impl FnOnce(&mut Board, &mut Window, &mut Context<Board>) -> R) -> Result<R> {
        self.window.update(cx, act)
    }

    fn picture(&self, cx: &mut AsyncApp) -> Result<image::RgbaImage> {
        cx.update_window(self.window.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            window.render_to_image()
        })?
    }

    fn shoot(&self, name: &str, shots: &Path, cx: &mut AsyncApp) -> Result<image::RgbaImage> {
        let picture = self.picture(cx)?;
        picture.save(shots.join(format!("{name}.png")))?;
        println!("{name}: {}x{}", picture.width(), picture.height());
        Ok(picture)
    }
}

#[derive(Clone, Copy)]
enum Mouse {
    Down,
    Move,
    Drag,
    Up,
}

impl Hidden {
    /// Does something with the mouse as the system would report it. The real pointer stays put.
    fn mouse(&self, what: Mouse, x: f32, y: f32, cx: &mut AsyncApp) -> Result<()> {
        let (position, button, modifiers) = (point(px(x), px(y)), MouseButton::Left, Modifiers::default());
        let moved = |pressed_button| MouseMoveEvent { position, pressed_button, modifiers }.to_platform_input();
        let event = match what {
            Mouse::Down => MouseDownEvent { button, position, modifiers, click_count: 1, ..Default::default() }.to_platform_input(),
            Mouse::Up => MouseUpEvent { button, position, modifiers, click_count: 1 }.to_platform_input(),
            Mouse::Move => moved(None),
            Mouse::Drag => moved(Some(button)),
        };
        cx.update_window(self.window.into(), |_, window, cx| window.dispatch_event(event, cx))?;
        Ok(())
    }
}

/// How many pixels have about this color.
fn count(picture: &image::RgbaImage, hex: u32) -> usize {
    let wanted = [hex >> 16 & 255, hex >> 8 & 255, hex & 255].map(|channel| channel as i32);
    picture.pixels().filter(|pixel| (0..3).all(|at| (i32::from(pixel[at]) - wanted[at]).abs() <= 6)).count()
}

/// The same folders and terminals as in the design.
fn sample() -> (Model, Id) {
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

async fn pictures(shots: &Path, cx: &mut AsyncApp) -> Result<()> {
    const BLUE: u32 = 0x6aa7f8;
    const AMBER: u32 = 0xf0ac42;
    let hidden = Hidden::open("/home/me", cx).await?;
    let look = |board: &mut Board, theme, folder_colors, window: &mut Window, cx: &mut Context<Board>| {
        board.apply(Config { theme, folder_colors, ..Config::default() }, window, cx);
    };
    hidden.shoot("1-first-start", shots, cx)?;

    let (model, selected) = sample();
    let folder = model.folders[0].id;
    let pane = model.workspaces.iter().flat_map(|w| &w.tabs).find(|tab| tab.id == selected).unwrap().focused_pane;
    hidden.with(cx, |board, window, cx| {
        board.clock = Some(NOW);
        board.take(Arrived::Model(model), window, cx);
        board.select(selected, window, cx);
    })?;
    hidden.picture(cx)?; // Gives the terminal its size, which comes before its output.
    hidden.with(cx, |board, window, cx| board.take(Arrived::Output { pane, data: OUTPUT.as_bytes().to_vec() }, window, cx))?;
    let dark = hidden.shoot("2-dark", shots, cx)?;
    ensure!(count(&dark, 0x141517) > 100_000, "it is dark unless told otherwise");
    ensure!(count(&dark, BLUE) > 20, "folders have their colors unless told otherwise");
    ensure!(count(&dark, AMBER) > 20, "a question is amber");

    hidden.with(cx, |board, window, cx| look(board, Theme::Dark, false, window, cx))?;
    let plain = hidden.shoot("3-colors-off", shots, cx)?;
    ensure!(count(&plain, BLUE) == 0, "without colors no folder is blue");
    ensure!(count(&plain, AMBER) > 20, "but a question is still amber");

    hidden.with(cx, |board, window, cx| look(board, Theme::Light, true, window, cx))?;
    let light = hidden.shoot("4-light", shots, cx)?;
    ensure!(count(&light, 0xfcfcfb) > 100_000, "it is light when told so");
    hidden.with(cx, |board, window, cx| look(board, Theme::Dark, true, window, cx))?;

    for (name, menu, x, y) in [
        ("5-folder-menu", Menu::Folder(folder), 150.0, 40.0),
        ("6-add-menu", Menu::Add, 190.0, 640.0),
        ("7-settings-menu", Menu::Settings, 280.0, 640.0),
    ] {
        hidden.with(cx, |board, _, _| board.menu = Some((menu, point(px(x), px(y)))))?;
        hidden.shoot(name, shots, cx)?;
    }
    hidden.with(cx, |board, _, _| board.menu = None)?;

    // Held over the second row of the second folder, a terminal lands before that row.
    let listed = |board: &Board, at: usize| board.model.folders[at].tabs.iter().map(|tab| board.model.title(*tab)).collect::<Vec<_>>();
    hidden.picture(cx)?;
    hidden.mouse(Mouse::Down, 80.0, 313.0, cx)?;
    for (x, y) in [(84.0, 300.0), (100.0, 230.0), (110.0, 214.0)] {
        hidden.mouse(Mouse::Drag, x, y, cx)?;
        hidden.picture(cx)?;
    }
    hidden.shoot("9-dragging", shots, cx)?;
    hidden.mouse(Mouse::Up, 110.0, 214.0, cx)?;
    let (into, loose) = hidden.with(cx, |board, _, _| (listed(board, 1), board.model.loose.len()))?;
    ensure!(into == ["Retry failed webhooks", "PowerShell", "Write refund tests"] && loose == 0, "it was dropped in: {into:?}");

    hidden.picture(cx)?;
    hidden.mouse(Mouse::Move, 281.0, 155.0, cx)?;
    cx.background_executor().timer(Duration::from_millis(1200)).await;
    hidden.shoot("10-hint", shots, cx)?;
    hidden.mouse(Mouse::Move, 700.0, 600.0, cx)?;

    // A click on a folder closes it, and a second one opens it again.
    for closed in [true, false] {
        hidden.mouse(Mouse::Down, 90.0, 33.0, cx)?;
        hidden.mouse(Mouse::Up, 90.0, 33.0, cx)?;
        ensure!(hidden.with(cx, |board, _, _| board.model.folders[0].collapsed)? == closed, "a click opens and closes a folder");
        hidden.picture(cx)?;
    }

    // Selecting with the mouse. Nothing is copied, as the clipboard is the user's own.
    hidden.mouse(Mouse::Down, 324.0, 97.0, cx)?;
    hidden.mouse(Mouse::Drag, 362.0, 97.0, cx)?;
    hidden.mouse(Mouse::Up, 362.0, 97.0, cx)?;
    let selected_text = hidden.with(cx, |board, _, _| board.panes[&pane].screen.selected_text())?;
    ensure!(selected_text.as_deref() == Some("I'll "), "it selected {selected_text:?}");

    hidden.with(cx, |board, window, cx| {
        let mut split = board.model.clone();
        split.split(pane, muxboard_core::model::Dir::Right, None);
        board.take(Arrived::Model(split), window, cx);
    })?;
    hidden.shoot("11-split", shots, cx)?;
    Ok(()) // It stays open, because the program ends with its last window.
}

// ---------- with a real background process ----------

struct Daemon {
    dir: PathBuf,
    child: Child,
}

impl Daemon {
    fn start(muxboard: &Path) -> Result<Daemon> {
        let dir = std::env::temp_dir().join(format!("mb-window-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let mut command = Command::new(muxboard);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000); // No console window.
        }
        command.arg("daemon").env("MUXBOARD_DATA_DIR", &dir).stdin(Stdio::null()).stdout(Stdio::null());
        let daemon = Daemon { child: command.spawn().context("start the background process")?, dir };
        let deadline = Instant::now() + Duration::from_secs(10);
        while muxboard_core::ipc::connect_stream(&daemon.dir).is_err() {
            ensure!(Instant::now() < deadline, "the background process does not answer");
            std::thread::sleep(Duration::from_millis(25));
        }
        Ok(daemon)
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = muxboard_core::ipc::stop(&self.dir, muxboard_core::protocol::PROTOCOL_VERSION);
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Hidden {
    /// Waits until the window has come to a state, drawing it meanwhile as a screen would.
    async fn until(&self, what: &str, cx: &mut AsyncApp, check: impl Fn(&Board) -> bool) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            self.picture(cx)?;
            if self.with(cx, |board, _, _| check(board))? {
                return Ok(());
            }
            let seen = self.with(cx, |board, _, _| (board.front.and_then(|pane| Some(board.panes.get(&pane)?.screen.text())), board.notice.clone()))?;
            ensure!(Instant::now() < deadline, "timed out waiting for {what}: {seen:?}");
            cx.background_executor().timer(Duration::from_millis(50)).await;
        }
    }

    fn press(&self, keys: &'static str, cx: &mut AsyncApp) -> Result<()> {
        for key in keys.split(' ') {
            let mut stroke = Keystroke::parse(key)?;
            let plain = !stroke.modifiers.control && !stroke.modifiers.alt;
            let typed = if key == "space" { " " } else { key };
            stroke.key_char = Some(typed.to_string()).filter(|text| plain && text.chars().count() == 1);
            cx.update_window(self.window.into(), |_, window, cx| window.dispatch_keystroke(stroke, cx))?;
        }
        Ok(())
    }
}

fn says(board: &Board, text: &str) -> bool {
    let pane = board.front.and_then(|pane| board.panes.get(&pane));
    pane.is_some_and(|pane| pane.screen.text().iter().any(|line| line.trim() == text))
}

async fn live(muxboard: &Path, shots: &Path, cx: &mut AsyncApp) -> Result<()> {
    let daemon = Daemon::start(muxboard)?;
    let home = daemon.dir.join("home");
    std::fs::create_dir_all(&home)?;
    let hidden = Hidden::open(&home.to_string_lossy(), cx).await?;
    let (link, inbox) = Link::open(&daemon.dir)?;
    hidden.with(cx, |board, window, cx| board.connect(link, inbox, window, cx))?;

    hidden.with(cx, |board, _, _| board.new_terminal_outside())?;
    hidden.until("a terminal outside every folder", cx, |board| {
        board.front.is_some() && board.model.folders.is_empty() && board.model.loose.len() == 1
    })
    .await?;
    hidden.until("its prompt", cx, |board| {
        let pane = board.front.and_then(|pane| board.panes.get(&pane));
        pane.is_some_and(|pane| pane.screen.text().iter().any(|line| line.trim_end().ends_with(['>', '$', '%'])))
    })
    .await?;
    hidden.press("e c h o space a b backspace c enter", cx)?;
    hidden.until("what was typed to run", cx, |board| says(board, "ac")).await?;

    hidden.with(cx, |board, _, _| board.new_folder())?;
    hidden.until("a folder to name", cx, |board| board.renaming.is_some() && board.model.folders.len() == 1).await?;
    hidden.press("w o r k enter", cx)?;
    hidden.until("its name", cx, |board| board.model.folders[0].name == "work").await?;
    let folder = hidden.with(cx, |board, _, _| {
        let folder = board.model.folders[0].id;
        board.new_terminal_in(folder);
        folder
    })?;
    hidden.until("a terminal in the folder and on screen", cx, |board| {
        board.model.folders[0].tabs.len() == 1 && board.current_folder().is_some_and(|at| at.id == folder)
    })
    .await?;
    hidden.shoot("12-live", shots, cx)?;

    hidden.with(cx, |board, _, _| board.change_setting("theme", serde_json::json!("light")))?;
    hidden.until("the light theme", cx, |board| board.config.theme == Theme::Light).await?;
    ensure!(hidden.with(cx, |board, _, _| board.notice.clone())?.is_none(), "nothing went wrong");
    println!("live: typed, ran, foldered and themed");
    Ok(())
}

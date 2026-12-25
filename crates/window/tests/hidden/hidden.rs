//! The real window without ever showing it, and hands to use it with. The user's own mouse,
//! keyboard and clipboard stay untouched.

use anyhow::{anyhow, bail, ensure, Context as _, Result};
use gpui::{prelude::*, *};
use muxboard_core::keymap::{Action, Chord};
use muxboard_core::layout::places;
use muxboard_core::model::{Id, PaneState};
use muxboard_core::status;
use muxboard_window::alerts::Effect;
use muxboard_window::board::Board;
use muxboard_window::dialogs::Dialog;
use muxboard_window::ui::drawn;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub const WINDOWS: bool = cfg!(windows);
const PATIENCE: Duration = Duration::from_secs(30);

pub async fn sleep(milliseconds: u64, cx: &AsyncApp) {
    cx.background_executor().timer(Duration::from_millis(milliseconds)).await;
}

pub struct Hidden {
    pub window: WindowHandle<Board>,
    pub shots: PathBuf,
    pub cx: AsyncApp,
    pub daemon: Option<Daemon>,
}

#[derive(Clone, Copy)]
pub enum Mouse {
    Down,
    Move,
    Drag,
    Up,
}

/// A key press as the system reports it, for a chord such as `ctrl+shift+p` or a character.
pub fn stroke(chord: &str) -> Keystroke {
    let mut held = Modifiers::default();
    let mut key = chord;
    while let Some((modifier, rest)) = key.split_once('+').filter(|(modifier, rest)| !modifier.is_empty() && !rest.is_empty()) {
        match modifier {
            "ctrl" => held.control = true,
            "alt" => held.alt = true,
            "shift" => held.shift = true,
            "cmd" => held.platform = true,
            _ => break,
        }
        key = rest;
    }
    let plain = !held.control && !held.alt && !held.platform;
    let key_char = if key == "space" { Some(" ") } else { Some(key).filter(|key| key.chars().count() == 1) };
    let mut stroke = Keystroke { modifiers: held, key: key.to_lowercase(), key_char: key_char.filter(|_| plain).map(String::from) };
    // Windows leaves out the Shift of a symbol and reports what it makes.
    if let (true, Some(at)) = (WINDOWS && held.shift, "=-,.".find(key)) {
        (stroke.key, stroke.modifiers.shift) = ("+_<>"[at..=at].to_string(), false);
    }
    stroke
}

impl Hidden {
    pub async fn open(home: &str, shots: &Path, cx: &mut AsyncApp) -> Result<Hidden> {
        let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(1100.0), px(680.0)));
        let home = home.to_string();
        let build = |window: &mut Window, cx: &mut App| {
            cx.new(|cx| {
                let mut board = Board::new(home, window, cx);
                board.alerts.log = Some(vec![]);
                board.in_use = Some(true);
                board
            })
        };
        let window = cx.update(|cx| cx.open_window(muxboard_window::options(bounds, false), build)).await?;
        // A window that is not shown has not taken the size it was opened with.
        window.update(cx, |_, window, _| window.resize(size(px(1100.0), px(680.0))))?;
        sleep(200, cx).await;
        Ok(Hidden { window, shots: shots.to_path_buf(), cx: cx.clone(), daemon: None })
    }

    pub fn with<R>(&mut self, act: impl FnOnce(&mut Board, &mut Window, &mut Context<Board>) -> R) -> Result<R> {
        self.window.update(&mut self.cx, act)
    }

    pub fn resize(&mut self, width: f32, height: f32) -> Result<()> {
        self.with(|_, window, _| window.resize(size(px(width), px(height))))
    }

    pub fn draw(&mut self) -> Result<()> {
        self.cx.update_window(self.window.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
    }

    pub fn picture(&mut self) -> Result<image::RgbaImage> {
        self.draw()?;
        self.cx.update_window(self.window.into(), |_, window, _| window.render_to_image())?
    }

    pub fn shoot(&mut self, name: &str) -> Result<image::RgbaImage> {
        let picture = self.picture()?;
        picture.save(self.shots.join(format!("{name}.png")))?;
        Ok(picture)
    }

    // ---------- the mouse ----------

    /// Does something with the mouse as the system would report it. The real pointer stays put.
    pub fn mouse(&mut self, what: Mouse, at: Point<Pixels>, how: Press) -> Result<()> {
        let Press { button, modifiers, clicks: click_count } = how;
        let moved = |pressed_button| MouseMoveEvent { position: at, pressed_button, modifiers }.to_platform_input();
        let event = match what {
            Mouse::Down => MouseDownEvent { button, position: at, modifiers, click_count, ..Default::default() }.to_platform_input(),
            Mouse::Up => MouseUpEvent { button, position: at, modifiers, click_count }.to_platform_input(),
            Mouse::Move => moved(None),
            Mouse::Drag => moved(Some(button)),
        };
        self.cx.update_window(self.window.into(), |_, window, cx| window.dispatch_event(event, cx))?;
        Ok(())
    }

    pub fn click_at(&mut self, at: Point<Pixels>, how: Press) -> Result<()> {
        self.draw()?;
        self.mouse(Mouse::Move, at, how)?;
        self.draw()?;
        for clicks in 1..=how.clicks {
            self.mouse(Mouse::Down, at, Press { clicks, ..how })?;
            self.draw()?;
            self.mouse(Mouse::Up, at, Press { clicks, ..how })?;
            self.draw()?;
        }
        Ok(())
    }

    pub fn drag(&mut self, from: Point<Pixels>, to: Point<Pixels>) -> Result<()> {
        self.draw()?;
        self.mouse(Mouse::Move, from, PLAIN)?;
        self.mouse(Mouse::Down, from, PLAIN)?;
        for step in 1..=4 {
            let part = step as f32 / 4.0;
            self.mouse(Mouse::Drag, from + point((to.x - from.x) * part, (to.y - from.y) * part), PLAIN)?;
            self.draw()?;
        }
        self.mouse(Mouse::Up, to, PLAIN)?;
        self.draw()
    }

    /// The middle of what has this name. Of several it is the last, which is on top.
    pub fn place(&mut self, name: &str) -> Result<Point<Pixels>> {
        self.draw()?;
        drawn::find(name).last().map(|place| place.center()).ok_or_else(|| anyhow!("there is no {name:?}, only {:?}", drawn::names()))
    }

    pub fn is_there(&mut self, name: &str) -> Result<bool> {
        self.draw()?;
        Ok(!drawn::find(name).is_empty())
    }

    pub fn click(&mut self, name: &str) -> Result<()> {
        let at = self.place(name)?;
        self.click_at(at, PLAIN).with_context(|| format!("click {name}"))
    }

    pub fn double_click(&mut self, name: &str) -> Result<()> {
        let at = self.place(name)?;
        self.click_at(at, Press { clicks: 2, ..PLAIN })
    }

    /// Chooses something from the menu that a right click opens.
    pub fn menu(&mut self, name: &str, choice: &str) -> Result<()> {
        let at = self.place(name)?;
        self.click_at(at, Press { button: MouseButton::Right, ..PLAIN })?;
        self.click(choice)
    }

    // ---------- the keyboard ----------

    /// Presses keys one after the other, separated by spaces.
    pub fn press(&mut self, keys: &str) -> Result<()> {
        for chord in keys.split(' ') {
            self.stroke(stroke(chord))?;
        }
        Ok(())
    }

    /// Presses the key that an action has on this system.
    pub fn act(&mut self, action: Action) -> Result<()> {
        let Chord { ctrl, alt, shift, cmd, key } = action.default_key(!WINDOWS).with_context(|| format!("{action:?} has no key"))?;
        let held = [(ctrl, "ctrl+"), (alt, "alt+"), (shift, "shift+"), (cmd, "cmd+")].into_iter().filter(|(on, _)| *on).map(|(_, name)| name);
        self.press(&(held.collect::<String>() + &key))
    }

    /// Empties the line that is typed at a shell.
    pub fn empty_line(&mut self) -> Result<()> {
        self.press(if WINDOWS { "escape" } else { "ctrl+u" })
    }

    /// Returns whether anything took the key. What nobody takes is left to the system.
    pub fn stroke(&mut self, keystroke: Keystroke) -> Result<bool> {
        self.draw()?;
        self.cx.update_window(self.window.into(), |_, window, cx| {
            let taken = window.dispatch_keystroke(keystroke.clone(), cx);
            window.dispatch_event(KeyUpEvent { keystroke }.to_platform_input(), cx);
            taken
        })
    }

    pub fn type_text(&mut self, text: &str) -> Result<()> {
        for c in text.chars() {
            let key = if c == ' ' { "space".to_string() } else { c.to_lowercase().to_string() };
            let modifiers = Modifiers { shift: c.is_uppercase(), ..Default::default() };
            self.stroke(Keystroke { modifiers, key, key_char: Some(c.to_string()) })?;
        }
        Ok(())
    }

    /// Replaces what is in a field, and enters it.
    pub fn fill(&mut self, field: &str, text: &str) -> Result<()> {
        self.click(field)?;
        self.press(if WINDOWS { "ctrl+a" } else { "cmd+a" })?;
        self.press("backspace")?;
        self.type_text(text)?;
        self.press("enter")
    }

    // ---------- waiting ----------

    /// Waits until the window has come to a state, drawing it meanwhile as a screen would.
    pub async fn until(&mut self, what: &str, mut check: impl FnMut(&mut Board, &mut Context<Board>) -> bool) -> Result<()> {
        let deadline = Instant::now() + PATIENCE;
        loop {
            self.draw()?;
            if self.with(|board, _, cx| check(board, cx))? {
                return self.draw();
            }
            if Instant::now() > deadline {
                let state = self.state()?;
                let _ = self.shoot("failure");
                bail!("timed out waiting for {what}: {state}");
            }
            sleep(25, &self.cx).await;
        }
    }

    pub async fn until_there(&mut self, name: &str) -> Result<()> {
        self.until(&format!("{name:?}"), |_, _| !drawn::find(name).is_empty()).await
    }

    fn state(&mut self) -> Result<String> {
        self.with(|board, _, _| {
            let question = board.question.as_ref().map(|question| (question.title.clone(), question.body.clone()));
            let notice = board.notice.as_ref().map(|notice| notice.text.clone());
            let screen = board.front.and_then(|pane| Some(board.panes.get(&pane)?.screen.text().into_iter().filter(|line| !line.is_empty()).collect::<Vec<_>>()));
            let cursor = board.front.and_then(|pane| board.panes.get(&pane)?.screen.cursor());
            format!("question {question:?}, notice {notice:?}, sidebar {:?}, front {:?}, cursor {cursor:?}, screen {screen:#?}", sidebar(board), board.front)
        })
    }

    // ---------- terminals ----------

    pub fn front(&mut self) -> Result<Id> {
        self.with(|board, _, _| board.front)?.context("a pane in front")
    }

    /// Everything that a pane shows and has scrolled off it.
    pub fn text(&mut self, pane: Id) -> Result<String> {
        self.with(|board, _, _| all_text(board, pane))
    }

    pub async fn shows(&mut self, pane: Id, text: &str) -> Result<()> {
        self.until(&format!("{text:?} in pane {pane}"), |board, _| all_text(board, pane).contains(text)).await
    }

    /// Waits until the shell of the pane in front takes commands.
    pub async fn prompt(&mut self) -> Result<Id> {
        let pane = self.front()?;
        self.until("the prompt", |board, _| {
            let screen = board.panes.get(&pane).map(|pane| pane.screen.text()).unwrap_or_default();
            screen.iter().rfind(|line| !line.trim().is_empty()).is_some_and(|line| line.trim_end().ends_with(['>', '$', '%', '#']))
        })
        .await?;
        Ok(pane)
    }

    pub fn enter(&mut self, line: &str) -> Result<()> {
        self.type_text(line)?;
        self.press("enter")
    }

    /// Types a command whose output differs from what was typed, and waits for that output.
    pub async fn runs(&mut self, a: &str, b: &str) -> Result<()> {
        let pane = self.front()?;
        self.enter(&if WINDOWS { format!("echo ('{a}'+'{b}')") } else { format!("echo {a}''{b}") })?;
        self.shows(pane, &format!("{a}{b}")).await
    }

    /// Where some text is on a pane's screen. Of several it is the last.
    pub fn text_place(&mut self, pane: Id, text: &str) -> Result<Point<Pixels>> {
        self.draw()?;
        self.with(|board, _, _| {
            let cell = board.letters.as_ref()?.cell;
            let pane = board.panes.get(&pane)?;
            let lines = pane.screen.text();
            let row = lines.iter().rposition(|line| line.contains(text))?;
            let column = lines[row].split(text).next()?.chars().count();
            Some(pane.area.origin + point(cell.width * (column as f32 + 1.5), cell.height * (row as f32 + 0.5)))
        })?
        .with_context(|| format!("{text:?} is not on screen"))
    }

    pub fn pane_place(&mut self, pane: Id) -> Result<Point<Pixels>> {
        self.draw()?;
        self.with(|board, _, _| board.panes.get(&pane).map(|pane| pane.area.center()))?.context("no such pane")
    }

    // ---------- the background process ----------

    pub async fn connect(&mut self) -> Result<()> {
        let dir = self.daemon.as_ref().context("no background process")?.data.clone();
        self.with(|board, window, cx| board.start(dir, "dev", window, cx))?;
        self.until("the connection", |board, _| board.link.is_some()).await
    }

    /// Another window in place of this one, as if muxboard was closed and opened again.
    pub async fn reopen(&mut self) -> Result<()> {
        let home = self.with(|board, _, _| board.home.clone())?;
        let mut cx = self.cx.clone();
        let mut new = Hidden::open(&home, &self.shots, &mut cx).await?;
        new.daemon = self.daemon.take();
        let old = std::mem::replace(self, new);
        self.connect().await?;
        old.window.update(&mut cx, |_, window, _| window.remove_window())?;
        self.until("the terminals", |board, _| board.front.is_some()).await
    }

    pub fn effects(&mut self) -> Result<Vec<Effect>> {
        self.with(|board, _, _| board.alerts.log.as_mut().map(std::mem::take).unwrap_or_default())
    }

    pub async fn until_effect(&mut self, what: &str, wanted: impl Fn(&Effect) -> bool) -> Result<()> {
        self.until(what, |board, _| board.alerts.log.iter().flatten().any(&wanted)).await
    }
}

/// How a mouse button is pressed.
#[derive(Clone, Copy)]
pub struct Press {
    pub button: MouseButton,
    pub modifiers: Modifiers,
    pub clicks: usize,
}

pub const NONE: Modifiers = Modifiers { control: false, alt: false, shift: false, platform: false, function: false };
pub const PLAIN: Press = Press { button: MouseButton::Left, modifiers: NONE, clicks: 1 };
/// With the key held that opens links.
pub const OPENS: Press = Press { modifiers: Modifiers { control: WINDOWS, platform: !WINDOWS, ..NONE }, ..PLAIN };

/// The sidebar as text: every folder with its tabs, or with how many it hides, then the others.
pub fn sidebar(board: &Board) -> String {
    let sections = status::sections(&board.model, 0).into_iter().map(|section| {
        let names = section.rows.iter().map(|row| row.name.as_str()).collect::<Vec<_>>().join(", ");
        match section.folder {
            Some(folder) if folder.collapsed => format!("{} ({})", folder.name, section.rows.len()),
            Some(folder) => format!("{}: {names}", folder.name),
            None => names,
        }
    });
    sections.collect::<Vec<_>>().join(" | ")
}

pub fn all_text(board: &Board, pane: Id) -> String {
    board.panes.get(&pane).map(|pane| pane.screen.all_text()).unwrap_or_default()
}

/// The question or dialog that is on top, by its title.
pub fn title(board: &Board) -> String {
    if let Some(question) = &board.question {
        return question.title.to_string();
    }
    match &board.dialog {
        Some(Dialog::Palette(_)) => "palette",
        Some(Dialog::Settings(_)) => "settings",
        Some(Dialog::Worktree(_)) => "worktree",
        Some(Dialog::Approval(_)) => "approval",
        None => "",
    }
    .to_string()
}

/// The entry of the palette that is marked.
pub fn marked(board: &Board) -> String {
    match &board.dialog {
        Some(Dialog::Palette(palette)) => {
            let (titles, at) = palette.listed();
            titles.get(at).map(ToString::to_string).unwrap_or_default()
        }
        _ => String::new(),
    }
}

pub fn state_of(board: &Board, pane: Id) -> &'static str {
    match board.model.panes.get(&pane).map(|pane| &pane.state) {
        Some(PaneState::Idle) => "idle",
        Some(PaneState::Working { .. }) => "working",
        Some(PaneState::Needs { .. }) => "needs",
        None => "gone",
    }
}

pub fn panes_on_screen(board: &Board) -> usize {
    let tab = board.selected.and_then(|tab| status::place(&board.model, tab));
    tab.map_or(0, |(_, tab)| places(&tab.layout).0.len())
}

/// A real background process with folders of its own.
pub struct Daemon {
    pub root: PathBuf,
    pub data: PathBuf,
    /// What stands in for the settings of the agents on this computer, which no check may touch.
    pub claude: PathBuf,
    program: PathBuf,
    pub child: Child,
}

fn quiet(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // No console window.
    }
    command
}

/// The debug build of `muxboard`, which lets a stand-in for its window in. `MB_MUXBOARD` names another.
fn muxboard() -> Result<PathBuf> {
    if let Some(named) = std::env::var_os("MB_MUXBOARD") {
        return Ok(named.into());
    }
    let name = if WINDOWS { "muxboard.exe" } else { "muxboard" };
    let beside = std::env::current_exe()?.ancestors().map(|folder| folder.join(name)).find(|file| file.is_file());
    beside.context("build the background process first: cargo build -p muxboard")
}

impl Daemon {
    pub fn start(name: &str) -> Result<Daemon> {
        let program = muxboard()?;
        let root = std::env::temp_dir().join(format!("mb-window-{name}-{}", std::process::id()));
        for folder in ["data", "home", "claude"] {
            std::fs::create_dir_all(root.join(folder))?;
        }
        let root = muxboard_core::gitx::plain(&PathBuf::from(root.canonicalize()?.to_string_lossy().trim_start_matches(r"\\?\")));
        let (data, claude) = (root.join("data"), root.join("claude"));
        std::fs::write(claude.join("settings.json"), "{}\n")?;
        let mut command = Command::new(&program);
        command.arg("daemon").env("MUXBOARD_DATA_DIR", &data).env("CLAUDE_CONFIG_DIR", &claude).env("CODEX_HOME", root.join("no-codex"));
        // What is typed here stays out of the history of the user's own shells.
        command.env("MUXBOARD_CHECKS", "1").env("HISTFILE", root.join("history"));
        if cfg!(target_os = "macos") {
            // What a Mac gives its users, with a prompt that is short on any machine.
            std::fs::write(data.join("config.json"), r#"{"shell":["/bin/zsh"]}"#)?;
            std::fs::write(root.join("home/.zshrc"), "PS1='%# '\n")?;
            command.env("ZDOTDIR", root.join("home"));
        }
        let child = quiet(&mut command).stdin(Stdio::null()).stdout(Stdio::null()).spawn().context("start the background process")?;
        let daemon = Daemon { root, data, claude, program, child };
        let deadline = Instant::now() + Duration::from_secs(10);
        while muxboard_core::ipc::connect_stream(&daemon.data).is_err() {
            ensure!(Instant::now() < deadline, "the background process does not answer");
            std::thread::sleep(Duration::from_millis(25));
        }
        Ok(daemon)
    }

    /// Runs the command-line tool as if from inside a pane.
    pub fn tool(&self, pane: Id, arguments: &[&str], input: &str) -> Result<()> {
        use std::io::Write;
        let mut command = Command::new(&self.program);
        command.args(arguments).env("MUXBOARD_DATA_DIR", &self.data).env("MUXBOARD_PANE", pane.to_string());
        let mut child = quiet(&mut command).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn()?;
        child.stdin.take().context("its input")?.write_all(input.as_bytes())?;
        let done = child.wait_with_output()?;
        ensure!(done.status.success(), "muxboard {arguments:?} failed: {}", String::from_utf8_lossy(&done.stderr));
        Ok(())
    }

    pub fn hook(&self, pane: Id, event: &str, input: &str) -> Result<()> {
        self.tool(pane, &["hook", "claude", event], input)
    }

    /// The settings as they are saved.
    pub fn saved(&self) -> serde_json::Value {
        let text = std::fs::read_to_string(self.data.join("config.json")).unwrap_or_default();
        serde_json::from_str(&text).unwrap_or_default()
    }

    pub fn configure(&self, text: &str) -> Result<()> {
        Ok(std::fs::write(self.data.join("config.json"), text)?)
    }

    pub fn ended(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(Some(_)))
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        // Asked before it is killed, as a killed one leaves its console hosts running on Windows.
        let _ = muxboard_core::ipc::stop(&self.data, muxboard_core::protocol::PROTOCOL_VERSION);
        let _ = self.child.kill();
        let _ = self.child.wait();
        for _ in 0..20 {
            if std::fs::remove_dir_all(&self.root).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

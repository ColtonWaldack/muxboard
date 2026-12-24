//! Records the README's pictures from the real window with sample folders and terminals. Not one of
//! the checks:
//!
//!     cargo test -p muxboard-window --test hidden -- demo
//!     cargo test -p muxboard-window --test hidden -- demo folders      one of them
//!
//! Frame by frame, with a clock of its own, so they do not depend on how fast this computer is.
//! Needs ffmpeg on the `PATH`. They go to `docs/media`.

use crate::hidden::Mouse;
use anyhow::{ensure, Context as _, Result};
use gpui::{prelude::*, *};
use muxboard_core::branches::Known;
use muxboard_core::config::Config;
use muxboard_core::gitx::Branches;
use muxboard_core::model::{Dir, Id, Model, NeedKind, PaneState};
use muxboard_window::board::Board;
use muxboard_window::dialogs::Dialog;
use muxboard_window::link::Arrived;
use muxboard_window::settings::AgentLink;
use muxboard_window::ui::drawn;
use std::path::{Path, PathBuf};
use std::process::Command;

const SIZE: (f32, f32) = (1180.0, 720.0);
const SCALE: f32 = 2.0;
const START: u64 = 1_000_000_000;
/// Frames are this many milliseconds apart while nothing moves.
const CALM: u64 = 150;

/// The board with what a recording needs besides: the pointer, and the keys that are pressed.
struct Stage {
    board: Entity<Board>,
    pointer: Option<Point<Pixels>>,
    keys: Option<SharedString>,
}

impl Render for Stage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let pointer = self.pointer.map(|at| {
            canvas(
                |_, _, _| (),
                move |_, (), window, _| {
                    let outline = [(2.0, 1.0), (2.0, 18.5), (6.6, 14.3), (9.6, 21.2), (12.7, 19.8), (9.7, 13.1), (15.9, 13.1)];
                    for (grow, color) in [(1.0, rgb(0xffffff)), (0.0, rgb(0x111111))] {
                        let mut path = PathBuilder::fill();
                        if grow > 0.0 {
                            path = PathBuilder::stroke(px(2.6));
                        }
                        let place = |(x, y): (f32, f32)| at + point(px(x), px(y));
                        path.move_to(place(outline[0]));
                        outline[1..].iter().for_each(|corner| path.line_to(place(*corner)));
                        path.close();
                        if let Ok(path) = path.build() {
                            window.paint_path(path, color);
                        }
                    }
                },
            )
            .absolute()
            .size_full()
        });
        let keys = self.keys.clone().map(|keys| {
            let cap = div().px(px(18.0)).py(px(9.0)).rounded(px(10.0)).bg(rgb(0xf2f2f0)).text_color(rgb(0x161719)).text_size(px(19.0)).font_weight(FontWeight::SEMIBOLD).shadow_lg();
            div().absolute().bottom(px(34.0)).left_0().w_full().flex().justify_center().child(cap.font_family(".SystemUIFont").child(keys))
        });
        div().w(px(SIZE.0)).h(px(SIZE.1)).relative().child(self.board.clone()).child(deferred(div().absolute().top_0().left_0().w(px(SIZE.0)).h(px(SIZE.1)).children(keys).children(pointer).id("over")).priority(9))
    }
}

struct Recorder {
    window: WindowHandle<Stage>,
    cx: AsyncApp,
    folder: PathBuf,
    /// The files, and how long each is shown.
    frames: Vec<(PathBuf, u64)>,
    clock: u64,
    at: Point<Pixels>,
    model: Model,
}

impl Recorder {
    async fn open(name: &str, shots: &Path, cx: &mut AsyncApp) -> Result<Recorder> {
        drawn::watch();
        let folder = shots.join(format!("demo-{name}"));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder)?;
        let bounds = Bounds::new(Point::default(), size(px(SIZE.0), px(SIZE.1)));
        let build = |window: &mut Window, cx: &mut App| {
            let board = cx.new(|cx| {
                let mut board = Board::new("/home/sam".into(), window, cx);
                board.alerts.log = Some(vec![]);
                board.in_use = Some(true);
                board
            });
            cx.new(|_| Stage { board, pointer: None, keys: None })
        };
        let window = cx.update(|cx| cx.open_window(muxboard_window::options(bounds, false), build)).await?;
        window.update(cx, |_, window, _| {
            // The board is as large as `SIZE`. The larger scale takes a larger window.
            window.resize(size(px(SIZE.0 * SCALE), px(SIZE.1 * SCALE)));
            window.set_scale_factor(SCALE);
        })?;
        let at = point(px(SIZE.0 * 0.55), px(SIZE.1 * 0.6));
        let mut recorder = Recorder { window, cx: cx.clone(), folder, frames: vec![], clock: 0, at, model: Model::default() };
        cx.background_executor().timer(std::time::Duration::from_millis(200)).await;
        recorder.with(|board, _, _| board.clock = Some(START))?;
        Ok(recorder)
    }

    fn with<R>(&mut self, act: impl FnOnce(&mut Board, &mut Window, &mut Context<Board>) -> R) -> Result<R> {
        self.window.update(&mut self.cx, |stage, window, cx| stage.board.clone().update(cx, |board, cx| act(board, window, cx)))
    }

    fn draw(&mut self) -> Result<()> {
        let clock = START + self.clock;
        let turned = (self.clock / 150 % 8) as u8;
        self.with(|board, _, cx| {
            (board.clock, board.spinner_step) = (Some(clock), turned);
            cx.notify();
        })?;
        self.cx.update_window(self.window.into(), |_, window, cx| {
            window.set_scale_factor(SCALE);
            window.draw(cx).clear(cx);
        })
    }

    fn frame(&mut self, time: u64) -> Result<()> {
        self.draw()?;
        let picture = self.cx.update_window(self.window.into(), |_, window, _| window.render_to_image())??;
        let file = self.folder.join(format!("{:04}.png", self.frames.len()));
        picture.save(&file)?;
        self.frames.push((file, time));
        self.clock += time;
        Ok(())
    }

    fn hold(&mut self, mut time: u64) -> Result<()> {
        while time > 0 {
            let step = time.min(CALM);
            self.frame(step)?;
            time -= step;
        }
        Ok(())
    }

    fn show(&mut self) -> Result<()> {
        let model = self.model.clone();
        self.with(|board, window, cx| board.take(Arrived::Model(model), window, cx))
    }

    fn change(&mut self, change: impl FnOnce(&mut Model)) -> Result<()> {
        // What was done with the mouse is in the board alone.
        self.model = self.with(|board, _, _| board.model.clone())?;
        change(&mut self.model);
        self.show()
    }

    fn state(&mut self, pane: Id, state: PaneState) -> Result<()> {
        self.change(|model| model.panes.get_mut(&pane).unwrap().state = state)
    }

    fn print(&mut self, pane: Id, text: &str) -> Result<()> {
        let data = text.replace('\n', "\r\n").into_bytes();
        self.with(|board, window, cx| board.take(Arrived::Output { pane, data }, window, cx))
    }

    /// Prints lines the way a program does, one after another.
    fn lines(&mut self, pane: Id, text: &str, time: u64) -> Result<()> {
        for line in text.split_inclusive('\n') {
            self.print(pane, line)?;
            self.frame(time)?;
        }
        Ok(())
    }

    fn stage(&mut self, change: impl FnOnce(&mut Stage)) -> Result<()> {
        self.window.update(&mut self.cx, |stage, _, cx| {
            change(stage);
            cx.notify();
        })
    }

    fn press(&mut self, stroke: Keystroke) -> Result<()> {
        self.draw()?;
        let taken = self.cx.update_window(self.window.into(), |_, window, cx| {
            let taken = window.dispatch_keystroke(stroke.clone(), cx);
            window.dispatch_event(KeyUpEvent { keystroke: stroke.clone() }.to_platform_input(), cx);
            taken
        })?;
        ensure!(taken, "nothing took {stroke:?}");
        Ok(())
    }

    /// Presses a key and shows which.
    fn key(&mut self, chord: &'static str, label: &str) -> Result<()> {
        self.stage(|stage| stage.keys = Some(label.to_string().into()))?;
        self.hold(450)?;
        self.press(Keystroke::parse(chord)?)
    }

    fn key_shown(&mut self) -> Result<()> {
        self.hold(600)?;
        self.stage(|stage| stage.keys = None)
    }

    fn typing(&mut self, text: &str, time: u64) -> Result<()> {
        for c in text.chars() {
            let key = if c == ' ' { "space".to_string() } else { c.to_lowercase().to_string() };
            self.press(Keystroke { modifiers: Modifiers { shift: c.is_uppercase(), ..Default::default() }, key, key_char: Some(c.to_string()) })?;
            self.frame(time)?;
        }
        Ok(())
    }

    fn mouse(&mut self, what: Mouse, clicks: usize) -> Result<()> {
        let (position, button) = (self.at, MouseButton::Left);
        let event = match what {
            Mouse::Down => MouseDownEvent { button, position, click_count: clicks, ..Default::default() }.to_platform_input(),
            Mouse::Up => MouseUpEvent { button, position, click_count: clicks, ..Default::default() }.to_platform_input(),
            Mouse::Move | Mouse::Drag => {
                MouseMoveEvent { position, pressed_button: matches!(what, Mouse::Drag).then_some(button), ..Default::default() }.to_platform_input()
            }
        };
        self.cx.update_window(self.window.into(), |_, window, cx| window.dispatch_event(event, cx))?;
        Ok(())
    }

    /// Moves the pointer there, softly at both ends.
    fn glide(&mut self, to: Point<Pixels>, time: u64, how: Mouse) -> Result<()> {
        let (from, steps) = (self.at, time / 45);
        for step in 1..=steps {
            let part = step as f32 / steps as f32;
            let eased = if part < 0.5 { 2.0 * part * part } else { 1.0 - (2.0 - 2.0 * part).powi(2) / 2.0 };
            self.at = from + point((to.x - from.x) * eased, (to.y - from.y) * eased);
            let at = self.at;
            self.mouse(how, 1)?;
            self.stage(|stage| stage.pointer = Some(at))?;
            self.frame(45)?;
        }
        Ok(())
    }

    fn place(&mut self, name: &str) -> Result<Point<Pixels>> {
        self.draw()?;
        drawn::find(name).last().map(|place| place.center()).with_context(|| format!("there is no {name:?}, only {:?}", drawn::names()))
    }

    fn click(&mut self, name: &str, clicks: usize) -> Result<()> {
        let to = self.place(name)?;
        self.glide(to, 550, Mouse::Move)?;
        for click in 1..=clicks {
            self.mouse(Mouse::Down, click)?;
            self.draw()?;
            self.mouse(Mouse::Up, click)?;
            self.draw()?;
        }
        self.frame(150)
    }

    fn drag(&mut self, name: &str, to: Point<Pixels>) -> Result<()> {
        let from = self.place(name)?;
        self.glide(from, 550, Mouse::Move)?;
        self.mouse(Mouse::Down, 1)?;
        self.frame(120)?;
        self.glide(to, 750, Mouse::Drag)?;
        self.hold(200)?;
        self.mouse(Mouse::Up, 1)?;
        self.hold(500)
    }

    /// Makes the picture out of the frames.
    fn finish(mut self, name: &str) -> Result<()> {
        let list = self.frames.iter().chain(self.frames.last()).map(|(file, time)| {
            format!("file '{}'\nduration {}\n", file.to_string_lossy().replace('\\', "/"), *time as f64 / 1000.0)
        });
        let list = format!("ffconcat version 1.0\n{}", list.collect::<String>());
        std::fs::write(self.folder.join("list.txt"), list)?;
        let made = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/media").join(format!("{name}.gif"));
        let filter = "scale=1300:-1:flags=lanczos,split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=none:diff_mode=rectangle";
        let done = Command::new("ffmpeg")
            .args(["-y", "-loglevel", "error", "-f", "concat", "-safe", "0", "-i"])
            .arg(self.folder.join("list.txt"))
            .args(["-filter_complex", filter, "-fps_mode", "vfr"])
            .arg(&made)
            .status()?;
        ensure!(done.success(), "ffmpeg failed");
        println!("{name}.gif: {} frames, {:.1} s, {} KB", self.frames.len(), self.clock as f64 / 1000.0, std::fs::metadata(&made)?.len() / 1024);
        std::fs::remove_dir_all(&self.folder)?;
        self.window.update(&mut self.cx, |_, window, _| window.remove_window())
    }
}

// ---------- the sample ----------

struct Sample {
    csv: Id,
    tests: Id,
    migration: Id,
    checkout: Id,
    csv_tab: Id,
}

const WORKING: PaneState = PaneState::Working { since: START };

fn needs(kind: NeedKind, text: &str, since: u64) -> PaneState {
    PaneState::Needs { kind, text: text.into(), since }
}

/// Three folders with agents, servers and shells in them.
fn sample(model: &mut Model) -> Sample {
    fn tab(model: &mut Model, folder: &str, name: &str, running: &str) -> (Id, Id) {
        let workspace = model.workspaces.iter().find(|workspace| workspace.folder == folder).map(|workspace| workspace.id);
        let pane = match workspace {
            Some(workspace) => model.new_tab(workspace, None, vec![]).unwrap(),
            None => {
                let workspace = model.open_folder(folder, vec![]);
                model.workspaces.iter().find(|other| other.id == workspace).unwrap().tabs[0].focused_pane
            }
        };
        let tab = model.locate(pane).unwrap().1;
        model.rename_tab(tab, name);
        model.panes.get_mut(&pane).unwrap().running = Some(running.to_string()).filter(|running| !running.is_empty());
        (tab, pane)
    }
    let (ledger, shop) = ("/home/sam/code/ledger-api", "/home/sam/code/storefront");
    let (csv_tab, csv) = tab(model, ledger, "CSV import", "claude");
    let (_, migration) = tab(model, ledger, "Import batches", "claude");
    tab(model, ledger, "Rounding errors", "codex");
    let (_, checkout) = tab(model, shop, "Checkout form", "claude");
    tab(model, shop, "Dev server", "npm run dev");
    for folder in [ledger, shop] {
        let workspace = model.workspaces.iter().find(|workspace| workspace.folder == folder).unwrap().id;
        model.set_repo(workspace, folder);
    }
    tab(model, "/home/sam", "PowerShell", "");
    let tests = model.split(csv, Dir::Right, None).unwrap();
    model.panes.get_mut(&tests).unwrap().running = Some("cargo watch -x test".into());
    model.focus(csv);
    Sample { csv, tests, migration, checkout, csv_tab }
}

const DOT: &str = "\x1b[32m●\x1b[0m";

fn bold(text: &str) -> String {
    format!("\x1b[1m{text}\x1b[0m")
}

fn dim(text: &str) -> String {
    format!("\x1b[90m{text}\x1b[0m")
}

fn green(text: &str) -> String {
    format!("\x1b[32m{text}\x1b[0m")
}

fn blue(text: &str) -> String {
    format!("\x1b[34m{text}\x1b[0m")
}

impl Recorder {
    fn begin(&mut self) -> Result<Sample> {
        let mut made = None;
        self.change(|model| made = Some(sample(model)))?;
        let sample = made.context("no sample")?;
        self.with(|board, window, cx| board.select(sample.csv_tab, window, cx))?;
        // Every terminal that is looked at gets its size before its text.
        self.draw()?;
        Ok(sample)
    }

    fn filled(&mut self, sample: &Sample) -> Result<()> {
        self.print(sample.csv, &format!(
            "{} Add CSV import for bank statements\n\n{DOT} {}(src/import/csv.rs)\n{}\n\n{DOT} {}(cargo test import)\n{}\n\n{DOT} Two coffees on one day would count as\n  a repeat, so I'm adding the row number.\n",
            dim(">"), bold("Update"), dim("  └ Added 3 lines, removed 1"), bold("Bash"), dim("  └ 2 passed, 1 failed"),
        ))?;
        self.print(sample.tests, &format!(
            "{} cargo watch -x test\n{} test profile in 6.41s\n\nrunning 3 tests\nparses_quoted_fields ... {}\nsame_day_same_sum ... \x1b[31mFAILED\x1b[0m\ndrops_exact_repeat ... {}\n",
            dim("$"), green("    Finished"), green("ok"), green("ok"),
        ))
    }
}

// ---------- the scenes ----------

/// Agents work, two of them come to need you, and one key goes to each.
fn attention(on: &mut Recorder) -> Result<()> {
    let Sample { csv, tests, migration, checkout, .. } = on.begin()?;
    for pane in [csv, migration, checkout] {
        on.state(pane, WORKING)?;
    }
    on.print(csv, &format!("{} Add CSV import for bank statements\n\n{DOT} I'll start with the row parser.\n\n", dim(">")))?;
    on.print(tests, &format!("{} cargo watch -x test\n", dim("$")))?;
    on.hold(900)?;
    on.lines(csv, &format!("{DOT} {}(src/import/mod.rs)\n{}\n\n{DOT} {}(src/import/csv.rs)\n{}\n", bold("Read"), dim("  └ 212 lines"), bold("Update"), dim("  └ Added 3 lines, removed 1")), 130)?;
    on.lines(tests, &format!("{} ledger-api v0.4.2\n{} test profile in 6.41s\n\nrunning 3 tests\n", green("   Compiling"), green("    Finished")), 130)?;
    let since = START + on.clock;
    on.state(migration, needs(NeedKind::Permission, "Allow Bash? sqlx migrate run", since))?;
    on.hold(900)?;
    on.lines(csv, "\x1b[90m     58 \x1b[0mfn parse_row(record: &StringRecord) {\n\x1b[48;2;66;32;34m     59 -   record[2].parse::<f64>()?;           \x1b[0m\n\x1b[48;2;28;58;38m     59 +   Decimal::from_str(&record[2])?;     \x1b[0m\n", 130)?;
    let since = START + on.clock;
    on.state(checkout, needs(NeedKind::Done, "The new address form is ready to look at", since))?;
    on.lines(tests, &format!("parses_quoted_fields ... {}\ndrops_exact_repeat ... {}\n", green("ok"), green("ok")), 200)?;
    on.hold(1300)?;
    on.key("ctrl-shift-j", "Ctrl + Shift + J")?;
    on.draw()?;
    on.print(migration, &format!(
        "{DOT} The migration is written. The import tests\n  need it in the dev database.\n\n{}\n\n  sqlx migrate run --database-url $DEV_DB\n\nDo you want to proceed?\n{}\n  2. No, and tell Claude what to do differently",
        bold("Bash command"), blue("❯ 1. Yes"),
    ))?;
    on.key_shown()?;
    on.hold(1500)?;
    on.state(migration, WORKING)?;
    on.lines(migration, &format!("\x1b[2K\r\x1b[1A\x1b[2K\x1b[1A\x1b[2K\r{DOT} {}(sqlx migrate run)\n{}\n", bold("Bash"), dim("  └ Applied 7/import batches (38 ms)")), 450)?;
    on.hold(500)?;
    on.key("ctrl-shift-j", "Ctrl + Shift + J")?;
    on.draw()?;
    on.print(checkout, &format!(
        "{} Rebuild the address form on the checkout page\n\n{DOT} {}(src/checkout/AddressForm.tsx)\n{}\n\n{DOT} {}(npm test -- checkout)\n{}\n\n{DOT} The new address form is ready to look at. It fills in the city from the\n  postcode, and every field now has a label that screen readers announce.\n\n{} ",
        dim(">"), bold("Update"), dim("  └ Added 84 lines, removed 131"), bold("Bash"), dim("  └ 42 passed"), dim(">"),
    ))?;
    on.state(checkout, PaneState::Idle)?;
    on.key_shown()?;
    on.hold(2000)
}

/// Making a folder, moving terminals into it, and renaming one.
fn folders(on: &mut Recorder) -> Result<()> {
    let sample = on.begin()?;
    on.filled(&sample)?;
    on.state(sample.csv, WORKING)?;
    on.hold(500)?;
    on.click("Add folder", 1)?;
    on.hold(300)?;
    on.click("New folder", 1)?;
    let mut folder = 0;
    on.change(|model| folder = model.new_folder("New folder"))?;
    on.with(|board, window, cx| board.rename(muxboard_window::panel::Named::Folder(folder), "New folder", window, cx))?;
    on.hold(300)?;
    on.typing("Billing", 60)?;
    on.press(Keystroke::parse("enter")?)?;
    on.hold(400)?;
    let into = on.place("Billing")?;
    on.drag("CSV import", into)?;
    let into = on.place("CSV import")?;
    on.drag("Rounding errors", into)?;
    on.click("Dev server", 2)?;
    on.hold(250)?;
    on.typing("API server", 60)?;
    on.press(Keystroke::parse("enter")?)?;
    on.hold(400)?;
    on.click("storefront", 1)?;
    on.hold(1800)
}

/// A branch found by a few letters, and its worktree with an agent in it.
fn worktree(on: &mut Recorder) -> Result<()> {
    let sample = on.begin()?;
    on.filled(&sample)?;
    on.hold(500)?;
    on.key("ctrl-shift-n", "Ctrl + Shift + N")?;
    let list = |names: &[&str]| names.iter().map(|name| name.to_string()).collect::<Vec<_>>();
    let known = Known {
        all: Branches { local: list(&["main", "feat/csv-import", "fix/rounding"]), remote: list(&["origin/main", "origin/feat/receipt-ocr", "origin/feat/refunds"]) },
        open: list(&["main"]),
        current: Some("main".into()),
    };
    on.with(|board, _, _| {
        if let Some(Dialog::Worktree(form)) = &mut board.dialog {
            (form.known, form.base) = (Some(known), "main".into());
        }
    })?;
    on.key_shown()?;
    on.typing("rcpt", 130)?;
    on.hold(900)?;
    on.press(Keystroke::parse("tab")?)?;
    on.hold(600)?;
    on.click("Claude Code", 1)?;
    on.hold(700)?;
    on.with(|board, window, cx| board.close_dialog(window, cx))?;
    let (mut agent, mut run) = (0, 0);
    on.change(|model| {
        let repo = model.repos.iter().find(|repo| repo.name == "ledger-api").unwrap().id;
        let workspace = model.add_workspace(repo, "/home/sam/code/ledger-api.worktrees/feat-receipt-ocr", true, vec![]).unwrap();
        let made = model.workspaces.iter_mut().find(|other| other.id == workspace).unwrap();
        made.branch = Some("feat/receipt-ocr".into());
        agent = made.tabs[0].focused_pane;
        run = model.split(agent, Dir::Right, None).unwrap();
        model.panes.get_mut(&run).unwrap().running = Some("cargo watch -x test".into());
        model.focus(agent);
        model.settle();
    })?;
    on.with(|board, window, cx| board.focus_pane(agent, window, cx))?;
    on.draw()?;
    on.hold(500)?;
    on.lines(run, &format!("{} cargo watch -x test\n{} ledger-api v0.4.2\n", dim("$"), green("   Compiling")), 200)?;
    on.change(|model| model.panes.get_mut(&agent).unwrap().running = Some("claude".into()))?;
    on.print(agent, &format!("{} ", dim(">")))?;
    let ask = "Read the total from a photo of a receipt";
    for part in ask.as_bytes().chunks(3) {
        on.print(agent, std::str::from_utf8(part)?)?;
        on.frame(50)?;
    }
    on.print(agent, "\n\n")?;
    on.change(|model| {
        let pane = model.panes.get_mut(&agent).unwrap();
        (pane.state, pane.title) = (PaneState::Working { since: START + 60_000 }, Some("Receipt photos to transactions".into()));
    })?;
    on.hold(600)?;
    on.lines(agent, &format!("{DOT} I'll look at how imports work first.\n\n{DOT} {}(src/import/mod.rs)\n{}\n", bold("Read"), dim("  └ 212 lines")), 250)?;
    on.lines(run, &format!("{} test profile in 7.02s\n\ntest result: {}. 61 passed\n", green("    Finished"), green("ok")), 250)?;
    on.hold(2200)
}

/// A larger text that shows at once, an agent connected, and a new key.
fn settings(on: &mut Recorder) -> Result<()> {
    let sample = on.begin()?;
    on.filled(&sample)?;
    on.hold(400)?;
    on.key("ctrl-,", "Ctrl + ,")?;
    let agents = |claude, codex| {
        let link = |agent: &str, on| AgentLink { agent: agent.into(), connected: Some(on), note: None };
        vec![link("claude", claude), link("codex", codex)]
    };
    let change = |on: &mut Recorder, change: &dyn Fn(&mut Config)| {
        on.with(|board, window, cx| {
            let mut config = board.config.clone();
            change(&mut config);
            board.apply(config, window, cx);
        })
    };
    let set = |on: &mut Recorder, links: Vec<AgentLink>| {
        on.with(|board, _, cx| {
            if let Some(Dialog::Settings(page)) = &mut board.dialog {
                (page.agents, page.connecting) = (links, None);
            }
            cx.notify();
        })
    };
    on.key_shown()?;
    for size in [14.0, 15.0, 16.0] {
        on.click("Larger text", 1)?;
        change(on, &|config| config.font_size = size)?;
        on.with(|board, _, cx| {
            if let Some(Dialog::Settings(page)) = &board.dialog {
                page.size.update(cx, |field, cx| field.set_text(&size.to_string(), cx));
            }
        })?;
        on.hold(350)?;
    }
    on.hold(400)?;
    set(on, agents(true, false))?;
    on.click("Agents", 1)?;
    on.hold(700)?;
    on.click("Status from Codex", 1)?;
    set(on, agents(true, true))?;
    on.hold(900)?;
    on.click("Keys", 1)?;
    on.hold(500)?;
    on.click("New folder: None", 1)?;
    on.hold(500)?;
    on.key("ctrl-alt-n", "Ctrl + Alt + N")?;
    change(on, &|config| {
        config.keymap.insert("new_folder".into(), Some("ctrl+alt+n".into()));
    })?;
    on.key_shown()?;
    on.hold(1800)
}

pub async fn run(shots: &Path, cx: &mut AsyncApp) -> Result<()> {
    let scenes = [("attention", attention as fn(&mut Recorder) -> Result<()>), ("folders", folders), ("worktree", worktree), ("settings", settings)];
    let named: Vec<String> = std::env::args().collect();
    let all = !scenes.iter().any(|(name, _)| named.iter().any(|other| other == name));
    for (name, scene) in scenes.into_iter().filter(|(name, _)| all || named.iter().any(|other| other == name)) {
        let mut recorder = Recorder::open(name, shots, cx).await?;
        scene(&mut recorder).with_context(|| name.to_string())?;
        recorder.finish(name)?;
    }
    Ok(())
}

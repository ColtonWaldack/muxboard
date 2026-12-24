//! The background process. One thread owns all state and handles one message at a time;
//! every other thread only sends it messages.

mod access;
mod clients;
mod files;
#[cfg(windows)]
mod job;
mod projects;
mod ptys;
mod store;

use crate::hooks;
use muxboard_core::attention::{AgentEvent, Attention};
use muxboard_core::ipc::{self, Client};
use muxboard_core::model::{Id, Model, NeedKind};
use muxboard_core::project::Trust;
use muxboard_core::config::Config;
use muxboard_core::protocol::{version_mismatch, Envelope, Frame, Request, ServerMsg, PROTOCOL_VERSION};
use muxboard_core::scanner::{clean_text, Scanner, Signal};
use muxboard_core::shellint::{self, Launch};
use muxboard_core::{config, gitx, paths, title};
use projects::Step;
use ptys::{Pty, Ring, CURSOR_REPORT, REPLAY_BYTES};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How long a daemon with nothing to do waits for its first client before giving up.
const STARTUP_GRACE: Duration = Duration::from_secs(30);
/// Model snapshots go out at most this often.
const PUSH_INTERVAL: Duration = Duration::from_millis(16);
const MAX_STATUSES: usize = 20;
/// Erases what has scrolled off the screen.
const CLEAR_HISTORY: &[u8] = b"\x1b[3J";
/// Where the shell integration scripts are, inside the data folder.
const SHELL_FILES: &str = "shell";
/// A busy program's output comes in tiny pieces, and every piece costs a trip to the window. So
/// the first is passed on at once, and what follows is gathered for this long or up to this size.
const GATHER: Duration = Duration::from_millis(5);
const MAX_GATHER: usize = 64 * 1024;
/// How much of a pane's output may be on its way to a client before it counts as behind.
const MAX_BEHIND: usize = 1024 * 1024;
/// How long the daemon may take to close its terminals' consoles before it exits anyway.
const CLOSE_LIMIT: Duration = Duration::from_secs(5);
/// The state file is written once the model has been quiet for this long.
const SAVE_DELAY: Duration = Duration::from_millis(500);

pub enum Msg {
    Connected { client: u64, window: bool, out: SyncSender<Frame> },
    Frame { client: u64, frame: Frame },
    Gone { client: u64 },
    Output { pane: Id, data: Vec<u8> },
    Exited { pane: Id, code: i32 },
    /// What to do now that another thread has finished its part.
    Then(Box<dyn FnOnce(&mut Daemon) + Send>),
}

struct ClientState {
    out: SyncSender<Frame>,
    hello: bool,
    /// It is muxboard's own window. Others may do little: see `access`.
    window: bool,
    subscribed: bool,
    attached: HashMap<Id, Flow>,
}

/// What a client was sent of a pane and has not dealt with yet.
#[derive(Clone, Copy, Default)]
struct Flow {
    bytes: usize,
    /// It was behind when there was more, so it needs a replay once it has caught up.
    missed: bool,
}



/// What the daemon keeps for a pane beyond the model: its replay buffer, what its output and
/// its agent have said, and, while the process is alive, its pty.
struct PaneRt {
    ring: Ring,
    /// Output that is in the ring but was not passed on yet, and when some last was.
    held: Vec<u8>,
    passed_on: Instant,
    pty: Option<Pty>,
    scanner: Scanner,
    attention: Attention,
    /// What is left to do in it, one step per prompt.
    steps: VecDeque<Step>,
    /// Whether its shell says when it shows a prompt.
    reports_prompts: bool,
    at_prompt: bool,
    /// A command was started and its end has not been reported.
    in_command: bool,
    /// The agent's session is over, so the next prompt begins another.
    new_session: bool,
}

impl PaneRt {
    fn command_started(&mut self) {
        self.at_prompt = false;
        self.in_command = true;
    }
}

pub struct Daemon {
    dir: PathBuf,
    /// When the model last changed, if that change has not been saved yet.
    unsaved: Option<Instant>,
    model: Model,
    panes: HashMap<Id, PaneRt>,
    clients: HashMap<u64, ClientState>,
    /// The pane with the keyboard and the client that said so. None when no window has it.
    focus: Option<(u64, Id)>,
    events: Sender<Msg>,
    /// Takes folders to read the branches of.
    lookups: Sender<Vec<String>>,
    /// Whether it is still at it, and the panes to look at after that. A pane counts once, however
    /// often it says where it is.
    looking: bool,
    to_look_at: BTreeSet<Id>,
    trust: Trust,
    /// The last settings that could be read.
    config: Config,
    /// Something to tell the user once a window asks for the settings.
    notice: Option<String>,
    started: Instant,
    had_client: bool,
    stopping: bool,
    model_dirty: bool,
    last_push: Instant,
}

type Answer = Result<Option<Value>, String>;

pub fn run() -> io::Result<()> {
    // The app starts this in a process group of its own, for which Windows switches Ctrl+C off.
    // That would pass on to every shell, so switch it back on.
    // SAFETY: a plain call without pointers.
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::System::Console::SetConsoleCtrlHandler(None, 0);
    }
    let dir = paths::data_dir();
    paths::make_private(&dir)?;
    if Client::connect_raw(&dir).is_ok() {
        return Err(io::Error::new(io::ErrorKind::AddrInUse, "already running for this data folder"));
    }
    // Nothing answered, so a socket file left here belongs to a daemon that died.
    #[cfg(unix)]
    let _ = std::fs::remove_file(paths::socket_path(&dir));
    let listener = ipc::listen(&dir)?;
    let (events, rx) = mpsc::channel();
    clients::accept_loop(listener, events.clone());
    let (model, notice) = store::load(&dir);
    if let Some(notice) = &notice {
        eprintln!("muxboard daemon: {notice}");
    }
    if let Err(err) = shellint::write_files(&dir.join(SHELL_FILES)) {
        eprintln!("muxboard daemon: no shell integration: {err}");
    }
    let mut daemon = Daemon {
        lookups: projects::follow_branches(events.clone()),
        looking: false,
        to_look_at: BTreeSet::new(),
        trust: Trust::load(&dir),
        config: Config::default(),
        notice,
        dir,
        unsaved: None,
        model,
        panes: HashMap::new(),
        clients: HashMap::new(),
        focus: None,
        events,
        started: Instant::now(),
        had_client: false,
        stopping: false,
        model_dirty: false,
        last_push: Instant::now(),
    };
    daemon.look_at_all();
    daemon.run(rx);
    ptys::wait_until_closed(CLOSE_LIMIT);
    Ok(())
}

fn home_dir() -> PathBuf {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    home.map(PathBuf::from).filter(|dir| dir.is_dir()).unwrap_or_else(|| PathBuf::from("."))
}

/// The folder to start a pane in: the first of these that still exists, else the home folder.
fn start_dir(wanted: &[&str]) -> PathBuf {
    wanted.iter().map(PathBuf::from).find(|dir| dir.is_dir()).unwrap_or_else(home_dir)
}

/// What to run for a pane, and in which folder. An empty command means the user's shell, or for
/// a folder inside WSL the shell there.
fn command_and_folder(
    command: &[String],
    shell: &[String],
    folders: &[&str],
) -> (Vec<String>, PathBuf) {
    let cwd = folders[0];
    let inside = shellint::wsl_folder(cwd).filter(|_| cfg!(windows));
    let mut argv = match (command, &inside) {
        ([], Some((distribution, _))) => vec!["wsl.exe".into(), "-d".into(), distribution.clone()],
        ([], None) if !shell.is_empty() => shell.to_vec(),
        ([], None) => ptys::default_shell(),
        _ => command.to_vec(),
    };
    let Some((_, path)) = inside else { return (argv, start_dir(folders)) };
    if shellint::program_name(&argv[0]) == "wsl" && !argv.iter().any(|arg| arg == "--cd") {
        argv.splice(1..1, ["--cd".to_string(), path]);
        // The folder is given to wsl.exe itself. Touching it from here could block for seconds,
        // while Windows starts the distribution.
        return (argv, home_dir());
    }
    (argv, PathBuf::from(cwd))
}

/// This process's PATH with the folder of the `muxboard` program in front.
fn path_with_own_folder() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let path = std::env::var_os("PATH").unwrap_or_default();
    let folders = std::iter::once(exe.parent()?.to_path_buf()).chain(std::env::split_paths(&path));
    std::env::join_paths(folders).ok()?.into_string().ok()
}

/// Unix time in milliseconds.
fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64)
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|window| window == needle)
}

impl Daemon {
    fn run(mut self, rx: Receiver<Msg>) {
        while !self.stopping && !self.should_exit() {
            // With a client or a terminal, only a message can change anything.
            let mut wait = if self.had_client { Duration::MAX } else { STARTUP_GRACE };
            if self.model_dirty {
                wait = wait.min(PUSH_INTERVAL.saturating_sub(self.last_push.elapsed()));
            }
            if let Some(changed) = self.unsaved {
                wait = wait.min(SAVE_DELAY.saturating_sub(changed.elapsed()));
            }
            if self.panes.values().any(|rt| !rt.held.is_empty()) {
                wait = wait.min(GATHER);
            }
            match rx.recv_timeout(wait.min(Duration::from_secs(3600))) {
                Ok(msg) => self.handle(msg),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            let due = |rt: &PaneRt| !rt.held.is_empty() && rt.passed_on.elapsed() >= GATHER;
            let due: Vec<Id> = self.panes.iter().filter(|(_, rt)| due(rt)).map(|(pane, _)| *pane).collect();
            for pane in due {
                self.pass_on(pane);
            }
            if self.model_dirty && self.last_push.elapsed() >= PUSH_INTERVAL {
                self.push_model();
            }
            if self.unsaved.is_some_and(|changed| changed.elapsed() >= SAVE_DELAY) {
                self.save();
            }
        }
        if self.unsaved.is_some() {
            self.save();
        }
    }

    /// True once nothing is running and nobody is connected. A connection that never said
    /// hello (such as another daemon checking whether this one is alive) does not count.
    fn should_exit(&self) -> bool {
        let running = self.panes.values().any(|pane| pane.pty.is_some());
        let connected = self.clients.values().any(|client| client.hello);
        !running && !connected && (self.had_client || self.started.elapsed() > STARTUP_GRACE)
    }

    fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Connected { client, window, out } => {
                let state = ClientState { out, hello: false, window, subscribed: false, attached: HashMap::new() };
                self.clients.insert(client, state);
            }
            Msg::Gone { client } => self.drop_client(client),
            Msg::Frame { client, frame } => match frame {
                Frame::Control(_) => match frame.parse::<Envelope>() {
                    // The client closes its end once it reads this, which arrives here as `Gone`.
                    Some(Envelope { request: Request::Bye, .. }) => {
                        self.send(client, Frame::control(&ServerMsg::Bye));
                    }
                    Some(Envelope { request: Request::Ack { pane, bytes }, .. }) => {
                        self.caught_up(client, pane, bytes);
                    }
                    Some(Envelope { id, request }) => {
                        let (known, window) = self.clients.get(&client).map_or((false, false), |c| (c.hello, c.window));
                        let left = if !known {
                            Ok(Some(request)) // Which `request` refuses, unless it is the hello.
                        } else if window || access::open_to_all(&request) {
                            self.answer_later(client, id, request)
                        } else {
                            Err(access::REFUSED.to_string())
                        };
                        let answer = match left {
                            Ok(None) => return,
                            Ok(Some(request)) => self.request(client, request),
                            Err(why) => Err(why),
                        };
                        self.reply(client, id, answer);
                    }
                    None => self.drop_client(client),
                },
                Frame::Input { pane, data } => {
                    let allowed = self.clients.get(&client).is_some_and(|c| c.hello && c.window);
                    if allowed {
                        self.type_into(pane, data);
                    }
                }
                Frame::Output { .. } | Frame::Replay { .. } => {}
            },
            Msg::Output { pane, data } => self.output(pane, data),
            Msg::Then(then) => then(self),
            Msg::Exited { pane, code } => {
                if let Some(rt) = self.panes.get_mut(&pane) {
                    rt.pty = None;
                    rt.steps.clear();
                    rt.attention = Attention::default();
                }
                if let Some(model) = self.model.panes.get_mut(&pane) {
                    model.exit_code = Some(code);
                    model.running = None;
                    self.refresh(pane);
                    self.model_dirty = true;
                }
            }
        }
    }

    fn request(&mut self, client: u64, request: Request) -> Answer {
        let hello = self.clients.get(&client).ok_or("unknown client")?.hello;
        match request {
            Request::Hello { version, client: name } => {
                if version != PROTOCOL_VERSION {
                    return Err(version_mismatch(version));
                }
                let state = self.clients.get_mut(&client).ok_or("unknown client")?;
                state.window |= cfg!(debug_assertions) && name == access::STAND_IN;
                if name == "app" && !state.window {
                    return Err("the background process belongs to another copy of muxboard".into());
                }
                state.hello = true;
                self.had_client = true;
                Ok(Some(json!({ "version": PROTOCOL_VERSION })))
            }
            _ if !hello => Err("say hello first".into()),
            Request::Bye => Ok(None), // answered in `handle`, before this is reached
            Request::Subscribe => {
                self.clients.get_mut(&client).ok_or("unknown client")?.subscribed = true;
                let snapshot = self.model_frame();
                self.send(client, snapshot);
                Ok(None)
            }
            Request::Attach { pane } => {
                if self.model.panes.get(&pane).is_some_and(|pane| pane.dormant) {
                    self.start(pane, Ring::new(REPLAY_BYTES));
                    self.touch();
                }
                self.pass_on(pane);
                let replay = self.panes.get(&pane).ok_or("no such pane")?.ring.snapshot();
                self.clients.get_mut(&client).ok_or("unknown client")?.attached.insert(pane, Flow::default());
                if !replay.is_empty() {
                    self.send(client, Frame::Replay { pane, data: replay });
                }
                Ok(None)
            }
            Request::Detach { pane } => {
                self.clients.get_mut(&client).ok_or("unknown client")?.attached.remove(&pane);
                Ok(None)
            }
            Request::StopAll => {
                self.stopping = true;
                Ok(None)
            }
            Request::OpenFolder { path, command } => {
                let path = gitx::plain(Path::new(&path)).to_string_lossy().replacen(r"\\wsl$\", r"\\wsl.localhost\", 1);
                let workspace = self.model.open_folder(&path, command);
                let at = self.model.workspaces.iter().find(|w| w.id == workspace);
                let tab = at.and_then(|w| w.tabs.iter().find(|t| t.id == w.active_tab));
                let pane = tab.map(|t| t.focused_pane).ok_or("the folder has no tab")?;
                self.changed();
                Ok(Some(self.where_is(pane)))
            }
            Request::NewTab { workspace, name, command, folder, outside } => {
                let pane = self.model.new_tab(workspace, name, command).ok_or("no such workspace")?;
                if let (true, Some((_, tab))) = (folder.is_some() || outside, self.model.locate(pane)) {
                    self.model.move_tab(tab, folder, usize::MAX);
                }
                self.changed();
                Ok(Some(self.where_is(pane)))
            }
            Request::MoveTab { tab, folder, index } => {
                let moved = self.model.move_tab(tab, folder, index);
                self.done(moved, "no such tab or folder")
            }
            Request::NewFolder { name } => {
                let folder = self.model.new_folder(&clean_text(&name));
                self.touch();
                Ok(Some(json!({ "folder": folder })))
            }
            Request::RenameFolder { folder, name } => {
                let renamed = self.model.rename_folder(folder, &clean_text(&name));
                self.done(renamed, "no such folder, or no name")
            }
            Request::MoveFolder { folder, index } => {
                let moved = self.model.move_folder(folder, index);
                self.done(moved, "no such folder")
            }
            Request::CollapseFolder { folder, collapsed } => {
                let done = self.model.collapse_folder(folder, collapsed);
                self.done(done, "no such folder")
            }
            Request::ColorFolder { folder, color } => {
                let colored = self.model.color_folder(folder, color);
                self.done(colored, "no such folder")
            }
            Request::DeleteFolder { folder } => {
                let deleted = self.model.delete_folder(folder);
                self.done(deleted, "no such folder")
            }
            Request::CloseFolder { folder } => {
                let tabs = self.model.folders.iter().find(|f| f.id == folder).ok_or("no such folder")?.tabs.clone();
                for tab in tabs {
                    self.model.close_tab(tab);
                }
                self.changed();
                Ok(None)
            }
            Request::CloseTab { tab } => {
                self.model.close_tab(tab);
                self.changed();
                Ok(None)
            }
            Request::RenameTab { tab, name } => {
                let renamed = self.model.rename_tab(tab, &clean_text(&name));
                self.done(renamed, "no such tab")
            }
            Request::Split { pane, dir, command } => {
                let new = self.model.split(pane, dir, command).ok_or("no such pane")?;
                self.changed();
                Ok(Some(json!({ "pane": new })))
            }
            Request::ClosePane { pane } => {
                self.model.close_pane(pane);
                self.changed();
                Ok(None)
            }
            Request::RestartPane { pane } => {
                let rt = self.panes.remove(&pane).ok_or("no such pane")?;
                if rt.pty.is_some() {
                    self.panes.insert(pane, rt);
                    return Err("the pane is still running".into());
                }
                self.start(pane, rt.ring);
                self.touch();
                Ok(None)
            }
            Request::SetRatio { tab, path, ratio } => {
                let set = self.model.set_ratio(tab, &path, ratio);
                self.done(set, "no split at that path")
            }
            Request::Resize { pane, cols, rows } => {
                if let Some(pty) = self.panes.get(&pane).and_then(|p| p.pty.as_ref()) {
                    pty.resize(cols, rows);
                }
                Ok(None)
            }
            Request::Focus { pane, window_focused } => {
                if pane.is_some_and(|pane| self.model.focus(pane)) {
                    self.touch();
                }
                self.set_focus(pane.filter(|_| window_focused).map(|pane| (client, pane)));
                Ok(None)
            }
            Request::Notify { pane, kind, text } => {
                let focused = self.is_focused(pane);
                self.attention(pane)?.notify(kind, &text, focused, now());
                self.refresh(pane);
                Ok(None)
            }
            Request::Hook { pane, event, prompt } => {
                let focused = self.is_focused(pane);
                let rt = self.panes.get_mut(&pane).ok_or("no such pane")?;
                rt.new_session |= event == AgentEvent::Ended;
                if let (Some(model), Some(name)) = (self.model.panes.get_mut(&pane), prompt.as_deref().and_then(title::of_prompt)) {
                    if rt.new_session || (model.title.is_none() && model.prompt.is_none()) {
                        model.title = None;
                        model.prompt = Some(name);
                        self.model_dirty = true;
                    }
                    rt.new_session = false;
                }
                rt.attention.agent(event, focused, now());
                self.refresh(pane);
                self.look_at(pane); // An agent changes branches without a prompt in between.
                Ok(None)
            }
            Request::StatusSet { pane, key, text } => {
                let statuses = self.statuses(pane)?;
                if statuses.len() >= MAX_STATUSES && !statuses.contains_key(&key) {
                    return Err(format!("a tab holds at most {MAX_STATUSES} status texts"));
                }
                statuses.insert(key, clean_text(&text));
                self.model_dirty = true;
                Ok(None)
            }
            Request::StatusClear { pane, key } => {
                self.statuses(pane)?.remove(&key);
                self.model_dirty = true;
                Ok(None)
            }
            Request::List => Ok(Some(serde_json::to_value(&self.model).map_err(|err| err.to_string())?)),
            Request::Ack { .. } => Ok(None), // Dealt with in `handle`, without a reply.
            Request::ClearHistory { pane } => {
                self.panes.get(&pane).ok_or("no such pane")?;
                // As part of the output, so that later replays forget it as well.
                self.output(pane, CLEAR_HISTORY.to_vec());
                Ok(None)
            }
            Request::Settings => {
                let mistake = self.read_settings();
                let notice = self.notice.take();
                Ok(Some(json!({ "config": self.config, "mistake": mistake, "notice": notice })))
            }
            Request::ChangeSettings { changes } => {
                config::change(&self.dir, changes)?;
                self.request(client, Request::Settings)
            }
            Request::Agents => Ok(Some(hooks::agents())),
            Request::ConnectAgent { agent, on } => {
                let agent = hooks::named(&agent)?;
                if on { hooks::install(agent, false)? } else { hooks::uninstall(agent)? }
                Ok(Some(hooks::agents()))
            }
            Request::SettingsFile => {
                let file = config::create(&self.dir).map_err(|err| format!("the settings file: {err}"))?;
                Ok(Some(json!({ "path": file })))
            }
            // Taken by `answer_later` before this is reached.
            Request::Branches { .. }
            | Request::Worktrees { .. }
            | Request::WorktreeCreate { .. }
            | Request::WorktreeRemove { .. }
            | Request::Project { .. }
            | Request::TrustProject { .. }
            | Request::RunCommand { .. }
            | Request::FindPaths { .. } => Ok(None),
        }
    }

    /// Reads the settings again. With a mistake in them the last good ones stay, and the mistake
    /// is returned.
    fn read_settings(&mut self) -> Option<String> {
        let (config, mistake) = config::load(&self.dir);
        if mistake.is_none() {
            self.config = config;
        }
        mistake
    }

    fn attention(&mut self, pane: Id) -> Result<&mut Attention, String> {
        self.panes.get_mut(&pane).map(|rt| &mut rt.attention).ok_or_else(|| "no such pane".to_string())
    }

    /// The status texts of the tab that a pane is in.
    fn statuses(&mut self, pane: Id) -> Result<&mut BTreeMap<String, String>, String> {
        let (_, tab) = self.model.locate(pane).ok_or("no such pane")?;
        let found = self.model.workspaces.iter_mut().flat_map(|w| &mut w.tabs).find(|t| t.id == tab);
        found.map(|t| &mut t.statuses).ok_or_else(|| "no such pane".to_string())
    }

    /// The reply that names a new pane.
    fn where_is(&self, pane: Id) -> Value {
        let (workspace, tab) = self.model.locate(pane).unzip();
        json!({ "workspace": workspace, "tab": tab, "pane": pane })
    }

    fn is_focused(&self, pane: Id) -> bool {
        self.focus.is_some_and(|(_, focused)| focused == pane)
    }

    fn set_focus(&mut self, focus: Option<(u64, Id)>) {
        let before = std::mem::replace(&mut self.focus, focus);
        if let Some(rt) = focus.and_then(|(_, pane)| self.panes.get_mut(&pane)) {
            rt.attention.seen();
        }
        for (_, pane) in [before, focus].into_iter().flatten() {
            self.refresh(pane);
        }
    }

    fn type_into(&mut self, pane: Id, data: Vec<u8>) {
        let Some(rt) = self.panes.get_mut(&pane) else { return };
        rt.attention.typed(&data);
        if let Some(pty) = &rt.pty {
            pty.write(data);
        }
        self.refresh(pane);
    }

    /// Brings a pane's state in the model up to date with its attention.
    fn refresh(&mut self, pane: Id) {
        let focused = self.is_focused(pane);
        let (Some(rt), Some(model)) = (self.panes.get(&pane), self.model.panes.get_mut(&pane)) else { return };
        let state = rt.attention.state(focused);
        if model.state != state {
            model.state = state;
            // Not `touch`: this is never saved, so it is no reason to write the file.
            self.model_dirty = true;
        }
    }

    /// Marks the model as changed: subscribers get a snapshot and the state file gets saved.
    fn touch(&mut self) {
        self.model_dirty = true;
        self.unsaved = Some(Instant::now());
    }

    fn save(&mut self) {
        self.unsaved = None;
        if let Err(err) = store::save(&self.dir, &self.model) {
            eprintln!("muxboard daemon: could not save the layout: {err}");
        }
    }

    /// Finishes a request that changes the model without adding or removing panes.
    fn done(&mut self, happened: bool, otherwise: &str) -> Answer {
        if !happened {
            return Err(otherwise.to_string());
        }
        self.touch();
        Ok(None)
    }

    /// Call after the set of panes may have changed: starts new ones and ends removed ones.
    fn changed(&mut self) {
        self.panes.retain(|pane, _| self.model.panes.contains_key(pane));
        let waiting = self.model.panes.values().filter(|pane| !pane.dormant && !self.panes.contains_key(&pane.id));
        let new: Vec<Id> = waiting.map(|pane| pane.id).collect();
        for pane in new {
            self.start(pane, Ring::new(REPLAY_BYTES));
        }
        self.touch();
    }

    /// Starts the process for a pane that is in the model. A failure is written into the pane.
    fn start(&mut self, pane: Id, ring: Ring) {
        let Some((workspace, _)) = self.model.locate(pane) else { return };
        self.read_settings();
        let at = self.model.workspaces.iter().find(|w| w.id == workspace);
        let folder = at.map(|w| w.folder.clone()).unwrap_or_default();
        let repo = at.and_then(|w| self.model.repos.iter().find(|r| r.id == w.repo));
        let root = repo.map(|r| r.root.clone()).unwrap_or_default();
        let Some(spec) = self.model.panes.get_mut(&pane) else { return };
        spec.dormant = false;
        let wanted = spec.cwd.clone();
        let (argv, cwd) = command_and_folder(&spec.command, &self.config.shell, &[&wanted, &folder, &root]);
        let launch = if self.config.shell_integration {
            shellint::integrate(argv.clone(), &self.dir.join(SHELL_FILES), |name| std::env::var(name).ok())
        } else {
            Launch { argv: argv.clone(), env: vec![] }
        };
        let reports_prompts = launch != Launch { argv, env: vec![] };
        let mut env = vec![
            ("MUXBOARD_PANE", pane.to_string()),
            ("MUXBOARD_WORKSPACE", workspace.to_string()),
            ("COLORTERM", "truecolor".to_string()),
            // Also hides the terminal that muxboard itself may have been started from.
            ("TERM_PROGRAM", "muxboard".to_string()),
            ("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION").to_string()),
        ];
        // An app started from the Finder has no language set, and without one shells and editors
        // on a Mac do not use UTF-8.
        let has_language = ["LC_ALL", "LC_CTYPE", "LANG"].iter().any(|name| std::env::var_os(name).is_some());
        if cfg!(target_os = "macos") && !has_language {
            env.push(("LANG", "en_US.UTF-8".to_string()));
        }
        // So that `muxboard` works in the pane and talks to this daemon.
        env.push(("MUXBOARD_DATA_DIR", self.dir.to_string_lossy().into_owned()));
        if let Some(path) = path_with_own_folder() {
            env.push(("PATH", path));
        }
        if let Ok(exe) = std::env::current_exe() {
            env.push(("MUXBOARD_EXE", exe.to_string_lossy().into_owned()));
            if let Some(folder) = exe.parent().filter(|_| cfg!(unix)) {
                env.push(("MUXBOARD_BIN", folder.to_string_lossy().into_owned()));
            }
        }
        if cfg!(unix) {
            env.push(("TERM", "xterm-256color".to_string()));
        }
        let env: Vec<(String, String)> =
            env.into_iter().map(|(name, value)| (name.to_string(), value)).chain(launch.env).collect();
        let started = Pty::spawn(pane, &launch.argv, &cwd, &env, self.events.clone());
        spec.exit_code = started.as_ref().err().map(|_| -1);
        let (pty, failure) = match started {
            Ok(pty) => (Some(pty), None),
            Err(why) => (None, Some(format!("muxboard: {why}\r\n"))),
        };
        spec.running = None;
        let rt = PaneRt {
            ring,
            held: vec![],
            passed_on: Instant::now(),
            pty,
            scanner: Scanner::default(),
            attention: Attention::default(),
            steps: VecDeque::new(),
            reports_prompts,
            at_prompt: false,
            in_command: false,
            new_session: false,
        };
        self.panes.insert(pane, rt);
        self.refresh(pane);
        self.look_at(pane);
        if let Some(text) = failure {
            self.output(pane, text.into_bytes());
        } else if shellint::wsl_folder(&wanted).is_none() && !Path::new(&wanted).is_dir() {
            let note = format!("muxboard: {wanted} does not exist any more. This terminal starts in {}.\r\n", cwd.display());
            self.output(pane, note.into_bytes());
        }
    }

    /// Records a pane's output and passes it to every client attached to that pane.
    fn output(&mut self, pane: Id, data: Vec<u8>) {
        let Some(rt) = self.panes.get_mut(&pane) else { return };
        rt.ring.push(&data);
        let signals = rt.scanner.feed(&data);
        if !signals.is_empty() {
            self.heard(pane, signals);
        }
        let Some(rt) = self.panes.get(&pane) else { return };
        if !self.clients.values().any(|c| c.attached.contains_key(&pane)) {
            // ConPTY asks for the cursor position when a pane starts and waits for the answer.
            // With no app attached there is no terminal to give it, so answer here.
            if let Some(pty) = rt.pty.as_ref().filter(|_| contains(&data, b"\x1b[6n")) {
                pty.write(CURSOR_REPORT.to_vec());
            }
            return;
        }
        let Some(rt) = self.panes.get_mut(&pane) else { return };
        rt.held.extend(data);
        if rt.held.len() >= MAX_GATHER || rt.passed_on.elapsed() >= GATHER {
            self.pass_on(pane);
        }
    }

    /// Sends a pane's gathered output to every client that is attached to it and keeps up.
    fn pass_on(&mut self, pane: Id) {
        let Some(rt) = self.panes.get_mut(&pane).filter(|rt| !rt.held.is_empty()) else { return };
        let data = std::mem::take(&mut rt.held);
        rt.passed_on = Instant::now();
        let mut watchers = vec![];
        for (client, state) in &mut self.clients {
            let Some(flow) = state.attached.get_mut(&pane) else { continue };
            flow.missed |= flow.bytes > MAX_BEHIND;
            if !flow.missed {
                flow.bytes += data.len();
                watchers.push(*client);
            }
        }
        for client in watchers {
            self.send(client, Frame::Output { pane, data: data.clone() });
        }
    }

    /// Takes in how much of a pane's output a client has dealt with. One that had to miss some
    /// gets it all as a replay, once there is little left of what it had been sent before.
    fn caught_up(&mut self, client: u64, pane: Id, bytes: usize) {
        self.pass_on(pane);
        let flow = self.clients.get_mut(&client).and_then(|c| c.attached.get_mut(&pane));
        let (Some(flow), Some(rt)) = (flow, self.panes.get(&pane)) else { return };
        flow.bytes = flow.bytes.saturating_sub(bytes);
        if flow.missed && flow.bytes < MAX_BEHIND / 4 {
            flow.missed = false;
            let data = rt.ring.snapshot();
            self.send(client, Frame::Replay { pane, data });
        }
    }

    /// Acts on what a pane's output said.
    fn heard(&mut self, pane: Id, signals: Vec<Signal>) {
        let focused = self.is_focused(pane);
        let (Some(rt), Some(model)) = (self.panes.get_mut(&pane), self.model.panes.get_mut(&pane)) else { return };
        let (cwd, running, session) = (model.cwd.clone(), model.running.clone(), model.title.clone());
        let mut prompted = false;
        for signal in signals {
            match signal {
                Signal::Notify { title, body } => {
                    let text = if body.is_empty() { title } else { body };
                    rt.attention.in_band(&text, focused, now());
                }
                Signal::Bell => rt.attention.in_band("", focused, now()),
                // Shells report their folder at every prompt.
                Signal::Cwd(folder) => {
                    // Anything can print this.
                    if !paths::leaves(&folder, &model.cwd) {
                        model.cwd = folder;
                    }
                    prompted = true;
                    rt.at_prompt = !rt.in_command;
                }
                Signal::Title(text) => {
                    // Other programs set titles too, but only an agent's says what the tab is for.
                    if rt.attention.has_agent() || model.running.as_deref().is_some_and(title::is_agent) {
                        if let Some(name) = title::of_session(&text, &model.cwd) {
                            model.title = Some(name);
                            rt.new_session = false;
                        }
                    }
                }
                Signal::CommandStart { name } => {
                    if title::is_agent(&name) {
                        (model.title, model.prompt) = (None, None);
                    }
                    model.running = Some(name).filter(|name| !name.is_empty());
                    rt.command_started();
                }
                Signal::CommandEnd { code } => {
                    model.running = None;
                    rt.attention.agent_gone();
                    rt.in_command = false;
                    if code.is_some_and(|code| code != 0) && !rt.steps.is_empty() {
                        rt.steps.clear();
                        rt.attention.notify(NeedKind::Done, "The setup failed, so the rest was not started", focused, now());
                    }
                }
            }
        }
        let (moved, changed) = (model.cwd != cwd || model.title != session, model.running != running);
        if moved {
            self.touch();
        } else if changed {
            self.model_dirty = true;
        }
        self.refresh(pane);
        if prompted {
            self.look_at(pane);
            self.next_step(pane);
        }
    }

    fn model_frame(&self) -> Frame {
        Frame::Control(json!({ "type": "model", "model": &self.model }).to_string())
    }

    fn push_model(&mut self) {
        self.model_dirty = false;
        self.last_push = Instant::now();
        let snapshot = self.model_frame();
        let subscribers: Vec<u64> = self.clients.iter().filter(|(_, c)| c.subscribed).map(|(id, _)| *id).collect();
        for client in subscribers {
            self.send(client, snapshot.clone());
        }
    }

    fn reply(&mut self, client: u64, id: u64, answer: Answer) {
        let (ok, data, error) = match answer {
            Ok(data) => (true, data, None),
            Err(error) => (false, None, Some(error)),
        };
        self.send(client, Frame::control(&ServerMsg::Reply { id, ok, error, data }));
    }

    /// Queues a frame for a client. A client whose queue is full or closed is dropped.
    fn send(&mut self, client: u64, frame: Frame) {
        let delivered = self.clients.get(&client).is_some_and(|c| c.out.try_send(frame).is_ok());
        if !delivered {
            self.drop_client(client);
        }
    }

    fn drop_client(&mut self, client: u64) {
        self.clients.remove(&client);
        if self.focus.is_some_and(|(focused_by, _)| focused_by == client) {
            self.set_focus(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mb-daemon-{name}"));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_pane_starts_in_its_own_folder_when_that_exists() {
        let own = temp_dir("own");
        let workspace = temp_dir("own-ws");
        assert_eq!(start_dir(&[&own.to_string_lossy(), &workspace.to_string_lossy()]), own);
    }

    #[test]
    fn a_missing_folder_falls_back_to_the_workspace_folder() {
        let workspace = temp_dir("fallback-ws");
        assert_eq!(start_dir(&["/no/such/folder/muxboard", &workspace.to_string_lossy()]), workspace);
    }

    #[test]
    fn with_both_missing_a_pane_starts_in_the_home_folder() {
        assert_eq!(start_dir(&["/no/such/folder/a", "/no/such/folder/b"]), home_dir());
    }
}

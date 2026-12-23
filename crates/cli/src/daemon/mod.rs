//! The background process. One thread owns all state and handles one message at a time;
//! every other thread only sends it messages.

mod clients;
mod projects;
mod ptys;
mod store;

use muxboard_core::attention::Attention;
use muxboard_core::ipc::{self, Client};
use muxboard_core::model::{Id, Model, NeedKind};
use muxboard_core::project::Trust;
use muxboard_core::protocol::{Envelope, Frame, Request, ServerMsg, PROTOCOL_VERSION};
use muxboard_core::scanner::{clean_text, Scanner, Signal};
use muxboard_core::shellint::{self, Launch};
use muxboard_core::{config, gitx, paths};
use projects::Step;
use ptys::{Pty, Ring, CURSOR_REPORT, REPLAY_BYTES};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How long a daemon with nothing to do waits for its first client before giving up.
const STARTUP_GRACE: Duration = Duration::from_secs(30);
/// Model snapshots go out at most this often.
const PUSH_INTERVAL: Duration = Duration::from_millis(16);
const MAX_STATUSES: usize = 20;
/// Where the shell integration scripts are, inside the data folder.
const SHELL_FILES: &str = "shell";
const IDLE_TICK: Duration = Duration::from_millis(250);
/// How long the daemon may take to close its terminals' consoles before it exits anyway.
const CLOSE_LIMIT: Duration = Duration::from_secs(5);
/// The state file is written once the model has been quiet for this long.
const SAVE_DELAY: Duration = Duration::from_millis(500);

pub enum Msg {
    Connected { client: u64, out: SyncSender<Frame> },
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
    subscribed: bool,
    attached: HashSet<Id>,
}

/// What the daemon keeps for a pane beyond the model: its replay buffer, what its output and
/// its agent have said, and, while the process is alive, its pty.
struct PaneRt {
    ring: Ring,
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
    /// Folders to read the branch of.
    lookups: Sender<String>,
    trust: Trust,
    started: Instant,
    had_client: bool,
    stopping: bool,
    model_dirty: bool,
    last_push: Instant,
}

type Answer = Result<Option<Value>, String>;

pub fn run() -> io::Result<()> {
    let dir = paths::data_dir();
    create_private_dir(&dir)?;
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
    if let Some(notice) = notice {
        eprintln!("muxboard daemon: {notice}");
    }
    if let Err(err) = shellint::write_files(&dir.join(SHELL_FILES)) {
        eprintln!("muxboard daemon: no shell integration: {err}");
    }
    let daemon = Daemon {
        lookups: projects::follow_branches(events.clone()),
        trust: Trust::load(&dir),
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

fn create_private_dir(dir: &Path) -> io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir)
}

fn home_dir() -> PathBuf {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    home.map(PathBuf::from).filter(|dir| dir.is_dir()).unwrap_or_else(|| PathBuf::from("."))
}

/// The folder to start a pane in: its own if that still exists, else its workspace's folder,
/// else the home folder.
fn start_dir(cwd: &str, workspace_folder: &str) -> PathBuf {
    [cwd, workspace_folder].into_iter().map(PathBuf::from).find(|dir| dir.is_dir()).unwrap_or_else(home_dir)
}

/// What to run for a pane, and in which folder. An empty command means the user's shell, or for
/// a folder inside WSL the shell there.
fn command_and_folder(
    command: &[String],
    shell: &[String],
    cwd: &str,
    workspace_folder: &str,
) -> (Vec<String>, PathBuf) {
    let inside = shellint::wsl_folder(cwd).filter(|_| cfg!(windows));
    let mut argv = match (command, &inside) {
        ([], Some((distribution, _))) => vec!["wsl.exe".into(), "-d".into(), distribution.clone()],
        ([], None) if !shell.is_empty() => shell.to_vec(),
        ([], None) => ptys::default_shell(),
        _ => command.to_vec(),
    };
    let Some((_, path)) = inside else { return (argv, start_dir(cwd, workspace_folder)) };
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
            let mut wait = IDLE_TICK;
            if self.model_dirty {
                wait = wait.min(PUSH_INTERVAL.saturating_sub(self.last_push.elapsed()));
            }
            if let Some(changed) = self.unsaved {
                wait = wait.min(SAVE_DELAY.saturating_sub(changed.elapsed()));
            }
            match rx.recv_timeout(wait) {
                Ok(msg) => self.handle(msg),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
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
            Msg::Connected { client, out } => {
                let state = ClientState { out, hello: false, subscribed: false, attached: HashSet::new() };
                self.clients.insert(client, state);
            }
            Msg::Gone { client } => self.drop_client(client),
            Msg::Frame { client, frame } => match frame {
                Frame::Control(_) => match frame.parse::<Envelope>() {
                    // The client closes its end once it reads this, which arrives here as `Gone`.
                    Some(Envelope { request: Request::Bye, .. }) => {
                        self.send(client, Frame::control(&ServerMsg::Bye));
                    }
                    Some(Envelope { id, request }) => {
                        let known = self.clients.get(&client).is_some_and(|c| c.hello);
                        let answer = match if known { self.answer_later(client, id, request) } else { Ok(Some(request)) } {
                            Ok(None) => return,
                            Ok(Some(request)) => self.request(client, request),
                            Err(why) => Err(why),
                        };
                        self.reply(client, id, answer);
                    }
                    None => self.drop_client(client),
                },
                Frame::Input { pane, data } => {
                    let allowed = self.clients.get(&client).is_some_and(|c| c.hello);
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
            Request::Hello { version, .. } => {
                if version != PROTOCOL_VERSION {
                    return Err(format!(
                        "protocol version mismatch: the daemon speaks {PROTOCOL_VERSION}, the client {version}"
                    ));
                }
                self.clients.get_mut(&client).ok_or("unknown client")?.hello = true;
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
                let replay = self.panes.get(&pane).ok_or("no such pane")?.ring.snapshot();
                self.clients.get_mut(&client).ok_or("unknown client")?.attached.insert(pane);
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
                self.list_worktrees(path);
                let pane = self
                    .model
                    .workspaces
                    .iter()
                    .find(|w| w.id == workspace)
                    .and_then(|w| w.tabs.iter().find(|t| t.id == w.active_tab))
                    .map(|t| t.focused_pane);
                self.changed();
                Ok(Some(json!({ "workspace": workspace, "pane": pane })))
            }
            Request::CloseWorkspace { workspace } => {
                self.model.close_workspace(workspace);
                self.changed();
                Ok(None)
            }
            Request::MoveWorkspace { workspace, index } => {
                let moved = self.model.move_workspace(workspace, index);
                self.done(moved, "no such workspace")
            }
            Request::NewTab { workspace, name, command } => {
                let pane = self.model.new_tab(workspace, name, command).ok_or("no such workspace")?;
                self.changed();
                Ok(Some(json!({ "pane": pane })))
            }
            Request::CloseTab { tab } => {
                self.model.close_tab(tab);
                self.changed();
                Ok(None)
            }
            Request::RenameTab { tab, name } => {
                let renamed = self.model.rename_tab(tab, &name);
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
            Request::Hook { pane, event } => {
                let focused = self.is_focused(pane);
                self.attention(pane)?.agent(event, focused, now());
                self.refresh(pane);
                self.look_at(pane); // An agent changes branches without a prompt in between.
                Ok(None)
            }
            Request::StatusSet { workspace, key, text } => {
                let statuses = self.statuses(workspace)?;
                if statuses.len() >= MAX_STATUSES && !statuses.contains_key(&key) {
                    return Err(format!("a workspace holds at most {MAX_STATUSES} status texts"));
                }
                statuses.insert(key, clean_text(&text));
                self.model_dirty = true;
                Ok(None)
            }
            Request::StatusClear { workspace, key } => {
                self.statuses(workspace)?.remove(&key);
                self.model_dirty = true;
                Ok(None)
            }
            Request::Send { pane, text } => {
                self.model.panes.get(&pane).ok_or("no such pane")?;
                if self.panes.get(&pane).is_none_or(|rt| rt.pty.is_none()) {
                    return Err("nothing is running in that pane".into());
                }
                self.type_into(pane, text.into_bytes());
                Ok(None)
            }
            Request::List => Ok(Some(serde_json::to_value(&self.model).map_err(|err| err.to_string())?)),
            // Taken by `answer_later` before this is reached.
            Request::Branches { .. }
            | Request::WorktreeCreate { .. }
            | Request::WorktreeRemove { .. }
            | Request::Project { .. }
            | Request::TrustProject { .. }
            | Request::RunCommand { .. } => Ok(None),
        }
    }

    fn attention(&mut self, pane: Id) -> Result<&mut Attention, String> {
        self.panes.get_mut(&pane).map(|rt| &mut rt.attention).ok_or_else(|| "no such pane".to_string())
    }

    fn statuses(&mut self, workspace: Id) -> Result<&mut BTreeMap<String, String>, String> {
        let found = self.model.workspaces.iter_mut().find(|w| w.id == workspace);
        found.map(|w| &mut w.statuses).ok_or_else(|| "no such workspace".to_string())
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
        let folder = self.model.workspaces.iter().find(|w| w.id == workspace).map(|w| w.folder.clone());
        let folder = folder.unwrap_or_default();
        let Some(spec) = self.model.panes.get_mut(&pane) else { return };
        spec.dormant = false;
        let config = config::load(&self.dir).0;
        let (argv, cwd) = command_and_folder(&spec.command, &config.shell, &spec.cwd, &folder);
        let launch = if config.shell_integration {
            shellint::integrate(argv.clone(), &self.dir.join(SHELL_FILES), |name| std::env::var(name).ok())
        } else {
            Launch { argv: argv.clone(), env: vec![] }
        };
        let reports_prompts = launch != Launch { argv, env: vec![] };
        let mut env = vec![
            ("MUXBOARD_PANE", pane.to_string()),
            ("MUXBOARD_WORKSPACE", workspace.to_string()),
            ("COLORTERM", "truecolor".to_string()),
        ];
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
            pty,
            scanner: Scanner::default(),
            attention: Attention::default(),
            steps: VecDeque::new(),
            reports_prompts,
            at_prompt: false,
            in_command: false,
        };
        self.panes.insert(pane, rt);
        self.refresh(pane);
        self.look_at(pane);
        if let Some(text) = failure {
            self.output(pane, text.into_bytes());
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
        let watchers: Vec<u64> =
            self.clients.iter().filter(|(_, c)| c.attached.contains(&pane)).map(|(id, _)| *id).collect();
        if watchers.is_empty() {
            // ConPTY asks for the cursor position when a pane starts and waits for the answer.
            // With no app attached there is no terminal to give it, so answer here.
            if let Some(pty) = rt.pty.as_ref().filter(|_| contains(&data, b"\x1b[6n")) {
                pty.write(CURSOR_REPORT.to_vec());
            }
            return;
        }
        for client in watchers {
            self.send(client, Frame::Output { pane, data: data.clone() });
        }
    }

    /// Acts on what a pane's output said.
    fn heard(&mut self, pane: Id, signals: Vec<Signal>) {
        let focused = self.is_focused(pane);
        let (Some(rt), Some(model)) = (self.panes.get_mut(&pane), self.model.panes.get_mut(&pane)) else { return };
        let (cwd, running) = (model.cwd.clone(), model.running.clone());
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
                    model.cwd = folder;
                    prompted = true;
                    rt.at_prompt = !rt.in_command;
                }
                Signal::CommandStart { name } => {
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
        let (moved, changed) = (model.cwd != cwd, model.running != running);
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
        assert_eq!(start_dir(&own.to_string_lossy(), &workspace.to_string_lossy()), own);
    }

    #[test]
    fn a_missing_folder_falls_back_to_the_workspace_folder() {
        let workspace = temp_dir("fallback-ws");
        assert_eq!(start_dir("/no/such/folder/muxboard", &workspace.to_string_lossy()), workspace);
    }

    #[test]
    fn with_both_missing_a_pane_starts_in_the_home_folder() {
        assert_eq!(start_dir("/no/such/folder/a", "/no/such/folder/b"), home_dir());
    }
}

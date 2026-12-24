//! Starts a real daemon in its own data folder for an integration test.
#![allow(dead_code)]

use muxboard_core::ipc::Client;
use muxboard_core::model::{Id, Model};
use muxboard_core::protocol::{Frame, Request, ServerMsg};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

const MUXBOARD: &str = env!("CARGO_BIN_EXE_muxboard");
static NEXT: AtomicU32 = AtomicU32::new(0);

pub struct TestDaemon {
    pub dir: PathBuf,
    child: Child,
}

pub fn spawn_daemon(dir: &Path) -> Child {
    spawn_daemon_with(Path::new(MUXBOARD), dir, |_, _| {})
}

fn spawn_daemon_with(muxboard: &Path, dir: &Path, prepare: impl FnOnce(&Path, &mut Command)) -> Child {
    let mut command = Command::new(muxboard);
    // Never let a test run put a console window on screen.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
        .arg("daemon")
        .env("MUXBOARD_DATA_DIR", dir)
        // What is typed here stays out of the history of the user's own shells.
        .env("MUXBOARD_CHECKS", "1")
        .env("HISTFILE", dir.join("history"))
        .stdin(Stdio::null())
        .stdout(Stdio::null());
    prepare(dir, &mut command);
    command.spawn().expect("start the daemon")
}

/// Waits for a process to end. None if it is still running after `timeout`.
pub fn wait_exit(child: &mut Child, timeout: Duration) -> Option<std::process::ExitStatus> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait().expect("poll the process") {
            return Some(status);
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

impl TestDaemon {
    pub fn start() -> TestDaemon {
        TestDaemon::start_with(|_, _| {})
    }

    /// Starts a daemon after `prepare` has set up its new data folder and its environment.
    pub fn start_with(prepare: impl FnOnce(&Path, &mut Command)) -> TestDaemon {
        TestDaemon::start_program(Path::new(MUXBOARD), prepare)
    }

    /// Starts the daemon of another copy of muxboard.
    pub fn start_from(muxboard: &Path) -> TestDaemon {
        TestDaemon::start_program(muxboard, |_, _| {})
    }

    fn start_program(muxboard: &Path, prepare: impl FnOnce(&Path, &mut Command)) -> TestDaemon {
        let unique = format!("mb-test-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst));
        let dir = std::env::temp_dir().join(unique);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create the test data folder");
        let child = spawn_daemon_with(muxboard, &dir, prepare);
        TestDaemon::wait_for(dir, child)
    }

    /// Starts a daemon on an existing data folder, for restart tests.
    pub fn start_in(dir: PathBuf) -> TestDaemon {
        let child = spawn_daemon(&dir);
        TestDaemon::wait_for(dir, child)
    }

    fn wait_for(dir: PathBuf, child: Child) -> TestDaemon {
        let daemon = TestDaemon { dir, child };
        let deadline = Instant::now() + Duration::from_secs(10);
        while Client::connect_raw(&daemon.dir).is_err() {
            assert!(Instant::now() < deadline, "the daemon did not start listening");
            std::thread::sleep(Duration::from_millis(25));
        }
        daemon
    }

    /// A client with the rights of the window, which a debug build gives to this name.
    pub fn client(&self) -> Client {
        Client::connect(&self.dir, "dev").expect("connect and say hello")
    }

    /// Waits for the daemon to exit by itself. None if it is still running after `timeout`.
    pub fn wait_exit(&mut self, timeout: Duration) -> Option<std::process::ExitStatus> {
        wait_exit(&mut self.child, timeout)
    }

    /// The processes the daemon started that are still alive, as "name pid". Works after it exits.
    #[cfg(windows)]
    pub fn children(&self) -> Vec<String> {
        let script = format!(
            "Get-CimInstance Win32_Process -Filter 'ParentProcessId={}' | ForEach-Object {{ $_.Name + ' ' + $_.ProcessId }}",
            self.child.id()
        );
        pwsh(&script).lines().map(String::from).collect()
    }

    /// Ends the daemon the way a crash does, with no chance to clean up.
    pub fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    /// Stops the daemon but keeps its data folder. Returns the folder.
    pub fn stop_keeping_data(mut self) -> PathBuf {
        let _ = self.child.kill();
        let _ = self.child.wait();
        std::mem::take(&mut self.dir)
    }
}

impl Drop for TestDaemon {
    fn drop(&mut self) {
        // Ask first. On Windows a daemon that is killed leaves its console hosts running.
        if let Ok(mut client) = Client::connect(&self.dir, "test cleanup") {
            let _ = client.request(Request::StopAll);
            wait_exit(&mut self.child, Duration::from_secs(3));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        // The shells end just after the daemon does. Until then Windows keeps their folder.
        let deadline = Instant::now() + Duration::from_secs(3);
        while self.dir.exists() && std::fs::remove_dir_all(&self.dir).is_err() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// What a PowerShell script prints.
#[cfg(windows)]
pub fn pwsh(script: &str) -> String {
    use std::os::windows::process::CommandExt;
    let mut command = Command::new("pwsh.exe");
    command.args(["-NoProfile", "-Command", script]).creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    String::from_utf8_lossy(&command.output().expect("run PowerShell").stdout).trim().to_string()
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// Reads output and replay frames for `pane` until the collected bytes contain `needle`.
/// Returns everything collected. Panics after `timeout`.
pub fn read_until(client: &mut Client, pane: Id, needle: &[u8], timeout: Duration) -> Vec<u8> {
    let deadline = Instant::now() + timeout;
    let mut seen = Vec::new();
    loop {
        if contains(&seen, needle) {
            return seen;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(
            !left.is_zero(),
            "timed out waiting for {:?}; saw {:?}",
            String::from_utf8_lossy(needle),
            String::from_utf8_lossy(&seen)
        );
        match client.recv(left) {
            Some(Frame::Output { pane: from, data }) if from == pane => {
                // A real terminal answers a live cursor-position query, and ConPTY waits for
                // that answer when a pane starts. Queries inside a replay are never answered.
                if contains(&data, b"\x1b[6n") {
                    client.send(&Frame::Input { pane, data: b"\x1b[1;1R".to_vec() }).expect("answer the query");
                }
                seen.extend(data);
            }
            Some(Frame::Replay { pane: from, data }) if from == pane => seen.extend(data),
            _ => {}
        }
    }
}

/// Attaches to a pane and waits until its shell shows a prompt.
pub fn attach_ready(client: &mut Client, pane: Id) {
    client.request(Request::Attach { pane }).expect("send").expect("attach");
    wait_ready(client, pane);
}

/// Waits until the shell in an attached pane shows a prompt.
pub fn wait_ready(client: &mut Client, pane: Id) {
    let prompt: &[u8] = if cfg!(windows) { b"> " } else { b"$ " };
    read_until(client, pane, prompt, Duration::from_secs(30));
}

/// Opens a folder with a plain shell, attaches, and waits for the prompt. Returns the pane id.
pub fn attached_shell(client: &mut Client, dir: &Path) -> Id {
    let pane = open_shell(client, dir);
    attach_ready(client, pane);
    pane
}

/// A shell that starts fast and prints no banner, as the command for a test pane.
pub fn plain_shell() -> Vec<String> {
    if cfg!(windows) {
        vec!["pwsh.exe".into(), "-NoProfile".into(), "-NoLogo".into()]
    } else {
        vec!["/bin/sh".into()]
    }
}

/// Opens a folder with a plain shell in it. Returns the pane id.
pub fn open_shell(client: &mut Client, dir: &Path) -> Id {
    let request = Request::OpenFolder { path: dir.to_string_lossy().into_owned(), command: plain_shell() };
    let data = client.request(request).expect("send").expect("open folder").expect("reply data");
    data["pane"].as_u64().expect("pane id") as Id
}

pub fn type_into(client: &mut Client, pane: Id, text: &str) {
    client.send(&Frame::Input { pane, data: text.as_bytes().to_vec() }).unwrap();
}

pub fn ok(client: &mut Client, request: Request) -> Option<serde_json::Value> {
    client.request(request).expect("send").expect("the daemon accepted the request")
}

/// The next model snapshot, skipping terminal output.
pub fn next_model(client: &mut Client) -> Model {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(!left.is_zero(), "timed out waiting for a model snapshot");
        if let Some(ServerMsg::Model { model }) = client.recv(left).and_then(|f| f.parse()) {
            return model;
        }
    }
}

/// Keeps reading snapshots until one satisfies `done`.
pub fn model_where(client: &mut Client, done: impl Fn(&Model) -> bool) -> Model {
    loop {
        let model = next_model(client);
        if done(&model) {
            return model;
        }
    }
}

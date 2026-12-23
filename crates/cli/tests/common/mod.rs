//! Starts a real daemon in its own data folder for an integration test.
#![allow(dead_code)]

use muxboard_core::ipc::Client;
use muxboard_core::model::Id;
use muxboard_core::protocol::{Frame, Request};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

static NEXT: AtomicU32 = AtomicU32::new(0);

pub struct TestDaemon {
    pub dir: PathBuf,
    child: Child,
}

pub fn spawn_daemon(dir: &Path) -> Child {
    Command::new(env!("CARGO_BIN_EXE_muxboard"))
        .arg("daemon")
        .env("MUXBOARD_DATA_DIR", dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .expect("start the daemon")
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
        let unique = format!("mb-test-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst));
        let dir = std::env::temp_dir().join(unique);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create the test data folder");
        TestDaemon::start_in(dir)
    }

    /// Starts a daemon on an existing data folder, for restart tests.
    pub fn start_in(dir: PathBuf) -> TestDaemon {
        let child = spawn_daemon(&dir);
        let daemon = TestDaemon { dir, child };
        let deadline = Instant::now() + Duration::from_secs(10);
        while Client::connect_raw(&daemon.dir).is_err() {
            assert!(Instant::now() < deadline, "the daemon did not start listening");
            std::thread::sleep(Duration::from_millis(25));
        }
        daemon
    }

    pub fn client(&self) -> Client {
        Client::connect(&self.dir, "test").expect("connect and say hello")
    }

    /// Waits for the daemon to exit by itself. None if it is still running after `timeout`.
    pub fn wait_exit(&mut self, timeout: Duration) -> Option<std::process::ExitStatus> {
        wait_exit(&mut self.child, timeout)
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
        let _ = self.child.kill();
        let _ = self.child.wait();
        if !self.dir.as_os_str().is_empty() {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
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

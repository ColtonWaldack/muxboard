mod common;

use common::{attach_ready, attached_shell, open_shell, read_until, wait_ready, TestDaemon};
use muxboard_core::ipc::Client;
use muxboard_core::model::{Dir, Id, Model};
use muxboard_core::protocol::{Frame, Request, ServerMsg};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(20);

/// A shell command that prints `a` followed by `b`. The joined text appears only in the
/// command's output, never in the echo of what was typed.
fn echo_joined(a: &str, b: &str) -> String {
    if cfg!(windows) {
        format!("echo ('{a}'+'{b}')\r")
    } else {
        format!("echo {a}''{b}\n")
    }
}

fn enter(line: &str) -> String {
    format!("{line}{}", if cfg!(windows) { "\r" } else { "\n" })
}

fn type_into(client: &mut Client, pane: Id, text: &str) {
    client.send(&Frame::Input { pane, data: text.as_bytes().to_vec() }).unwrap();
}

fn ok(client: &mut Client, request: Request) -> Option<serde_json::Value> {
    client.request(request).expect("send").expect("the daemon accepted the request")
}

/// The next model snapshot, skipping terminal output.
fn next_model(client: &mut Client) -> Model {
    let deadline = Instant::now() + WAIT;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(!left.is_zero(), "timed out waiting for a model snapshot");
        if let Some(ServerMsg::Model { model }) = client.recv(left).and_then(|f| f.parse()) {
            return model;
        }
    }
}

/// Keeps reading snapshots until one satisfies `done`.
fn model_where(client: &mut Client, done: impl Fn(&Model) -> bool) -> Model {
    loop {
        let model = next_model(client);
        if done(&model) {
            return model;
        }
    }
}

#[test]
fn a_command_typed_into_an_attached_pane_runs_and_its_output_comes_back() {
    let daemon = TestDaemon::start();
    let mut client = daemon.client();
    let pane = attached_shell(&mut client, &daemon.dir);
    type_into(&mut client, pane, &echo_joined("mark", "er-1"));
    read_until(&mut client, pane, b"marker-1", WAIT);
}

#[test]
fn reattaching_replays_what_was_printed_before() {
    let daemon = TestDaemon::start();
    let mut first = daemon.client();
    let pane = attached_shell(&mut first, &daemon.dir);
    type_into(&mut first, pane, &echo_joined("mark", "er-2"));
    read_until(&mut first, pane, b"marker-2", WAIT);
    drop(first);

    let mut second = daemon.client();
    ok(&mut second, Request::Attach { pane });
    read_until(&mut second, pane, b"marker-2", WAIT);
}

#[test]
fn output_printed_while_nobody_is_attached_is_in_the_replay() {
    let daemon = TestDaemon::start();
    let mut first = daemon.client();
    let pane = attached_shell(&mut first, &daemon.dir);
    let delayed = if cfg!(windows) {
        "Start-Sleep -Milliseconds 1500; echo ('la'+'te-3')\r"
    } else {
        "sleep 1.5; echo la''te-3\n"
    };
    type_into(&mut first, pane, delayed);
    // Wait for the echo of what was typed, so the command has reached the shell.
    read_until(&mut first, pane, b"leep", WAIT);
    drop(first);
    std::thread::sleep(Duration::from_millis(2500));

    let mut second = daemon.client();
    ok(&mut second, Request::Attach { pane });
    read_until(&mut second, pane, b"late-3", WAIT);
}

#[test]
fn a_pane_started_with_nobody_attached_still_reaches_its_prompt() {
    let daemon = TestDaemon::start();
    let mut client = daemon.client();
    let pane = open_shell(&mut client, &daemon.dir);
    // Not attached yet: the shell must start without a terminal answering its queries.
    std::thread::sleep(Duration::from_millis(3000));
    attach_ready(&mut client, pane);
    type_into(&mut client, pane, &echo_joined("mark", "er-4"));
    read_until(&mut client, pane, b"marker-4", WAIT);
}

#[test]
fn subscribers_get_the_model_now_and_again_after_each_change() {
    let daemon = TestDaemon::start();
    let mut client = daemon.client();
    let pane = open_shell(&mut client, &daemon.dir);
    ok(&mut client, Request::Subscribe);
    let model = next_model(&mut client);
    assert_eq!(model.panes.len(), 1);
    assert!(model.panes.contains_key(&pane));

    let data = ok(&mut client, Request::Split { pane, dir: Dir::Right, command: None }).unwrap();
    let new = data["pane"].as_u64().unwrap() as Id;
    let model = model_where(&mut client, |m| m.panes.len() == 2);
    assert!(model.panes.contains_key(&new));
}

#[test]
fn focusing_a_pane_is_remembered_in_the_model() {
    let daemon = TestDaemon::start();
    let mut client = daemon.client();
    let pane = open_shell(&mut client, &daemon.dir);
    ok(&mut client, Request::Split { pane, dir: Dir::Right, command: None });
    ok(&mut client, Request::Focus { pane: Some(pane), window_focused: true });
    ok(&mut client, Request::Subscribe);
    assert_eq!(next_model(&mut client).workspaces[0].tabs[0].focused_pane, pane);
}

#[test]
fn a_split_pane_gets_its_own_running_shell() {
    let daemon = TestDaemon::start();
    let mut client = daemon.client();
    let pane = open_shell(&mut client, &daemon.dir);
    let data = ok(&mut client, Request::Split { pane, dir: Dir::Down, command: None }).unwrap();
    let new = data["pane"].as_u64().unwrap() as Id;
    attach_ready(&mut client, new);
    type_into(&mut client, new, &echo_joined("mark", "er-5"));
    read_until(&mut client, new, b"marker-5", WAIT);
}

#[test]
fn the_exit_code_is_recorded_when_the_process_ends() {
    let daemon = TestDaemon::start();
    let mut client = daemon.client();
    let pane = attached_shell(&mut client, &daemon.dir);
    ok(&mut client, Request::Subscribe);
    type_into(&mut client, pane, &enter("exit 3"));
    let model = model_where(&mut client, |m| m.panes[&pane].exit_code.is_some());
    assert_eq!(model.panes[&pane].exit_code, Some(3));
}

#[test]
fn restarting_an_exited_pane_gives_a_working_shell_again() {
    let daemon = TestDaemon::start();
    let mut client = daemon.client();
    let pane = attached_shell(&mut client, &daemon.dir);
    ok(&mut client, Request::Subscribe);
    type_into(&mut client, pane, &enter("exit 0"));
    model_where(&mut client, |m| m.panes[&pane].exit_code.is_some());

    ok(&mut client, Request::RestartPane { pane });
    let model = model_where(&mut client, |m| m.panes[&pane].exit_code.is_none());
    assert_eq!(model.panes[&pane].exit_code, None);
    wait_ready(&mut client, pane);
    type_into(&mut client, pane, &echo_joined("mark", "er-6"));
    read_until(&mut client, pane, b"marker-6", WAIT);
}

#[test]
fn resize_reaches_the_process() {
    let daemon = TestDaemon::start();
    let mut client = daemon.client();
    let pane = attached_shell(&mut client, &daemon.dir);
    ok(&mut client, Request::Resize { pane, cols: 132, rows: 40 });
    let ask = if cfg!(windows) { "echo ('cols='+$Host.UI.RawUI.WindowSize.Width)\r" } else { "echo cols=$(stty size | cut -d' ' -f2)\n" };
    type_into(&mut client, pane, ask);
    read_until(&mut client, pane, b"cols=132", WAIT);
}

#[test]
fn a_command_that_cannot_start_leaves_a_pane_that_explains_why() {
    let daemon = TestDaemon::start();
    let mut client = daemon.client();
    let request = Request::OpenFolder {
        path: daemon.dir.to_string_lossy().into_owned(),
        command: vec!["no-such-program-muxboard-test".into()],
    };
    let pane = ok(&mut client, request).unwrap()["pane"].as_u64().unwrap() as Id;
    ok(&mut client, Request::Attach { pane });
    read_until(&mut client, pane, b"no-such-program-muxboard-test", WAIT);
}

#[test]
fn the_daemon_exits_once_the_last_pane_is_closed_and_the_last_client_leaves() {
    let mut daemon = TestDaemon::start();
    let mut client = daemon.client();
    let pane = open_shell(&mut client, &daemon.dir);
    ok(&mut client, Request::ClosePane { pane });
    drop(client);
    assert!(daemon.wait_exit(Duration::from_secs(10)).is_some(), "the daemon should have exited");
}

#[test]
fn the_daemon_stays_while_a_pane_is_running_and_no_client_is_connected() {
    let mut daemon = TestDaemon::start();
    let mut client = daemon.client();
    open_shell(&mut client, &daemon.dir);
    drop(client);
    assert!(daemon.wait_exit(Duration::from_secs(2)).is_none(), "the daemon should still be running");
}

#[test]
fn stop_all_ends_the_daemon_even_with_panes_running() {
    let mut daemon = TestDaemon::start();
    let mut client = daemon.client();
    open_shell(&mut client, &daemon.dir);
    let _ = client.request(Request::StopAll);
    assert!(daemon.wait_exit(Duration::from_secs(10)).is_some(), "the daemon should have exited");
}

/// Each pane has a hidden console host. One left behind is about 7 MB that nobody ever frees.
#[cfg(windows)]
#[test]
fn stop_all_leaves_no_process_behind_even_while_shells_are_starting() {
    let mut daemon = TestDaemon::start();
    let mut client = daemon.client();
    let pane = open_shell(&mut client, &daemon.dir);
    for _ in 0..7 {
        ok(&mut client, Request::Split { pane, dir: Dir::Right, command: None });
    }
    let _ = client.request(Request::StopAll);
    assert!(daemon.wait_exit(Duration::from_secs(15)).is_some(), "the daemon should have exited");
    std::thread::sleep(Duration::from_millis(500));
    let left = daemon.children();
    assert!(left.is_empty(), "still running: {left:?}");
}
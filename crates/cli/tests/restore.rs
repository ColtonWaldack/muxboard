mod common;

use common::{attach_ready, open_shell, read_until, TestDaemon};
use muxboard_core::model::{Dir, Id, Model, Node};
use muxboard_core::protocol::{Frame, Request, ServerMsg};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(20);

fn model_of(client: &mut muxboard_core::ipc::Client) -> Model {
    client.request(Request::Subscribe).unwrap().unwrap();
    let deadline = Instant::now() + WAIT;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(!left.is_zero(), "timed out waiting for a model snapshot");
        if let Some(ServerMsg::Model { model }) = client.recv(left).and_then(|f| f.parse()) {
            return model;
        }
    }
}

#[test]
fn a_restarted_daemon_brings_back_the_layout_with_working_shells() {
    let mut daemon = TestDaemon::start();
    let mut client = daemon.client();
    let pane = open_shell(&mut client, &daemon.dir);
    let split = Request::Split { pane, dir: Dir::Right, command: None };
    let second = client.request(split).unwrap().unwrap().unwrap()["pane"].as_u64().unwrap() as Id;
    let before = model_of(&mut client);

    let _ = client.request(Request::StopAll);
    drop(client);
    assert!(daemon.wait_exit(Duration::from_secs(10)).is_some(), "the daemon should stop");
    let daemon = TestDaemon::start_in(daemon.stop_keeping_data());

    let mut client = daemon.client();
    let after = model_of(&mut client);
    assert_eq!(after.workspaces, before.workspaces);
    assert!(matches!(after.workspaces[0].tabs[0].layout, Node::Split { .. }));

    // The restored pane has a fresh, working shell.
    attach_ready(&mut client, second);
    let echo = if cfg!(windows) { "echo ('back'+'-again')\r" } else { "echo back''-again\n" };
    client.send(&Frame::Input { pane: second, data: echo.as_bytes().to_vec() }).unwrap();
    read_until(&mut client, second, b"back-again", WAIT);
}

#[test]
fn a_layout_change_is_saved_without_being_asked() {
    let daemon = TestDaemon::start();
    let mut client = daemon.client();
    open_shell(&mut client, &daemon.dir);
    let file = daemon.dir.join("state.json");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !file.exists() {
        assert!(Instant::now() < deadline, "state.json was never written");
        std::thread::sleep(Duration::from_millis(50));
    }
    let saved: Model = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved.workspaces.len(), 1);
}

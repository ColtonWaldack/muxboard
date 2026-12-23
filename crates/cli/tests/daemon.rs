mod common;

use common::{spawn_daemon, wait_exit, TestDaemon};
use muxboard_core::ipc::Client;
use muxboard_core::protocol::{Request, PROTOCOL_VERSION};
use std::time::Duration;

fn hello(version: u32) -> Request {
    Request::Hello { version, client: "test".into() }
}

#[test]
fn hello_succeeds_and_reports_the_protocol_version() {
    let daemon = TestDaemon::start();
    let mut client = Client::connect_raw(&daemon.dir).unwrap();
    let data = client.request(hello(PROTOCOL_VERSION)).unwrap().unwrap().unwrap();
    assert_eq!(data["version"], PROTOCOL_VERSION);
}

#[test]
fn hello_with_another_version_is_refused() {
    let daemon = TestDaemon::start();
    let mut client = Client::connect_raw(&daemon.dir).unwrap();
    let error = client.request(hello(PROTOCOL_VERSION + 1)).unwrap().unwrap_err();
    assert!(error.contains("version"), "got: {error}");
}

#[test]
fn requests_before_hello_are_refused() {
    let daemon = TestDaemon::start();
    let mut client = Client::connect_raw(&daemon.dir).unwrap();
    let error = client.request(Request::Subscribe).unwrap().unwrap_err();
    assert!(error.contains("hello"), "got: {error}");
}

#[test]
fn a_second_daemon_for_the_same_data_folder_exits_with_an_error() {
    let daemon = TestDaemon::start();
    let mut second = spawn_daemon(&daemon.dir);
    let status = wait_exit(&mut second, Duration::from_secs(10)).expect("the second daemon should exit");
    assert!(!status.success());
    // The first one is still serving.
    daemon.client();
}

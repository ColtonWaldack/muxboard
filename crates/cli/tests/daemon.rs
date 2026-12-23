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

#[cfg(unix)]
#[test]
fn only_the_user_can_reach_the_socket_and_the_data_folder() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |path: &std::path::Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    // Also when the folder was there before and open to everyone.
    let daemon = TestDaemon::start_with(|dir, _| std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755)).unwrap());
    assert_eq!(mode(&daemon.dir), 0o700);
    assert_eq!(mode(&daemon.dir.join("daemon.sock")), 0o600);
}

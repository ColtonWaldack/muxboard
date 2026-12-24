//! Only muxboard's own window may type into terminals, read them, or run something in them.

mod common;

use common::{attached_shell, ok, read_until, type_into, TestDaemon};
use muxboard_core::ipc::Client;
use muxboard_core::model::Dir;
use muxboard_core::protocol::Request;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(20);
const ENTER: &str = if cfg!(windows) { "\r" } else { "\n" };

/// A command that prints `a` and `b` in one word, which is not what its own text looks like.
fn echo(a: &str, b: &str) -> String {
    if cfg!(windows) { format!("echo ('{a}'+'{b}'){ENTER}") } else { format!("echo {a}''{b}{ENTER}") }
}

#[test]
fn another_program_can_run_read_approve_and_close_nothing() {
    let daemon = TestDaemon::start();
    let mut other = Client::connect(&daemon.dir, "test").unwrap();
    let path = daemon.dir.to_string_lossy().into_owned();
    let command = vec!["git".to_string()];
    let text = String::new;
    let refused = [
        Request::OpenFolder { path, command: command.clone() },
        Request::NewTab { workspace: 1, name: None, command: command.clone(), folder: None, outside: false },
        Request::Split { pane: 1, dir: Dir::Right, command: Some(command) },
        Request::WorktreeCreate { repo: 1, branch: text(), base: text(), start: Some(text()) },
        Request::WorktreeRemove { workspace: 1, force: true },
        Request::TrustProject { workspace: 1, content: text() },
        Request::RunCommand { workspace: 1, name: text() },
        Request::RestartPane { pane: 1 },
        Request::Subscribe,
        Request::Attach { pane: 1 },
        Request::ClosePane { pane: 1 },
        Request::CloseTab { tab: 1 },
        Request::ChangeSettings { changes: Default::default() },
        Request::ConnectAgent { agent: text(), on: true },
    ];
    for request in refused {
        let what = format!("{request:?}");
        let why = other.request(request).unwrap().expect_err(&what);
        assert!(why.contains("only muxboard's own window"), "{what}: {why}");
    }
    ok(&mut other, Request::List);
}

#[test]
#[cfg(debug_assertions)]
fn what_another_program_types_goes_nowhere() {
    let daemon = TestDaemon::start();
    let mut window = daemon.client();
    let pane = attached_shell(&mut window, &daemon.dir);
    let mut other = Client::connect(&daemon.dir, "test").unwrap();
    type_into(&mut other, pane, &echo("in", "truder"));
    ok(&mut other, Request::List); // Answered once what came before it has been dealt with.
    type_into(&mut window, pane, &echo("do", "ne"));
    let seen = String::from_utf8_lossy(&read_until(&mut window, pane, b"done", WAIT)).into_owned();
    assert!(!seen.contains("truder"), "got: {seen}");
}

/// Release builds are what people use, so run this one with `--release` as well.
#[test]
fn the_name_that_the_tests_use_works_only_in_a_debug_build() {
    let daemon = TestDaemon::start();
    let answer = daemon.client().request(Request::Subscribe).unwrap();
    assert_eq!(answer.is_ok(), cfg!(debug_assertions), "{answer:?}");
}

#[test]
fn the_window_is_known_by_its_program_and_not_by_what_it_says() {
    let folder = std::env::temp_dir().join(format!("mb-window-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let place = |from: &Path, name: &str| -> PathBuf {
        let to = folder.join(name).with_extension(std::env::consts::EXE_EXTENSION);
        std::fs::copy(from, &to).unwrap();
        to
    };
    let muxboard = place(Path::new(env!("CARGO_BIN_EXE_muxboard")), "muxboard");
    let own = std::env::current_exe().unwrap();
    let (window, other) = (place(&own, "muxboard-app"), place(&own, "other"));

    let daemon = TestDaemon::start_from(&muxboard);
    let run = |program: &Path| {
        let args = ["in_place_of_the_window", "--exact", "--nocapture"];
        let output = Command::new(program).args(args).env("MB_IN_PLACE", &daemon.dir).output().unwrap();
        let said = [output.stdout, output.stderr].concat();
        (output.status.success(), String::from_utf8_lossy(&said).into_owned())
    };
    let (worked, said) = run(&other);
    assert!(!worked && said.contains("another copy"), "got: {said}");
    let (worked, said) = run(&window);
    assert!(worked, "got: {said}");

    drop(daemon);
    let _ = std::fs::remove_dir_all(&folder);
}

/// No test by itself: the one above runs copies of this program, and this is what they do.
#[test]
fn in_place_of_the_window() {
    let Some(dir) = std::env::var_os("MB_IN_PLACE").map(PathBuf::from) else { return };
    let mut client = Client::connect(&dir, "app").unwrap();
    let pane = attached_shell(&mut client, &dir);
    type_into(&mut client, pane, &echo("ty", "ped"));
    read_until(&mut client, pane, b"typed", WAIT);
}

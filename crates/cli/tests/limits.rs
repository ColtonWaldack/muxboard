//! What keeps the daemon usable: clients that fall behind, folders that are gone, settings with
//! mistakes, paths in the output, and ending it, also when it speaks another version or crashes.

mod common;

use common::{attach_ready, attached_shell, model_where, ok, open_shell, read_until, type_into, TestDaemon};
use muxboard_core::ipc::{self, Client};
use muxboard_core::model::Id;
use muxboard_core::protocol::{Frame, Request};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(30);

/// Prints `megabytes` and then a word that its echo does not contain. Windows only passes on what
/// is on screen 60 times a second, so there the terminal has to be large and every line another.
fn flood(client: &mut Client, pane: Id, megabytes: usize) {
    ok(client, Request::Resize { pane, cols: 400, rows: 200 });
    let command = if cfg!(windows) {
        let lines = megabytes * 2500;
        format!("$x = 'x' * 380; for ($i = 0; $i -lt {lines}; $i++) {{ [Console]::Out.WriteLine(\"$i $x\") }}; echo ('flood'+'-over')\r")
    } else {
        format!("yes \"$(printf '%099d' 0)\" | head -n {}; echo flood''-over\n", megabytes * 10_000)
    };
    type_into(client, pane, &command);
}

/// Receives for a while without telling the daemon. Returns the live output and replays.
fn receive(client: &mut Client, pane: Id, quiet: Duration) -> (Vec<Vec<u8>>, Vec<Vec<u8>>) {
    let (mut live, mut replays) = (vec![], vec![]);
    while let Some(frame) = client.recv(quiet) {
        match frame {
            Frame::Output { pane: from, data } if from == pane => live.push(data),
            Frame::Replay { pane: from, data } if from == pane => replays.push(data),
            _ => {}
        }
    }
    (live, replays)
}

#[test]
fn a_client_that_falls_behind_is_spared_the_flood_and_then_brought_up_to_date() {
    let daemon = TestDaemon::start();
    let mut client = daemon.client();
    let pane = attached_shell(&mut client, &daemon.dir);
    flood(&mut client, pane, 12);
    let (live, replays) = receive(&mut client, pane, Duration::from_secs(3));
    let bytes: usize = live.iter().map(Vec::len).sum();
    assert!(bytes > 1_000_000 && bytes < 1_200_000, "it was sent {bytes} bytes");
    assert!(replays.is_empty());
    assert!(live.len() < 1000, "in {} pieces", live.len());

    let ack = Request::Ack { pane, bytes };
    client.send(&Frame::control(&muxboard_core::protocol::Envelope { id: 0, request: ack })).unwrap();
    let (_, replays) = receive(&mut client, pane, Duration::from_secs(1));
    assert_eq!(replays.len(), 1);
    assert!(String::from_utf8_lossy(&replays[0]).contains("flood-over"), "the replay ends with the present");

    // Caught up, so the pane is live again.
    type_into(&mut client, pane, if cfg!(windows) { "echo ('all'+'-well')\r" } else { "echo all''-well\n" });
    read_until(&mut client, pane, b"all-well", WAIT);
}

#[test]
fn a_program_is_never_held_up_by_a_client_that_does_not_keep_up() {
    let daemon = TestDaemon::start();
    let mut client = daemon.client();
    let pane = attached_shell(&mut client, &daemon.dir);
    flood(&mut client, pane, 12);
    let mut other = daemon.client();
    let deadline = Instant::now() + WAIT;
    loop {
        assert!(Instant::now() < deadline, "the flood never ended");
        let mut late = daemon.client();
        ok(&mut late, Request::Attach { pane });
        let (_, replays) = receive(&mut late, pane, Duration::from_millis(300));
        if replays.iter().any(|data| String::from_utf8_lossy(data).contains("flood-over")) {
            break;
        }
    }
    ok(&mut other, Request::List);
}

#[test]
fn clearing_the_history_reaches_the_window_and_later_replays() {
    let daemon = TestDaemon::start();
    let mut client = daemon.client();
    let pane = attached_shell(&mut client, &daemon.dir);
    ok(&mut client, Request::ClearHistory { pane });
    read_until(&mut client, pane, b"\x1b[3J", WAIT);
    let mut late = daemon.client();
    ok(&mut late, Request::Attach { pane });
    read_until(&mut late, pane, b"\x1b[3J", WAIT);
}

fn find(client: &mut Client, pane: Id, names: &[&str]) -> Vec<Value> {
    let names = names.iter().map(|name| name.to_string()).collect();
    ok(client, Request::FindPaths { pane, names }).unwrap().as_array().unwrap().clone()
}

#[test]
fn names_in_the_output_are_found_from_the_panes_folder() {
    let daemon = TestDaemon::start();
    std::fs::create_dir_all(daemon.dir.join("src/in ner")).unwrap();
    std::fs::write(daemon.dir.join("src/a.rs"), "").unwrap();
    let mut client = daemon.client();
    let pane = open_shell(&mut client, &daemon.dir);
    let whole = daemon.dir.join("src").join("a.rs").to_string_lossy().into_owned();
    let url = format!("file://{}{}", if cfg!(windows) { "/" } else { "" }, whole.replace('\\', "/"));
    let found = find(&mut client, pane, &["src/a.rs", "src/in ner", "src/b.rs", &whole, "", &url]);
    let path = |value: &Value| value["path"].as_str().map(|path| path.replace('\\', "/"));
    assert!(path(&found[0]).unwrap().ends_with("src/a.rs"));
    assert_eq!((&found[0]["folder"], &found[1]["folder"]), (&json!(false), &json!(true)));
    assert_eq!((&found[2], &found[4]), (&Value::Null, &Value::Null));
    assert_eq!(path(&found[3]).unwrap(), whole.replace('\\', "/"));
    assert_eq!(path(&found[5]), path(&found[3]));
}

/// Looking at such a path would sign in to that computer, so it must not even be tried. The
/// time shows it: Windows takes seconds to give up on a computer that is not there.
#[cfg(windows)]
#[test]
fn a_path_on_another_computer_is_never_looked_at() {
    let daemon = TestDaemon::start();
    let mut client = daemon.client();
    let pane = attached_shell(&mut client, &daemon.dir);
    let start = Instant::now();
    let found = find(&mut client, pane, &[r"\\muxboard-test.invalid\x\a", "//muxboard-test.invalid/x/a", "file://muxboard-test.invalid/x"]);
    assert!(found.iter().all(Value::is_null));
    // Nor when a program claims to be in such a folder.
    let claim = r"[Console]::Write([char]27 + ']9;9;\\muxboard-test.invalid\x' + [char]7); echo ('claim'+'ed')";
    type_into(&mut client, pane, &format!("{claim}\r"));
    read_until(&mut client, pane, b"claimed", WAIT);
    let list = ok(&mut client, Request::List).unwrap();
    assert!(!list.to_string().contains("muxboard-test.invalid"));
    assert!(start.elapsed() < Duration::from_secs(5), "took {:?}", start.elapsed());
}

#[test]
fn a_pane_whose_folder_is_gone_says_where_it_starts_instead() {
    let mut daemon = TestDaemon::start();
    let gone = daemon.dir.join("gone");
    std::fs::create_dir(&gone).unwrap();
    let mut client = daemon.client();
    let pane = open_shell(&mut client, &gone);
    ok(&mut client, Request::StopAll);
    drop(client);
    assert!(daemon.wait_exit(Duration::from_secs(10)).is_some());
    let deadline = Instant::now() + Duration::from_secs(5);
    while std::fs::remove_dir(&gone).is_err() {
        assert!(Instant::now() < deadline, "the folder stays in use");
        std::thread::sleep(Duration::from_millis(50));
    }
    let daemon = TestDaemon::start_in(daemon.stop_keeping_data());
    let mut client = daemon.client();
    ok(&mut client, Request::Attach { pane });
    read_until(&mut client, pane, b"does not exist any more", WAIT);
}

#[test]
fn a_mistake_in_the_settings_is_reported_and_the_last_good_ones_stay() {
    let daemon = TestDaemon::start();
    let file = daemon.dir.join("config.json");
    let mut client = daemon.client();
    let settings = |client: &mut Client| ok(client, Request::Settings).unwrap();
    assert_eq!(settings(&mut client)["config"]["font_size"], 13.0);
    std::fs::write(&file, r#"{"font_size":16}"#).unwrap();
    assert_eq!(settings(&mut client)["config"]["font_size"], 16.0);
    std::fs::write(&file, r#"{"font_size":"#).unwrap();
    let broken = settings(&mut client);
    assert_eq!(broken["config"]["font_size"], 16.0);
    assert!(broken["mistake"].as_str().unwrap().contains("config.json"));

    std::fs::remove_file(&file).unwrap();
    let path = ok(&mut client, Request::SettingsFile).unwrap();
    assert_eq!(std::path::Path::new(path["path"].as_str().unwrap()), file);
    assert!(std::fs::read_to_string(&file).unwrap().contains("font_family"));
}

#[test]
fn a_layout_that_could_not_be_read_is_mentioned_once() {
    let daemon = TestDaemon::start_with(|dir, _| std::fs::write(dir.join("state.json"), "{ oops").unwrap());
    let mut client = daemon.client();
    let said = ok(&mut client, Request::Settings).unwrap();
    assert!(said["notice"].as_str().unwrap().contains("state.json.bak"));
    assert_eq!(ok(&mut client, Request::Settings).unwrap()["notice"], Value::Null);
}

#[test]
fn a_daemon_of_another_version_can_be_stopped() {
    let mut daemon = TestDaemon::start();
    let mut client = daemon.client();
    open_shell(&mut client, &daemon.dir);
    assert!(ipc::stop(&daemon.dir, 999).unwrap());
    assert!(daemon.wait_exit(Duration::from_secs(1)).is_some(), "stop waits until it is gone");
    assert!(!ipc::stop(&daemon.dir, 999).unwrap(), "there is none to stop now");
}

#[test]
fn panes_say_which_terminal_they_are_in() {
    let daemon = TestDaemon::start();
    let mut client = daemon.client();
    let pane = attached_shell(&mut client, &daemon.dir);
    type_into(&mut client, pane, if cfg!(windows) { "echo \"in=$env:TERM_PROGRAM\"\r" } else { "echo \"in=$TERM_PROGRAM\"\n" });
    read_until(&mut client, pane, b"in=muxboard", WAIT);
}

#[cfg(windows)]
#[test]
fn when_the_daemon_is_killed_its_shells_go_and_programs_with_their_own_window_stay() {
    let mut daemon = TestDaemon::start();
    let mut client = daemon.client();
    let pane = open_shell(&mut client, &daemon.dir);
    ok(&mut client, Request::Split { pane, dir: muxboard_core::model::Dir::Right, command: None });
    attach_ready(&mut client, pane);
    // Stands in for an editor started from a terminal.
    let start = "'pid=' + (Start-Process ping.exe '-n 60 127.0.0.1' -WindowStyle Hidden -PassThru).Id + ';'\r";
    type_into(&mut client, pane, start);
    let said = read_until(&mut client, pane, b";", WAIT);
    let mut said = String::from_utf8_lossy(&said).into_owned();
    while !said.contains("pid=1") && !(2..=9).any(|digit| said.contains(&format!("pid={digit}"))) {
        said += &String::from_utf8_lossy(&read_until(&mut client, pane, b";", WAIT));
    }
    let editor = said.rsplit("pid=").next().unwrap().split(';').next().unwrap().trim().to_string();
    ok(&mut client, Request::Subscribe);
    model_where(&mut client, |m| m.panes.len() == 2);
    assert!(daemon.children().len() >= 4, "two shells and two consoles: {:?}", daemon.children());

    // The consoles that are still starting are the ones that would stay for good.
    for _ in 0..4 {
        ok(&mut client, Request::Split { pane, dir: muxboard_core::model::Dir::Down, command: None });
    }
    daemon.kill();
    let deadline = Instant::now() + Duration::from_secs(8);
    while !daemon.children().is_empty() {
        assert!(Instant::now() < deadline, "left behind: {:?}", daemon.children());
    }
    let alive = format!("(Get-Process -Id {editor} -ErrorAction Ignore).Name; Stop-Process -Id {editor} -ErrorAction Ignore");
    assert_eq!(common::pwsh(&alive).to_lowercase(), "ping", "the program with its own window should still run");
}

/// The app starts the daemon in a process group of its own. Windows switches Ctrl+C off for such
/// a process and for everything it starts, unless that is undone.
#[cfg(windows)]
#[test]
fn ctrl_c_interrupts_although_the_daemon_has_its_own_process_group() {
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let daemon = TestDaemon::start_with(|_, command| {
        command.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
    });
    let mut client = daemon.client();
    let pane = attached_shell(&mut client, &daemon.dir);
    for (command, started) in [("Start-Sleep 60", "Start-Sleep"), ("ping.exe -n 60 127.0.0.1", "ping.exe")] {
        ok(&mut client, Request::Subscribe);
        type_into(&mut client, pane, &format!("{command}\r"));
        model_where(&mut client, |m| m.panes[&pane].running.as_deref().is_some_and(|name| name.starts_with(started)));
        std::thread::sleep(Duration::from_millis(500));
        type_into(&mut client, pane, "\x03");
        model_where(&mut client, |m| m.panes[&pane].running.is_none());
    }
}

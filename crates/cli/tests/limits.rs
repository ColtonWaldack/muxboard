//! What keeps the daemon usable: clients that fall behind, folders that are gone, settings with
//! mistakes, paths in the output, and ending it, also when it speaks another version or crashes.

mod common;

#[cfg(windows)]
use common::{attach_ready, model_where};
use common::{attached_shell, ok, open_shell, read_until, type_into, TestDaemon};
use muxboard_core::ipc::{self, Client};
use muxboard_core::model::Id;
use muxboard_core::protocol::{Frame, Request};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(30);

/// Prints until there is a file `stop` in the pane's folder, and then a word that its echo does
/// not contain. Windows only passes on what is on screen 60 times a second, and less when it is
/// busy, so there the terminal has to be large and every line another.
fn flood(client: &mut Client, pane: Id) {
    ok(client, Request::Resize { pane, cols: 400, rows: 200 });
    let command = if cfg!(windows) {
        "$x = 'x' * 380; $i = 0; while (-not (Test-Path stop)) { foreach ($n in 1..100) { $i++; [Console]::Out.WriteLine(\"$i $x\") } }; echo ('flood'+'-over')\r"
    } else {
        "while [ ! -e stop ]; do yes \"$(printf '%099d' 0)\" | head -n 1000; done; echo flood''-over\n"
    };
    type_into(client, pane, command);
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
    flood(&mut client, pane);
    // Quiet for this long means that it is sent nothing more.
    let deadline = Instant::now() + WAIT;
    let (mut bytes, mut replays) = (0, vec![]);
    while bytes < 1_000_000 && Instant::now() < deadline {
        let (live, more) = receive(&mut client, pane, Duration::from_secs(3));
        bytes += live.iter().map(Vec::len).sum::<usize>();
        replays.extend(more);
    }
    assert!(bytes > 1_000_000 && bytes < 1_200_000, "it was sent {bytes} bytes");
    assert!(replays.is_empty());

    // It ends some time after this, so the client may fall behind again.
    std::fs::write(daemon.dir.join("stop"), "").unwrap();
    let deadline = Instant::now() + WAIT;
    loop {
        assert!(Instant::now() < deadline, "it was never brought up to date");
        let ack = Request::Ack { pane, bytes };
        client.send(&Frame::control(&muxboard_core::protocol::Envelope { id: 0, request: ack })).unwrap();
        let (live, replays) = receive(&mut client, pane, Duration::from_secs(1));
        bytes = live.iter().map(Vec::len).sum();
        assert_eq!(replays.len(), 1, "caught up once, so one replay");
        if String::from_utf8_lossy(&[replays, live].concat().concat()).contains("flood-over") {
            break;
        }
    }

    // Caught up, so the pane is live again.
    type_into(&mut client, pane, if cfg!(windows) { "echo ('all'+'-well')\r" } else { "echo all''-well\n" });
    read_until(&mut client, pane, b"all-well", WAIT);
}

#[test]
fn a_program_is_never_held_up_by_a_client_that_does_not_keep_up() {
    let daemon = TestDaemon::start();
    let mut client = daemon.client();
    let pane = attached_shell(&mut client, &daemon.dir);
    flood(&mut client, pane);
    receive(&mut client, pane, Duration::from_secs(3));
    std::fs::write(daemon.dir.join("stop"), "").unwrap();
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

/// Looking at such a path would sign in to that computer, so it must not even be tried. Tested
/// with this computer's own network name: the file is there, and still it is not found.
#[cfg(windows)]
#[test]
fn a_path_on_another_computer_is_never_looked_at() {
    let daemon = TestDaemon::start();
    let mut client = daemon.client();
    let pane = attached_shell(&mut client, &daemon.dir);
    let share = r"\\localhost\C$\Windows";
    let file = format!(r"{share}\win.ini");
    if !std::path::Path::new(&file).exists() {
        eprintln!("skipped: this account cannot open {file}");
        return;
    }
    let names = [file.clone(), file.replace('\\', "/"), format!("file:{}", file.replace('\\', "/")), format!(r"\\?\UNC\{}", &file[2..])];
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    assert_eq!(find(&mut client, pane, &names), vec![Value::Null; 4]);
    // The same file by its ordinary name is found, so it is the computer that was refused.
    assert!(find(&mut client, pane, &[r"C:\Windows\win.ini"])[0]["path"].is_string());

    // Nor is a program believed that claims to be in such a folder.
    let folder = |client: &mut Client| {
        let model = ok(client, Request::List).unwrap();
        model["panes"][0]["cwd"].as_str().unwrap().to_string()
    };
    let before = folder(&mut client);
    let claim = |folder: &str| format!("[Console]::Write([char]27 + ']9;9;{folder}' + [char]7 + 'claim' + 'ed;'); Start-Sleep 2\r");
    type_into(&mut client, pane, &claim(share));
    read_until(&mut client, pane, b"claimed;", WAIT);
    assert_eq!(folder(&mut client), before);
    // While one on this computer is.
    type_into(&mut client, pane, &claim(r"C:\Windows"));
    read_until(&mut client, pane, b"claimed;", WAIT);
    assert_eq!(folder(&mut client), r"C:\Windows");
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
fn settings_can_be_changed_and_the_reply_says_what_they_are_now() {
    let daemon = TestDaemon::start();
    let mut client = daemon.client();
    let change = |changes: Value| Request::ChangeSettings { changes: changes.as_object().unwrap().clone() };
    let now = ok(&mut client, change(json!({ "font_size": 900, "shell": ["bash"] }))).unwrap();
    assert_eq!((&now["config"]["font_size"], &now["config"]["shell"]), (&json!(72.0), &json!(["bash"])));
    let why = client.request(change(json!({ "shell": 5 }))).unwrap().unwrap_err();
    assert!(why.contains("config.json"), "got: {why}");
    assert_eq!(ok(&mut client, Request::Settings).unwrap()["config"], now["config"]);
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
        // The shell says that a command runs a little before it does, so press it until it works.
        let deadline = Instant::now() + WAIT;
        let running = |client: &mut Client| {
            let model: muxboard_core::model::Model = serde_json::from_value(ok(client, Request::List).unwrap()).unwrap();
            model.panes[&pane].running.is_some()
        };
        while running(&mut client) {
            assert!(Instant::now() < deadline, "Ctrl+C does not end {started}");
            type_into(&mut client, pane, "\x03");
            std::thread::sleep(Duration::from_millis(500));
        }
    }
}

/// Batch files go through cmd.exe, which takes characters in their arguments for its own.
#[cfg(windows)]
#[test]
fn an_argument_to_a_batch_file_cannot_run_something_else() {
    let daemon = TestDaemon::start();
    let (tool, hit) = (daemon.dir.join("tool.cmd"), daemon.dir.join("hit.txt"));
    std::fs::write(&tool, "@echo got %1\r\n@ping -n 30 127.0.0.1 >nul\r\n").unwrap();
    let mut client = daemon.client();
    let evil = format!("a&echo x>{}", hit.display());
    for (argument, shown) in [("plain", "got plain"), (evil.as_str(), "batch file")] {
        let command = vec![tool.to_string_lossy().into_owned(), argument.to_string()];
        let folder = daemon.dir.join(shown);
        std::fs::create_dir(&folder).unwrap();
        let path = folder.to_string_lossy().into_owned();
        let pane = ok(&mut client, Request::OpenFolder { path, command }).unwrap()["pane"].as_u64().unwrap() as Id;
        ok(&mut client, Request::Attach { pane });
        read_until(&mut client, pane, shown.as_bytes(), WAIT);
    }
    assert!(!hit.exists());
}

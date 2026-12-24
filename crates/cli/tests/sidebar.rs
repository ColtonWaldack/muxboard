//! Folders, tabs and their names in a real daemon.

mod common;

#[cfg(windows)]
use {common::{attached_shell, model_where, type_into}, muxboard_core::attention::AgentEvent};
use common::{ok, open_shell, TestDaemon};
use muxboard_core::ipc::Client;
use muxboard_core::model::{FolderColor, Id, Model};
use muxboard_core::protocol::Request;
use serde_json::json;
use std::time::Duration;

fn model(client: &mut Client) -> Model {
    serde_json::from_value(ok(client, Request::List).unwrap()).unwrap()
}

fn id(reply: Option<serde_json::Value>, what: &str) -> Id {
    reply.unwrap()[what].as_u64().unwrap_or_else(|| panic!("the reply names no {what}")) as Id
}

#[test]
fn folders_hold_tabs_and_come_back_after_a_restart() {
    let mut daemon = TestDaemon::start();
    let mut client = daemon.client();
    let pane = open_shell(&mut client, &daemon.dir);
    let workspace = model(&mut client).workspaces[0].id;
    let first = model(&mut client).locate(pane).unwrap().1;
    let reviews = id(ok(&mut client, Request::NewFolder { name: "Reviews".into() }), "folder");
    let later = id(ok(&mut client, Request::NewFolder { name: "Later".into() }), "folder");

    let in_folder = Request::NewTab { workspace, name: Some("notes".into()), command: common::plain_shell(), folder: Some(reviews), outside: false };
    let second = id(ok(&mut client, in_folder), "tab");
    ok(&mut client, Request::MoveTab { tab: first, folder: Some(reviews), index: 0 });
    ok(&mut client, Request::RenameFolder { folder: reviews, name: "Code review".into() });
    ok(&mut client, Request::CollapseFolder { folder: later, collapsed: true });
    ok(&mut client, Request::ColorFolder { folder: later, color: FolderColor::None });
    ok(&mut client, Request::ColorFolder { folder: reviews, color: FolderColor::Pink });
    ok(&mut client, Request::MoveFolder { folder: later, index: 9 });
    ok(&mut client, Request::RenameTab { tab: first, name: "PR 12".into() });
    let beside = |outside| Request::NewTab { workspace, name: None, command: common::plain_shell(), folder: None, outside };
    let third = id(ok(&mut client, beside(false)), "tab");
    assert_eq!(model(&mut client).folders[0].tabs, [first, second, third], "it goes where the last one is");
    let outside = id(ok(&mut client, beside(true)), "tab");
    assert_eq!(model(&mut client).loose, [outside]);
    ok(&mut client, Request::CloseTab { tab: third });
    ok(&mut client, Request::CloseTab { tab: outside });
    for wrong in [
        Request::RenameFolder { folder: 999, name: "x".into() },
        Request::RenameFolder { folder: reviews, name: " ".into() },
        Request::MoveTab { tab: 999, folder: None, index: 0 },
        Request::DeleteFolder { folder: 999 },
        Request::ColorFolder { folder: 999, color: FolderColor::Pink },
        Request::CloseFolder { folder: 999 },
    ] {
        assert!(client.request(wrong.clone()).unwrap().is_err(), "{wrong:?}");
    }

    ok(&mut client, Request::StopAll);
    drop(client);
    assert!(daemon.wait_exit(Duration::from_secs(10)).is_some());
    let daemon = TestDaemon::start_in(daemon.stop_keeping_data());
    let mut client = daemon.client();
    let m = model(&mut client);
    let names: Vec<(&str, bool)> = m.folders.iter().map(|f| (f.name.as_str(), f.collapsed)).collect();
    assert_eq!(names, [("Code review", false), ("Later", true)]);
    assert_eq!([m.folders[0].color, m.folders[1].color], [FolderColor::Pink, FolderColor::None]);
    assert_eq!(m.folders[0].tabs, [first, second]);
    assert_eq!((m.title(first), m.title(second)), ("PR 12".into(), "notes".into()));

    ok(&mut client, Request::DeleteFolder { folder: later });
    ok(&mut client, Request::CloseFolder { folder: reviews });
    let m = model(&mut client);
    assert!(m.workspaces.is_empty() && m.panes.is_empty(), "closing a folder closes its tabs");
    assert_eq!(m.folders.len(), 1, "but the user's folder stays");
}

/// Prints a window title the way Claude Code does, as a program called claude.
#[cfg(windows)]
#[test]
fn a_tab_is_called_what_the_agent_calls_its_session() {
    let mut daemon = TestDaemon::start();
    let mut client = daemon.client();
    let pane = attached_shell(&mut client, &daemon.dir);
    let tab = model(&mut client).locate(pane).unwrap().1;
    ok(&mut client, Request::Subscribe);
    let titled = |client: &mut Client, title: &str| {
        let title = title.to_string();
        model_where(client, |m| m.title(tab) == title);
    };
    let program = "function claude { foreach ($t in $args) { if ($t -eq 'wait') { Start-Sleep 30 } else { [Console]::Write([char]27 + ']0;' + $t + [char]7); Start-Sleep -Milliseconds 400 } } }\r";
    type_into(&mut client, pane, program);
    type_into(&mut client, pane, "claude '* Claude Code' '* Fixing the export' \r");
    titled(&mut client, "Fixing the export");
    // The shell sets the title to its own path again when the agent is gone. That is no session.
    model_where(&mut client, |m| m.panes[&pane].running.is_none());
    type_into(&mut client, pane, "[Console]::Write([char]27 + ']0;not an agent' + [char]7); Start-Sleep 1\r");
    model_where(&mut client, |m| m.panes[&pane].running.is_some());
    model_where(&mut client, |m| m.panes[&pane].running.is_none());
    assert_eq!(model(&mut client).title(tab), "Fixing the export");

    // The next session starts without a name, and gets one from its first prompt until it has its own.
    let folder = daemon.dir.file_name().unwrap().to_string_lossy().into_owned();
    type_into(&mut client, pane, "claude '* Claude Code' wait\r");
    titled(&mut client, &folder);
    let prompt = |text: &str| Request::Hook { pane, event: AgentEvent::Prompt, prompt: Some(text.into()) };
    ok(&mut client, prompt("Now the secret import\nwith details"));
    titled(&mut client, "Now the secret import");
    ok(&mut client, prompt("And another thing"));
    assert_eq!(model(&mut client).title(tab), "Now the secret import", "only the first prompt names it");
    type_into(&mut client, pane, "\x03");
    std::thread::sleep(Duration::from_millis(700));
    type_into(&mut client, pane, "claude '* Importing statements'\r");
    titled(&mut client, "Importing statements");

    // The user's own name wins, and an empty one gives it back.
    ok(&mut client, Request::RenameTab { tab, name: "Mine".into() });
    assert_eq!(model(&mut client).title(tab), "Mine");
    ok(&mut client, Request::RenameTab { tab, name: "".into() });
    ok(&mut client, prompt("Now the secret import"));

    // The session's title is kept with the layout. What was typed is not.
    ok(&mut client, Request::StopAll);
    drop(client);
    assert!(daemon.wait_exit(Duration::from_secs(10)).is_some());
    let saved = std::fs::read_to_string(daemon.dir.join("state.json")).unwrap();
    assert!(saved.contains("Importing statements") && !saved.contains("secret"));
}

#[test]
fn a_layout_from_before_folders_is_tidied_and_kept_aside() {
    let pane = |id: Id, cwd: &str| json!({ "id": id, "command": [], "cwd": cwd, "branch": null, "running": null, "state": "idle", "exit_code": null, "dormant": true });
    let workspace = |id: Id, repo: Id, folder: &str, worktree: bool, pane: Id| {
        let tab = json!({ "id": id + 100, "name": "1", "layout": { "type": "leaf", "pane": pane }, "focused_pane": pane });
        json!({ "id": id, "repo": repo, "folder": folder, "branch": folder.rsplit('/').next(), "is_worktree": worktree, "tabs": [tab], "active_tab": id + 100, "statuses": {} })
    };
    let old = json!({
        "repos": [{ "id": 1, "root": "/x/home", "name": "home", "git": false }, { "id": 2, "root": "/x/app", "name": "app", "git": true }],
        "workspaces": [workspace(10, 1, "/x/home", false, 1), workspace(11, 2, "/x/app", false, 2), workspace(12, 2, "/x/app.worktrees/a", true, 3), workspace(13, 2, "/x/app.worktrees/b", true, 4)],
        "panes": [pane(1, "/x/home"), pane(2, "/x/app"), pane(3, "/x/app.worktrees/a"), pane(4, "/x/app.worktrees/b/src")],
        "next_id": 200,
    });
    let text = old.to_string();
    let daemon = TestDaemon::start_with(|dir, _| std::fs::write(dir.join("state.json"), &text).unwrap());
    let mut client = daemon.client();
    let m = model(&mut client);
    assert_eq!(m.loose, [110]);
    assert_eq!((m.folders[0].name.as_str(), m.folders[0].tabs.clone()), ("app", vec![111, 113]), "the one that was used stays");
    assert_eq!(std::fs::read_to_string(daemon.dir.join("state-before-folders.json")).unwrap(), text);
}

//! The attention rules at work in a real daemon with real shells.

mod common;

use common::{attached_shell, model_where, next_model, ok, open_shell, type_into, TestDaemon};
use muxboard_core::attention::AgentEvent;
use muxboard_core::ipc::Client;
use muxboard_core::model::{Dir, Id, Model, NeedKind, PaneState};
use muxboard_core::protocol::Request;
use std::time::Duration;

fn needs_text(model: &Model, pane: Id) -> Option<&str> {
    match &model.panes[&pane].state {
        PaneState::Needs { text, .. } => Some(text),
        _ => None,
    }
}

fn hook(client: &mut Client, pane: Id, event: AgentEvent) {
    ok(client, Request::Hook { pane, event });
}

fn focus(client: &mut Client, pane: Id, window_focused: bool) {
    ok(client, Request::Focus { pane: Some(pane), window_focused });
}

/// A command that prints a notification, written so that its echo does not contain one.
fn print_osc_777(text: &str) -> String {
    if cfg!(windows) {
        format!("[Console]::Write([char]27 + ']777;notify;Build;{text}' + [char]7)\r")
    } else {
        format!("printf '\\033]777;notify;Build;{text}\\007'\n")
    }
}

#[test]
fn a_notification_in_the_output_marks_the_pane_until_it_is_focused() {
    let daemon = TestDaemon::start();
    let mut client = daemon.client();
    let pane = attached_shell(&mut client, &daemon.dir);
    ok(&mut client, Request::Subscribe);
    type_into(&mut client, pane, &print_osc_777("all green"));
    model_where(&mut client, |m| needs_text(m, pane) == Some("all green"));
    focus(&mut client, pane, true);
    model_where(&mut client, |m| m.panes[&pane].state == PaneState::Idle);
}

#[test]
fn a_notification_in_the_pane_you_are_in_is_not_an_alarm() {
    let daemon = TestDaemon::start();
    let mut client = daemon.client();
    let pane = attached_shell(&mut client, &daemon.dir);
    focus(&mut client, pane, true);
    type_into(&mut client, pane, &print_osc_777("seen"));
    // A second one, from a pane nobody is in, shows that the first has been dealt with.
    let data = ok(&mut client, Request::Split { pane, dir: Dir::Right, command: None }).unwrap();
    let other = data["pane"].as_u64().unwrap() as Id;
    focus(&mut client, pane, true);
    ok(&mut client, Request::Notify { pane: other, kind: NeedKind::Done, text: "other".into() });
    std::thread::sleep(Duration::from_millis(1500));
    ok(&mut client, Request::Subscribe);
    let model = model_where(&mut client, |m| needs_text(m, other) == Some("other"));
    assert_eq!(model.panes[&pane].state, PaneState::Idle);
}

#[test]
fn an_agents_turn_goes_from_working_to_asking_to_done() {
    let daemon = TestDaemon::start();
    let mut client = daemon.client();
    let pane = attached_shell(&mut client, &daemon.dir);
    ok(&mut client, Request::Subscribe);

    hook(&mut client, pane, AgentEvent::Prompt);
    model_where(&mut client, |m| matches!(m.panes[&pane].state, PaneState::Working { .. }));

    hook(&mut client, pane, AgentEvent::Permission { text: "Allow Bash?".into(), tool: None });
    let asking = |m: &Model| matches!(m.panes[&pane].state, PaneState::Needs { kind: NeedKind::Permission, .. });
    model_where(&mut client, asking);
    focus(&mut client, pane, true);
    model_where(&mut client, |m| matches!(m.panes[&pane].state, PaneState::Working { .. }));
    focus(&mut client, pane, false);
    model_where(&mut client, asking);

    // Typing the answer settles it.
    type_into(&mut client, pane, "1");
    model_where(&mut client, |m| matches!(m.panes[&pane].state, PaneState::Working { .. }));

    hook(&mut client, pane, AgentEvent::Done { text: "All done.\nMore".into() });
    model_where(&mut client, |m| needs_text(m, pane) == Some("All done. More"));
}

#[test]
fn the_pane_in_front_counts_as_unseen_once_the_window_is_gone() {
    let daemon = TestDaemon::start();
    let mut app = daemon.client();
    let pane = open_shell(&mut app, &daemon.dir);
    focus(&mut app, pane, true);
    drop(app);

    let mut client = daemon.client();
    ok(&mut client, Request::Subscribe);
    next_model(&mut client);
    std::thread::sleep(Duration::from_millis(300));
    ok(&mut client, Request::Notify { pane, kind: NeedKind::Done, text: "still here?".into() });
    model_where(&mut client, |m| needs_text(m, pane) == Some("still here?"));
}

#[test]
fn an_ended_process_no_longer_works_or_asks() {
    let daemon = TestDaemon::start();
    let mut client = daemon.client();
    let pane = attached_shell(&mut client, &daemon.dir);
    ok(&mut client, Request::Subscribe);
    hook(&mut client, pane, AgentEvent::Prompt);
    model_where(&mut client, |m| matches!(m.panes[&pane].state, PaneState::Working { .. }));
    type_into(&mut client, pane, if cfg!(windows) { "exit\r" } else { "exit\n" });
    model_where(&mut client, |m| m.panes[&pane].exit_code.is_some() && m.panes[&pane].state == PaneState::Idle);
}

#[test]
fn what_agents_say_is_never_written_to_disk() {
    let daemon = TestDaemon::start();
    let mut client = daemon.client();
    let pane = open_shell(&mut client, &daemon.dir);
    let workspace = ok(&mut client, Request::List).unwrap()["workspaces"][0]["id"].as_u64().unwrap() as Id;
    ok(&mut client, Request::Notify { pane, kind: NeedKind::Done, text: "the secret plan".into() });
    ok(&mut client, Request::StatusSet { workspace, key: "k".into(), text: "the secret chip".into() });
    // A change of layout is what makes the daemon save.
    ok(&mut client, Request::Split { pane, dir: Dir::Down, command: None });
    std::thread::sleep(Duration::from_millis(1200));
    let saved = std::fs::read_to_string(daemon.dir.join("state.json")).unwrap();
    assert!(saved.contains("split"), "the layout should have been saved");
    assert!(!saved.contains("secret"), "agent text was saved");
}

#[test]
fn status_chips_are_set_replaced_and_cleared() {
    let daemon = TestDaemon::start();
    let mut client = daemon.client();
    open_shell(&mut client, &daemon.dir);
    ok(&mut client, Request::Subscribe);
    let workspace = next_model(&mut client).workspaces[0].id;
    let set = |text: &str| Request::StatusSet { workspace, key: "tests".into(), text: text.into() };
    ok(&mut client, set("2 failing"));
    ok(&mut client, set("1\nfailing"));
    model_where(&mut client, |m| m.workspaces[0].statuses.get("tests").map(String::as_str) == Some("1 failing"));
    ok(&mut client, Request::StatusClear { workspace, key: "tests".into() });
    model_where(&mut client, |m| m.workspaces[0].statuses.is_empty());
    assert!(client.request(Request::StatusClear { workspace: 9999, key: "x".into() }).unwrap().is_err());
}

#[test]
fn a_command_without_a_name_is_not_shown_as_running() {
    let daemon = TestDaemon::start();
    // Only the marks printed here should count, not those of the shell itself.
    std::fs::write(daemon.dir.join("config.json"), r#"{"shell_integration":false}"#).unwrap();
    let mut client = daemon.client();
    let pane = attached_shell(&mut client, &daemon.dir);
    ok(&mut client, Request::Subscribe);
    let start = |name: &str| {
        if cfg!(windows) {
            format!("[Console]::Write([char]27 + ']6973;run;{name}' + [char]7)\r")
        } else {
            format!("printf '\\033]6973;run;{name}\\007'\n")
        }
    };
    type_into(&mut client, pane, &start("npm test"));
    model_where(&mut client, |m| m.panes[&pane].running.as_deref() == Some("npm test"));
    type_into(&mut client, pane, &start(""));
    model_where(&mut client, |m| m.panes[&pane].running.is_none());
}

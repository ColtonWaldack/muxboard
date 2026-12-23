//! The command-line tool against a real daemon.

mod common;

use common::{attached_shell, model_where, next_model, ok, open_shell, type_into, TestDaemon};
use muxboard_core::ipc::Client;
use muxboard_core::model::{Id, Model, NeedKind, Node, PaneState};
use muxboard_core::protocol::Request;
use serde_json::json;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::Duration;

/// Runs `muxboard` as a script would, with nothing of this process's own muxboard settings.
fn muxboard(dir: &Path, pane: Option<Id>, args: &[&str], stdin: &str) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_muxboard"));
    command.args(args).env("MUXBOARD_DATA_DIR", dir).env_remove("MUXBOARD_PANE").env_remove("MUXBOARD_WORKSPACE");
    if let Some(pane) = pane {
        command.env("MUXBOARD_PANE", pane.to_string());
    }
    let mut child =
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().expect("run muxboard");
    let _ = child.stdin.take().unwrap().write_all(stdin.as_bytes());
    child.wait_with_output().unwrap()
}

fn run_ok(dir: &Path, args: &[&str]) -> String {
    let output = muxboard(dir, None, args, "");
    assert!(output.status.success(), "{args:?} failed: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap()
}

fn start() -> (TestDaemon, Client, Id) {
    let daemon = TestDaemon::start();
    let mut client = daemon.client();
    let pane = open_shell(&mut client, &daemon.dir);
    ok(&mut client, Request::Subscribe);
    (daemon, client, pane)
}

fn needs(model: &Model, pane: Id, kind: NeedKind, text: &str) -> bool {
    matches!(&model.panes[&pane].state, PaneState::Needs { kind: k, text: t, .. } if *k == kind && t == text)
}

#[test]
fn notify_marks_the_pane_it_names() {
    let (daemon, mut client, pane) = start();
    run_ok(&daemon.dir, &["notify", "--pane", &pane.to_string(), "Build", "finished"]);
    model_where(&mut client, |m| needs(m, pane, NeedKind::Done, "Build finished"));
    run_ok(&daemon.dir, &["notify", "--kind", "permission", "--pane", &pane.to_string(), "Pick one"]);
    model_where(&mut client, |m| needs(m, pane, NeedKind::Permission, "Pick one"));
}

#[test]
fn inside_a_pane_the_command_is_on_the_path_and_knows_its_pane() {
    let daemon = TestDaemon::start();
    let mut client = daemon.client();
    let pane = attached_shell(&mut client, &daemon.dir);
    ok(&mut client, Request::Subscribe);
    let enter = if cfg!(windows) { "\r" } else { "\n" };
    type_into(&mut client, pane, &format!("muxboard notify from inside; muxboard status set build ok{enter}"));
    // In one go, as both can arrive in the same snapshot.
    let built = |m: &Model| m.workspaces[0].tabs[0].statuses.get("build").map(String::as_str) == Some("ok");
    model_where(&mut client, |m| needs(m, pane, NeedKind::Done, "from inside") && built(m));
}

#[test]
fn status_is_set_and_cleared() {
    let (daemon, mut client, pane) = start();
    let pane = pane.to_string();
    run_ok(&daemon.dir, &["status", "set", "--pane", &pane, "tests", "2 failing"]);
    model_where(&mut client, |m| m.workspaces[0].tabs[0].statuses.get("tests").map(String::as_str) == Some("2 failing"));
    run_ok(&daemon.dir, &["status", "clear", "--pane", &pane, "tests"]);
    model_where(&mut client, |m| m.workspaces[0].tabs[0].statuses.is_empty());
}

#[test]
fn a_tab_can_be_named_from_a_script() {
    let (daemon, mut client, pane) = start();
    let pane = pane.to_string();
    run_ok(&daemon.dir, &["tab", "rename", "--pane", &pane, "Fix", "the", "export"]);
    let model = model_where(&mut client, |m| m.workspaces[0].tabs[0].name == "Fix the export");
    assert!(run_ok(&daemon.dir, &["list"]).starts_with("Fix the export"));
    assert_eq!(model.title(model.workspaces[0].tabs[0].id), "Fix the export");
    run_ok(&daemon.dir, &["tab", "rename", "--pane", &pane]);
    model_where(&mut client, |m| m.workspaces[0].tabs[0].name.is_empty());
}

#[test]
fn split_and_tab_print_the_new_pane() {
    let (daemon, mut client, pane) = start();
    let workspace = next_model(&mut client).workspaces[0].id.to_string();

    let split = run_ok(&daemon.dir, &["split", "right", "--pane", &pane.to_string()]);
    let new: Id = split.trim().parse().expect("a pane id");
    let model = model_where(&mut client, |m| m.panes.contains_key(&new));
    assert_eq!(model.panes[&new].command, model.panes[&pane].command);
    assert!(matches!(model.workspaces[0].tabs[0].layout, Node::Split { .. }));

    let tab = run_ok(&daemon.dir, &["tab", "new", "--workspace", &workspace, "--name", "servers"]);
    let third: Id = tab.trim().parse().expect("a pane id");
    let model = model_where(&mut client, |m| m.panes.contains_key(&third));
    assert_eq!(model.workspaces[0].tabs[1].name, "servers");
}

#[test]
fn list_shows_every_pane_as_text_and_as_json() {
    let (daemon, _client, pane) = start();
    run_ok(&daemon.dir, &["notify", "--pane", &pane.to_string(), "look here"]);
    let text = run_ok(&daemon.dir, &["list"]);
    let line = text.lines().find(|line| line.trim_start().starts_with(&pane.to_string())).expect("a line for the pane");
    assert!(line.contains("needs you") && line.contains("look here"), "got: {line}");
    let model: Model = serde_json::from_str(&run_ok(&daemon.dir, &["list", "--json"])).unwrap();
    assert!(needs(&model, pane, NeedKind::Done, "look here"));
}

#[test]
fn without_a_pane_or_a_daemon_it_says_so() {
    let (daemon, _client, _) = start();
    let output = muxboard(&daemon.dir, None, &["notify", "hi"], "");
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("--pane"));

    let empty = daemon.dir.join("nobody-here");
    std::fs::create_dir_all(&empty).unwrap();
    let output = muxboard(&empty, None, &["list"], "");
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("not running"));
}

#[test]
fn a_mistake_ends_with_code_2_and_says_where_help_is() {
    let nowhere = std::env::temp_dir();
    let output = muxboard(&nowhere, None, &["notify", "--pain", "3", "hi"], "");
    let said = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_eq!(output.status.code(), Some(2));
    assert!(said.contains("--pain") && said.contains("muxboard --help"), "got: {said}");
    assert_eq!(muxboard(&nowhere, None, &[], "").status.code(), Some(2));
    assert!(run_ok(&nowhere, &["--help"]).contains("muxboard <command>"));
    assert_eq!(run_ok(&nowhere, &["--version"]).trim(), format!("muxboard {}", env!("CARGO_PKG_VERSION")));
}

#[test]
fn hooks_report_an_agents_turn() {
    let (daemon, mut client, pane) = start();
    let hook = |event: &str, input: &str| {
        let output = muxboard(&daemon.dir, Some(pane), &["hook", "claude", event], input);
        assert_eq!(output.status.code(), Some(0));
        assert!(output.stdout.is_empty() && output.stderr.is_empty(), "a hook's output can end up in the agent's context");
    };
    hook("UserPromptSubmit", r#"{"prompt":"do it"}"#);
    model_where(&mut client, |m| matches!(m.panes[&pane].state, PaneState::Working { .. }));
    hook("PermissionRequest", r#"{"tool_name":"Bash","tool_input":{"command":"npm test"}}"#);
    model_where(&mut client, |m| needs(m, pane, NeedKind::Permission, "Allow Bash? npm test"));
    hook("PostToolUse", r#"{"tool_name":"Bash","tool_input":{"command":"npm test"},"tool_response":"ok"}"#);
    model_where(&mut client, |m| matches!(m.panes[&pane].state, PaneState::Working { .. }));
    hook("Stop", r#"{"last_assistant_message":"All tests pass.\n\nDetails follow.","background_tasks":[]}"#);
    model_where(&mut client, |m| needs(m, pane, NeedKind::Done, "All tests pass."));
}

/// Exit code 2 from a hook tells Claude Code to block what it was about to do.
#[test]
fn a_hook_never_fails_and_never_speaks_whatever_it_is_given() {
    let (daemon, _client, pane) = start();
    let empty = daemon.dir.join("nobody-here");
    std::fs::create_dir_all(&empty).unwrap();
    let cases: [(&Path, Option<Id>, &[&str], &str); 7] = [
        (&daemon.dir, None, &["hook", "claude", "Stop"], "{}"),
        (&daemon.dir, Some(pane), &["hook", "claude", "Stop"], "not json"),
        (&daemon.dir, Some(pane), &["hook", "claude", "NoSuchEvent"], "{}"),
        (&daemon.dir, Some(pane), &["hook", "nobody", "Stop", "extra"], ""),
        (&daemon.dir, Some(pane), &["hook"], ""),
        (&daemon.dir, Some(999_999), &["hook", "claude", "Stop"], "{}"),
        (&empty, Some(pane), &["hook", "claude", "Stop"], "{}"),
    ];
    for (dir, pane, args, input) in cases {
        let output = muxboard(dir, pane, args, input);
        assert_eq!(output.status.code(), Some(0), "{args:?} {input:?}");
        assert!(output.stdout.is_empty() && output.stderr.is_empty(), "{args:?} {input:?}");
    }
}

#[test]
fn hooks_are_installed_where_the_agent_looks_and_removed_without_a_trace() {
    let home = std::env::temp_dir().join("mb-hooks-home");
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let settings = home.join("settings.json");
    let original = "{\n  \"model\": \"opus\",\n  \"hooks\": {\n    \"Stop\": [\n      {\n        \"hooks\": [\n          {\n            \"type\": \"command\",\n            \"command\": \"say done\"\n          }\n        ]\n      }\n    ]\n  }\n}\n";
    std::fs::write(&settings, original).unwrap();
    let hooks = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_muxboard")).arg("hooks").args(args).env("CLAUDE_CONFIG_DIR", &home).output();
        let output = output.unwrap();
        assert!(output.status.success(), "{args:?}: {}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8(output.stdout).unwrap()
    };

    let preview = hooks(&["install", "claude", "--dry-run"]);
    assert!(preview.contains("UserPromptSubmit") && preview.contains("settings.json"), "got: {preview}");
    assert_eq!(std::fs::read_to_string(&settings).unwrap(), original, "a dry run changes nothing");

    let said = hooks(&["install", "claude"]);
    assert!(said.contains("UserPromptSubmit"), "it shows what it adds");
    let installed = std::fs::read_to_string(&settings).unwrap();
    assert!(installed.contains("say done") && installed.contains("\"UserPromptSubmit\"") && installed.contains("\"opus\""));
    assert!(hooks(&["install", "claude"]).contains("already"), "a second install changes nothing");
    assert_eq!(std::fs::read_to_string(&settings).unwrap(), installed);
    assert!(hooks(&["show", "claude"]).contains("installed"));

    hooks(&["uninstall", "claude"]);
    assert_eq!(std::fs::read_to_string(&settings).unwrap(), original);
    let left: Vec<_> = std::fs::read_dir(&home).unwrap().map(|f| f.unwrap().file_name()).collect();
    assert_eq!(left, ["settings.json"], "no backup is left behind");
}

#[test]
fn the_window_can_connect_an_agent_and_see_which_ones_are() {
    let daemon = TestDaemon::start_with(|dir, command| {
        std::fs::create_dir(dir.join("claude")).unwrap();
        std::fs::write(dir.join("claude/settings.json"), "{\n  \"model\": \"opus\"\n}\n").unwrap();
        command.env("CLAUDE_CONFIG_DIR", dir.join("claude")).env("CODEX_HOME", dir.join("no-codex"));
    });
    let settings = || std::fs::read_to_string(daemon.dir.join("claude/settings.json")).unwrap();
    let mut client = daemon.client();
    let agents = ok(&mut client, Request::Agents).unwrap();
    assert_eq!((&agents[0]["agent"], &agents[0]["connected"], &agents[0]["note"]), (&json!("claude"), &json!(false), &json!(null)));
    assert_eq!((&agents[1]["agent"], &agents[1]["connected"]), (&json!("codex"), &json!(null)));
    assert!(agents[1]["note"].as_str().unwrap().contains("no-codex"), "it says why: {agents}");

    let mut connect = |agent: &str, on: bool| client.request(Request::ConnectAgent { agent: agent.into(), on }).unwrap();
    assert_eq!(connect("claude", true).unwrap().unwrap()[0]["connected"], json!(true));
    assert!(settings().contains("UserPromptSubmit") && settings().contains("opus"));
    assert_eq!(connect("claude", false).unwrap().unwrap()[0]["connected"], json!(false));
    assert!(!settings().contains("UserPromptSubmit"));
    assert!(connect("codex", true).unwrap_err().contains("no-codex"));
    assert!(connect("vim", true).is_err());
}

#[test]
fn stop_ends_the_background_process_and_says_when_there_is_none() {
    let mut daemon = TestDaemon::start();
    let mut client = daemon.client();
    open_shell(&mut client, &daemon.dir);
    assert!(run_ok(&daemon.dir, &["stop"]).contains("has stopped"));
    assert!(daemon.wait_exit(Duration::from_secs(1)).is_some());
    assert!(run_ok(&daemon.dir, &["stop"]).contains("not running"), "having nothing to stop is not a failure");
}

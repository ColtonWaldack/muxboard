//! Repos in a real daemon: following the branch, worktrees, and the project file.

mod common;

use common::{attach_ready, ok, open_shell, plain_shell, read_until, type_into, TestDaemon};
use muxboard_core::ipc::Client;
use muxboard_core::model::{Id, Model, Node, PaneState, Workspace};
use muxboard_core::protocol::Request;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(30);

fn git(dir: &Path, args: &[&str]) -> String {
    let mut command = Command::new("git");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let output = command.arg("-C").arg(dir).args(args).output().unwrap();
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// A daemon with a fast shell as the default, and a repo with one commit in its data folder.
fn with_repo() -> (TestDaemon, Client, PathBuf) {
    let daemon = TestDaemon::start();
    std::fs::write(daemon.dir.join("config.json"), json!({ "shell": plain_shell() }).to_string()).unwrap();
    let client = daemon.client(); // Before git, which can take longer than the daemon waits for someone.
    let repo = daemon.dir.canonicalize().unwrap().join("app");
    let repo = PathBuf::from(repo.to_string_lossy().trim_start_matches(r"\\?\"));
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.name", "Test"]);
    git(&repo, &["config", "user.email", "test@example.invalid"]);
    git(&repo, &["config", "commit.gpgsign", "false"]);
    std::fs::write(repo.join("file.txt"), "one\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "first"]);
    (daemon, client, repo)
}

/// Waits for a model like this, starting with the current one.
fn model_where(client: &mut Client, done: impl Fn(&Model) -> bool) -> Model {
    ok(client, Request::Subscribe);
    common::model_where(client, done)
}

fn on<'m>(model: &'m Model, branch: &str) -> Option<&'m Workspace> {
    model.workspaces.iter().find(|w| w.branch.as_deref() == Some(branch))
}

/// Opens the repo and waits until it is known to be one. Returns its workspace and pane.
fn open_repo(client: &mut Client, repo: &Path) -> (Id, Id) {
    let pane = open_shell(client, repo);
    let model = model_where(client, |m| on(m, "main").is_some());
    (on(&model, "main").unwrap().id, pane)
}

fn create(client: &mut Client, repo: Id, branch: &str, start: Option<&str>) -> Value {
    let (branch, base, start) = (branch.to_string(), "main".to_string(), start.map(String::from));
    ok(client, Request::WorktreeCreate { repo, branch, base, start }).unwrap()
}

fn enter(line: &str) -> String {
    format!("{line}{}", if cfg!(windows) { "\r" } else { "\n" })
}

/// A command that prints `word`, written so that its echo does not contain it.
fn print(word: &str) -> String {
    let (a, b) = word.split_at(word.len() / 2);
    format!("echo {a}\"\"{b}")
}

#[test]
fn the_branch_follows_the_shell() {
    let (_daemon, mut client, repo) = with_repo();
    // On Unix the plain shell of the other tests does not say when it shows a prompt.
    let command = if cfg!(windows) { plain_shell() } else { vec!["/bin/bash".to_string()] };
    let path = repo.to_string_lossy().into_owned();
    let pane = ok(&mut client, Request::OpenFolder { path, command }).unwrap()["pane"].as_u64().unwrap() as Id;
    attach_ready(&mut client, pane);
    ok(&mut client, Request::Subscribe);
    let model = model_where(&mut client, |m| m.panes[&pane].branch.as_deref() == Some("main"));
    assert!(model.repos[0].git);
    type_into(&mut client, pane, &enter("git switch -q -c other"));
    model_where(&mut client, |m| m.panes[&pane].branch.as_deref() == Some("other") && on(m, "other").is_some());
    type_into(&mut client, pane, &enter("cd .."));
    let model = model_where(&mut client, |m| m.panes[&pane].branch.is_none());
    assert_eq!(model.workspaces[0].branch.as_deref(), Some("other"), "the workspace stays where it is");
}

#[test]
fn an_agent_that_switches_branches_is_followed() {
    let (_daemon, mut client, repo) = with_repo();
    let (_, pane) = open_repo(&mut client, &repo);
    git(&repo, &["switch", "-q", "-c", "by-agent"]);
    ok(&mut client, Request::Hook { pane, event: muxboard_core::attention::AgentEvent::Prompt, prompt: None });
    model_where(&mut client, |m| on(m, "by-agent").is_some());
}

#[test]
fn opening_a_repo_opens_one_tab_and_its_worktrees_only_on_request() {
    let (daemon, mut client, repo) = with_repo();
    for name in ["fix", "other"] {
        git(&repo, &["worktree", "add", "-q", "-b", name, &daemon.dir.join(format!("elsewhere-{name}")).to_string_lossy()]);
    }
    open_repo(&mut client, &repo);
    std::thread::sleep(Duration::from_millis(500));
    let model: Model = serde_json::from_value(ok(&mut client, Request::List).unwrap()).unwrap();
    assert_eq!((model.workspaces.len(), model.panes.len()), (1, 1));

    let repo_id = model.repos[0].id;
    let closed = |client: &mut Client| {
        let list = ok(client, Request::Worktrees { repo: repo_id }).unwrap();
        let mut list: Vec<(String, String)> = list.as_array().unwrap().iter().map(|at| (at["branch"].as_str().unwrap().into(), at["folder"].as_str().unwrap().into())).collect();
        list.sort();
        list
    };
    let list = closed(&mut client);
    assert_eq!(list.iter().map(|(branch, _)| branch.as_str()).collect::<Vec<_>>(), ["fix", "other"]);
    ok(&mut client, Request::OpenFolder { path: list[0].1.clone(), command: plain_shell() });
    let model = model_where(&mut client, |m| on(m, "fix").is_some());
    assert_eq!((model.repos.len(), model.folders.len()), (1, 1));
    assert_eq!(model.folders[0].tabs.len(), 2, "both are in the repo's folder");
    assert_eq!(closed(&mut client).len(), 1);
}

#[test]
fn a_worktree_that_is_opened_is_put_under_its_repo() {
    let (daemon, mut client, repo) = with_repo();
    let there = daemon.dir.canonicalize().unwrap().join("elsewhere");
    let there = there.to_string_lossy().trim_start_matches(r"\\?\").to_string();
    git(&repo, &["worktree", "add", "-q", "-b", "fix", &there]);
    open_shell(&mut client, Path::new(&there));
    let model = model_where(&mut client, |m| on(m, "fix").is_some());
    assert_eq!((model.repos.len(), model.repos[0].name.as_str(), model.folders[0].name.as_str()), (1, "app", "app"));
    assert!(on(&model, "fix").unwrap().is_worktree);
}

#[test]
fn a_new_worktree_opens_and_types_what_to_start() {
    let (daemon, mut client, repo) = with_repo();
    let (_, _) = open_repo(&mut client, &repo);
    let repo_id = model_where(&mut client, |m| m.repos[0].git).repos[0].id;
    let made = create(&mut client, repo_id, "feat/ocr", Some(&print("started")));
    let pane = made["pane"].as_u64().unwrap() as Id;
    ok(&mut client, Request::Attach { pane });
    read_until(&mut client, pane, b"started", WAIT);
    let model = model_where(&mut client, |m| on(m, "feat/ocr").is_some());
    let workspace = on(&model, "feat/ocr").unwrap();
    assert_eq!(json!(workspace.id), made["workspace"]);
    assert!(workspace.is_worktree);
    assert!(Path::new(&workspace.folder).ends_with("app.worktrees/feat-ocr"));
    assert!(daemon.dir.join("app.worktrees/feat-ocr/file.txt").exists());
}

/// Git checks a branch out only once, so asking for one again has to lead to where it is.
#[test]
fn a_branch_that_is_checked_out_already_is_gone_to() {
    let (_daemon, mut client, repo) = with_repo();
    let (_, home) = open_repo(&mut client, &repo);
    let repo_id = model_where(&mut client, |m| m.repos[0].git).repos[0].id;
    let made = create(&mut client, repo_id, "feat/ocr", None);
    let listed = ok(&mut client, Request::Branches { repo: repo_id }).unwrap();
    assert_eq!(listed["open"], json!(["main", "feat/ocr"]));

    let again = create(&mut client, repo_id, "feat/ocr", Some(&print("typed-again")));
    assert_eq!((&again["workspace"], &again["pane"]), (&made["workspace"], &made["pane"]));
    assert_eq!(create(&mut client, repo_id, "main", None)["pane"], json!(home), "the main checkout counts too");
    let pane = made["pane"].as_u64().unwrap() as Id;
    ok(&mut client, Request::Attach { pane });
    type_into(&mut client, pane, &enter(&print("only-this")));
    let seen = read_until(&mut client, pane, b"only-this", WAIT);
    assert!(!String::from_utf8_lossy(&seen).contains("typed-again"), "nothing is typed into a terminal that is in use");

    // Without a tab it opens one, and that may start something.
    let workspace = made["workspace"].as_u64().unwrap() as Id;
    let tab = made["tab"].as_u64().unwrap() as Id;
    ok(&mut client, Request::CloseTab { tab });
    let back = create(&mut client, repo_id, "feat/ocr", Some(&print("started")));
    assert_ne!(back["workspace"], json!(workspace));
    let pane = back["pane"].as_u64().unwrap() as Id;
    ok(&mut client, Request::Attach { pane });
    read_until(&mut client, pane, b"started", WAIT);
}

#[test]
fn a_worktree_that_git_refuses_is_reported_and_adds_nothing() {
    let (_daemon, mut client, repo) = with_repo();
    open_repo(&mut client, &repo);
    let repo = model_where(&mut client, |m| m.repos[0].git).repos[0].id;
    let request = Request::WorktreeCreate { repo, branch: "no..name".into(), base: "main".into(), start: None };
    let refused = client.request(request).unwrap().unwrap_err();
    assert!(refused.contains("no..name"), "got {refused}");
    let unknown = Request::WorktreeCreate { repo: 999, branch: "x".into(), base: "main".into(), start: None };
    assert!(client.request(unknown).unwrap().is_err());
    let model: Model = serde_json::from_value(ok(&mut client, Request::List).unwrap()).unwrap();
    assert_eq!(model.workspaces.len(), 1);
}

#[test]
fn branches_are_listed_with_the_current_one() {
    let (_daemon, mut client, repo) = with_repo();
    git(&repo, &["branch", "older"]);
    open_repo(&mut client, &repo);
    let repo = model_where(&mut client, |m| m.repos[0].git).repos[0].id;
    let reply = ok(&mut client, Request::Branches { repo }).unwrap();
    assert_eq!(reply["current"], "main");
    assert_eq!(reply["local"].as_array().unwrap().len(), 2);
}

#[test]
fn removing_a_worktree_ends_its_terminals_and_deletes_its_folder() {
    let (daemon, mut client, repo) = with_repo();
    let (main, _) = open_repo(&mut client, &repo);
    let repo_id = model_where(&mut client, |m| m.repos[0].git).repos[0].id;
    let made = create(&mut client, repo_id, "fix", None);
    let (workspace, pane) = (made["workspace"].as_u64().unwrap() as Id, made["pane"].as_u64().unwrap() as Id);
    attach_ready(&mut client, pane);
    let folder = daemon.dir.join("app.worktrees").join("fix");

    // Work that would be lost is reported, and nothing happens yet.
    std::fs::write(folder.join("new.txt"), "x").unwrap();
    let asked = ok(&mut client, Request::WorktreeRemove { workspace, force: false }).unwrap();
    assert_eq!(asked["removed"], false);
    assert!(asked["why"].as_str().unwrap().contains("1 file"));
    type_into(&mut client, pane, &enter(&print("still-here")));
    read_until(&mut client, pane, b"still-here", WAIT);

    let done = ok(&mut client, Request::WorktreeRemove { workspace, force: true }).unwrap();
    assert_eq!(done["removed"], true);
    assert!(!folder.exists());
    assert!(git(&repo, &["branch"]).contains("fix"), "the branch stays");
    let model: Model = serde_json::from_value(ok(&mut client, Request::List).unwrap()).unwrap();
    assert_eq!(model.workspaces.iter().map(|w| w.id).collect::<Vec<_>>(), [main]);

    let refused = client.request(Request::WorktreeRemove { workspace: main, force: true }).unwrap();
    assert!(refused.is_err(), "the main folder is not a worktree");
    assert!(repo.join("file.txt").exists());
}

const PROJECT: &str = r#"{
    "commands": [{ "name": "Where", "command": "git branch --show-current" }],
    "worktree": {
        "setup": "git tag was-set-up",
        "layout": [{ "split": "right", "run": "git tag from-layout" }, { "split": "down" }]
    }
}"#;

fn approve(client: &mut Client, workspace: Id) {
    let shown = ok(client, Request::Project { workspace }).unwrap();
    assert_eq!(shown["trusted"], false);
    let content = shown["content"].as_str().unwrap().to_string();
    ok(client, Request::TrustProject { workspace, content });
    assert_eq!(ok(client, Request::Project { workspace }).unwrap()["trusted"], true);
}

/// Waits for git to know a tag, which shows that a command ran without reading the screen.
fn wait_for_tag(repo: &Path, tag: &str) {
    let deadline = std::time::Instant::now() + WAIT;
    while git(repo, &["tag", "--list", tag]).is_empty() {
        assert!(std::time::Instant::now() < deadline, "no command made the tag {tag}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn an_approved_setup_runs_before_the_layout_and_the_start_command() {
    let (_daemon, mut client, repo) = with_repo();
    std::fs::write(repo.join(".muxboard.json"), PROJECT).unwrap();
    let (main, _) = open_repo(&mut client, &repo);
    let repo_id = model_where(&mut client, |m| m.repos[0].git).repos[0].id;
    approve(&mut client, main);
    let made = create(&mut client, repo_id, "fix", Some("git tag started"));
    assert_eq!(made["setup_skipped"], false);
    for tag in ["was-set-up", "from-layout", "started"] {
        wait_for_tag(&repo, tag);
    }
    let pane = made["pane"].as_u64().unwrap() as Id;
    let model: Model = serde_json::from_value(ok(&mut client, Request::List).unwrap()).unwrap();
    let tab = &on(&model, "fix").unwrap().tabs[0];
    assert_eq!(tab.layout.panes().len(), 3);
    assert!(matches!(&tab.layout, Node::Split { a, .. } if **a == Node::Leaf { pane }));
    assert_eq!(tab.focused_pane, pane, "the first pane keeps the focus");
}

#[test]
fn a_setup_that_was_not_approved_is_skipped() {
    let (_daemon, mut client, repo) = with_repo();
    std::fs::write(repo.join(".muxboard.json"), PROJECT).unwrap();
    open_repo(&mut client, &repo);
    let repo_id = model_where(&mut client, |m| m.repos[0].git).repos[0].id;
    let made = create(&mut client, repo_id, "fix", Some("git tag started"));
    assert_eq!(made["setup_skipped"], true);
    wait_for_tag(&repo, "started");
    assert_eq!(git(&repo, &["tag"]), "started");
}

#[test]
fn after_a_setup_that_fails_nothing_else_starts_and_the_pane_asks_for_you() {
    // The plain shell on other systems does not say how a command ended.
    if !cfg!(windows) {
        return;
    }
    let (_daemon, mut client, repo) = with_repo();
    std::fs::write(repo.join(".muxboard.json"), r#"{"worktree":{"setup":"git no-such-command"}}"#).unwrap();
    let (main, _) = open_repo(&mut client, &repo);
    let repo_id = model_where(&mut client, |m| m.repos[0].git).repos[0].id;
    approve(&mut client, main);
    let made = create(&mut client, repo_id, "fix", Some("git tag started"));
    let pane = made["pane"].as_u64().unwrap() as Id;
    model_where(&mut client, |m| {
        // A snapshot from before the pane was made may still be on its way.
        let state = m.panes.get(&pane).map(|pane| &pane.state);
        matches!(state, Some(PaneState::Needs { text, .. }) if text.contains("setup"))
    });
    assert_eq!(git(&repo, &["tag"]), "");
}

#[test]
fn a_project_command_runs_only_while_its_file_is_as_approved() {
    let (_daemon, mut client, repo) = with_repo();
    let file = repo.join(".muxboard.json");
    std::fs::write(&file, PROJECT).unwrap();
    let (workspace, _) = open_repo(&mut client, &repo);
    let run = || Request::RunCommand { workspace, name: "Where".into() };
    assert!(client.request(run()).unwrap().unwrap_err().contains("approve"));
    approve(&mut client, workspace);

    let pane = ok(&mut client, run()).unwrap()["pane"].as_u64().unwrap() as Id;
    ok(&mut client, Request::Attach { pane });
    read_until(&mut client, pane, b"main", WAIT);
    let model: Model = serde_json::from_value(ok(&mut client, Request::List).unwrap()).unwrap();
    let tabs = &model.workspaces[0].tabs;
    assert_eq!((tabs.len(), tabs[1].name.as_str(), tabs[1].id), (2, "Where", model.workspaces[0].active_tab));

    if cfg!(windows) {
        // Its tab is at a prompt again, so it is used a second time.
        model_where(&mut client, |m| m.panes.get(&pane).is_some_and(|pane| pane.running.is_none()));
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(ok(&mut client, run()).unwrap()["pane"], pane);
        read_until(&mut client, pane, b"main", WAIT);
    }

    std::fs::write(&file, PROJECT.replace("git branch", "git push")).unwrap();
    assert!(client.request(run()).unwrap().unwrap_err().contains("approve"), "an edit takes the approval away");
    let old = Request::TrustProject { workspace, content: PROJECT.into() };
    assert!(client.request(old).unwrap().is_err(), "approving is only possible for what is there now");
}

#[test]
fn a_folder_without_a_project_file_says_so() {
    let (_daemon, mut client, repo) = with_repo();
    let (workspace, _) = open_repo(&mut client, &repo);
    assert_eq!(ok(&mut client, Request::Project { workspace }), None);
    std::fs::write(repo.join(".muxboard.json"), "{ oops").unwrap();
    let said = client.request(Request::Project { workspace }).unwrap().unwrap_err();
    assert!(said.contains(".muxboard.json"), "got {said}");
}

/// Needs a WSL distribution named Ubuntu with git. Run with MUXBOARD_TEST_WSL=1.
#[cfg(windows)]
#[test]
fn a_repo_inside_wsl_has_worktrees_too() {
    use std::os::windows::process::CommandExt;
    if std::env::var_os("MUXBOARD_TEST_WSL").is_none() {
        return;
    }
    let inside = format!("/tmp/mb-test-{}", std::process::id());
    let wsl = |script: String| {
        let mut command = Command::new("wsl.exe");
        command.args(["-d", "Ubuntu", "-e", "sh", "-c", &script]).creation_flags(0x0800_0000);
        assert!(command.output().unwrap().status.success(), "{script}");
    };
    wsl(format!(
        "mkdir -p {inside}/app && cd {inside}/app && git init -q -b main && \
         git -c user.name=T -c user.email=t@example.invalid commit -q --allow-empty -m first"
    ));
    let daemon = TestDaemon::start();
    let mut client = daemon.client();
    let app = format!(r"\\wsl$\Ubuntu{}\app", inside.replace('/', "\\"));
    let opened = ok(&mut client, Request::OpenFolder { path: app, command: vec![] }).unwrap();
    let model = model_where(&mut client, |m| on(m, "main").is_some());
    assert_eq!(json!(on(&model, "main").unwrap().id), opened["workspace"]);

    let made = create(&mut client, model.repos[0].id, "feat/x", Some("git branch --show-current > ../said"));
    let model = model_where(&mut client, |m| on(m, "feat/x").is_some());
    let workspace = on(&model, "feat/x").unwrap();
    let folder = format!(r"\\wsl.localhost\Ubuntu{}\app.worktrees\feat-x", inside.replace('/', "\\"));
    assert_eq!((workspace.folder.as_str(), workspace.is_worktree, model.repos.len()), (folder.as_str(), true, 1));
    let said = Path::new(&folder).parent().unwrap().join("said");
    let deadline = std::time::Instant::now() + WAIT;
    while std::fs::read_to_string(&said).unwrap_or_default().trim() != "feat/x" {
        assert!(std::time::Instant::now() < deadline, "the start command did not run");
        std::thread::sleep(Duration::from_millis(200));
    }
    std::fs::remove_file(said).unwrap();
    let workspace = made["workspace"].as_u64().unwrap() as Id;
    let done = ok(&mut client, Request::WorktreeRemove { workspace, force: false }).unwrap();
    assert_eq!(done["removed"], true);
    assert!(!Path::new(&folder).exists());
    wsl(format!("rm -rf {inside}"));
}

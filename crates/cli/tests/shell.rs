//! Shell integration in real shells: the folder and the running command, as the model has them.

mod common;

#[cfg(windows)]
use common::attach_ready;
use common::{model_where, ok, read_until, type_into, TestDaemon};
use muxboard_core::ipc::Client;
use muxboard_core::model::{Id, Model};
use muxboard_core::protocol::Request;
use std::path::Path;
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(60);

fn open(client: &mut Client, dir: &Path, command: &[&str]) -> Id {
    let command = command.iter().map(|arg| arg.to_string()).collect();
    let request = Request::OpenFolder { path: dir.to_string_lossy().into_owned(), command };
    ok(client, request).unwrap()["pane"].as_u64().unwrap() as Id
}

fn enter(line: &str) -> String {
    format!("{line}{}", if cfg!(windows) { "\r" } else { "\n" })
}

fn running(model: &Model, pane: Id) -> Option<&str> {
    model.panes[&pane].running.as_deref()
}

/// Changes folder and runs a command that takes a moment, in a shell already at its prompt.
fn follows_folder_and_command(client: &mut Client, pane: Id, folder: &Path, cd: &str, wait: &str) {
    ok(client, Request::Subscribe);
    type_into(client, pane, &enter(cd));
    // Shells may spell a folder in another way, such as without the short names of Windows.
    let wanted = folder.canonicalize().unwrap();
    model_where(client, |m| Path::new(&m.panes[&pane].cwd).canonicalize().is_ok_and(|cwd| cwd == wanted));
    type_into(client, pane, &enter(wait));
    model_where(client, |m| running(m, pane) == Some(wait));
    model_where(client, |m| running(m, pane).is_none());
}

#[cfg(windows)]
mod windows {
    use super::*;

    const GIT_BASH: &str = r"C:\Program Files\Git\bin\bash.exe";

    fn powershell_is_followed(program: &str) {
        let daemon = TestDaemon::start();
        let inner = daemon.dir.join("in ner");
        std::fs::create_dir_all(&inner).unwrap();
        let mut client = daemon.client();
        let pane = open(&mut client, &daemon.dir, &[program, "-NoProfile", "-NoLogo"]);
        attach_ready(&mut client, pane);
        follows_folder_and_command(&mut client, pane, &inner, "cd 'in ner'", "Start-Sleep -Milliseconds 700");
    }

    #[test]
    fn powershell_7() {
        powershell_is_followed("pwsh.exe");
    }

    #[test]
    fn windows_powershell() {
        powershell_is_followed("powershell.exe");
    }

    #[test]
    fn the_users_own_prompt_still_sees_whether_the_last_command_worked() {
        let daemon = TestDaemon::start();
        let mut client = daemon.client();
        let pane = open(&mut client, &daemon.dir, &["pwsh.exe", "-NoProfile", "-NoLogo"]);
        attach_ready(&mut client, pane);
        // Stands in for a prompt from the user's profile, which the integration wraps.
        type_into(&mut client, pane, &enter("$MuxboardState.Prompt = { \"worked=$? code=$LASTEXITCODE> \" }"));
        read_until(&mut client, pane, b"worked=True", WAIT);
        type_into(&mut client, pane, &enter("cmd /c exit 7"));
        read_until(&mut client, pane, b"worked=False code=7>", WAIT);
        type_into(&mut client, pane, &enter("cd ."));
        read_until(&mut client, pane, b"worked=True code=7>", WAIT);
    }

    #[test]
    fn with_the_setting_off_a_shell_starts_as_it_is() {
        let daemon = TestDaemon::start();
        std::fs::write(daemon.dir.join("config.json"), r#"{"shell_integration":false}"#).unwrap();
        let mut client = daemon.client();
        let pane = open(&mut client, &daemon.dir, &["pwsh.exe", "-NoProfile", "-NoLogo"]);
        attach_ready(&mut client, pane);
        type_into(&mut client, pane, &enter("echo ('state='+($null -eq $MuxboardState))"));
        read_until(&mut client, pane, b"state=True", WAIT);
    }

    #[test]
    fn git_bash() {
        if !Path::new(GIT_BASH).exists() {
            return;
        }
        let daemon = TestDaemon::start();
        let inner = daemon.dir.join("in%20ner");
        std::fs::create_dir_all(&inner).unwrap();
        let mut client = daemon.client();
        let pane = open(&mut client, &daemon.dir, &[GIT_BASH]);
        ok(&mut client, Request::Attach { pane });
        read_until(&mut client, pane, b"\x1b]7;file://", WAIT);
        follows_folder_and_command(&mut client, pane, &inner, "cd in%20ner", "sleep 0.7");
    }

    /// Needs a WSL distribution named Ubuntu. Run with MUXBOARD_TEST_WSL=1.
    #[test]
    fn wsl_is_followed_and_has_the_muxboard_command() {
        if std::env::var_os("MUXBOARD_TEST_WSL").is_none() {
            return;
        }
        let daemon = TestDaemon::start();
        let mut client = daemon.client();
        // No command: a folder inside WSL gets the shell inside WSL.
        let pane = open(&mut client, Path::new(r"\\wsl.localhost\Ubuntu\usr"), &[]);
        ok(&mut client, Request::Attach { pane });
        read_until(&mut client, pane, b"\x1b]7;file://wsl.localhost/Ubuntu/usr\x1b", Duration::from_secs(60));
        let share = Path::new(r"\\wsl.localhost\Ubuntu\usr\share");
        follows_folder_and_command(&mut client, pane, share, "cd share", "sleep 0.7");
        type_into(&mut client, pane, &enter("muxboard status set where wsl"));
        model_where(&mut client, |m| m.workspaces[0].tabs[0].statuses.get("where").map(String::as_str) == Some("wsl"));
        type_into(&mut client, pane, &enter("muxboard hooks show claude"));
        let said = read_until(&mut client, pane, b"UserPromptSubmit: /mnt/", WAIT);
        assert!(String::from_utf8_lossy(&said).contains("wsl.localhost"), "it should mean the settings inside WSL");
    }
}

/// The default shell on a Mac. It keeps the user's startup files and is followed like the others.
#[cfg(unix)]
#[test]
fn zsh() {
    if !Path::new("/bin/zsh").exists() {
        return;
    }
    let daemon = TestDaemon::start_with(|dir, command| {
        let home = dir.join("home");
        std::fs::create_dir_all(home.join("inner")).unwrap();
        std::fs::write(home.join(".zshrc"), "alias hi='echo from-rc'\n").unwrap();
        command.env("HOME", home).env_remove("ZDOTDIR");
    });
    let home = daemon.dir.canonicalize().unwrap().join("home");
    let mut client = daemon.client();
    let pane = open(&mut client, &home, &["/bin/zsh", "-l"]);
    ok(&mut client, Request::Attach { pane });
    read_until(&mut client, pane, b"\x1b]7;file://", WAIT);
    follows_folder_and_command(&mut client, pane, &home.join("inner"), "cd inner", "sleep 0.7");
    type_into(&mut client, pane, &enter("hi"));
    read_until(&mut client, pane, b"from-rc", WAIT);
}

/// Bash with startup files of its own, so that the test knows what is in them.
fn bash_with_home(login: bool) -> Option<(TestDaemon, Client, Id)> {
    let program = if cfg!(windows) { r"C:\Program Files\Git\bin\bash.exe" } else { "/bin/bash" };
    if !Path::new(program).exists() {
        return None;
    }
    let daemon = TestDaemon::start_with(|dir, command| {
        let home = dir.join("home");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join(".bashrc"), "alias hi='echo from-rc'\nPROMPT_COMMAND='echo \"status=$?\"'\n").unwrap();
        std::fs::write(home.join(".bash_profile"), "alias hi='echo from-profile'\n").unwrap();
        command.env("HOME", home);
    });
    let mut client = daemon.client();
    let argv: &[&str] = if login { &[program, "--login"] } else { &[program] };
    let pane = open(&mut client, &daemon.dir, argv);
    ok(&mut client, Request::Attach { pane });
    read_until(&mut client, pane, b"\x1b]7;file://", WAIT);
    Some((daemon, client, pane))
}

#[test]
fn bash_keeps_the_users_rc_file_and_prompt_command() {
    let Some((_daemon, mut client, pane)) = bash_with_home(false) else { return };
    type_into(&mut client, pane, &enter("hi"));
    read_until(&mut client, pane, b"from-rc", WAIT);
    type_into(&mut client, pane, &enter("(exit 5)"));
    read_until(&mut client, pane, b"status=5", WAIT);
}

#[test]
fn a_login_bash_reads_the_users_profile() {
    let Some((_daemon, mut client, pane)) = bash_with_home(true) else { return };
    type_into(&mut client, pane, &enter("hi"));
    read_until(&mut client, pane, b"from-profile", WAIT);
}

#[test]
fn a_command_kept_out_of_the_history_is_not_named() {
    let Some((_daemon, mut client, pane)) = bash_with_home(false) else { return };
    ok(&mut client, Request::Subscribe);
    type_into(&mut client, pane, &enter("HISTCONTROL=ignorespace"));
    type_into(&mut client, pane, &enter("echo ready''-now"));
    read_until(&mut client, pane, b"ready-now", WAIT);
    // The leading space hides it. Neither it nor the command before it may show up.
    type_into(&mut client, pane, &enter(" sleep 1.5; echo sec''ret-done"));
    let deadline = std::time::Instant::now() + Duration::from_millis(500);
    while std::time::Instant::now() < deadline {
        if let Some(muxboard_core::protocol::ServerMsg::Model { model }) =
            client.recv(Duration::from_millis(100)).and_then(|frame| frame.parse())
        {
            assert!(running(&model, pane).is_none_or(|name| !name.contains("sleep")), "named {:?}", running(&model, pane));
        }
    }
    read_until(&mut client, pane, b"secret-done", WAIT);
}

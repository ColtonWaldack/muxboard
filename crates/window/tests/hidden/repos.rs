//! Branches, worktrees and project commands.

use crate::check;
use crate::hidden::*;
use anyhow::{ensure, Context as _, Result};
use muxboard_window::board::Board;
use muxboard_window::dialogs::Dialog;
use muxboard_window::worktrees::WorktreeForm;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Repo(PathBuf);

impl Repo {
    fn git(&self, arguments: &[&str]) -> Result<String> {
        let mut command = Command::new("git");
        command.arg("-C").arg(&self.0).args(arguments);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000); // No console window.
        }
        let done = command.output()?;
        ensure!(done.status.success(), "git {arguments:?}: {}", String::from_utf8_lossy(&done.stderr));
        Ok(String::from_utf8_lossy(&done.stdout).trim().to_string())
    }

    fn has_tag(&self, tag: &str) -> Result<bool> {
        Ok(self.git(&["tag"])?.lines().any(|line| line == tag))
    }
}

fn form(board: &Board) -> Option<&WorktreeForm> {
    match &board.dialog {
        Some(Dialog::Worktree(form)) => Some(form),
        _ => None,
    }
}

/// The title of the terminal on screen.
fn shown(board: &Board) -> String {
    board.selected.map(|tab| board.model.title(tab)).unwrap_or_default()
}

const NEW: &str = if WINDOWS { "ctrl+shift+n" } else { "cmd+shift+n" };
const PALETTE: &str = if WINDOWS { "ctrl+shift+p" } else { "cmd+shift+p" };

/// Opens the dialog and waits for the branches.
async fn new_worktree(on: &mut Hidden) -> Result<()> {
    on.press(NEW)?;
    on.until("the branches", |board, _| form(board).is_some_and(|form| form.known.is_some())).await
}

/// Runs something from the palette.
async fn palette(on: &mut Hidden, typed: &str, wanted: &str) -> Result<()> {
    on.press(PALETTE)?;
    on.type_text(typed)?;
    on.until(&format!("{wanted:?} in the palette"), |board, _| marked(board) == wanted).await?;
    on.press("enter")
}

async fn asks(on: &mut Hidden, wanted: &str) -> Result<()> {
    on.until(&format!("the question {wanted:?}"), |board, _| title(board) == wanted).await
}

pub async fn run(on: &mut Hidden) -> Result<()> {
    let root = on.daemon.as_ref().context("no background process")?.root.clone();
    let repo = Repo(root.join("app"));
    std::fs::create_dir_all(repo.0.join("src"))?;
    repo.git(&["init", "-q", "-b", "main"])?;
    for (key, value) in [("user.name", "Test"), ("user.email", "test@example.invalid"), ("commit.gpgsign", "false")] {
        repo.git(&["config", key, value])?;
    }
    std::fs::write(repo.0.join("file.txt"), "one\n")?;
    repo.git(&["add", "."])?;
    repo.git(&["commit", "-q", "-m", "first"])?;
    let folder = root.join("app.worktrees").join("feat-ocr");
    let project = |at: &Path, project: serde_json::Value| std::fs::write(at.join(".muxboard.json"), project.to_string());

    let shell = check!("opening a repo makes a folder named after it, with a terminal named after its branch", {
        let path = repo.0.to_string_lossy().into_owned();
        on.with(|board, _, _| board.open_folder(path))?;
        on.until("the terminal", |board, _| sidebar(board) == "app: main | " && board.front.is_some()).await?;
        on.prompt().await
    });

    check!("cd is followed, and a new branch renames the terminal", {
        on.enter("cd src")?;
        on.until("the new folder", |board, _| board.model.panes[&shell].cwd.ends_with("src")).await?;
        on.enter("git switch -q -c side")?;
        on.until("the new branch", |board, _| shown(board) == "side").await?;
        on.enter("git switch -q main")?;
        on.until("the old branch", |board, _| shown(board) == "main").await
    });

    check!("the dialog says what a branch name will do", {
        new_worktree(on).await?;
        ensure!(on.with(|board, _, _| form(board).unwrap().base == "main")?, "it is not based on the current branch");
        on.type_text("side/ocr v2")?;
        on.shoot("50-worktree")?;
        on.press("enter")?;
        asks(on, "Create a new branch named side/ocr v2?").await?;
        on.press("enter")?;
        on.until("git's complaint", |board, _| form(board).is_some_and(|form| form.problem.contains("not a valid branch name"))).await?;
        on.press("escape")?;
        ensure!(on.with(|board, _, _| title(board).is_empty())?, "Escape did not close it");
        Ok(())
    });

    let worktree = check!("a worktree is made from the dialog and opens with a shell", {
        on.menu("app", "New worktree…")?;
        on.until("the branches", |board, _| form(board).is_some_and(|form| form.known.is_some())).await?;
        on.type_text("feat/ocr")?;
        on.press("enter")?;
        asks(on, "Create a new branch named feat/ocr?").await?;
        on.press("escape")?;
        ensure!(on.with(|board, _, cx| form(board).is_some_and(|form| form.branch.read(cx).text() == "feat/ocr"))?, "the dialog is not as it was");
        ensure!(!folder.exists(), "it was made without a yes");
        on.press("enter")?;
        on.press("enter")?;
        on.until("the worktree", |board, _| shown(board) == "feat/ocr" && title(board).is_empty()).await?;
        ensure!(folder.join("file.txt").exists(), "there are no files in it");
        let worktree = on.prompt().await?;
        on.runs("in-the", "-worktree").await?;
        Ok(worktree)
    });

    check!("part of a branch's name finds it, Tab fills it in, and Enter goes there", {
        on.click("main")?;
        new_worktree(on).await?;
        on.type_text("fcr")?; // Letters in order are enough.
        ensure!(on.with(|board, _, _| form(board).unwrap().fits.first().is_some_and(|fit| fit.name == "feat/ocr" && fit.note == "has a worktree"))?, "it is not found");
        on.shoot("51-branches")?;
        on.press("tab")?;
        ensure!(on.with(|board, _, cx| form(board).is_some_and(|form| form.branch.read(cx).text() == "feat/ocr" && form.fits.is_empty()))?, "Tab does not fill it in");
        on.press("enter")?;
        on.until("the terminal it has", |board, _| board.front == Some(worktree) && title(board).is_empty()).await?;
        ensure!(on.with(|board, _, _| sidebar(board) == "app: main, feat/ocr | ")?, "it opened another");

        new_worktree(on).await?;
        on.press("down")?;
        ensure!(on.with(|board, _, _| form(board).unwrap().fits.len() == 3)?, "not all branches are listed");
        on.press("escape")?;
        ensure!(on.with(|board, _, _| form(board).is_some_and(|form| form.fits.is_empty()))?, "Escape closed more than the list");
        on.type_text("m")?;
        // The arrows choose, and then Enter alone is enough.
        on.press("up down enter")?;
        on.until("the main checkout", |board, _| board.front == Some(shell) && title(board).is_empty()).await?;
        on.click("feat/ocr")
    });

    check!("project commands wait for approval, then run in a terminal of their own", {
        project(&folder, json!({
            "commands": [{ "name": "Say hello", "command": "git log -1 --format=hello-%s" }, { "name": "Danger", "command": "git tag danger", "confirm": true }],
            "worktree": { "setup": "git tag was-set-up" },
        }))?;
        on.press(PALETTE)?;
        on.type_text("say hello")?;
        sleep(400, &on.cx).await;
        ensure!(on.with(|board, _, _| marked(board).is_empty())?, "offered before it was approved");
        on.press("escape")?;
        palette(on, "review", "Review project commands").await?;
        asks(on, "approval").await?;
        on.shoot("52-approval")?;
        let shows = on.with(|board, _, _| match &board.dialog {
            Some(Dialog::Approval(approval)) => approval.found.content.clone(),
            _ => String::new(),
        })?;
        ensure!(["hello-%s", "git tag danger", "git tag was-set-up"].iter().all(|part| shows.contains(part)), "it does not show all of it");
        on.press("enter")?; // Must not approve: Enter may have been meant for something else.
        ensure!(on.with(|board, _, _| title(board).is_empty())?, "it is still open");
        palette(on, "review", "Review project commands").await?;
        asks(on, "approval").await?;
        on.click("Approve")?;
        asks(on, "palette").await?;
        on.type_text("say hello")?;
        on.until("the command", |board, _| marked(board) == "Say hello").await?;
        on.press("enter")?;
        on.until("its terminal", |board, _| shown(board) == "Say hello").await?;
        let pane = on.front()?;
        on.shows(pane, "hello-first").await
    });

    check!("a command that wants to be confirmed is", {
        palette(on, "danger", "Danger").await?;
        asks(on, "Run Danger?").await?;
        on.press("escape")?;
        sleep(500, &on.cx).await;
        ensure!(!repo.has_tag("danger")?, "it ran anyway");
        Ok(())
    });

    check!("a new worktree asks about a setup command that was not approved", {
        project(&repo.0, json!({ "worktree": { "setup": "git tag set-up-2" } }))?;
        on.click("main")?;
        new_worktree(on).await?;
        on.type_text("second")?;
        on.press("enter enter")?;
        asks(on, "approval").await?;
        on.click("Approve")?;
        on.until("the worktree", |board, _| shown(board) == "second" && title(board).is_empty()).await?;
        for _ in 0..200 {
            if repo.has_tag("set-up-2")? {
                break;
            }
            on.draw()?;
            sleep(100, &on.cx).await;
        }
        ensure!(repo.has_tag("set-up-2")?, "the setup did not run");
        on.press(if WINDOWS { "ctrl+shift+w" } else { "cmd+w" })?;
        asks(on, "Close second?").await?;
        on.click("Close")?;
        on.until("it to go", |board, _| !sidebar(board).contains("second")).await?;
        ensure!(root.join("app.worktrees").join("second").exists(), "closing it deleted the folder");
        Ok(())
    });

    check!("a worktree with changes is removed only after a second question", {
        on.click("feat/ocr")?;
        palette(on, "remove worktree", "Remove worktree").await?;
        asks(on, "Remove feat/ocr?").await?;
        on.press("enter")?;
        asks(on, "Remove feat/ocr anyway?").await?;
        on.press("enter")?; // Keeps it.
        sleep(300, &on.cx).await;
        ensure!(folder.join(".muxboard.json").exists(), "it was removed anyway");
        on.menu("feat/ocr", "Remove worktree…")?;
        asks(on, "Remove feat/ocr?").await?;
        on.click("Remove worktree")?;
        asks(on, "Remove feat/ocr anyway?").await?;
        on.click("Remove anyway")?;
        on.until("it to go", |board, _| !sidebar(board).contains("feat/ocr")).await?;
        for _ in 0..100 {
            if !folder.exists() {
                break;
            }
            sleep(50, &on.cx).await;
        }
        ensure!(!folder.exists(), "the folder is still there");
        ensure!(repo.git(&["branch"])?.contains("feat/ocr"), "the branch is gone");
        Ok(())
    });

    check!("opening the repo opens none of its worktrees, but offers them", {
        for n in 1..=12 {
            let at = root.join("agents").join(n.to_string());
            repo.git(&["worktree", "add", "-q", "-b", &format!("agent-{n}"), &at.to_string_lossy()])?;
        }
        palette(on, "open worktree", "Open worktree").await?;
        on.until("all of them", |board, _| match &board.dialog {
            Some(Dialog::Palette(palette)) => palette.listed().0.iter().filter(|title| title.starts_with("agent-")).count() == 12,
            _ => false,
        })
        .await?;
        on.type_text("agent-7")?;
        on.press("enter")?;
        on.until("just that one", |board, _| shown(board) == "agent-7" && sidebar(board).matches("agent-").count() == 1).await?;
        on.prompt().await.map(drop)
    });
    Ok(())
}

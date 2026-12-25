//! Terminals, folders and agents.

use crate::check;
use crate::hidden::*;
use anyhow::{ensure, Context as _, Result};
use gpui::{point, px};
use muxboard_core::config::Sound;
use muxboard_core::keymap::Action;
use muxboard_window::alerts::Effect;

pub async fn run(on: &mut Hidden) -> Result<()> {
    let root = on.daemon.as_ref().context("no background process")?.root.clone();
    let (second, third) = (root.join("second-folder"), root.join("third-folder"));
    for folder in [&second, &third] {
        std::fs::create_dir_all(folder)?;
    }

    let one = check!("the first start offers a terminal, which opens in the home folder", {
        on.until_there("Just a terminal").await?;
        on.click("Just a terminal")?;
        on.until("a terminal", |board, _| board.front.is_some() && board.model.loose.len() == 1).await?;
        let one = on.prompt().await?;
        on.runs("typed", "-one").await?;
        Ok(one)
    });

    let two = check!("split right by key gives a second shell that has the keyboard", {
        on.act(Action::SplitRight)?;
        on.until("the new pane in front", |board, _| panes_on_screen(board) == 2 && board.front.is_some_and(|front| front != one)).await?;
        let two = on.prompt().await?;
        on.runs("typed", "-two").await?;
        ensure!(!on.text(one)?.contains("typed-two"), "typed into both panes");
        Ok(two)
    });

    let three = check!("split down from the palette", {
        on.act(Action::Palette)?;
        on.type_text("split down")?;
        on.until("it to be marked", |board, _| marked(board) == "Split down").await?;
        on.press("enter")?;
        on.until("the new pane in front", |board, _| panes_on_screen(board) == 3 && board.front.is_some_and(|front| front != one && front != two)).await?;
        on.prompt().await
    });

    check!("focus moves by direction and by click", {
        for (action, pane) in [(Action::FocusLeft, one), (Action::FocusRight, two), (Action::FocusDown, three), (Action::FocusUp, two)] {
            on.act(action)?;
            ensure!(on.front()? == pane, "{action:?} went to {} and not {pane}", on.front()?);
        }
        let at = on.pane_place(one)?;
        on.click_at(at, PLAIN)?;
        ensure!(on.front()? == one, "the click went elsewhere");
        on.runs("after", "-click").await?;
        Ok(())
    });

    check!("an agent's hooks show it working, then asking, and the jump key goes there", {
        let daemon = on.daemon.as_ref().unwrap();
        daemon.hook(three, "UserPromptSubmit", r#"{"prompt":"Fix the export"}"#)?;
        on.until("it to work", |board, _| state_of(board, three) == "working").await?;
        let daemon = on.daemon.as_ref().unwrap();
        daemon.hook(three, "PermissionRequest", r#"{"tool_name":"Bash","tool_input":{"command":"npm test"}}"#)?;
        on.until("the question", |board, _| {
            let row = muxboard_core::status::row(&board.model, board.selected.unwrap(), board.clock.unwrap_or(0));
            state_of(board, three) == "needs" && row.is_some_and(|row| row.text == "Allow Bash? npm test")
        })
        .await?;
        let picture = on.shoot("20-asks")?;
        ensure!(crate::pictures::count(&picture, 0xf0ac42) > 1500, "a ring around the pane that asks");
        on.act(Action::Jump)?;
        ensure!(on.front()? == three, "it went elsewhere");
        Ok(())
    });

    check!("a question left unanswered is still open, and an answer settles it", {
        on.act(Action::FocusLeft)?;
        on.until("it to ask again", |board, _| state_of(board, three) == "needs").await?;
        on.act(Action::Jump)?;
        on.type_text("1")?;
        on.act(Action::FocusLeft)?;
        on.until("work going on", |board, _| state_of(board, three) == "working").await?;
        let daemon = on.daemon.as_ref().unwrap();
        daemon.hook(three, "Stop", r#"{"last_assistant_message":"**All** tests pass.\n\nMore.","background_tasks":[]}"#)?;
        on.until("the summary", |board, _| {
            let row = muxboard_core::status::row(&board.model, board.selected.unwrap(), 0);
            row.is_some_and(|row| row.text == "All tests pass." && row.state == muxboard_core::status::RowState::Finished)
        })
        .await?;
        let at = on.pane_place(three)?;
        on.click_at(at, PLAIN)?;
        on.until("nothing left to do", |board, _| state_of(board, three) == "idle").await?;
        on.empty_line()?; // Of the "1".
        on.act(Action::FocusLeft)
    });

    check!("the desktop is told once, and only while the window is not in use", {
        on.effects()?;
        on.daemon.as_ref().unwrap().tool(three, &["notify", "in the window"], "")?;
        on.until("the need", |board, _| state_of(board, three) == "needs").await?;
        ensure!(on.effects()?.is_empty(), "announced while the window is in use");
        on.with(|board, window, _| {
            board.in_use = Some(false);
            board.came_or_went(window);
        })?;
        on.daemon.as_ref().unwrap().tool(two, &["notify", "while away"], "")?;
        on.until_effect("a notification", |effect| matches!(effect, Effect::Notify { body, .. } if body == "while away")).await?;
        on.effects()?;
        on.daemon.as_ref().unwrap().tool(two, &["notify", "again"], "")?;
        sleep(400, &on.cx).await;
        ensure!(on.effects()?.is_empty(), "announced twice");
        on.with(|board, window, _| {
            board.in_use = Some(true);
            board.came_or_went(window);
        })?;
        on.daemon.as_ref().unwrap().tool(three, &["status", "set", "tests", "2 failing"], "")?;
        on.until("its status", |board, _| {
            muxboard_core::status::row(&board.model, board.selected.unwrap(), 0).is_some_and(|row| row.chips == ["2 failing"])
        })
        .await?;
        settle(on, &[two, three, one]).await
    });

    check!("a sound calls for an agent in another pane, once, and also while the window is in use", {
        let choose = |board: &mut muxboard_window::board::Board, sound| board.config.notification_sound = sound;
        on.with(|board, _, _| choose(board, Sound::Pop))?;
        on.daemon.as_ref().unwrap().tool(two, &["notify", "listen"], "")?;
        on.until_effect("the sound", |effect| *effect == Effect::Sound(Sound::Pop)).await?;
        on.effects()?;
        on.daemon.as_ref().unwrap().tool(two, &["notify", "listen again"], "")?; // The same alarm, with other words.
        on.daemon.as_ref().unwrap().tool(one, &["notify", "right here"], "")?; // In front of the user.
        sleep(400, &on.cx).await;
        ensure!(on.effects()?.is_empty(), "it was heard again");
        settle(on, &[two, one]).await?;
        on.with(|board, _, _| choose(board, Sound::System))?;
        on.daemon.as_ref().unwrap().tool(two, &["notify", "in use"], "")?;
        on.until("the need", |board, _| state_of(board, two) == "needs").await?;
        ensure!(on.effects()?.is_empty(), "the system's sound is only for while the user is away");
        on.with(|board, _, _| choose(board, Sound::None))?;
        settle(on, &[two, one]).await
    });

    check!("dragging a line resizes both panes, and the shell in them knows", {
        let before = on.with(|board, _, _| board.panes[&one].screen.size().0)?;
        let from = on.place("Line between left and right")?;
        let from = point(from.x, from.y - px(200.0)); // The middle is where the other line meets this one.
        on.drag(from, point(from.x + px(180.0), from.y))?;
        sleep(400, &on.cx).await; // The model of the background process must not undo it.
        let (columns, ratio) = on.with(|board, _, _| {
            let tab = muxboard_core::status::place(&board.model, board.selected.unwrap()).unwrap().1;
            (board.panes[&one].screen.size().0, muxboard_core::layout::places(&tab.layout).1[0].ratio)
        })?;
        ensure!(ratio > 0.6 && columns > before + 15, "ratio {ratio}, {before} columns became {columns}");
        if WINDOWS {
            on.enter("echo ('cols='+$Host.UI.RawUI.WindowSize.Width)")?;
            on.shows(one, &format!("cols={columns}")).await?;
        }
        Ok(())
    });

    check!("closing a pane by key gives its room and the keyboard to its neighbour", {
        on.act(Action::FocusRight)?;
        on.act(Action::FocusDown)?;
        ensure!(on.front()? == three, "the bottom right pane is not in front");
        on.act(Action::ClosePane)?;
        on.until("two panes", |board, _| panes_on_screen(board) == 2 && board.front == Some(two)).await?;
        on.runs("still", "-here").await
    });

    check!("a new terminal gets its own row, a name of its own, and Ctrl+Tab goes there", {
        on.act(Action::NewTab)?;
        reads(on, "home, home").await?;
        on.until("it on screen", |board, _| panes_on_screen(board) == 1).await?;
        on.double_click("home")?;
        on.until("a field for the name", |board, _| board.renaming.is_some()).await?;
        on.type_text("servers")?;
        on.press("enter")?;
        reads(on, "home, servers").await?;
        on.press("ctrl+tab")?;
        on.until("the other one", |board, _| board.front == Some(two)).await?;
        on.menu("servers", "Name it after its session")?;
        reads(on, "home, home").await?;
        on.press("ctrl+tab")?;
        on.prompt().await?;
        on.act(Action::Palette)?;
        on.type_text("rename terminal")?;
        on.press("enter")?;
        on.until("a field for the name", |board, _| board.renaming.is_some()).await?;
        on.type_text("x")?;
        on.press("escape")?;
        reads(on, "home, home").await
    });

    check!("a terminal with nothing running in it closes without a question", {
        on.act(Action::Palette)?;
        on.type_text("close terminal")?;
        on.press("enter")?;
        reads(on, "home").await?;
        on.until("the other one", |board, _| panes_on_screen(board) == 2).await
    });

    check!("opening projects adds one terminal each and shows it", {
        for folder in [&second, &third] {
            let path = folder.to_string_lossy().into_owned();
            on.with(|board, _, _| board.open_folder(path))?;
            let name = folder.file_name().unwrap().to_string_lossy().into_owned();
            on.until(&name, |board, _| board.selected.is_some_and(|tab| board.model.title(tab) == name)).await?;
        }
        reads(on, "home, second-folder, third-folder").await
    });

    check!("a new folder is named right away, and takes terminals that are dragged into it", {
        on.click("Add folder")?;
        on.click("New folder")?;
        on.until("a field for the name", |board, _| board.renaming.is_some()).await?;
        on.type_text("Reviews")?;
        on.press("enter")?;
        reads(on, "Reviews:  | home, second-folder, third-folder").await?;
        let (from, to) = (on.place("second-folder")?, on.place("Reviews")?);
        on.drag(from, to)?;
        reads(on, "Reviews: second-folder | home, third-folder").await?;
        // Over the terminal in there, where a slot opens above it, and on to below it.
        let (from, to) = (on.place("third-folder")?, on.place("second-folder")?);
        on.mouse(Mouse::Down, from, PLAIN)?;
        for y in [4.0, 2.0, 0.0, 28.0, 30.0] {
            on.mouse(Mouse::Drag, point(to.x, to.y + px(y)), PLAIN)?;
            on.draw()?;
        }
        on.mouse(Mouse::Up, point(to.x, to.y + px(30.0)), PLAIN)?;
        reads(on, "Reviews: second-folder, third-folder | home").await?;
        // And within the folder.
        let (from, to) = (on.place("third-folder")?, on.place("second-folder")?);
        on.drag(from, to)?;
        reads(on, "Reviews: third-folder, second-folder | home").await?;
        sleep(300, &on.cx).await; // The background process must agree.
        reads(on, "Reviews: third-folder, second-folder | home").await
    });

    check!("folders are renamed, reordered and collapsed, and still call for you", {
        on.menu("home", "Move to a new folder")?;
        on.until("a field for the name", |board, _| board.renaming.is_some()).await?;
        on.type_text("Base")?;
        on.press("enter")?;
        reads(on, "Base: home | Reviews: third-folder, second-folder | ").await?;
        on.menu("Reviews", "Rename")?;
        on.type_text("Code review")?;
        on.press("enter")?;
        reads(on, "Base: home | Code review: third-folder, second-folder | ").await?;
        let (from, to) = (on.place("Code review")?, on.place("Base")?);
        on.drag(from, to)?;
        reads(on, "Code review: third-folder, second-folder | Base: home | ").await?;
        on.click("Base")?;
        reads(on, "Code review: third-folder, second-folder | Base (1) | ").await?;
        on.click("third-folder")?;
        on.daemon.as_ref().unwrap().tool(two, &["notify", "over here"], "")?;
        on.until("the need", |board, _| state_of(board, two) == "needs").await?;
        on.act(Action::Jump)?;
        ensure!(on.front()? == two, "it went elsewhere");
        on.click("Base")?;
        reads(on, "Code review: third-folder, second-folder | Base: home | ").await
    });

    check!("a new terminal in a folder stays there, and the number keys follow the sidebar", {
        on.click("New terminal in Code review")?;
        reads(on, "Code review: third-folder, second-folder, second-folder | Base: home | ").await?;
        on.until("it in front", |board, _| board.selected == muxboard_core::status::order(&board.model).get(2).copied()).await?;
        on.act(Action::Tab(4))?;
        ensure!(on.front()? == two, "the fourth terminal");
        on.act(Action::Tab(3))?;
        on.prompt().await?;
        on.act(Action::Palette)?;
        on.type_text("close terminal")?;
        on.press("enter")?;
        reads(on, "Code review: third-folder, second-folder | Base: home | ").await
    });

    check!("removing a folder keeps its terminals", {
        on.menu("Base", "Remove folder, keep terminals")?;
        reads(on, "Code review: third-folder, second-folder | home").await
    });

    check!("the sidebar hides and comes back", {
        let width = |board: &mut muxboard_window::board::Board| board.panes[&board.front.unwrap()].area.size.width;
        let before = on.with(|board, _, _| width(board))?;
        on.act(Action::ToggleSidebar)?;
        on.draw()?;
        ensure!(!on.is_there("New terminal")? && on.with(|board, _, _| width(board))? > before, "it is still there");
        on.act(Action::ToggleSidebar)?;
        ensure!(on.is_there("New terminal")?, "it did not come back");
        Ok(())
    });

    check!("an ended process says so, and Enter starts it again", {
        on.click("second-folder")?;
        let pane = on.prompt().await?;
        on.enter("exit 3")?;
        on.until("its end", |board, _| board.model.panes[&pane].exit_code == Some(3)).await?;
        on.press("enter")?;
        on.until("a running shell", |board, _| board.model.panes[&pane].exit_code.is_none()).await?;
        sleep(1500, &on.cx).await;
        on.runs("back", "-again").await?;
        let columns = on.with(|board, _, _| board.panes[&pane].screen.size().0)?;
        on.enter(if WINDOWS { "echo \"width=$([Console]::WindowWidth);\"" } else { "echo \"width=$(tput cols);\"" })?;
        on.shows(pane, &format!("width={columns};")).await
    });

    check!("opening the window again brings back the layout and the earlier output", {
        on.act(Action::Tab(3))?;
        ensure!(on.front()? == two, "the terminal of the start in front");
        on.reopen().await?;
        reads(on, "Code review: third-folder, second-folder | home").await?;
        on.until("both panes", |board, _| panes_on_screen(board) == 2 && board.front == Some(two)).await?;
        on.shows(two, "typed-two").await?;
        on.shows(one, "after-click").await?;
        on.runs("after", "-reopening").await
    });

    let vim = ["C:/Program Files/Git/usr/bin/vim.exe", "/usr/bin/vim"].into_iter().find(|vim| std::path::Path::new(vim).exists());
    if let Some(vim) = vim {
        check!("a full-screen program is drawn whole again after that, and takes the mouse", {
            on.enter(&format!("{}'{vim}' -u NONE -c \"set mouse=a\" -c \"call setline(1, 'full'.'-screen')\"", if WINDOWS { "& " } else { "" }))?;
            on.shows(two, "full-screen").await?;
            for _ in 0..3 {
                on.reopen().await?;
                on.until("the whole screen", |board, _| {
                    let lines = board.panes.get(&two).map(|pane| pane.screen.text()).unwrap_or_default();
                    lines.first().is_some_and(|line| line.starts_with("full-screen")) && lines.iter().skip(1).take(4).all(|line| line.starts_with('~'))
                })
                .await?;
            }
            if on.with(|board, _, _| board.panes[&two].screen.follows_mouse())? {
                sleep(500, &on.cx).await; // Until the last change of its size is dealt with.
                let at = on.text_place(two, "-screen")?;
                on.click_at(at, PLAIN)?;
                let sent = on.with(|board, _, _| board.panes[&two].screen.mouse(muxboard_term::Mouse::Press(muxboard_term::Button::Left), 5, 0, Default::default()))?;
                let what = format!("the cursor where it was clicked, for which {:?} was sent", String::from_utf8_lossy(&sent.unwrap_or_default()));
                on.until(&what, |board, _| board.panes[&two].screen.cursor().is_some_and(|cursor| (4..=7).contains(&cursor.column))).await?;
                ensure!(!on.with(|board, _, _| board.panes[&two].screen.has_selection())?, "the click also selected");
            }
            on.type_text(":q!")?;
            on.press("enter")?;
            on.prompt().await?;
            on.runs("vim", "-closed").await
        });
    }

    check!("closing a folder's terminals asks first, and so does one that is busy", {
        on.click("third-folder")?;
        let pane = on.prompt().await?;
        on.enter(if WINDOWS { "Start-Sleep 60" } else { "sleep 60" })?;
        on.until("the command to run", |board, _| board.model.panes[&pane].running.is_some()).await?;
        on.act(Action::ClosePane)?;
        on.until("the question", |board, _| title(board) == "Close third-folder?").await?;
        on.press("escape")?;
        ensure!(on.with(|board, _, _| title(board).is_empty())?, "Escape did not close it");
        on.menu("Code review", "Close its terminals…")?;
        on.until("the question", |board, _| title(board) == "Close the terminals in Code review?").await?;
        on.shoot("21-question")?;
        on.press("enter")?;
        reads(on, "Code review:  | home").await?;
        on.menu("Code review", "Remove folder")?;
        reads(on, "home").await
    });

    check!("closing the window can leave everything running", {
        ensure!(!on.with(|board, window, cx| board.may_close(window, cx))?, "it did not ask");
        on.until("the question", |board, _| title(board).ends_with("are still running")).await?;
        on.press("escape")?;
        ensure!(on.with(|board, _, _| title(board).is_empty())?, "Escape did not close it");
        on.reopen().await?;
        ensure!(!on.daemon.as_mut().unwrap().ended(), "the background process ended");
        Ok(())
    });

    check!("when the background process ends the window offers to start it again, whatever is pressed next", {
        let data = on.daemon.as_ref().unwrap().data.clone();
        on.with(|board, _, _| board.send(muxboard_core::protocol::Request::StopAll))?;
        on.until("the offer", |board, _| board.link.is_none() && board.notice.as_ref().is_some_and(|notice| notice.start_again)).await?;
        on.act(Action::NewTab)?;
        sleep(200, &on.cx).await;
        ensure!(on.with(|board, _, _| board.notice.as_ref().is_some_and(|notice| notice.start_again))?, "another notice took its place");
        ensure!(on.is_there("Start again")?, "no button to start it again");
        ensure!(on.daemon.as_mut().unwrap().ended(), "it still runs");
        ensure!(data.join("state.json").exists(), "the layout is not saved");
        Ok(())
    });
    Ok(())
}

async fn reads(on: &mut Hidden, text: &str) -> Result<()> {
    on.until(&format!("the sidebar to read {text:?}"), |board, _| sidebar(board) == text).await
}

/// Looks at panes, so that nothing is left to do in them. The last one stays in front.
async fn settle(on: &mut Hidden, panes: &[u32]) -> Result<()> {
    for pane in panes {
        let at = on.pane_place(*pane)?;
        on.click_at(at, PLAIN)?;
        on.until("it to be settled", |board, _| state_of(board, *pane) == "idle").await?;
    }
    on.effects().map(drop)
}

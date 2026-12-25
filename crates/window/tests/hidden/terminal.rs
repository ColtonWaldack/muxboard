//! Everyday use of a terminal: copy, paste, find, zoom, links and dropped files.

use crate::check;
use crate::hidden::*;
use anyhow::{ensure, Context as _, Result};
use gpui::{point, px, AppContext as _, InputEvent as _, Keystroke, Modifiers, MouseButton, Pixels, Point, ScrollDelta, ScrollEvent};
use muxboard_window::alerts::Effect;
use std::path::Path;

/// Turns the wheel, by lines as the system reports them.
fn wheel(on: &mut Hidden, position: Point<Pixels>, lines: f32) -> Result<()> {
    let turned = ScrollEvent { position, delta: ScrollDelta::Lines(point(0.0, lines)), ..Default::default() };
    on.cx.update_window(on.window.into(), |_, window, cx| window.dispatch_event(turned.to_platform_input(), cx))?;
    on.draw()
}

pub async fn run(on: &mut Hidden) -> Result<()> {
    let root = on.daemon.as_ref().context("no background process")?.root.clone();
    let work = root.join("work place");
    std::fs::create_dir_all(work.join("src"))?;
    std::fs::write(work.join("src/a.rs"), "")?;
    let path = work.to_string_lossy().into_owned();
    on.with(|board, _, _| board.open_folder(path))?;
    on.until("the folder", |board, _| board.front.is_some()).await?;
    let pane = on.prompt().await?;

    check!("a prompt that wraps stays whole while the window changes its size", {
        // First with it at the top of an empty screen, and then with a full one.
        for full in [false, true] {
            if full {
                on.enter(if WINDOWS { "1..40 | % { \"filled $_\" }" } else { "seq -f 'filled %g' 40" })?;
                on.shows(pane, "filled 40").await?;
                on.prompt().await?;
            }
            for (width, height, wait) in
                [(760.0, 680.0, 500), (700.0, 680.0, 500), (900.0, 500.0, 500), (1100.0, 680.0, 60), (700.0, 440.0, 60), (720.0, 680.0, 60), (1100.0, 680.0, 700)]
            {
                on.resize(width, height)?;
                on.draw()?;
                sleep(wait, &on.cx).await;
            }
            on.draw()?;
            let rows = on.with(|board, _, _| board.panes[&pane].screen.text())?;
            let rows: Vec<&String> = rows.iter().filter(|row| !row.is_empty()).collect();
            let whole = rows.last().is_some_and(|row| row.matches("work place").count() == 1 && (!WINDOWS || row.starts_with("PS ") && row.matches("PS ").count() == 1));
            ensure!(whole, "the prompt is not whole: {rows:#?}");
            if full {
                let filled: Vec<u32> = rows.iter().filter_map(|row| row.strip_prefix("filled ")?.parse().ok()).collect();
                ensure!(filled.last() == Some(&40) && filled.windows(2).all(|two| two[1] == two[0] + 1), "rows were lost: {rows:#?}");
            }
        }
        on.runs("after", "-resizing").await
    });

    check!("a double click and Ctrl+Shift+C copy a word", {
        on.enter("echo 'apple banana'")?;
        on.until("it twice", |board, _| all_text(board, pane).matches("apple banana").count() == 2).await?;
        on.prompt().await?;
        let at = on.text_place(pane, "banana")?;
        on.click_at(at, Press { clicks: 2, ..PLAIN })?;
        on.press(if WINDOWS { "ctrl+shift+c" } else { "cmd+c" })?;
        ensure!(on.effects()? == [Effect::Copy("banana".into())], "another word");
        Ok(())
    });

    check!("Ctrl+C copies a selection, and without one interrupts", {
        let at = on.text_place(pane, "apple")?;
        on.click_at(at, Press { clicks: 2, ..PLAIN })?;
        on.press(if WINDOWS { "ctrl+c" } else { "cmd+c" })?;
        ensure!(on.effects()? == [Effect::Copy("apple".into())], "another word");
        on.enter(if WINDOWS { "Start-Sleep 60" } else { "sleep 60" })?;
        // While PowerShell still reads the line, Ctrl+C is a key like any other and interrupts nothing.
        on.until("the command to start", |board, _| board.model.panes[&pane].running.is_some()).await?;
        sleep(200, &on.cx).await;
        on.press("ctrl+c")?; // The selection is gone after a copy.
        on.until("the prompt", |board, _| board.model.panes[&pane].running.is_none()).await?;
        on.runs("still", "-awake").await
    });

    check!("a drag selects over rows, and beyond the top it scrolls", {
        on.enter(if WINDOWS { "1..80 | % { \"row $_ x\" }" } else { "seq -f 'row %g x' 80" })?;
        on.shows(pane, "row 80 x").await?;
        on.prompt().await?;
        let from = on.text_place(pane, "row 79 x")?;
        on.mouse(Mouse::Down, from, PLAIN)?;
        let above = point(from.x, on.with(|board, _, _| board.panes[&pane].area.top())? - px(60.0));
        for _ in 0..4 {
            on.mouse(Mouse::Drag, above, PLAIN)?;
            on.draw()?;
        }
        let before = on.with(|board, _, _| board.panes[&pane].screen.scrolled().0)?;
        on.until("it to scroll on by itself", |board, _| board.panes[&pane].screen.scrolled().0 > before).await?;
        on.mouse(Mouse::Up, above, PLAIN)?;
        let (scrolled, selected) = on.with(|board, _, _| (board.panes[&pane].screen.scrolled().0, board.panes[&pane].screen.selected_text().unwrap_or_default()))?;
        ensure!(scrolled > 5 && selected.contains("row 50 x"), "scrolled {scrolled}, selected {selected:?}");
        Ok(())
    });

    check!("the wheel and the bar at the edge scroll back, and typing returns to the end", {
        let at = on.pane_place(pane)?;
        on.with(|board, _, _| board.panes.get_mut(&pane).unwrap().screen.scroll_to_end())?;
        let scrolled = |on: &mut Hidden| on.with(|board, _, _| board.panes[&pane].screen.scrolled().0);
        // Windows has counted the lines for a notch already.
        wheel(on, at, if WINDOWS { 6.0 } else { 2.0 })?;
        ensure!(scrolled(on)? == 6, "two notches are {} rows", scrolled(on)?);
        wheel(on, at, u32::MAX as f32)?;
        let rows = on.with(|board, _, _| board.panes[&pane].screen.size().1)?;
        ensure!(scrolled(on)? <= 6 + rows, "a notch is {} rows", scrolled(on)?);
        on.press("shift+pagedown shift+pagedown shift+pagedown")?;
        ensure!(scrolled(on)? == 0, "not down again");
        on.press("shift+pageup")?;
        ensure!(scrolled(on)? == rows - 1, "a page is {} of {rows} rows", scrolled(on)?);
        let area = on.with(|board, _, _| board.panes[&pane].area)?;
        let bar = area.right() + px(8.0);
        on.drag(point(bar, area.bottom() - px(20.0)), point(bar, area.top() + px(2.0)))?;
        let (offset, history) = on.with(|board, _, _| board.panes[&pane].screen.scrolled())?;
        ensure!(offset == history && history > 0, "{offset} of {history}");
        on.press("escape")?;
        ensure!(on.with(|board, _, _| board.panes[&pane].screen.scrolled().0)? == 0, "it stayed up there");
        Ok(())
    });

    check!("pasted text cannot press keys, and does not run a line without asking", {
        let paste = |on: &mut Hidden, text: &str| on.with(|board, window, cx| board.paste(text, window, cx));
        paste(on, "echo safe\x1b[201~\x03-text")?;
        on.shows(pane, "echo safe[201~-text").await?;
        on.press("ctrl+c")?;
        sleep(300, &on.cx).await;
        // A shell that can tell a paste from typing shows it and waits for Enter.
        if on.with(|board, _, _| board.panes[&pane].screen.runs_when_pasted("a\nb"))? {
            let two = "echo ('one'+'-ran')\necho ('two'+'-ran')\n";
            paste(on, two)?;
            on.until("the question", |board, _| title(board) == "Paste and run 2 lines?").await?;
            on.press("escape")?;
            // A line can end in more ways than one, and there can be a lot of blank space before that.
            paste(on, &format!("echo ('one'+'-ran'){}\recho ('two'+'-ran')\r", " ".repeat(300)))?;
            on.until("the question", |board, _| title(board) == "Paste and run 2 lines?").await?;
            let body = on.with(|board, _, _| board.question.as_ref().map(|question| question.body.to_string()))?.unwrap_or_default();
            ensure!(body.contains("('one'+'-ran')\necho ('two'"), "it shows {body:?}");
            on.press("escape")?;
            sleep(300, &on.cx).await;
            ensure!(!on.text(pane)?.contains("-ran"), "it ran without an answer");
            paste(on, two)?;
            on.press("enter")?;
            on.shows(pane, "one-ran").await?;
            on.shows(pane, "two-ran").await?;
        }
        on.prompt().await.map(drop)
    });

    check!("find counts the matches, steps through them, and gives the keyboard back", {
        on.press(if WINDOWS { "ctrl+shift+f" } else { "cmd+f" })?;
        on.type_text("BANANA")?;
        let count = |board: &mut muxboard_window::board::Board| board.find.as_ref().map(|find| (find.at + 1, find.found.len())).unwrap_or_default();
        let (at, all) = on.with(|board, _, _| count(board))?;
        ensure!(all >= 2 && at == all, "match {at} of {all}, and not the newest first");
        on.shoot("30-find")?;
        on.press("enter")?;
        ensure!(on.with(|board, _, _| count(board))? == (all - 1, all), "Enter goes to the one before");
        on.press("shift+enter")?;
        on.click("Older match")?;
        ensure!(on.with(|board, _, _| count(board))? == (all - 1, all), "the button does too");
        on.type_text("xyz")?;
        ensure!(on.with(|board, _, _| count(board))?.1 == 0, "there is none of those");
        on.press("escape")?;
        ensure!(on.with(|board, _, _| board.find.is_none())?, "the field stayed");
        on.runs("typing", "-again").await?;
        // Going to another pane ends it as well, and takes the keyboard along.
        on.press(if WINDOWS { "ctrl+shift+f" } else { "cmd+f" })?;
        on.press(if WINDOWS { "alt+shift+=" } else { "cmd+d" })?;
        on.until("the new pane in front", |board, _| panes_on_screen(board) == 2 && board.front != Some(pane)).await?;
        ensure!(on.with(|board, _, _| board.find.is_none())?, "it is still finding");
        on.prompt().await?;
        on.runs("typed", "-elsewhere").await?;
        on.press(if WINDOWS { "ctrl+shift+w" } else { "cmd+w" })?;
        on.until("one pane", |board, _| panes_on_screen(board) == 1).await
    });

    if WINDOWS {
        check!("Alt Gr types its characters, and Alt+F4 is left to Windows", {
            let modifiers = Modifiers { control: true, alt: true, ..Default::default() };
            on.stroke(Keystroke { modifiers, key: "7".into(), key_char: Some("{".into()) })?;
            on.until("the character", |board, _| board.panes[&pane].screen.text().iter().any(|line| line.trim_end().ends_with('{'))).await?;
            on.press("backspace")?;
            ensure!(!on.stroke(stroke("alt+f4"))?, "it was taken");
            Ok(())
        });
    }

    check!("the text grows and shrinks, and keeps its size when the window is opened again", {
        let columns = |on: &mut Hidden| -> Result<usize> {
            on.draw()?;
            on.with(|board, _, _| board.panes[&pane].screen.size().0)
        };
        let normal = columns(on)?;
        on.press(if WINDOWS { "ctrl+= ctrl+=" } else { "cmd+= cmd+=" })?;
        let larger = columns(on)?;
        ensure!(larger < normal, "{larger} columns, and {normal} before");
        on.reopen().await?;
        on.until("the same size", |board, _| board.panes.get(&pane).is_some_and(|pane| pane.screen.size().0 == larger)).await?;
        on.press(if WINDOWS { "ctrl+0" } else { "cmd+0" })?;
        ensure!(columns(on)? == normal, "not the normal size");
        on.shows(pane, "typing-again").await
    });

    check!("Ctrl+click opens a file at its line and an address, a plain click does not", {
        on.enter("echo 'error at src/a.rs:12:3 see https://example.com/x?y=1. and src/missing.rs:9'")?;
        on.until("it twice", |board, _| all_text(board, pane).matches("src/missing.rs").count() >= 2).await?;
        on.prompt().await?;
        let file = on.text_place(pane, "src/a.rs:12")?;
        on.mouse(Mouse::Move, file, PLAIN)?;
        on.until("the link", |board, _| board.hovered.is_some()).await?;
        on.shoot("31-link")?;
        on.click_at(file, PLAIN)?;
        ensure!(on.effects()?.is_empty(), "a plain click opened something");
        on.click_at(file, OPENS)?;
        let opened = on.effects()?;
        ensure!(matches!(&opened[..], [Effect::OpenPath { path, line: Some(12) }] if path.ends_with(Path::new("src").join("a.rs"))), "opened {opened:?}");
        let address = on.text_place(pane, "https://example")?;
        on.mouse(Mouse::Move, address, PLAIN)?;
        on.click_at(address, OPENS)?;
        ensure!(on.effects()? == [Effect::OpenUrl("https://example.com/x?y=1".into())], "another address");
        let missing = on.text_place(pane, "src/missing.rs")?;
        on.mouse(Mouse::Move, missing, PLAIN)?;
        sleep(400, &on.cx).await;
        on.click_at(missing, OPENS)?;
        ensure!(on.effects()?.is_empty(), "it opened a file that is not there");
        Ok(())
    });

    check!("a dropped file types its path into the pane it was dropped on", {
        on.press(if WINDOWS { "alt+shift+=" } else { "cmd+d" })?;
        on.until("the new pane in front", |board, _| panes_on_screen(board) == 2 && board.front != Some(pane)).await?;
        let other = on.prompt().await?;
        let dropped = work.join("src").join("a.rs");
        on.with(|board, window, cx| board.drop_files(pane, &[dropped], window, cx))?;
        ensure!(on.front()? == pane, "the pane is not in front");
        on.until("the path", |board, _| all_text(board, pane).replace('\n', "").contains("work place")).await?;
        on.press(if WINDOWS { "escape" } else { "ctrl+c" })?; // What empties the line.
        let at = on.pane_place(other)?;
        on.click_at(at, PLAIN)?;
        on.press(if WINDOWS { "ctrl+shift+w" } else { "cmd+w" })?;
        on.until("one pane", |board, _| panes_on_screen(board) == 1).await?;
        sleep(200, &on.cx).await; // Until the shell knows that it has all the room again.
        Ok(())
    });

    if WINDOWS {
        check!("Shift+Enter gives an agent a new line, and a shell what it always got", {
            on.enter("function claude { $k = [Console]::ReadKey($true); \"key=$($k.Modifiers)+$($k.Key);\" }")?;
            on.enter("claude")?;
            on.until("the agent to run", |board, _| board.model.panes[&pane].running.as_deref() == Some("claude")).await?;
            sleep(300, &on.cx).await;
            on.press("shift+enter")?;
            on.shows(pane, "key=Alt+Enter;").await?;
            on.prompt().await.map(drop)
        });
    }

    check!("clearing the scrollback forgets it, also when the window is opened again", {
        on.enter(if WINDOWS { "1..200 | % { \"line $_ end\" }" } else { "seq -f 'line %g end' 200" })?;
        on.shows(pane, "line 200 end").await?;
        ensure!(on.text(pane)?.contains("line 2 end"), "nothing to clear");
        on.prompt().await?;
        on.press(if WINDOWS { "ctrl+shift+k" } else { "cmd+k" })?;
        on.until("only the screen to be left", |board, _| {
            let text = all_text(board, pane);
            !text.contains("line 2 end") && text.contains("line 200 end")
        })
        .await?;
        on.reopen().await?;
        on.shows(pane, "line 200 end").await?;
        on.until("it to stay forgotten", |board, _| !all_text(board, pane).contains("line 2 end")).await
    });

    check!("a link that lies says where it leads", {
        on.with(|board, window, cx| {
            let data = b"\r\n\x1b]8;;https://evil.example/\x1b\\https://bank.example\x1b]8;;\x1b\\ \r\n".to_vec();
            board.take(muxboard_window::link::Arrived::Output { pane, data }, window, cx);
        })?;
        let at = on.text_place(pane, "https://bank")?;
        on.mouse(Mouse::Move, at, PLAIN)?;
        let goal = on.with(|board, _, _| board.hovered.as_ref().map(|hovered| hovered.goal.clone()))?;
        ensure!(goal == Some(muxboard_window::pointer::Goal::Address("https://evil.example/".into())), "it says {goal:?}");
        on.enter(if WINDOWS { "1..80 | % { \"row $_ x\" }" } else { "seq -f 'row %g x' 80" })?;
        on.shows(pane, "row 80 x").await?;
        on.prompt().await?;
        let long = format!("\r\n\x1b]8;;https://bank.example&{}@evil.example/\x1b\\see this\x1b]8;;\x1b\\ \r\n", "a".repeat(300));
        on.with(|board, window, cx| board.take(muxboard_window::link::Arrived::Output { pane, data: long.into_bytes() }, window, cx))?;
        let at = on.text_place(pane, "see this")?;
        on.mouse(Mouse::Move, at, PLAIN)?;
        ensure!(on.with(|board, _, _| board.hovered.is_some())?, "no link");
        on.shoot("32-long-link")?;
        wheel(on, at, 5.0)?;
        ensure!(on.with(|board, _, _| board.hovered.is_none())?, "it is still the link that was under the mouse before");
        wheel(on, at, -99.0)
    });

    if WINDOWS {
        check!("a right click copies a selection", {
            let at = on.text_place(pane, "row 79")?;
            on.click_at(at, Press { clicks: 2, ..PLAIN })?;
            on.click_at(at, Press { button: MouseButton::Right, ..PLAIN })?;
            ensure!(matches!(&on.effects()?[..], [Effect::Copy(text)] if text == "row"), "nothing was copied");
            Ok(())
        });
    }
    Ok(())
}

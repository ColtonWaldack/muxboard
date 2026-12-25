//! The settings: from the dialog and from the file.

use crate::check;
use crate::hidden::*;
use anyhow::{ensure, Context as _, Result};
use gpui::{point, px};
use muxboard_core::config::{Sound, Theme};
use muxboard_window::alerts::Effect;
use muxboard_window::board::Board;
use muxboard_window::dialogs::Dialog;
use muxboard_window::settings::SettingsPage;
use serde_json::{json, Value};

fn page(board: &Board) -> Option<&SettingsPage> {
    match &board.dialog {
        Some(Dialog::Settings(page)) => Some(page),
        _ => None,
    }
}

/// Waits until the settings are saved as wanted.
async fn saved(on: &mut Hidden, what: &str, wanted: impl Fn(&Value) -> bool) -> Result<()> {
    for _ in 0..400 {
        if wanted(&on.daemon.as_ref().context("no background process")?.saved()) {
            return Ok(());
        }
        on.draw()?;
        sleep(25, &on.cx).await;
    }
    anyhow::bail!("{what} was not saved: {}", on.daemon.as_ref().unwrap().saved())
}

pub async fn run(on: &mut Hidden) -> Result<()> {
    on.until_there("Just a terminal").await?;
    on.click("Just a terminal")?;
    on.until("a terminal", |board, _| board.front.is_some()).await?;
    let pane = on.prompt().await?;
    let settings = if WINDOWS { "ctrl+," } else { "cmd+," };
    let find = if WINDOWS { "ctrl+shift+f" } else { "cmd+f" };
    let come_back = |on: &mut Hidden| on.with(|board, window, _| board.came_or_went(window));

    check!("what was changed in the file applies when you come back to the window", {
        on.daemon.as_ref().unwrap().configure(r#"{"font_size":20,"scrollback":500,"keymap":{"find":"ctrl+shift+g"},"start":[{"name":"Aider","command":"aider"}]}"#)?;
        come_back(on)?;
        on.until("the new size", |board, _| board.config.font_size == 20.0 && board.config.scrollback == 500).await?;
        on.press("ctrl+shift+g")?;
        ensure!(on.with(|board, _, _| board.find.is_some())?, "find is not on its new key");
        on.press("escape")
    });

    check!("a mistake in the file is told once and changes nothing", {
        on.daemon.as_ref().unwrap().configure(r#"{ "font_size": "#)?;
        come_back(on)?;
        on.until("the notice", |board, _| board.notice.as_ref().is_some_and(|notice| notice.text.contains("config.json"))).await?;
        ensure!(on.with(|board, _, _| board.config.font_size)? == 20.0, "the settings changed");
        on.click("Dismiss")?;
        come_back(on)?;
        sleep(400, &on.cx).await;
        ensure!(on.with(|board, _, _| board.notice.is_none())?, "it was told again");
        std::fs::remove_file(on.daemon.as_ref().unwrap().data.join("config.json"))?;
        come_back(on)?;
        on.until("the defaults", |board, _| board.config.font_size == 13.0).await
    });

    check!("a change in the dialog applies at once and is saved", {
        on.press(if WINDOWS { "ctrl+=" } else { "cmd+=" })?;
        ensure!(on.with(|board, _, _| board.text_size())? == 14.0, "the text did not grow");
        on.press(settings)?;
        on.until("the dialog", |board, _| title(board) == "settings").await?;
        on.shoot("40-appearance")?;
        on.fill("Text size", "17")?;
        ensure!(on.with(|board, _, _| board.text_size())? == 17.0, "not that very size");
        on.fill("Text size", "900")?;
        ensure!(on.with(|board, _, cx| page(board).unwrap().size.read(cx).text().to_string())? == "72", "more than the largest there is");
        on.fill("Text size", "15")?;
        on.click("Larger text")?;
        ensure!(on.with(|board, _, _| board.config.font_size)? == 16.0, "the button does nothing");
        on.fill("Font", "Courier New")?;
        on.click("Folder colors")?;
        on.click("Theme")?;
        on.click("Light")?;
        saved(on, "the look", |saved| *saved == json!({ "font_size": 16.0, "font_family": "Courier New", "folder_colors": false, "theme": "light" })).await?;
        ensure!(on.with(|board, _, _| board.config.theme == Theme::Light)?, "it is still dark");
        on.click("Theme")?;
        on.press("up")?; // The list can be used with the keyboard as well.
        on.press("escape")?;
        ensure!(on.with(|board, _, _| title(board) == "settings" && board.choosing.is_none())?, "Escape closed more than the list");
        on.click("Theme")?;
        on.click("Theme")?;
        ensure!(on.with(|board, _, _| board.choosing.is_none())?, "a second click did not close the list");
        // Once it is open the arrows stay in the list, and Enter takes the line they are on.
        on.click("Theme")?;
        on.press("up up up up enter")?;
        ensure!(on.with(|board, _, _| board.config.theme == Theme::Dark && !board.config.folder_colors)?, "another choice, or another setting");
        saved(on, "the theme", |saved| saved["theme"] == "dark").await
    });

    check!("what was typed and not entered is saved when the dialog is closed", {
        let all = if WINDOWS { "ctrl+a" } else { "cmd+a" };
        on.click("Font")?;
        on.press(all)?;
        on.type_text("Consolas")?;
        on.press("escape")?;
        ensure!(on.with(|board, _, _| board.dialog.is_none())?, "it is still open");
        saved(on, "the font", |saved| saved["font_family"] == "Consolas").await?;
        on.press(settings)?;
        on.click("Font")?;
        on.press(all)?;
        on.type_text("Courier New")?;
        on.click_at(point(px(4.0), px(4.0)), PLAIN)?;
        saved(on, "the font", |saved| saved["font_family"] == "Courier New").await?;
        on.press(settings)
    });

    check!("the size of the whole window changes, and everything can still be clicked", {
        on.fill("Interface size", "150")?;
        saved(on, "the size", |saved| saved["ui_zoom"] == 1.5).await?;
        on.shoot("41-larger")?;
        on.fill("Interface size", "100")?;
        saved(on, "the size", |saved| saved["ui_zoom"] == 1.0).await
    });

    check!("a command is taken apart as a shell would, and a mistake in it is told", {
        on.click("Terminal")?;
        on.shoot("42-terminal")?;
        on.fill("Editor", r#""my editor"#)?;
        ensure!(on.with(|board, _, _| page(board).unwrap().problem.contains("quote"))?, "nothing was told");
        on.fill("Editor", r#""my editor" --at {line} {file}"#)?;
        ensure!(on.with(|board, _, _| page(board).unwrap().problem.is_empty())?, "it is still told");
        on.click("Follow the shell")?;
        on.fill("Scrollback", "2000")?;
        saved(on, "the terminal's settings", |saved| {
            saved["editor"] == json!(["my editor", "--at", "{line}", "{file}"]) && saved["shell_integration"] == false && saved["scrollback"] == 2000
        })
        .await?;
        on.click("Show the usual ones")?; // The last one is for the editor.
        on.click("zed")?;
        saved(on, "the editor", |saved| saved["editor"] == json!(["zed"])).await
    });

    check!("what a new worktree can start with is a list to edit", {
        on.click("Agents")?;
        on.until_there("Status from Claude Code").await?;
        on.shoot("43-agents")?;
        on.click("Add")?;
        on.type_text("Aider")?;
        on.press("tab")?;
        on.type_text("aider --dark")?;
        on.press("enter")?;
        saved(on, "the new line", |saved| saved["start"][2] == json!({ "name": "Aider", "command": "aider --dark" })).await?;
        let first = on.with(|_, _, _| muxboard_window::ui::drawn::find("Remove"))?[0].center();
        on.click_at(first, PLAIN)?;
        saved(on, "one line less", |saved| saved["start"].as_array().is_some_and(|starts| starts.len() == 2 && starts[0]["name"] == "Codex")).await
    });

    check!("an agent is connected and disconnected with a switch", {
        let settings = on.daemon.as_ref().unwrap().claude.join("settings.json");
        let hooks = || std::fs::read_to_string(&settings).unwrap_or_default().contains("UserPromptSubmit");
        let connected = |board: &Board, on| page(board).is_some_and(|page| page.agents.iter().any(|link| link.agent == "claude" && link.connected == Some(on)));
        for wanted in [true, false] {
            on.click("Status from Claude Code")?;
            on.until("the switch", |board, _| connected(board, wanted)).await?;
            ensure!(hooks() == wanted, "the hooks are not as the switch says");
        }
        ensure!(on.with(|board, _, _| page(board).unwrap().agents.iter().any(|link| link.agent == "codex" && link.connected.is_none()))?, "it offers an agent that is not there");
        Ok(())
    });

    check!("a sound is chosen from a list and heard at once", {
        on.effects()?;
        for sound in [Sound::Rise, Sound::Pop, Sound::System] {
            on.click("Sound")?;
            on.click(&if sound == Sound::System { "System default".to_string() } else { format!("{sound:?}") })?;
            ensure!(on.effects()? == [Effect::Sound(sound)], "{sound:?} was not heard");
            saved(on, "the sound", |saved| saved["notification_sound"] == json!(sound)).await?;
        }
        on.click("Play")?;
        ensure!(on.effects()? == [Effect::Sound(Sound::System)], "the button plays nothing");
        Ok(())
    });

    check!("a key is changed by pressing it, and taken from what had it", {
        on.click("Keys")?;
        on.shoot("44-keys")?;
        let choose = |on: &mut Hidden, name: &str, key: &str| -> Result<()> {
            on.fill("Search the keys", name)?;
            on.click(key)
        };
        choose(on, "find", if WINDOWS { "Find: Ctrl+Shift+F" } else { "Find: ⌘F" })?;
        on.press("ctrl+shift+g")?;
        saved(on, "the new key", |saved| saved["keymap"]["find"] == "ctrl+shift+g").await?;
        choose(on, "new folder", "New folder: None")?;
        on.press("shift+g")?; // Would make it impossible to type.
        ensure!(on.with(|board, _, _| page(board).unwrap().said.starts_with("That needs"))?, "it does not say why not");
        on.press("ctrl+shift+g")?;
        saved(on, "the key", |saved| saved["keymap"] == json!({ "find": null, "new_folder": "ctrl+shift+g" })).await?;
        ensure!(on.with(|board, _, _| page(board).unwrap().said.contains("Find"))?, "it does not say what lost its key");
        on.click("New folder: Ctrl+Shift+G").or_else(|_| on.click("New folder: ⌃⇧G"))?;
        on.press("escape")?;
        ensure!(on.with(|board, _, _| title(board) == "settings")?, "Escape closed the dialog");
        on.press("backspace")?; // Nothing is waiting for a key any more.
        on.fill("Search the keys", "find")?;
        on.click("Reset Find")?;
        saved(on, "the default", |saved| saved["keymap"] == json!({ "new_folder": "ctrl+shift+g" })).await?;
        on.click("Done")?;
        on.press(find)?;
        ensure!(on.with(|board, _, _| board.find.is_some())?, "find is not on its own key");
        on.press("escape")
    });

    check!("two keys changed in quick succession are both saved", {
        on.press(settings)?;
        on.click("Keys")?;
        on.fill("Search the keys", "terminal")?;
        for (key, chord) in [("Close terminal: None", "ctrl+shift+u"), ("Rename terminal: None", "ctrl+shift+y")] {
            on.click(key)?;
            on.press(chord)?;
        }
        saved(on, "both", |saved| saved["keymap"]["close_tab"] == "ctrl+shift+u" && saved["keymap"]["rename_tab"] == "ctrl+shift+y").await?;
        on.press("escape")
    });

    check!("the settings file opens from the dialog, and is made if there is none", {
        std::fs::remove_file(on.daemon.as_ref().unwrap().data.join("config.json"))?;
        on.click("Settings")?;
        on.shoot("45-gear")?;
        on.click("All settings…")?;
        on.effects()?;
        on.click("Open config.json")?;
        on.until_effect("the file to open", |effect| matches!(effect, Effect::OpenPath { path, .. } if path.ends_with("config.json"))).await?;
        ensure!(on.daemon.as_ref().unwrap().saved()["font_size"] == 13.0, "there is no file");
        on.effects()?;
        on.press(if WINDOWS { "ctrl+shift+e" } else { "cmd+shift+e" })?;
        ensure!(matches!(&on.effects()?[..], [Effect::OpenPath { path, line: None }] if path.ends_with("home")), "the folder did not open");
        come_back(on)?;
        on.until("the defaults", |board, _| board.config.keymap.is_empty()).await?;
        ensure!(on.front()? == pane, "another terminal is in front");
        on.runs("typing", "-again").await
    });
    Ok(())
}

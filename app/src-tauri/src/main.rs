// No console window behind the app in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bridge;
mod launch;

use muxboard_core::{config, paths};
use tauri::menu::{Menu, MenuBuilder, MenuItemBuilder, SubmenuBuilder};
use tauri::{AppHandle, Emitter, Manager, Wry};

/// What the front end needs before it can draw: see `Settings` in `app/src/wire.ts`.
#[tauri::command]
fn settings(app: AppHandle) -> serde_json::Value {
    let (config, notice) = config::load(&paths::data_dir());
    serde_json::json!({
        "home": app.path().home_dir().unwrap_or_default(),
        "platform": std::env::consts::OS,
        "keymap": config.keymap,
        "notification_sound": config.notification_sound,
        "notice": notice,
    })
}

/// The macOS menu bar. Tauri's default one is not used because its Quit item ends the app
/// without asking, and its Close Window item takes Cmd+W away from closing a pane.
fn mac_menu(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let quit = MenuItemBuilder::with_id("quit", "Quit muxboard").accelerator("Cmd+Q").build(app)?;
    let main = SubmenuBuilder::new(app, "muxboard")
        .about(None)
        .separator()
        .hide()
        .hide_others()
        .show_all()
        .separator()
        .item(&quit)
        .build()?;
    let edit = SubmenuBuilder::new(app, "Edit").undo().redo().separator().cut().copy().paste().select_all().build()?;
    let window = SubmenuBuilder::new(app, "Window").minimize().fullscreen().build()?;
    MenuBuilder::new(app).items(&[&main, &edit, &window]).build()
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .manage(bridge::Bridge::default())
        .invoke_handler(tauri::generate_handler![bridge::connect, bridge::request, bridge::write, settings])
        .setup(|app| {
            if cfg!(target_os = "macos") {
                app.set_menu(mac_menu(app.handle())?)?;
                app.on_menu_event(|app, event| {
                    if event.id() == "quit" {
                        let _ = app.emit("quit-requested", ());
                    }
                });
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("run the muxboard window");
}

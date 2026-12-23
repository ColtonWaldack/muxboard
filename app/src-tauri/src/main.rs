// No console window behind the app in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bridge;
mod launch;

use muxboard_core::ipc::{self, Client};
use muxboard_core::protocol::PROTOCOL_VERSION;
use muxboard_core::{config, opener, paths};
use std::path::PathBuf;
use tauri::menu::{Menu, MenuBuilder, MenuItemBuilder, SubmenuBuilder};
use tauri::{AppHandle, Emitter, Manager, WebviewWindowBuilder, Wry};

/// What the front end needs before anything else: see `Environment` in `app/src/wire.ts`.
#[tauri::command]
fn environment(app: AppHandle) -> serde_json::Value {
    serde_json::json!({ "home": app.path().home_dir().unwrap_or_default(), "platform": std::env::consts::OS })
}

#[tauri::command(async)]
fn open_path(path: PathBuf, line: Option<u32>) -> Result<(), String> {
    let editor = config::load(&paths::data_dir()).0.editor;
    opener::open_path(&editor, &path, line)
}

#[tauri::command(async)]
fn open_url(url: String) -> Result<(), String> {
    opener::open_url(&url)
}

/// Whether a daemon answers. This starts none.
#[tauri::command(async)]
fn daemon_running() -> bool {
    Client::connect(&paths::data_dir(), "check").is_ok()
}

/// Ends the daemon, whatever version it is.
#[tauri::command(async)]
fn stop_daemon() -> Result<(), String> {
    ipc::stop(&paths::data_dir(), PROTOCOL_VERSION).map(drop).map_err(|err| err.to_string())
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
        .invoke_handler(tauri::generate_handler![
            bridge::connect,
            bridge::request,
            bridge::write,
            environment,
            open_path,
            open_url,
            daemon_running,
            stop_daemon
        ])
        .setup(|app| {
            // The window is in tauri.conf.json, but reading the clipboard can only be allowed
            // here. Without it a right click could not paste on Windows.
            let window = &app.config().app.windows[0];
            WebviewWindowBuilder::from_config(app.handle(), window)?.enable_clipboard_access().build()?;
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

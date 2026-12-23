// No console window behind the app in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bridge;
mod launch;

fn main() {
    tauri::Builder::default()
        .manage(bridge::Bridge::default())
        .invoke_handler(tauri::generate_handler![bridge::connect, bridge::request, bridge::write])
        .run(tauri::generate_context!())
        .expect("run the muxboard window");
}

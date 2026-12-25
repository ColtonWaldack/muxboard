//! Uses the real window without ever showing it: draws it, presses its keys and buttons, and types
//! into real shells through a real background process. It leaves pictures behind.
//!
//!     cargo build -p muxboard
//!     cargo test -p muxboard-window --test hidden
//!     cargo test -p muxboard-window --test hidden -- panes      one part: pictures, panes, terminal,
//!                                                               settings or repos
//!
//! Several parts can run at the same time, each on its own. The pictures go to `MB_SHOTS`, or to
//! the system's folder for temporary files. The window system wants the main thread, so this is a
//! program of its own instead of a list of tests.

mod demo;
mod hidden;
mod panes;
mod pictures;
mod repos;
mod settings;
mod speed;
mod terminal;

use anyhow::Result;
use gpui::*;
use hidden::{Daemon, Hidden};
use std::path::{Path, PathBuf};

const PARTS: [&str; 5] = ["pictures", "panes", "terminal", "settings", "repos"];
/// These only run when they are named: see what they are for in their files.
const OTHERS: [&str; 2] = ["speed", "demo"];

fn main() {
    let shots = std::env::var_os("MB_SHOTS").map_or_else(|| std::env::temp_dir().join("muxboard-window"), PathBuf::from);
    std::fs::create_dir_all(&shots).expect("create the folder for pictures");
    let named: Vec<String> = std::env::args().skip(1).filter(|name| !name.starts_with('-')).collect();
    let parts: Vec<&str> = match named.is_empty() {
        true => PARTS.to_vec(),
        false => PARTS.into_iter().chain(OTHERS).filter(|part| named.iter().any(|name| name == part)).collect(),
    };
    assert!(!parts.is_empty(), "there is no such part: {named:?}");
    gpui_platform::application().with_quit_mode(QuitMode::Explicit).with_assets(muxboard_window::ui::Icons).run(move |cx| {
        cx.spawn(async move |cx| {
            let mut failed = false;
            for part in parts {
                match run(part, &shots, cx).await {
                    Ok(()) => println!("PASSED  {part}\n"),
                    Err(why) => {
                        failed = true;
                        println!("FAILED  {part}: {why:?}\n");
                    }
                }
            }
            // Here, as an app on a Mac ends when it quits, and says that all went well.
            std::process::exit(i32::from(failed));
        })
        .detach();
    });
    panic!("it did not run to its end");
}

async fn run(part: &str, shots: &Path, cx: &mut AsyncApp) -> Result<()> {
    if part == "demo" {
        return demo::run(shots, cx).await;
    }
    if part != "speed" {
        muxboard_window::ui::drawn::watch(); // Taking note of names takes time.
    }
    if part == "pictures" {
        let mut hidden = Hidden::open("/home/me", shots, cx).await?;
        pictures::run(&mut hidden).await?;
        return close(hidden);
    }
    let daemon = Daemon::start(part)?;
    let mut hidden = Hidden::open(&daemon.root.join("home").to_string_lossy(), shots, cx).await?;
    hidden.daemon = Some(daemon);
    hidden.connect().await?;
    match part {
        "panes" => panes::run(&mut hidden).await,
        "terminal" => terminal::run(&mut hidden).await,
        "settings" => settings::run(&mut hidden).await,
        "speed" => speed::run(&mut hidden).await,
        _ => repos::run(&mut hidden).await,
    }?;
    close(hidden)
}

fn close(mut hidden: Hidden) -> Result<()> {
    hidden.with(|_, window, _| window.remove_window())
}

/// Runs a check and says how it went.
#[macro_export]
macro_rules! check {
    ($what:literal, $body:expr) => {{
        let started = std::time::Instant::now();
        let done: anyhow::Result<_> = async { $body }.await;
        let done = anyhow::Context::context(done, $what)?;
        println!("ok  {:>5.1}s  {}", started.elapsed().as_secs_f32(), $what);
        done
    }};
}

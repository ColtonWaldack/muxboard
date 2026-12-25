//! muxboard's window. It draws on the graphics card with GPUI, Metal on a Mac and DirectX on
//! Windows, and has no web view.

pub mod actions;
pub mod alerts;
pub mod board;
pub mod dialogs;
pub mod field;
pub mod find;
pub mod link;
pub mod look;
pub mod memo;
pub mod palette;
pub mod pane;
pub mod panel;
pub mod pointer;
pub mod settings;
mod sound;
mod stage;
pub mod ui;
pub mod worktrees;

use board::{Board, MAC};
use gpui::{prelude::*, *};
use muxboard_core::model::Id;
use muxboard_core::paths;

/// What the window calls itself when it connects to the background process.
pub const CLIENT: &str = "app";

actions!(muxboard, [Quit, Hide, HideOthers, ShowAll, Minimize, FullScreen, About]);

pub fn run() {
    gpui_platform::application().with_assets(ui::Icons).run(|cx| {
        cx.set_app_identity("dev.muxboard.desktop", "muxboard");
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = Bounds::centered(None, size(px(1240.0), px(800.0)), cx);
        let opened = cx.open_window(options(bounds, true), |window, cx| {
            let home = std::env::home_dir().unwrap_or_default().to_string_lossy().into_owned();
            cx.new(|cx| {
                let mut board = Board::new(home, window, cx);
                board.start(paths::data_dir(), CLIENT, window, cx);
                board
            })
        });
        cx.spawn(async move |cx| {
            let Ok(window) = opened.await else {
                return cx.update(|cx| cx.quit());
            };
            let _ = window.update(cx, |_, window, cx| {
                let board = cx.weak_entity();
                window.on_window_should_close(cx, move |window, cx| {
                    board.update(cx, |board, cx| board.may_close(window, cx)).unwrap_or(true)
                });
            });
            cx.update(|cx| follow(window, cx));
        })
        .detach();
        cx.activate(true);
    });
}

/// What comes to the window from the system: the menu bar of a Mac, and clicks on notifications.
fn follow(window: WindowHandle<Board>, cx: &mut App) {
    cx.on_system_notification_response(move |response, cx| {
        let _ = window.update(cx, |board, window, cx| {
            window.activate_window();
            if let Ok(pane) = response.tag.parse::<Id>() {
                board.focus_pane(pane, window, cx);
            }
        });
        cx.activate(true);
    });
    if !MAC {
        return;
    }
    // Quitting asks first, as closing the window does.
    cx.on_action(move |_: &Quit, cx| {
        let _ = window.update(cx, |board, window, cx| {
            if board.may_close(window, cx) {
                window.remove_window();
            }
        });
    });
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(move |_: &Minimize, cx| drop(window.update(cx, |_, window, _| window.minimize_window())));
    cx.on_action(move |_: &FullScreen, cx| drop(window.update(cx, |_, window, _| window.toggle_fullscreen())));
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(move |_: &About, cx| drop(window.update(cx, |board, _, cx| board.tell(format!("muxboard {}", env!("CARGO_PKG_VERSION")), cx))));
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("alt-cmd-h", HideOthers, None),
        KeyBinding::new("cmd-m", Minimize, None),
        KeyBinding::new("ctrl-cmd-f", FullScreen, None),
    ]);
    cx.set_menus([
        Menu::new("muxboard").items([
            MenuItem::action("About muxboard", About),
            MenuItem::separator(),
            MenuItem::action("Hide muxboard", Hide),
            MenuItem::action("Hide Others", HideOthers),
            MenuItem::action("Show All", ShowAll),
            MenuItem::separator(),
            MenuItem::action("Quit muxboard", Quit),
        ]),
        Menu::new("Window").items([MenuItem::action("Minimize", Minimize), MenuItem::action("Full Screen", FullScreen)]),
    ]);
}

/// How the window is opened. Tests open it without showing it.
pub fn options(bounds: Bounds<Pixels>, show: bool) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(640.0), px(400.0))),
        titlebar: Some(TitlebarOptions {
            title: Some("muxboard".into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(20.0), px(20.0))),
        }),
        show,
        focus: show,
        ..Default::default()
    }
}

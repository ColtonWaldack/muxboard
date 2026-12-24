//! The native window. It draws on the graphics card with GPUI, Metal on a Mac and DirectX on
//! Windows, and has no web view.

pub mod board;
pub mod link;
pub mod look;
pub mod pane;
pub mod panel;

use board::Board;
use gpui::{prelude::*, *};
use link::Link;
use muxboard_core::paths;

pub fn run() {
    gpui_platform::application().with_assets(panel::Icons).run(|cx| {
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = Bounds::centered(None, size(px(1240.0), px(800.0)), cx);
        cx.open_window(options(bounds, true), |window, cx| {
            let home = std::env::home_dir().unwrap_or_default().to_string_lossy().into_owned();
            cx.new(|cx| {
                let mut board = Board::new(home, window, cx);
                match Link::open(&paths::data_dir()) {
                    Ok((link, inbox)) => board.connect(link, inbox, window, cx),
                    Err(why) => board.notice = Some(why.to_string()),
                }
                board
            })
        })
        .detach();
        cx.activate(true);
    });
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

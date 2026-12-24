//! What reaches beyond the window: sounds, notifications, the clipboard, and files and addresses
//! that are opened in other programs.

use crate::board::Board;
use crate::sound;
use gpui::*;
use muxboard_core::config::Sound;
use muxboard_core::model::Id;
use muxboard_core::{opener, status};
use std::collections::HashSet;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    Sound(Sound),
    Notify { pane: Id, title: String, body: String },
    Copy(String),
    OpenPath { path: PathBuf, line: Option<u32> },
    OpenUrl(String),
}

#[derive(Default)]
pub struct Alerts {
    /// Needs already announced on the desktop, and those already heard.
    told: HashSet<(Id, u64)>,
    heard: HashSet<(Id, u64)>,
    /// In tests, what would have happened. Nothing then leaves the window.
    pub log: Option<Vec<Effect>>,
}

impl Board {
    pub(crate) fn effect(&mut self, effect: Effect, cx: &mut Context<Self>) {
        if let Some(log) = &mut self.alerts.log {
            return log.push(effect);
        }
        match effect {
            Effect::Sound(sound) => sound::play(sound),
            Effect::Notify { pane, title, body } => cx.show_system_notification(SystemNotification {
                tag: pane.to_string().into(),
                title: title.into(),
                body: body.into(),
                actions: vec![],
            }),
            Effect::Copy(text) => cx.write_to_clipboard(ClipboardItem::new_string(text)),
            Effect::OpenPath { path, line } => {
                let editor = self.config.editor.clone();
                self.open_elsewhere(move || opener::open_path(&editor, &path, line), cx);
            }
            Effect::OpenUrl(address) => self.open_elsewhere(move || opener::open_url(&address), cx),
        }
    }

    /// Starting another program can take a moment, which the window does not wait for.
    fn open_elsewhere(&self, open: impl FnOnce() -> Result<(), String> + Send + 'static, cx: &mut Context<Self>) {
        let opened = cx.background_executor().spawn(async move { open() });
        cx.spawn(async move |board, cx| {
            if let Err(why) = opened.await {
                let _ = board.update(cx, |board, cx| board.tell(why, cx));
            }
        })
        .detach();
    }

    /// Says that panes have come to need the user: with a sound also while the window is in use, as
    /// a tab out of sight can need them, and on the desktop only while it is not.
    pub(crate) fn announce(&mut self, window: &Window, cx: &mut Context<Self>) {
        let (time, chosen) = (self.time(), self.config.notification_sound);
        let away = !self.is_in_use(window);
        // The one in front of the user speaks for itself.
        let seen = |pane: Id, front: Option<Id>| !away && front == Some(pane);
        let heard = status::news(&self.model, &mut self.alerts.heard, time);
        let calls = heard.iter().any(|news| !seen(news.pane, self.front));
        if calls && chosen != Sound::None && (away || chosen != Sound::System) {
            self.effect(Effect::Sound(chosen), cx);
        }
        if away {
            for news in status::news(&self.model, &mut self.alerts.told, time) {
                self.effect(Effect::Notify { pane: news.pane, title: news.title, body: news.body }, cx);
            }
        }
    }
}

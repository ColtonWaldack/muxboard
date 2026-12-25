//! The settings. Every change is saved and applied at once.

use crate::alerts::Effect;
use crate::board::{Board, MAC};
use crate::dialogs::Dialog;
use crate::field::{Field, FieldEvent};
use crate::sound;
use crate::ui::{button, control, key_cap, px, sign, switch, Named};
use gpui::{prelude::*, *};
use muxboard_core::args;
use muxboard_core::config::{Config, Sound, Start, Theme};
use muxboard_core::keymap::{rebind, Action, Chord, ACTIONS};
use muxboard_core::protocol::Request;
use muxboard_core::search::search;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::path::PathBuf;

const PAGES: [&str; 4] = ["Appearance", "Terminal", "Agents", "Keys"];
const THEMES: [(&str, Theme); 3] = [("Dark", Theme::Dark), ("Light", Theme::Light), ("Same as the system", Theme::System)];
const EDITORS: &[&str] = &["code", "cursor", "windsurf", "zed", "subl"];
const SHELLS: &[&str] = if cfg!(windows) {
    &["pwsh.exe -NoLogo", "powershell.exe -NoLogo", "cmd.exe", "wsl.exe"]
} else {
    &["/bin/zsh", "/bin/bash"]
};
const HOW_KEYS: &str = "Click a key to change it. Then press the new one, Backspace for none, or Escape to keep it.";

/// An agent that can tell muxboard what it is doing.
#[derive(Deserialize, Clone, Debug)]
pub struct AgentLink {
    pub agent: String,
    /// Whether it does. None if it cannot be asked to, for the reason in `note`.
    pub connected: Option<bool>,
    pub note: Option<String>,
}

/// What a field of the settings is for.
#[derive(Clone, Copy, PartialEq, Debug)]
enum For {
    Size,
    Zoom,
    Scrollback,
    Font,
    Shell,
    Editor,
    Filter,
    /// The name or the command of what a new worktree can start with, by the number of its line.
    Start(usize),
}

pub struct SettingsPage {
    pub page: usize,
    pub(crate) focus: FocusHandle,
    pub size: Entity<Field>,
    pub zoom: Entity<Field>,
    pub scrollback: Entity<Field>,
    pub font: Entity<Field>,
    pub shell: Entity<Field>,
    pub editor: Entity<Field>,
    pub filter: Entity<Field>,
    /// Name, command and a number of its own for each line.
    pub starts: Vec<(Entity<Field>, Entity<Field>, usize)>,
    next_start: usize,
    pub agents: Vec<AgentLink>,
    /// The agent whose switch was just used.
    pub connecting: Option<String>,
    pub problem: String,
    /// The action that is waiting for its new key.
    pub listening: Option<Action>,
    pub said: String,
    scroll: ScrollHandle,
    typed: Vec<Subscription>,
}

fn percent(zoom: f32) -> i64 {
    (zoom * 100.0).round() as i64
}

fn plain(number: f32) -> String {
    format!("{}", (number * 10.0).round() / 10.0)
}

impl Board {
    // ---------- reading and changing them ----------

    /// Takes in what was changed in the settings file. That happens in an editor, so coming back
    /// to the window is soon enough.
    pub(crate) fn read_settings(&mut self) {
        if !self.covered() {
            self.request(Request::Settings, |board, answer, window, cx| board.take_settings(answer, window, cx));
        }
    }

    pub(crate) fn take_settings(&mut self, answer: Result<Value, String>, window: &mut Window, cx: &mut Context<Self>) {
        let answer = match answer {
            Ok(answer) => answer,
            Err(why) => return self.tell(why, cx),
        };
        let known = self.keys.problems.first().cloned();
        if self.changing == 0 {
            match serde_json::from_value::<Config>(answer["config"].clone()) {
                Ok(config) if config != self.config => self.apply(config, window, cx),
                Ok(_) => {}
                Err(why) => return self.tell(why.to_string(), cx),
            }
        }
        let mistake = answer["mistake"].as_str().map(String::from);
        if mistake.is_some() && mistake != self.mistake {
            self.tell(mistake.clone().unwrap_or_default(), cx);
        } else if let Some(problem) = self.keys.problems.first().filter(|problem| known.as_ref() != Some(problem)) {
            self.tell(problem.clone(), cx);
        }
        self.mistake = mistake;
    }

    pub fn change_setting(&mut self, name: &str, value: Value, window: &mut Window, cx: &mut Context<Self>) {
        if self.link.is_none() {
            return;
        }
        let changes: Map<String, Value> = [(name.to_string(), value)].into_iter().collect();
        // Shown at once. The next change then builds on this one and not on what was before it.
        if let Ok(Value::Object(mut all)) = serde_json::to_value(&self.config) {
            all.extend(changes.clone());
            if let Ok(config) = serde_json::from_value::<Config>(Value::Object(all)) {
                self.apply(config.within_limits(), window, cx);
            }
        }
        if name == "font_size" {
            self.remember(|memo| memo.zoom = 0); // The size that was asked for, and not some steps from it.
        }
        self.changing += 1;
        self.request(Request::ChangeSettings { changes }, |board, answer, window, cx| {
            board.changing = board.changing.saturating_sub(1);
            match answer {
                Ok(answer) => board.take_settings(Ok(answer), window, cx),
                Err(why) => {
                    board.settings_problem(why, cx);
                    board.request(Request::Settings, |board, answer, window, cx| board.take_settings(answer, window, cx));
                }
            }
            board.fill_fields(false, window, cx);
        });
        if let Some(Dialog::Settings(page)) = &mut self.dialog {
            page.problem.clear();
        }
    }

    fn settings_problem(&mut self, why: String, cx: &mut Context<Self>) {
        match &mut self.dialog {
            Some(Dialog::Settings(page)) => page.problem = why,
            _ => self.tell(why, cx),
        }
        cx.notify();
    }

    // ---------- opening them ----------

    pub fn show_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut typed = vec![];
        let mut field = |what: For, label: &'static str, placeholder: &'static str, window: &mut Window, cx: &mut Context<Self>| {
            let field = cx.new(|cx| Field::new(label, "", window, cx).placeholder(placeholder));
            typed.push(self.follow_field(&field, what, window, cx));
            field
        };
        let page = SettingsPage {
            page: 0,
            focus: cx.focus_handle(),
            size: field(For::Size, "Text size", "", window, cx),
            zoom: field(For::Zoom, "Interface size", "", window, cx),
            scrollback: field(For::Scrollback, "Scrollback", "", window, cx),
            font: field(For::Font, "Font", "System monospaced font", window, cx),
            shell: field(For::Shell, "Shell", "System default", window, cx),
            editor: field(For::Editor, "Editor", "VS Code, or a plain text editor", window, cx),
            filter: field(For::Filter, "Search the keys", "Search", window, cx),
            starts: vec![],
            next_start: 0,
            agents: vec![],
            connecting: None,
            problem: self.mistake.clone().unwrap_or_default(),
            listening: None,
            said: HOW_KEYS.to_string(),
            scroll: ScrollHandle::new(),
            typed,
        };
        self.show(Dialog::Settings(Box::new(page)), window, cx);
        for start in self.config.start.clone() {
            self.add_start(&start, window, cx);
        }
        self.fill_fields(true, window, cx);
        self.request(Request::Settings, |board, answer, window, cx| {
            board.take_settings(answer, window, cx);
            board.fill_fields(false, window, cx);
        });
        self.request(Request::Agents, |board, answer, _, cx| board.take_agents(answer, cx));
    }

    fn follow_field(&self, field: &Entity<Field>, what: For, window: &mut Window, cx: &mut Context<Self>) -> Subscription {
        cx.subscribe_in(field, window, move |board, field, event, window, cx| {
            let text = field.read(cx).text().trim().to_string();
            match (what, event) {
                (For::Filter, FieldEvent::Changed) => cx.notify(),
                (For::Filter, _) | (_, FieldEvent::Changed) => {}
                _ => board.save_field(what, &text, window, cx),
            }
        })
    }

    /// Saves what was typed and not entered, for when the page is about to close.
    pub(crate) fn save_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Dialog::Settings(page)) = &self.dialog else { return };
        let fields = [(For::Size, &page.size), (For::Zoom, &page.zoom), (For::Scrollback, &page.scrollback), (For::Font, &page.font), (For::Shell, &page.shell), (For::Editor, &page.editor)];
        let typed = fields.into_iter().find(|(_, field)| field.read(cx).focus.is_focused(window)).map(|(what, field)| (what, field.read(cx).text().trim().to_string()));
        match typed {
            Some((what, text)) => self.save_field(what, &text, window, cx),
            None => self.save_starts(window, cx),
        }
    }

    /// Shows in every field what is saved. `all` includes the one that is being typed into.
    fn fill_fields(&mut self, all: bool, window: &Window, cx: &mut Context<Self>) {
        let config = &self.config;
        let Some(Dialog::Settings(page)) = &self.dialog else { return };
        for (field, text) in [
            (&page.size, plain(config.font_size)),
            (&page.zoom, percent(config.ui_zoom).to_string()),
            (&page.scrollback, config.scrollback.to_string()),
            (&page.font, config.font_family.clone()),
            (&page.shell, args::join(&config.shell)),
            (&page.editor, args::join(&config.editor)),
        ] {
            if all || !field.read(cx).focus.is_focused(window) {
                field.update(cx, |field, cx| field.set_text(&text, cx));
            }
        }
        cx.notify();
    }

    fn save_field(&mut self, what: For, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let config = &self.config;
        let number = text.replace(',', ".").parse::<f32>().ok().filter(|number| number.is_finite());
        let change = match what {
            For::Size => number.map(|size| size.clamp(6.0, 72.0)).filter(|size| plain(*size) != plain(config.font_size)).map(|size| ("font_size", json!(size))),
            For::Zoom => number.map(|zoom| zoom.clamp(50.0, 300.0)).filter(|zoom| zoom.round() as i64 != percent(config.ui_zoom)).map(|zoom| ("ui_zoom", json!(zoom / 100.0))),
            For::Scrollback => number.map(|lines| lines.clamp(0.0, 100_000.0) as u32).filter(|lines| *lines != config.scrollback).map(|lines| ("scrollback", json!(lines))),
            For::Font => (text != config.font_family).then(|| ("font_family", json!(text))),
            For::Shell | For::Editor => {
                let (name, saved) = if what == For::Shell { ("shell", &config.shell) } else { ("editor", &config.editor) };
                let Some(wanted) = args::split(text) else {
                    return self.settings_problem("A quote in this command is not closed.".to_string(), cx);
                };
                (wanted != *saved).then(|| (name, json!(wanted)))
            }
            For::Start(_) => return self.save_starts(window, cx),
            For::Filter => return,
        };
        if let Some((name, value)) = change {
            self.change_setting(name, value, window, cx);
        }
        self.fill_fields(true, window, cx);
    }

    fn step_setting(&mut self, what: For, by: f32, window: &mut Window, cx: &mut Context<Self>) {
        let now = match what {
            For::Size => self.config.font_size,
            For::Zoom => percent(self.config.ui_zoom) as f32,
            _ => self.config.scrollback as f32,
        };
        self.save_field(what, &(now + by).to_string(), window, cx);
    }

    // ---------- what a new worktree can start with ----------

    fn add_start(&mut self, start: &Start, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Dialog::Settings(page)) = &self.dialog else { return };
        let number = page.next_start;
        let made = [("Name", &start.name), ("Command", &start.command)].map(|(label, text)| cx.new(|cx| Field::new(label, text, window, cx).placeholder(label)));
        let typed = made.each_ref().map(|field| self.follow_field(field, For::Start(number), window, cx));
        let Some(Dialog::Settings(page)) = &mut self.dialog else { return };
        let [name, command] = made;
        if start.name.is_empty() {
            name.update(cx, |field, cx| field.take_focus(window, cx));
        }
        page.starts.push((name, command, number));
        page.next_start += 1;
        page.typed.extend(typed);
        cx.notify();
    }

    /// A line that is not complete yet stays on screen, but is not saved.
    fn save_starts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Dialog::Settings(page)) = &self.dialog else { return };
        let read = |field: &Entity<Field>| field.read(cx).text().trim().to_string();
        let starts = page.starts.iter().map(|(name, command, _)| Start { name: read(name), command: read(command) });
        let starts: Vec<Start> = starts.filter(|start| !start.name.is_empty() && !start.command.is_empty()).collect();
        if starts != self.config.start {
            self.change_setting("start", json!(starts), window, cx);
        }
    }

    // ---------- agents and sounds ----------

    fn take_agents(&mut self, answer: Result<Value, String>, cx: &mut Context<Self>) {
        let Some(Dialog::Settings(page)) = &mut self.dialog else { return };
        page.connecting = None;
        match answer.and_then(|agents| serde_json::from_value(agents).map_err(|why| why.to_string())) {
            Ok(agents) => page.agents = agents,
            Err(why) => page.problem = why,
        }
        cx.notify();
    }

    pub fn connect_agent(&mut self, agent: String, on: bool, cx: &mut Context<Self>) {
        let Some(Dialog::Settings(page)) = &mut self.dialog else { return };
        if page.connecting.is_some() {
            return;
        }
        page.problem.clear();
        page.connecting = Some(agent.clone());
        self.request(Request::ConnectAgent { agent, on }, |board, answer, _, cx| board.take_agents(answer, cx));
        cx.notify();
    }

    // ---------- keys ----------

    /// Takes a key press as the new key of the action that waits for one.
    pub(crate) fn new_key(&mut self, stroke: &Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Dialog::Settings(page)) = &mut self.dialog else { return };
        let Some(action) = page.listening else { return };
        let held = stroke.modifiers;
        let bare = !held.control && !held.alt && !held.platform;
        let Some(chord) = Chord::pressed(&stroke.key, held.control, held.alt, held.shift, held.platform) else { return };
        match stroke.key.as_str() {
            "escape" if bare => page.listening = None,
            "backspace" | "delete" if bare => self.set_key(action, None, window, cx),
            _ if chord.can_be_bound() => self.set_key(action, Some(chord), window, cx),
            _ => page.said = format!("That needs {} with it, or a function key.", if MAC { "⌘, ⌃ or ⌥" } else { "Ctrl or Alt" }),
        }
    }

    fn set_key(&mut self, action: Action, chord: Option<Chord>, window: &mut Window, cx: &mut Context<Self>) {
        let (keymap, taken) = rebind(MAC, &self.config.keymap, action, chord);
        if let Some(Dialog::Settings(page)) = &mut self.dialog {
            page.listening = None;
            page.said = match taken {
                Some(taken) => format!("“{}” had this key and has none now.", taken.about().title),
                None => HOW_KEYS.to_string(),
            };
        }
        self.change_setting("keymap", json!(keymap), window, cx);
    }

    fn open_settings_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_dialog(window, cx);
        self.request(Request::SettingsFile, |board, answer, _, cx| match answer {
            Ok(file) => {
                let path = PathBuf::from(file["path"].as_str().unwrap_or_default());
                board.effect(Effect::OpenPath { path, line: None }, cx);
            }
            Err(why) => board.tell(why, cx),
        });
    }

    // ---------- drawing ----------

    fn setting(&self, label: &'static str, help: impl Into<SharedString>, set: impl IntoElement) -> Div {
        let look = &self.look;
        div()
            .flex_none()
            .py(px(10.0))
            .flex()
            .items_center()
            .gap(px(20.0))
            .border_b_1()
            .border_color(look.line)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().font_weight(FontWeight::MEDIUM).child(label))
                    .child(div().text_size(px(12.0)).line_height(px(17.0)).text_color(look.soft_text).child(help.into())),
            )
            .child(div().flex_none().w(px(230.0)).flex().items_center().justify_end().gap(px(6.0)).child(set))
    }

    fn number(&self, field: &Entity<Field>, what: For, step: f32, name: &'static str, cx: &mut Context<Self>) -> impl IntoElement {
        let look = &self.look;
        let change = |sign: &'static str, by: f32, does: &'static str, cx: &mut Context<Self>| {
            button((name, usize::from(by > 0.0)), sign, false, look)
                .named(format!("{does} {name}"))
                .w(px(30.0))
                .px(Pixels::ZERO)
                .on_click(cx.listener(move |board, _, window, cx| board.step_setting(what, by, window, cx)))
        };
        div()
            .flex()
            .gap(px(4.0))
            .child(change("−", -step, "Smaller", cx))
            .child(div().w(px(74.0)).child(field.clone()))
            .child(change("+", step, "Larger", cx))
    }

    /// A field for a command, with a list of the usual ones.
    fn command(&self, field: &Entity<Field>, id: &'static str, known: &'static [&'static str], cx: &mut Context<Self>) -> impl IntoElement {
        let look = &self.look;
        let open = self.choosing == Some(id);
        let list = known.iter().map(|known| SharedString::from(*known)).collect();
        let list = self.choices(id, list, None, cx, move |board, at, window, cx| {
            board.change_setting(id, json!(args::split(known[at])), window, cx);
            board.fill_fields(true, window, cx);
        });
        div()
            .w_full()
            .flex()
            .flex_col()
            .child(
                div().flex().items_center().gap(px(4.0)).child(field.clone()).child(
                    sign(id, "caret", "Show the usual ones", look).on_click(cx.listener(move |board, _, window, cx| if open { board.close_choices(window, cx) } else { board.open_choices(id, window, cx) })),
                ),
            )
            .children(list)
    }

    pub(crate) fn draw_settings(&self, page: &SettingsPage, _: &Window, cx: &mut Context<Self>) -> AnyElement {
        let look = &self.look;
        let tabs = PAGES.iter().enumerate().map(|(at, name)| {
            let on = at == page.page;
            let hover = look.hover;
            control(("page", at), Role::Tab, look)
                .named(*name)
                .aria_selected(on)
                .h(px(30.0))
                .px(px(9.0))
                .rounded(px(8.0))
                .flex()
                .items_center()
                .map(|tab| if on { tab.bg(look.selected).font_weight(FontWeight::MEDIUM) } else { tab.text_color(look.soft_text).hover(move |style| style.bg(hover)) })
                .on_click(cx.listener(move |board, _, window, cx| {
                    board.close_choices(window, cx);
                    if let Some(Dialog::Settings(page)) = &mut board.dialog {
                        (page.page, page.listening) = (at, None);
                        page.scroll.set_offset(Point::default());
                    }
                    cx.notify();
                }))
                .child(*name)
        });
        let tabs: Vec<_> = tabs.collect();
        let content = match page.page {
            0 => self.appearance(page, cx),
            1 => self.terminal_settings(page, cx),
            2 => self.agent_settings(page, cx),
            _ => self.key_settings(page, cx),
        };
        let done = button("done", "Done", true, look).on_click(cx.listener(|board, _, window, cx| board.close_dialog(window, cx)));
        self.dialog_frame(740.0)
            .p(Pixels::ZERO)
            .h(px(540.0))
            .flex_row()
            .overflow_hidden()
            .track_focus(&page.focus)
            .child(
                div()
                    .flex_none()
                    .w(px(170.0))
                    .p(px(12.0))
                    .bg(look.panel)
                    .border_r_1()
                    .border_color(look.line)
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(div().px(px(9.0)).pt(px(6.0)).pb(px(10.0)).child(self.dialog_title("Settings")))
                    .children(tabs)
                    .child(div().flex_1())
                    .child(
                        control("open-file", Role::Button, look)
                            .named("Open config.json")
                            .h(px(28.0))
                            .px(px(9.0))
                            .rounded(px(8.0))
                            .flex()
                            .items_center()
                            .text_size(px(12.0))
                            .text_color(look.soft_text)
                            .hover({
                                let hover = look.hover;
                                move |style| style.bg(hover)
                            })
                            .on_click(cx.listener(|board, _, window, cx| board.open_settings_file(window, cx)))
                            .child("Open config.json"),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("settings-page")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&page.scroll)
                            .px(px(22.0))
                            .py(px(12.0))
                            .flex()
                            .flex_col()
                            .children(content),
                    )
                    .child(
                        div()
                            .flex_none()
                            .px(px(22.0))
                            .py(px(12.0))
                            .border_t_1()
                            .border_color(look.line)
                            .flex()
                            .items_center()
                            .gap(px(12.0))
                            .child(div().id("settings-problem").role(Role::Alert).flex_1().min_w_0().text_size(px(12.0)).child(page.problem.clone()))
                            .child(done),
                    ),
            )
            .into_any_element()
    }

    fn appearance(&self, page: &SettingsPage, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let config = &self.config;
        let colored = config.folder_colors;
        let theme = self.choice_of(
            "theme", "Theme", THEMES.iter().map(|(name, _)| (*name).into()).collect(), THEMES.iter().position(|(_, theme)| *theme == config.theme), cx,
            |board, at, window, cx| board.change_setting("theme", json!(THEMES[at].1), window, cx),
        );
        let colors = switch("folder-colors", "Folder colors", colored, &self.look)
            .on_click(cx.listener(move |board, _, window, cx| board.change_setting("folder_colors", json!(!colored), window, cx)));
        vec![
            self.setting("Theme", "The colors of the window and its terminals.", theme).into_any_element(),
            self.setting("Folder colors", "Shows each folder in the sidebar in its own color.", colors).into_any_element(),
            self.setting("Text size", "In terminals, in pixels.", self.number(&page.size, For::Size, 1.0, "text", cx)).into_any_element(),
            self.setting("Font", "The name of a font on this computer.", page.font.clone()).into_any_element(),
            self.setting("Interface size", "Of the whole window, in percent.", self.number(&page.zoom, For::Zoom, 10.0, "interface", cx)).into_any_element(),
        ]
    }

    fn terminal_settings(&self, page: &SettingsPage, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let follows = self.config.shell_integration;
        let follow = switch("shell_integration", "Follow the shell", follows, &self.look)
            .on_click(cx.listener(move |board, _, window, cx| board.change_setting("shell_integration", json!(!follows), window, cx)));
        vec![
            self.setting("Shell", "For new terminals. Put quotes around a path with spaces.", self.command(&page.shell, "shell", SHELLS, cx)).into_any_element(),
            self.setting("Follow the shell", "Lets it report its folder and the command in progress. For new terminals.", follow).into_any_element(),
            self.setting("Scrollback", "How many lines each terminal keeps.", self.number(&page.scrollback, For::Scrollback, 1000.0, "scrollback", cx)).into_any_element(),
            self.setting("Editor", "Opens the files you click. {file} and {line} say where they go, if it needs that.", self.command(&page.editor, "editor", EDITORS, cx))
                .into_any_element(),
        ]
    }

    fn agent_settings(&self, page: &SettingsPage, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = &self.look;
        let mut lines: Vec<AnyElement> = page
            .agents
            .iter()
            .enumerate()
            .map(|(at, link)| {
                let (label, help) = match link.agent.as_str() {
                    "claude" => ("Status from Claude Code", "Adds hooks to Claude Code's own settings. It uses them from its next session on."),
                    "codex" => ("Status from Codex", "Adds hooks to Codex. It asks you to approve them first: enter /hooks in it."),
                    _ => ("Status from another agent", ""),
                };
                let on = link.connected == Some(true);
                let (agent, usable) = (link.agent.clone(), link.connected.is_some() && page.connecting.is_none());
                let set = switch(("agent", at), label, on, look).when(!usable, |switch| switch.opacity(0.5)).when(usable, |switch| {
                    switch.on_click(cx.listener(move |board, _, _, cx| board.connect_agent(agent.clone(), !on, cx)))
                });
                self.setting(label, link.note.clone().unwrap_or_else(|| help.to_string()), set).into_any_element()
            })
            .collect();

        let sounds: Vec<Sound> = [Sound::None, Sound::System].into_iter().chain(sound::OWN).collect();
        let chosen = self.config.notification_sound;
        let names = sounds.iter().map(|sound| match sound {
            Sound::System => "System default".into(),
            sound => SharedString::from(format!("{sound:?}")),
        });
        let sound = self.choice_of("sound", "Sound", names.collect(), sounds.iter().position(|sound| *sound == chosen), cx, move |board, at, window, cx| {
            board.change_setting("notification_sound", json!(sounds[at]), window, cx);
            board.effect(Effect::Sound(sounds[at]), cx);
        });
        let again = button("play", "Play", false, look)
            .when(chosen == Sound::None, |play| play.opacity(0.5))
            .on_click(cx.listener(move |board, _, _, cx| board.effect(Effect::Sound(chosen), cx)));
        let help = "Plays when an agent in another pane needs you. The system default plays only while you use another app.";
        lines.push(self.setting("Sound", help, div().w_full().flex().items_center().gap(px(6.0)).child(sound).child(again)).into_any_element());

        lines.push(div().flex_none().pt(px(16.0)).pb(px(8.0)).font_weight(FontWeight::MEDIUM).child("New worktrees can start with").into_any_element());
        for (name, command, number) in &page.starts {
            let number = *number;
            let remove = sign(("remove-start", number), "x", "Remove", look).on_click(cx.listener(move |board, _, window, cx| {
                if let Some(Dialog::Settings(page)) = &mut board.dialog {
                    page.starts.retain(|(_, _, other)| *other != number);
                }
                board.save_starts(window, cx);
                cx.notify();
            }));
            let line = div().flex_none().mb(px(6.0)).flex().items_center().gap(px(6.0));
            lines.push(line.child(div().w(px(150.0)).flex_none().child(name.clone())).child(command.clone()).child(remove).into_any_element());
        }
        let add = button("add-start", "Add", false, look).on_click(cx.listener(|board, _, window, cx| {
            board.add_start(&Start { name: String::new(), command: String::new() }, window, cx);
        }));
        lines.push(div().flex_none().flex().child(add).into_any_element());
        lines
    }

    fn key_settings(&self, page: &SettingsPage, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = &self.look;
        let said = div().id("keys-said").role(Role::Status).flex_none().py(px(8.0)).text_size(px(12.0)).text_color(look.soft_text).child(page.said.clone());
        let mut lines = vec![div().flex_none().child(page.filter.clone()).into_any_element(), said.into_any_element()];
        let titles: Vec<&str> = ACTIONS.iter().map(|about| about.title).collect();
        for at in search(&titles, page.filter.read(cx).text()) {
            let about = &ACTIONS[at];
            let action = about.action;
            let listening = page.listening == Some(action);
            let label = match self.keys.of(action) {
                _ if listening => "Press the new key".to_string(),
                Some(chord) => chord.label(MAC),
                None => "None".to_string(),
            };
            let key = button(("key", at), "", listening, look)
                .named(format!("{}: {label}", about.title))
                .on_click(cx.listener(move |board, _, _, cx| {
                    if let Some(Dialog::Settings(page)) = &mut board.dialog {
                        page.listening = Some(action);
                        page.said = HOW_KEYS.to_string();
                    }
                    cx.notify();
                }))
                .h(px(26.0))
                .child(if listening { div().child(label).into_any_element() } else { key_cap(label, look).border_color(transparent_black()).into_any_element() });
            let reset = self.config.keymap.contains_key(about.id).then(|| {
                button(("reset", at), "Reset", false, look)
                    .named(format!("Reset {}", about.title))
                    .h(px(26.0))
                    .on_click(cx.listener(move |board, _, window, cx| board.set_key(action, action.default_key(MAC), window, cx)))
            });
            let line = div().flex_none().h(px(34.0)).flex().items_center().gap(px(8.0)).border_b_1().border_color(look.line);
            lines.push(line.child(div().flex_1().min_w_0().truncate().child(about.title)).children(reset).child(key).into_any_element());
        }
        if lines.len() == 2 {
            lines.push(div().text_color(look.faint_text).child("No matches").into_any_element());
        }
        lines
    }
}

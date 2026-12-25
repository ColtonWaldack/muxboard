//! The window: what the background process says there is, which tab is on screen, and how the parts
//! of the window share the keyboard and the mouse.

use crate::alerts::Alerts;
use crate::dialogs::{Dialog, Question};
use crate::find::Find;
use crate::link::{Arrived, Link};
use crate::look::Look;
use crate::memo::Memo;
use crate::pane::{Letters, Pane};
use crate::panel::{Menu, Renaming};
use crate::pointer::{Dragging, Hovered, LineLinks};
use crate::ui::{self, px, Named};
use gpui::{prelude::*, *};
use muxboard_core::config::Config;
use muxboard_core::keymap::{Chord, Keys};
use muxboard_core::model::{Folder, Id, Model};
use muxboard_core::protocol::Request;
use muxboard_core::status::{self, RowState};
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The spinner takes eight steps for a turn.
const STEP: Duration = Duration::from_millis(150);
/// How often the waiting times are looked at when nothing else happens.
const MINUTE: Duration = Duration::from_secs(20);
/// A flood of output must leave time for drawing.
const TURN: Duration = Duration::from_millis(8);
/// A connection that breaks again this soon is not put right by itself.
const RECONNECT_PAUSE: Duration = Duration::from_secs(10);

pub const MAC: bool = cfg!(target_os = "macos");

/// What follows the reply to a request.
type Then = Box<dyn FnOnce(&mut Board, Result<Value, String>, &mut Window, &mut Context<Board>)>;

/// One line at the bottom of the window, until it is dismissed or replaced.
#[derive(Clone)]
pub struct Notice {
    pub text: SharedString,
    /// It offers to start the background process again.
    pub start_again: bool,
}

pub struct Board {
    pub link: Option<Link>,
    waiting: HashMap<u64, Then>,
    /// Where the background process has its files. None until there is one to connect to.
    pub(crate) dir: Option<PathBuf>,
    client: &'static str,
    reconnected: Option<Instant>,

    pub model: Model,
    pub config: Config,
    pub keys: Keys,
    pub look: Look,
    pub letters: Option<Letters>,
    pub panes: HashMap<Id, Pane>,
    /// The tab on screen.
    pub selected: Option<Id>,
    /// The pane the keyboard is in.
    pub front: Option<Id>,

    // Changes made here before the background process confirms them. A model that was already on
    // its way would undo them for a moment, so they are made in it again.
    focusing: usize,
    pub(crate) dividing: Option<(Id, Vec<u8>, f32, usize)>,
    pub(crate) changing: usize,
    /// What is wrong with the settings file, as last told.
    pub(crate) mistake: Option<String>,

    pub menu: Option<(Menu, Point<Pixels>)>,
    pub renaming: Option<Renaming>,
    /// Where a dragged tab would land: a folder or none, and before which of its rows.
    pub landing: Option<(Option<Id>, usize)>,
    pub dialog: Option<Dialog>,
    /// Asked on top of everything else.
    pub question: Option<Question>,
    /// The list of choices that is open in a dialog.
    pub choosing: Option<&'static str>,
    /// That list, its line that has the keyboard at first, and what had it before.
    pub(crate) list: FocusHandle,
    pub(crate) first_choice: FocusHandle,
    pub(crate) opener: Option<FocusHandle>,
    pub find: Option<Find>,
    pub notice: Option<Notice>,

    pub(crate) dragging: Option<Dragging>,
    /// Scrolls on while a selection is held beyond the edge.
    pub(crate) selecting: Option<Task<()>>,
    pub hovered: Option<Hovered>,
    pub(crate) line_links: Option<LineLinks>,
    /// The cell the mouse was last in, so that moving within it says nothing new.
    pub(crate) cell: Option<(Id, usize, usize)>,
    /// Where the panes are.
    pub(crate) stage: Bounds<Pixels>,

    pub memo: Memo,
    pub alerts: Alerts,
    pub sidebar_hidden: bool,
    pub(crate) closing: bool,
    pub focus: FocusHandle,
    pub home: String,
    /// Stands still in tests.
    pub clock: Option<u64>,
    /// In tests, whether the user is in the window, which is never shown there.
    pub in_use: Option<bool>,
    pub spinner_step: u8,
    _ticking: Task<()>,
    _watching: Vec<Subscription>,
}

pub(crate) fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64)
}

impl Board {
    pub fn new(home: String, window: &mut Window, cx: &mut Context<Self>) -> Board {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let ticking = cx.spawn(async move |board, cx| loop {
            let Ok(turning) = board.update(cx, |board, cx| board.tick(cx)) else { return };
            cx.background_executor().timer(if turning { STEP } else { MINUTE }).await;
        });
        let watching = vec![
            cx.observe_window_activation(window, |board, window, cx| {
                board.came_or_went(window);
                cx.notify();
            }),
            cx.observe_window_appearance(window, |board, window, cx| board.apply(board.config.clone(), window, cx)),
            // What had the keyboard is gone. Without this, no key would arrive any more.
            cx.on_focus_lost(window, |board, window, cx| board.settle_focus(window, cx)),
        ];
        let config = Config::default();
        let look = Look::new(config.theme, window.appearance());
        cx.set_global(look.clone());
        Board {
            link: None,
            waiting: HashMap::new(),
            dir: None,
            client: crate::CLIENT,
            reconnected: None,
            model: Model::default(),
            look,
            keys: Keys::new(MAC, &config.keymap),
            config,
            letters: None,
            panes: HashMap::new(),
            selected: None,
            front: None,
            focusing: 0,
            dividing: None,
            changing: 0,
            mistake: None,
            menu: None,
            renaming: None,
            landing: None,
            dialog: None,
            question: None,
            choosing: None,
            list: cx.focus_handle(),
            first_choice: cx.focus_handle().tab_stop(true).tab_index(0),
            opener: None,
            find: None,
            notice: None,
            dragging: None,
            selecting: None,
            hovered: None,
            line_links: None,
            cell: None,
            stage: Bounds::default(),
            memo: Memo::default(),
            alerts: Alerts::default(),
            sidebar_hidden: false,
            closing: false,
            focus,
            home,
            clock: None,
            in_use: None,
            spinner_step: 0,
            _ticking: ticking,
            _watching: watching,
        }
    }

    // ---------- the background process ----------

    /// Connects to the background process of a data folder, and starts it if there is none.
    pub fn start(&mut self, dir: PathBuf, client: &'static str, window: &Window, cx: &mut Context<Self>) {
        (self.dir, self.client) = (Some(dir.clone()), client);
        self.memo = Memo::load(&dir);
        self.selected = self.memo.tab;
        let opened = cx.background_executor().spawn(async move { Link::open(&dir, client) });
        cx.spawn_in(window, async move |board, cx| {
            let opened = opened.await;
            let _ = board.update_in(cx, |board, window, cx| match opened {
                Ok((link, inbox)) => board.connect(link, inbox, window, cx),
                Err(why) => board.refused(&why.to_string(), window, cx),
            });
        })
        .detach();
    }

    /// The background process does not take this window, or there is none and it does not start.
    fn refused(&mut self, why: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (title, reason) = if why.contains("version mismatch") {
            ("muxboard has been updated", "is from another version")
        } else if why.contains("another copy") {
            ("Another copy of muxboard is running", "belongs to that copy")
        } else {
            self.notice = Some(Notice { text: why.to_string().into(), start_again: true });
            return cx.notify();
        };
        let body = format!(
            "The background process {reason} and does not work with this window. Restarting it ends the terminals that are running. \
             Your folders, tabs and panes come back."
        );
        self.ask(title, body, &["Quit", "Restart it"], window, cx, |board, answer, window, cx| {
            let Some(dir) = board.dir.clone().filter(|_| answer == Some(1)) else {
                board.closing = true;
                return window.remove_window();
            };
            let ended = cx.background_executor().spawn(async move { muxboard_core::ipc::stop(&dir, muxboard_core::protocol::PROTOCOL_VERSION) });
            cx.spawn_in(window, async move |board, cx| {
                let ended = ended.await;
                let _ = board.update_in(cx, |board, window, cx| match ended {
                    Ok(_) => board.start_again(window, cx),
                    Err(why) => board.tell(format!("It could not be ended: {why}"), cx),
                });
            })
            .detach();
        });
    }

    pub(crate) fn start_again(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.notice = None;
        self.waiting.clear();
        self.panes.clear();
        self.front = None;
        (self.focusing, self.dividing, self.changing) = (0, None, 0);
        if let Some(dir) = self.dir.clone() {
            self.start(dir, self.client, window, cx);
        }
        cx.notify();
    }

    /// Follows the background process from here on.
    pub fn connect(&mut self, link: Link, inbox: async_channel::Receiver<Arrived>, window: &Window, cx: &mut Context<Self>) {
        self.link = Some(link);
        self.request(Request::Settings, |board, answer, window, cx| {
            board.take_settings(answer.map(|mut settings| {
                // Said once, when the window opens.
                if settings["mistake"].is_null() {
                    settings["mistake"] = settings["notice"].take();
                }
                settings
            }), window, cx);
        });
        self.send(Request::Subscribe);
        cx.spawn_in(window, async move |board, cx| {
            while let Ok(first) = inbox.recv().await {
                let taken = board.update_in(cx, |board, window, cx| {
                    let started = Instant::now();
                    board.take(first, window, cx);
                    while started.elapsed() < TURN {
                        let Ok(next) = inbox.try_recv() else { break };
                        board.take(next, window, cx);
                    }
                    cx.notify();
                });
                if taken.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// Sends a request and goes on with its answer.
    pub fn request(&mut self, request: Request, then: impl FnOnce(&mut Board, Result<Value, String>, &mut Window, &mut Context<Board>) + 'static) {
        if let Some(link) = &mut self.link {
            let id = link.send(request);
            self.waiting.insert(id, Box::new(then));
        }
    }

    /// Sends a request that only has an answer when something is wrong.
    pub fn send(&mut self, request: Request) {
        self.request(request, |board, answer, _, cx| {
            if let Err(why) = answer {
                board.tell(why, cx);
            }
        });
    }

    pub fn tell(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        // Once the connection is gone everything fails, and the notice that offers to start again
        // says why.
        if self.link.is_some() || self.dir.is_none() {
            self.notice = Some(Notice { text: text.into(), start_again: false });
        }
        cx.notify();
    }

    pub fn take(&mut self, news: Arrived, window: &mut Window, cx: &mut Context<Self>) {
        match news {
            Arrived::Model(model) => self.follow(model, window, cx),
            Arrived::Output { pane, data } => self.output(pane, &data, cx),
            Arrived::Replay { pane, data } => self.replay(pane, &data, cx),
            Arrived::Lost => self.lost(window, cx),
            Arrived::Reply { id, answer } => {
                if let Some(then) = self.waiting.remove(&id) {
                    then(self, answer, window, cx);
                }
            }
        }
    }

    fn lost(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.link = None;
        self.waiting.clear();
        if self.closing {
            return window.remove_window();
        }
        // If it still answers, only the connection broke, and a new one puts that right. Not again
        // and again, though.
        let recently = self.reconnected.is_some_and(|at| at.elapsed() < RECONNECT_PAUSE);
        let answers = self.dir.as_ref().is_some_and(|dir| muxboard_core::ipc::connect_stream(dir).is_ok());
        if answers && !recently {
            self.reconnected = Some(Instant::now());
            return self.start_again(window, cx);
        }
        let text = "The background process has stopped, and the terminals with it.".into();
        self.notice = Some(Notice { text, start_again: true });
    }

    pub fn apply(&mut self, config: Config, window: &Window, cx: &mut Context<Self>) {
        self.look = Look::new(config.theme, window.appearance());
        cx.set_global(self.look.clone());
        ui::set_zoom(config.ui_zoom);
        self.keys = Keys::new(MAC, &config.keymap);
        self.config = config;
        self.letters = None;
        for pane in self.panes.values_mut() {
            pane.screen.set_theme(self.look.terminal.clone());
            pane.screen.set_scrollback(self.config.scrollback as usize);
        }
        cx.notify();
    }

    fn follow(&mut self, mut model: Model, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(front) = self.front.filter(|_| self.focusing > 0) {
            model.focus(front);
        }
        if let Some((tab, path, ratio, _)) = &self.dividing {
            model.set_ratio(*tab, path, *ratio);
        }
        let (before, after) = (status::order(&self.model), status::order(&model));
        self.model = model;
        // A tab that was just opened is asked for before the model has it.
        let coming = self.selected.is_some_and(|tab| !before.contains(&tab) && !after.contains(&tab));
        if !coming || before.is_empty() {
            let next = self.selected.and_then(|tab| status::nearest(&before, &after, tab));
            self.selected = next.or_else(|| after.first().copied());
        }
        self.panes.retain(|pane, _| self.model.panes.contains_key(pane));
        if self.find.as_ref().is_some_and(|find| !self.panes.contains_key(&find.pane)) {
            self.close_find(window, cx);
        }
        self.settle_front(window);
        self.announce(window, cx);
        cx.notify();
    }

    /// Puts the keyboard into the pane that the tab on screen has in front.
    pub fn settle_front(&mut self, window: &Window) {
        let tab = self.selected.and_then(|tab| status::place(&self.model, tab));
        let (front, shown) = tab.map(|(_, tab)| (tab.focused_pane, tab.layout.panes())).unzip();
        for pane in shown.unwrap_or_default() {
            let new = || Pane::new(self.config.scrollback as usize, &self.look);
            self.panes.entry(pane).or_insert_with(new);
        }
        if front != self.front {
            self.say_focused(false);
            self.front = front;
            self.find = None; // It was for the other pane.
            self.tell_focus(self.is_in_use(window));
        }
    }

    /// Whether the user is in this window rather than in another program.
    pub(crate) fn is_in_use(&self, window: &Window) -> bool {
        self.in_use.unwrap_or_else(|| window.is_window_active())
    }

    /// The user has come to the window, or has left it.
    pub fn came_or_went(&mut self, window: &Window) {
        let here = self.is_in_use(window);
        self.tell_focus(here);
        if here {
            self.read_settings();
        }
    }

    fn tell_focus(&mut self, window_focused: bool) {
        self.say_focused(window_focused);
        if self.link.is_some() {
            self.focusing += 1; // Until the reply, which does not come without a connection.
        }
        self.request(Request::Focus { pane: self.front, window_focused }, |board, _, _, _| board.focusing = board.focusing.saturating_sub(1));
    }

    /// Tells the program in front whether it has the keyboard, if it wants to know.
    fn say_focused(&mut self, on: bool) {
        let Some(front) = self.front else { return };
        let told = self.panes.get(&front).and_then(|pane| pane.screen.focused(on));
        self.type_into(front, told.unwrap_or_default());
    }

    /// Turns the spinner. Returns whether there is one.
    fn tick(&mut self, cx: &mut Context<Self>) -> bool {
        self.spinner_step = if cx.reduce_motion() { 0 } else { (self.spinner_step + 1) % 8 };
        cx.notify();
        let time = self.time();
        let working = |tab: &Id| status::row(&self.model, *tab, time).is_some_and(|row| row.state == RowState::Working);
        !cx.reduce_motion() && status::order(&self.model).iter().any(working)
    }

    // ---------- what is on screen ----------

    pub fn select(&mut self, tab: Id, window: &Window, cx: &mut Context<Self>) {
        self.selected = Some(tab);
        self.remember(|memo| memo.tab = Some(tab));
        self.settle_front(window);
        cx.notify();
    }

    pub fn focus_pane(&mut self, pane: Id, window: &Window, cx: &mut Context<Self>) {
        self.model.focus(pane);
        match self.model.locate(pane) {
            Some((_, tab)) if self.selected != Some(tab) => self.select(tab, window, cx),
            _ => self.settle_front(window),
        }
        cx.notify();
    }

    pub(crate) fn remember(&mut self, change: impl FnOnce(&mut Memo)) {
        let before = self.memo.clone();
        change(&mut self.memo);
        if let Some(dir) = self.dir.as_ref().filter(|_| self.memo != before) {
            self.memo.save(dir);
        }
    }

    /// The folder of the tab on screen, which is where a new terminal goes.
    pub fn current_folder(&self) -> Option<&Folder> {
        status::folder_of(&self.model, self.selected?)
    }

    // ---------- the keyboard ----------

    /// Whether something lies over the window that has to be dealt with first.
    pub fn covered(&self) -> bool {
        self.dialog.is_some() || self.question.is_some()
    }

    /// Gives the keyboard back to what is on top.
    pub fn settle_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(question) = &self.question {
            question.main.focus(window, cx);
        } else if let Some(dialog) = &self.dialog {
            dialog.focus(window, cx);
        } else {
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let stroke = &event.keystroke;
        let held = stroke.modifiers;
        if cfg!(windows) && held.alt && stroke.key == "f4" {
            return; // Windows closes the window if nobody else takes it.
        }
        if self.covered() {
            return self.dialog_key(stroke, window, cx);
        }
        if stroke.key == "escape" && self.menu.take().is_some() {
            cx.notify();
            return cx.stop_propagation();
        }
        let typing = !self.focus.is_focused(window); // In a field, which has had its turn already.
        if typing && stroke.key == "escape" {
            self.leave_field(window, cx);
            return cx.stop_propagation();
        }
        // Alt Gr is Ctrl and Alt together, and what it types is not a shortcut.
        let types = !MAC && held.control && held.alt && stroke.key_char.is_some();
        let chord = Chord::pressed(&stroke.key, held.control, held.alt, held.shift, held.platform).filter(|_| !types);
        if let Some(action) = chord.and_then(|chord| self.keys.action(&chord)) {
            self.run(action, window, cx);
        } else if typing || !self.clipboard_key(stroke, window, cx) && !self.press(stroke, cx) {
            return;
        }
        cx.stop_propagation();
    }

    /// Ends what is typed into a field of the window itself.
    fn leave_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.renaming = None;
        self.close_find(window, cx);
        self.settle_focus(window, cx);
    }

    /// Ctrl+C and Ctrl+V as other programs have them, and the older Ctrl+Insert and Shift+Insert.
    /// Without a selection Ctrl+C is for the program in the terminal.
    fn clipboard_key(&mut self, stroke: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let held = stroke.modifiers;
        if MAC || held.control == held.shift || held.alt || held.platform {
            return false;
        }
        match (stroke.key.as_str(), held.control) {
            ("c" | "insert", true) => self.front.is_some_and(|pane| self.copy(pane, cx)),
            ("v", true) | ("insert", false) => {
                self.paste_clipboard(window, cx);
                true
            }
            _ => false,
        }
    }
}

impl Render for Board {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !cx.has_active_drag() {
            self.landing = None;
        }
        #[cfg(debug_assertions)]
        ui::drawn::begin();
        let look = self.look.clone();
        let lost = self.link.is_none() && self.notice.as_ref().is_some_and(|notice| notice.start_again);
        div()
            .id("board")
            .role(Role::Application)
            .aria_label("muxboard")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .size_full()
            .flex()
            .bg(look.ground)
            .text_color(look.text)
            .font_family(".SystemUIFont")
            .text_size(px(13.0))
            .line_height(px(18.0))
            .cursor_default()
            .children((!self.sidebar_hidden).then(|| self.panel(window, cx).into_any_element()))
            .child(self.stage(lost, window, cx))
            .children(self.open_menu(cx))
            .children(self.over(window, cx))
            .children(self.notice.clone().map(|notice| {
                div()
                    .id("notice")
                    .role(Role::Alert)
                    .named(notice.text.clone())
                    .occlude()
                    .absolute()
                    .bottom(px(16.0))
                    .right(px(16.0))
                    .max_w(px(460.0))
                    .pl(px(14.0))
                    .pr(px(8.0))
                    .py(px(8.0))
                    .rounded(px(11.0))
                    .bg(look.raised)
                    .border_1()
                    .border_color(look.strong_line)
                    .shadow_lg()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(div().flex_1().min_w_0().child(notice.text))
                    .when(notice.start_again, |line| {
                        let again = ui::button("start-again", "Start again", true, &look);
                        line.child(again.on_click(cx.listener(|board, _, window, cx| board.start_again(window, cx))))
                    })
                    .child(ui::sign("dismiss", "x", "Dismiss", &look).on_click(cx.listener(|board, _, _, cx| {
                        board.notice = None;
                        cx.notify();
                    })))
            }))
    }
}

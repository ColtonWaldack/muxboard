//! The window: what the background process says there is, which tab is on screen, and what the user
//! does with it.

use crate::link::{Arrived, Link};
use crate::look::Look;
use crate::pane::{Letters, Pane};
use crate::panel::{self, Menu, Renaming};
use gpui::{prelude::*, *};
use muxboard_core::config::Config;
use muxboard_core::model::{Dir, Folder, Id, Model, Node};
use muxboard_core::paths::same_path;
use muxboard_core::protocol::Request;
use muxboard_core::status::{self, RowState};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The spinner takes eight steps for a turn.
const STEP: Duration = Duration::from_millis(150);
/// How often the waiting times are looked at when nothing else happens.
const MINUTE: Duration = Duration::from_secs(20);
/// A flood of output must leave time for drawing.
const TURN: Duration = Duration::from_millis(8);

/// What to do with the reply to a request.
pub enum Then {
    Nothing,
    ShowTab,
    TakeSettings,
    NameFolder,
}

pub struct Board {
    pub link: Option<Link>,
    waiting: HashMap<u64, Then>,
    pub model: Model,
    pub config: Config,
    pub look: Look,
    pub letters: Option<Letters>,
    pub panes: HashMap<Id, Pane>,
    /// The tab on screen.
    pub selected: Option<Id>,
    /// The pane the keyboard is in.
    pub front: Option<Id>,
    pub menu: Option<(Menu, Point<Pixels>)>,
    pub renaming: Option<Renaming>,
    /// Where a dragged tab would land: a folder or none, and before which of its rows.
    pub landing: Option<(Option<Id>, usize)>,
    pub notice: Option<String>,
    pub focus: FocusHandle,
    pub home: String,
    /// Stands still in tests.
    pub clock: Option<u64>,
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
                board.tell_focus(window.is_window_active());
                cx.notify();
            }),
            cx.observe_window_appearance(window, |board, window, cx| board.apply(board.config.clone(), window, cx)),
        ];
        let config = Config::default();
        Board {
            link: None,
            waiting: HashMap::new(),
            model: Model::default(),
            look: Look::new(config.theme, window.appearance()),
            config,
            letters: None,
            panes: HashMap::new(),
            selected: None,
            front: None,
            menu: None,
            renaming: None,
            landing: None,
            notice: None,
            focus,
            home,
            clock: None,
            spinner_step: 0,
            _ticking: ticking,
            _watching: watching,
        }
    }

    /// Follows the background process from here on.
    pub fn connect(&mut self, link: Link, inbox: async_channel::Receiver<Arrived>, window: &Window, cx: &mut Context<Self>) {
        self.link = Some(link);
        self.request(Request::Settings, Then::TakeSettings);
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

    pub fn request(&mut self, request: Request, then: Then) {
        if let Some(link) = &mut self.link {
            let id = link.send(request);
            self.waiting.insert(id, then);
        }
    }

    pub fn send(&mut self, request: Request) {
        self.request(request, Then::Nothing);
    }

    pub fn take(&mut self, news: Arrived, window: &mut Window, cx: &mut Context<Self>) {
        match news {
            Arrived::Model(model) => self.follow(model, window, cx),
            Arrived::Output { pane, data } => self.output(pane, &data, cx),
            Arrived::Replay { pane, data } => self.replay(pane, &data, cx),
            Arrived::Lost => {
                self.link = None;
                self.notice = Some("The connection to the background process was lost.".to_string());
            }
            Arrived::Reply { id, answer } => match (self.waiting.remove(&id), answer) {
                (_, Err(why)) => self.notice = Some(why),
                (Some(Then::TakeSettings), Ok(data)) => {
                    self.notice = ["mistake", "notice"].iter().find_map(|key| Some(data[key].as_str()?.to_string()));
                    match serde_json::from_value(data["config"].clone()) {
                        Ok(config) => self.apply(config, window, cx),
                        Err(why) => self.notice = Some(why.to_string()),
                    }
                }
                (Some(Then::ShowTab), Ok(data)) => {
                    self.selected = data["tab"].as_u64().map(|tab| tab as Id);
                    self.settle_front(window);
                }
                (Some(Then::NameFolder), Ok(data)) => {
                    if let Some(folder) = data["folder"].as_u64() {
                        self.renaming = Some(Renaming::folder(folder as Id, "New folder"));
                    }
                }
                _ => {}
            },
        }
    }

    pub fn apply(&mut self, config: Config, window: &Window, cx: &mut Context<Self>) {
        self.look = Look::new(config.theme, window.appearance());
        self.config = config;
        self.letters = None;
        for pane in self.panes.values_mut() {
            pane.screen.set_theme(self.look.terminal.clone());
        }
        cx.notify();
    }

    pub fn change_setting(&mut self, name: &str, value: Value) {
        let changes = [(name.to_string(), value)].into_iter().collect();
        self.request(Request::ChangeSettings { changes }, Then::TakeSettings);
    }

    fn follow(&mut self, model: Model, window: &Window, cx: &mut Context<Self>) {
        let (before, after) = (status::order(&self.model), status::order(&model));
        self.model = model;
        // A tab that was just opened is asked for before the model has it.
        let coming = self.selected.is_some_and(|tab| !before.contains(&tab) && !after.contains(&tab));
        if !coming {
            let next = self.selected.and_then(|tab| status::nearest(&before, &after, tab));
            self.selected = next.or_else(|| after.first().copied());
        }
        self.panes.retain(|pane, _| self.model.panes.contains_key(pane));
        self.settle_front(window);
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
            self.front = front;
            self.tell_focus(window.is_window_active());
        }
    }

    fn tell_focus(&mut self, window_focused: bool) {
        self.send(Request::Focus { pane: self.front, window_focused });
    }

    /// Turns the spinner. Returns whether there is one.
    fn tick(&mut self, cx: &mut Context<Self>) -> bool {
        self.spinner_step = (self.spinner_step + 1) % 8;
        cx.notify();
        let time = self.time();
        let working = |tab: &Id| status::row(&self.model, *tab, time).is_some_and(|row| row.state == RowState::Working);
        status::order(&self.model).iter().any(working)
    }

    // ---------- what the user does ----------

    pub fn select(&mut self, tab: Id, window: &Window, cx: &mut Context<Self>) {
        self.selected = Some(tab);
        self.settle_front(window);
        cx.notify();
    }

    fn focus_pane(&mut self, pane: Id, window: &Window, cx: &mut Context<Self>) {
        self.model.focus(pane);
        self.settle_front(window);
        cx.notify();
    }

    /// The folder of the tab on screen, which is where a new terminal goes.
    pub fn current_folder(&self) -> Option<&Folder> {
        status::folder_of(&self.model, self.selected?)
    }

    /// Opens a terminal in a folder of the sidebar. It starts where the folder's last tab is.
    pub fn new_terminal_in(&mut self, folder: Id) {
        let last = self.model.folders.iter().find(|f| f.id == folder).and_then(|f| f.tabs.last().copied());
        let near = last.or(self.selected).and_then(|tab| status::place(&self.model, tab));
        let workspace = near.map(|(workspace, _)| workspace.id);
        self.new_terminal(workspace, Some(folder));
    }

    /// Opens a terminal in the home folder, outside every folder of the sidebar.
    pub fn new_terminal_outside(&mut self) {
        let home = self.model.workspaces.iter().find(|w| same_path(&w.folder, &self.home)).map(|w| w.id);
        self.new_terminal(home, None);
    }

    fn new_terminal(&mut self, workspace: Option<Id>, folder: Option<Id>) {
        let request = match workspace {
            Some(workspace) => {
                Request::NewTab { workspace, name: None, command: vec![], folder, outside: folder.is_none() }
            }
            None => Request::OpenFolder { path: self.home.clone(), command: vec![] },
        };
        self.request(request, Then::ShowTab);
    }

    /// Opens a terminal beside the one on screen.
    pub fn new_terminal_here(&mut self) {
        match self.current_folder().map(|folder| folder.id) {
            Some(folder) => self.new_terminal_in(folder),
            None => self.new_terminal_outside(),
        }
    }

    pub fn new_folder(&mut self) {
        self.request(Request::NewFolder { name: "New folder".to_string() }, Then::NameFolder);
    }

    /// Lets the user pick a folder on their computer to work in.
    pub fn open_project(&mut self, cx: &mut Context<Self>) {
        let options = PathPromptOptions { files: false, directories: true, multiple: false, prompt: None };
        let picked = cx.prompt_for_paths(options);
        cx.spawn(async move |board, cx| {
            let Ok(Ok(Some(paths))) = picked.await else { return };
            let Some(path) = paths.first().map(|path| path.to_string_lossy().into_owned()) else { return };
            let open = Request::OpenFolder { path, command: vec![] };
            let _ = board.update(cx, |board, _| board.request(open, Then::ShowTab));
        })
        .detach();
    }

    /// Asks before something is closed, if that would end what runs in it.
    pub fn close(&mut self, what: &str, tabs: &[Id], request: Request, window: &mut Window, cx: &mut Context<Self>) {
        let panes = tabs.iter().filter_map(|tab| status::place(&self.model, *tab)).flat_map(|(_, tab)| tab.layout.panes());
        let running: Vec<_> = panes.filter_map(|pane| self.model.panes.get(&pane)).filter(|p| !p.dormant && p.exit_code.is_none()).collect();
        let busy = running.iter().any(|p| p.running.is_some() || p.state != Default::default());
        if !busy && tabs.len() < 2 {
            return self.send(request);
        }
        let stops = if running.len() == 1 { "Its terminal stops.".into() } else { format!("{} terminals stop.", running.len()) };
        let detail = format!("{stops} The files stay as they are.");
        let answer = window.prompt(PromptLevel::Warning, &format!("Close {what}?"), Some(&detail), &["Close", "Cancel"], cx);
        cx.spawn(async move |board, cx| {
            if answer.await == Ok(0) {
                let _ = board.update(cx, |board, _| board.send(request));
            }
        })
        .detach();
    }

    /// Goes to what has waited longest for the user.
    pub fn jump(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(pane) = status::next_waiting(&self.model, self.front) else { return };
        let Some((_, tab)) = self.model.locate(pane) else { return };
        self.model.focus(pane);
        self.select(tab, window, cx);
    }

    fn step_tab(&mut self, by: isize, window: &Window, cx: &mut Context<Self>) {
        let tabs = status::order(&self.model);
        let Some(at) = tabs.iter().position(|tab| Some(*tab) == self.selected) else { return };
        let next = (at as isize + by).rem_euclid(tabs.len() as isize) as usize;
        self.select(tabs[next], window, cx);
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let stroke = &event.keystroke;
        if stroke.key == "escape" && self.menu.take().is_some() {
            cx.notify();
        } else if self.renaming.is_some() {
            self.rename_key(stroke, cx);
        } else if !self.shortcut(stroke, window, cx) && !self.press(stroke, cx) {
            return;
        }
        cx.stop_propagation();
    }

    /// The keys of the window itself. The same as before, without the user's own for now.
    fn shortcut(&mut self, stroke: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let held = stroke.modifiers;
        let mac = cfg!(target_os = "macos");
        let main = if mac { held.platform && !held.shift } else { held.control && held.shift };
        let paste = if mac { held.platform } else { held.control };
        match stroke.key.as_str() {
            "tab" if held.control => self.step_tab(if held.shift { -1 } else { 1 }, window, cx),
            "v" if paste && !held.alt => self.paste(window, cx),
            // Without a selection, Ctrl+C is for the program.
            "c" if paste && !held.alt => return self.front.is_some_and(|pane| self.copy(pane, cx)),
            "t" if main => self.new_terminal_here(),
            "o" if main => self.open_project(cx),
            "j" if main => self.jump(window, cx),
            "w" if main => {
                let Some(pane) = self.front else { return true };
                self.send(Request::ClosePane { pane });
            }
            "d" if mac && held.platform => self.split(if held.shift { Dir::Down } else { Dir::Right }),
            "=" | "+" if !mac && held.alt && held.shift => self.split(Dir::Right),
            "-" | "_" if !mac && held.alt && held.shift => self.split(Dir::Down),
            _ => return false,
        }
        true
    }

    fn split(&mut self, dir: Dir) {
        if let Some(pane) = self.front {
            self.send(Request::Split { pane, dir, command: None });
        }
    }

    // ---------- drawing ----------

    /// The terminals of the tab on screen under a line that says which one it is.
    fn stage(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = &self.look;
        let tab = self.selected.and_then(|tab| status::place(&self.model, tab));
        let folder = self.current_folder();
        let title = self.selected.map(|tab| self.model.title(tab)).unwrap_or_default();
        let header = div()
            .h(px(48.0))
            .flex_none()
            .flex()
            .items_center()
            .child(
                div()
                    .id("title")
                    .window_control_area(WindowControlArea::Drag)
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .px(px(20.0))
                    .flex()
                    .items_center()
                    .gap(px(7.0))
                    .text_size(px(12.5))
                    .children(folder.map(|folder| {
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(px(7.0))
                            .text_color(look.soft_text)
                            .child(panel::icon("folder", 14.0, self.folder_tint(folder).unwrap_or(look.soft_text)))
                            .child(folder.name.clone())
                            .child(div().text_color(look.faint_text).child("/"))
                    }))
                    .child(div().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(title)),
            )
            .children(cfg!(windows).then(|| self.window_buttons(window)));
        let panes = tab.map(|(_, tab)| {
            let places = places(&tab.layout, (0.0, 0.0, 1.0, 1.0));
            let several = places.len() > 1;
            places.into_iter().map(|(pane, place)| self.pane(pane, place, several, cx)).collect::<Vec<_>>()
        });
        let nothing = panes.is_none().then(|| {
            div().size_full().flex().items_center().justify_center().text_color(look.faint_text).child("Nothing is open")
        });
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(header)
            .child(div().flex_1().min_h_0().relative().children(panes.into_iter().flatten()).children(nothing))
    }

    fn pane(&self, id: Id, (x, y, w, h): (f32, f32, f32, f32), several: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let look = &self.look;
        let front = self.front == Some(id);
        let state = self.model.panes.get(&id);
        let ended = state.and_then(|pane| pane.exit_code);
        div()
            .id(("pane", id as usize))
            .absolute()
            .left(relative(x))
            .top(relative(y))
            .w(relative(w))
            .h(relative(h))
            .flex()
            .flex_col()
            .border_color(look.line)
            .when(x > 0.0, |pane| pane.border_l_1())
            .when(y > 0.0, |pane| pane.border_t_1())
            .on_mouse_down(MouseButton::Left, cx.listener(move |board, event, window, cx| {
                board.focus_pane(id, window, cx);
                board.start_selecting(id, event, window);
            }))
            .on_mouse_move(cx.listener(move |board, event, window, cx| board.go_on_selecting(id, event, window, cx)))
            .on_mouse_down(MouseButton::Right, cx.listener(move |board, _, window, cx| {
                board.focus_pane(id, window, cx);
                // As in the Windows console.
                if !cfg!(target_os = "macos") && !board.copy(id, cx) {
                    board.paste(window, cx);
                }
            }))
            .on_scroll(cx.listener(move |board, event, window, cx| board.scroll(id, event, window, cx)))
            .when(several, |pane| {
                let name = state.map(status::program_name).unwrap_or_default();
                let color = if front { look.text } else { look.faint_text };
                pane.child(div().flex_none().h(px(26.0)).px(px(20.0)).text_size(px(12.0)).text_color(color).truncate().child(name))
            })
            .child(div().flex_1().min_h_0().px(px(20.0)).py(px(4.0)).child(self.terminal(id, cx)))
            .when(several && !front, |pane| pane.opacity(0.7))
            .children(ended.map(|code| {
                let text = format!("Ended with exit code {code}. Press Enter to start it again.");
                div().flex_none().px(px(20.0)).py(px(7.0)).text_size(px(12.0)).text_color(look.soft_text).child(text)
            }))
    }

    /// Windows draws none of its own once the title bar is ours.
    fn window_buttons(&self, window: &Window) -> impl IntoElement {
        let look = &self.look;
        let full = if window.is_maximized() { "\u{e923}" } else { "\u{e922}" };
        let buttons = [
            ("minimize", "\u{e921}", WindowControlArea::Min),
            ("maximize", full, WindowControlArea::Max),
            ("close", "\u{e8bb}", WindowControlArea::Close),
        ];
        let (hover, red, white) = (look.hover, rgb(0xc42b1c), rgb(0xffffff));
        div().flex().h_full().flex_none().items_start().children(buttons.map(|(id, glyph, area)| {
            div()
                .id(id)
                .window_control_area(area)
                .w(px(46.0))
                .h(px(32.0))
                .flex()
                .items_center()
                .justify_center()
                .font_family("Segoe Fluent Icons")
                .text_size(px(10.0))
                .hover(move |style| if id == "close" { style.bg(red).text_color(white) } else { style.bg(hover) })
                .child(glyph)
        }))
    }

    pub fn dark_or_light(&mut self, theme: &str) {
        self.change_setting("theme", json!(theme));
    }
}

/// Where each pane is, as parts of the whole.
fn places(node: &Node, (x, y, w, h): (f32, f32, f32, f32)) -> Vec<(Id, (f32, f32, f32, f32))> {
    match node {
        Node::Leaf { pane } => vec![(*pane, (x, y, w, h))],
        Node::Split { dir, ratio, a, b } => {
            let (first, second) = match dir {
                Dir::Right => ((x, y, w * ratio, h), (x + w * ratio, y, w * (1.0 - ratio), h)),
                Dir::Down => ((x, y, w, h * ratio), (x, y + h * ratio, w, h * (1.0 - ratio))),
            };
            places(a, first).into_iter().chain(places(b, second)).collect()
        }
    }
}

impl Render for Board {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !cx.has_active_drag() {
            self.landing = None;
        }
        let look = self.look.clone();
        div()
            .id("board")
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
            .child(self.panel(cx))
            .child(self.stage(window, cx))
            .children(self.open_menu(cx))
            .children(self.notice.clone().map(|text| {
                div()
                    .id("notice")
                    .absolute()
                    .bottom(px(16.0))
                    .right(px(16.0))
                    .max_w(px(420.0))
                    .px(px(14.0))
                    .py(px(9.0))
                    .rounded(px(11.0))
                    .bg(look.raised)
                    .border_1()
                    .border_color(look.strong_line)
                    .shadow_lg()
                    .on_click(cx.listener(|board, _, _, cx| {
                        board.notice = None;
                        cx.notify();
                    }))
                    .child(text)
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::{places, Dir, Node};

    #[test]
    fn splits_share_the_room() {
        let leaf = |pane| Box::new(Node::Leaf { pane });
        let right = Node::Split { dir: Dir::Down, ratio: 0.25, a: leaf(2), b: leaf(3) };
        let tree = Node::Split { dir: Dir::Right, ratio: 0.5, a: leaf(1), b: Box::new(right) };
        let whole = (0.0, 0.0, 1.0, 1.0);
        assert_eq!(places(&tree, whole), [(1, (0.0, 0.0, 0.5, 1.0)), (2, (0.5, 0.0, 0.5, 0.25)), (3, (0.5, 0.25, 0.5, 0.75))]);
    }
}

//! What the keyboard can do in the window: every action with its default key, the user's own keys
//! over them, and how a key is written.

use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Action {
    Palette,
    Jump,
    OpenFolder,
    NewFolder,
    RenameFolder,
    NewTab,
    SplitRight,
    SplitDown,
    ClosePane,
    FocusLeft,
    FocusRight,
    FocusUp,
    FocusDown,
    NextTab,
    PreviousTab,
    RenameTab,
    CloseTab,
    NewWorktree,
    OpenWorktree,
    RemoveWorktree,
    Copy,
    Paste,
    Find,
    Clear,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    OpenEditor,
    Settings,
    ToggleSidebar,
    /// The first to the ninth terminal in the sidebar.
    Tab(u8),
}

pub struct About {
    pub action: Action,
    /// Its name in `config.json`.
    pub id: &'static str,
    pub title: &'static str,
    /// The default key on a Mac and elsewhere. Empty for none.
    keys: [&'static str; 2],
}

const fn about(action: Action, id: &'static str, title: &'static str, mac: &'static str, elsewhere: &'static str) -> About {
    About { action, id, title, keys: [mac, elsewhere] }
}

/// Every action, in the order they are listed in.
pub const ACTIONS: &[About] = &[
    about(Action::Palette, "palette", "Command palette", "cmd+shift+p", "ctrl+shift+p"),
    about(Action::Jump, "jump", "Jump to the next agent that needs you", "cmd+j", "ctrl+shift+j"),
    about(Action::NewTab, "new_tab", "New terminal", "cmd+t", "ctrl+shift+t"),
    about(Action::OpenFolder, "open_folder", "Open project", "cmd+o", "ctrl+shift+o"),
    about(Action::NewFolder, "new_folder", "New folder", "", ""),
    about(Action::RenameFolder, "rename_folder", "Rename folder", "", ""),
    about(Action::SplitRight, "split_right", "Split right", "cmd+d", "alt+shift+="),
    about(Action::SplitDown, "split_down", "Split down", "cmd+shift+d", "alt+shift+-"),
    about(Action::ClosePane, "close_pane", "Close pane", "cmd+w", "ctrl+shift+w"),
    about(Action::FocusLeft, "focus_left", "Focus the pane to the left", "alt+cmd+left", "alt+left"),
    about(Action::FocusRight, "focus_right", "Focus the pane to the right", "alt+cmd+right", "alt+right"),
    about(Action::FocusUp, "focus_up", "Focus the pane above", "alt+cmd+up", "alt+up"),
    about(Action::FocusDown, "focus_down", "Focus the pane below", "alt+cmd+down", "alt+down"),
    about(Action::NextTab, "next_tab", "Next terminal", "ctrl+tab", "ctrl+tab"),
    about(Action::PreviousTab, "previous_tab", "Previous terminal", "ctrl+shift+tab", "ctrl+shift+tab"),
    about(Action::RenameTab, "rename_tab", "Rename terminal", "", ""),
    about(Action::CloseTab, "close_tab", "Close terminal", "", ""),
    about(Action::NewWorktree, "new_worktree", "New worktree", "cmd+shift+n", "ctrl+shift+n"),
    about(Action::OpenWorktree, "open_worktree", "Open worktree", "", ""),
    about(Action::RemoveWorktree, "remove_worktree", "Remove worktree", "", ""),
    // Ctrl+C and Ctrl+V are not here, because the first is also for the program in the terminal.
    about(Action::Copy, "copy", "Copy", "cmd+c", "ctrl+shift+c"),
    about(Action::Paste, "paste", "Paste", "cmd+v", "ctrl+shift+v"),
    about(Action::Find, "find", "Find", "cmd+f", "ctrl+shift+f"),
    about(Action::Clear, "clear", "Clear scrollback", "cmd+k", "ctrl+shift+k"),
    about(Action::ZoomIn, "zoom_in", "Larger text", "cmd+=", "ctrl+="),
    about(Action::ZoomOut, "zoom_out", "Smaller text", "cmd+-", "ctrl+-"),
    about(Action::ZoomReset, "zoom_reset", "Normal text size", "cmd+0", "ctrl+0"),
    about(Action::OpenEditor, "open_editor", "Open folder in editor", "cmd+shift+e", "ctrl+shift+e"),
    about(Action::Settings, "settings", "Settings", "cmd+,", "ctrl+,"),
    about(Action::ToggleSidebar, "toggle_sidebar", "Toggle sidebar", "cmd+b", "ctrl+shift+b"),
    about(Action::Tab(1), "tab_1", "Switch to terminal 1", "cmd+1", "ctrl+alt+1"),
    about(Action::Tab(2), "tab_2", "Switch to terminal 2", "cmd+2", "ctrl+alt+2"),
    about(Action::Tab(3), "tab_3", "Switch to terminal 3", "cmd+3", "ctrl+alt+3"),
    about(Action::Tab(4), "tab_4", "Switch to terminal 4", "cmd+4", "ctrl+alt+4"),
    about(Action::Tab(5), "tab_5", "Switch to terminal 5", "cmd+5", "ctrl+alt+5"),
    about(Action::Tab(6), "tab_6", "Switch to terminal 6", "cmd+6", "ctrl+alt+6"),
    about(Action::Tab(7), "tab_7", "Switch to terminal 7", "cmd+7", "ctrl+alt+7"),
    about(Action::Tab(8), "tab_8", "Switch to terminal 8", "cmd+8", "ctrl+alt+8"),
    about(Action::Tab(9), "tab_9", "Switch to terminal 9", "cmd+9", "ctrl+alt+9"),
];

impl Action {
    pub fn about(self) -> &'static About {
        ACTIONS.iter().find(|about| about.action == self).expect("every action is listed")
    }

    /// Its key when the user has not chosen another.
    pub fn default_key(self, mac: bool) -> Option<Chord> {
        Chord::parse(self.about().keys[usize::from(!mac)])
    }
}

/// A key with the modifiers held along with it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Chord {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub cmd: bool,
    pub key: String,
}

const NAMED: &[&str] = &[
    "=", "-", "[", "]", "\\", ";", "'", ",", ".", "/", "`", "left", "right", "up", "down", "tab", "enter", "escape", "space",
    "backspace", "delete", "home", "end", "pageup", "pagedown",
];

/// What Shift makes of a key, which some systems report in place of the key.
const SHIFTED: [&str; 2] = ["+_{}|:\"<>?~!@#$%^&*()", "=-[]\\;',./`1234567890"];

impl Chord {
    /// A key press. None for a modifier by itself and for keys that cannot be bound.
    pub fn pressed(key: &str, ctrl: bool, alt: bool, shift: bool, cmd: bool) -> Option<Chord> {
        let mut chord = Chord { ctrl, alt, shift, cmd, key: key.to_lowercase() };
        if let Some(at) = SHIFTED[0].chars().position(|shifted| chord.key.chars().eq([shifted])) {
            chord.key = SHIFTED[1][at..=at].to_string();
            chord.shift = true;
        }
        chord.is_a_key().then_some(chord)
    }

    fn is_a_key(&self) -> bool {
        let one = self.key.len() == 1 && self.key.as_bytes()[0].is_ascii_alphanumeric();
        one || NAMED.contains(&self.key.as_str()) || self.is_function_key()
    }

    fn is_function_key(&self) -> bool {
        self.key.strip_prefix('f').and_then(|number| number.parse::<u8>().ok()).is_some_and(|number| (1..=12).contains(&number))
    }

    /// Whether an action can have it. A bare letter could not be typed any more.
    pub fn can_be_bound(&self) -> bool {
        self.ctrl || self.alt || self.cmd || self.is_function_key()
    }

    /// Reads a chord such as `ctrl+shift+p`, in any order.
    pub fn parse(text: &str) -> Option<Chord> {
        let text = text.to_lowercase();
        let mut parts: Vec<&str> = text.split('+').map(str::trim).collect();
        let mut chord = Chord { ctrl: false, alt: false, shift: false, cmd: false, key: parts.pop()?.to_string() };
        for part in parts {
            match part {
                "ctrl" => chord.ctrl = true,
                "alt" => chord.alt = true,
                "shift" => chord.shift = true,
                "cmd" => chord.cmd = true,
                _ => return None,
            }
        }
        (chord.is_a_key() && chord.can_be_bound()).then_some(chord)
    }

    /// How it looks on a key cap.
    pub fn label(&self, mac: bool) -> String {
        let held = [(self.ctrl, "⌃", "Ctrl"), (self.alt, "⌥", "Alt"), (self.shift, "⇧", "Shift"), (self.cmd, "⌘", "Cmd")];
        let held = held.into_iter().filter(|(held, ..)| *held).map(|(_, on_mac, name)| if mac { on_mac } else { name });
        let symbol = match self.key.as_str() {
            "left" => "←",
            "right" => "→",
            "up" => "↑",
            "down" => "↓",
            "tab" => "⇥",
            "enter" => "↵",
            _ => "",
        };
        let key = if mac && !symbol.is_empty() { symbol.to_string() } else { capital(&self.key) };
        held.map(String::from).chain([key]).collect::<Vec<_>>().join(if mac { "" } else { "+" })
    }
}

impl std::fmt::Display for Chord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (held, name) in [(self.ctrl, "ctrl+"), (self.alt, "alt+"), (self.shift, "shift+"), (self.cmd, "cmd+")] {
            f.write_str(if held { name } else { "" })?;
        }
        f.write_str(&self.key)
    }
}

fn capital(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// The user's keys by the action's name, as in the settings. None leaves an action without one.
pub type Own = BTreeMap<String, Option<String>>;

#[derive(Debug, Default, Clone)]
pub struct Keys {
    actions: BTreeMap<Chord, Action>,
    /// A sentence for each of the user's keys that cannot be used.
    pub problems: Vec<String>,
}

impl Keys {
    pub fn new(mac: bool, own: &Own) -> Keys {
        let mut keys = Keys::default();
        let mut chosen = Vec::new();
        for (id, text) in own {
            let Some(about) = ACTIONS.iter().find(|about| about.id == id) else {
                keys.problems.push(format!("The keymap names an unknown action: {id}"));
                continue;
            };
            match text.as_deref().map(|text| (text, Chord::parse(text))) {
                Some((text, None)) => keys.problems.push(format!("The keymap has a key that is not valid for {id}: {text}")),
                Some((_, chord)) => chosen.push((about.action, chord)),
                None => chosen.push((about.action, None)),
            }
        }
        let standard = ACTIONS.iter().filter(|about| chosen.iter().all(|(action, _)| *action != about.action));
        keys.actions = standard.filter_map(|about| Some((about.action.default_key(mac)?, about.action))).collect();
        // The user's own go in last, so that they win over a default on the same chord.
        keys.actions.extend(chosen.into_iter().filter_map(|(action, chord)| Some((chord?, action))));
        keys
    }

    pub fn action(&self, chord: &Chord) -> Option<Action> {
        self.actions.get(chord).copied()
    }

    pub fn of(&self, action: Action) -> Option<&Chord> {
        self.actions.iter().find(|(_, bound)| **bound == action).map(|(chord, _)| chord)
    }
}

/// The user's keys after giving an action another one, or none. An action that had that key is
/// left without, and returned.
pub fn rebind(mac: bool, own: &Own, action: Action, chord: Option<Chord>) -> (Own, Option<Action>) {
    let taken = chord.as_ref().and_then(|chord| Keys::new(mac, own).action(chord)).filter(|had| *had != action);
    let mut own = own.clone();
    let mut set = |action: Action, chord: Option<Chord>| {
        let id = action.about().id.to_string();
        if chord == action.default_key(mac) {
            own.remove(&id);
        } else {
            own.insert(id, chord.map(|chord| chord.to_string()));
        }
    };
    if let Some(taken) = taken {
        set(taken, None);
    }
    set(action, chord);
    (own, taken)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(text: &str) -> Option<String> {
        Chord::parse(text).map(|chord| chord.to_string())
    }

    fn own(keys: &[(&str, Option<&str>)]) -> Own {
        keys.iter().map(|(id, key)| (id.to_string(), key.map(String::from))).collect()
    }

    fn does(keys: &Keys, chord: &str) -> Option<&'static str> {
        keys.action(&Chord::parse(chord).unwrap()).map(|action| action.about().id)
    }

    #[test]
    fn a_chord_is_the_same_whatever_order_or_case_it_is_written_in() {
        assert_eq!(parsed("Shift+Ctrl+P").as_deref(), Some("ctrl+shift+p"));
        assert_eq!(parsed("cmd + alt + Left").as_deref(), Some("alt+cmd+left"));
        assert_eq!(parsed("alt+shift+=").as_deref(), Some("alt+shift+="));
        assert_eq!(parsed("F5").as_deref(), Some("f5"));
    }

    #[test]
    fn a_chord_that_makes_no_sense_is_refused() {
        for bad in ["", "p", "shift+p", "ctrl", "ctrl+", "hyper+p", "ctrl+pp", "p+ctrl+x", "f13", "ctrl+ä"] {
            assert_eq!(parsed(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_shifted_symbol_is_known_by_its_key() {
        let pressed = |key, ctrl, alt, shift| Chord::pressed(key, ctrl, alt, shift, false).map(|chord| chord.to_string());
        assert_eq!(pressed("+", false, true, false).as_deref(), Some("alt+shift+="), "Windows leaves out the Shift");
        assert_eq!(pressed("_", false, true, true).as_deref(), Some("alt+shift+-"));
        assert_eq!(pressed("!", true, false, true).as_deref(), Some("ctrl+shift+1"));
        assert_eq!(pressed("=", true, false, false).as_deref(), Some("ctrl+="));
        assert_eq!(pressed("P", true, false, true).as_deref(), Some("ctrl+shift+p"));
        assert_eq!(pressed("shift", false, false, true), None, "a modifier alone is not a chord");
        assert_eq!(SHIFTED[0].len(), SHIFTED[1].len());
    }

    #[test]
    fn every_default_can_be_read_and_none_is_used_twice() {
        for mac in [true, false] {
            let written = ACTIONS.iter().filter(|about| !about.keys[usize::from(!mac)].is_empty()).count();
            let keys = Keys::new(mac, &Own::new());
            assert_eq!((keys.actions.len(), keys.problems.len()), (written, 0));
        }
        assert_eq!(does(&Keys::new(true, &Own::new()), "cmd+d"), Some("split_right"));
        assert_eq!(does(&Keys::new(false, &Own::new()), "alt+shift+="), Some("split_right"));
    }

    #[test]
    fn the_users_keys_replace_the_defaults() {
        let keys = Keys::new(false, &own(&[("split_right", Some("ctrl+shift+r")), ("close_pane", None)]));
        assert_eq!(does(&keys, "ctrl+shift+r"), Some("split_right"));
        assert_eq!(does(&keys, "alt+shift+="), None);
        assert_eq!(does(&keys, "ctrl+shift+w"), None);
        let keys = Keys::new(false, &own(&[("split_right", Some("ctrl+shift+w"))]));
        assert_eq!(does(&keys, "ctrl+shift+w"), Some("split_right"), "also when another action had it by default");
        assert!(keys.problems.is_empty());
    }

    #[test]
    fn a_mistake_is_reported_and_the_default_stays() {
        let keys = Keys::new(false, &own(&[("split_rihgt", Some("ctrl+r")), ("close_pane", Some("ctrl+nope"))]));
        assert_eq!(does(&keys, "ctrl+shift+w"), Some("close_pane"));
        assert_eq!(keys.problems.len(), 2);
        assert!(keys.problems.iter().any(|text| text.contains("split_rihgt")) && keys.problems.iter().any(|text| text.contains("ctrl+nope")));
    }

    #[test]
    fn a_key_is_labelled_as_each_system_does() {
        let label = |chord, mac| Chord::parse(chord).unwrap().label(mac);
        assert_eq!(label("cmd+shift+d", true), "⇧⌘D");
        assert_eq!(label("alt+cmd+left", true), "⌥⌘←");
        assert_eq!(label("ctrl+shift+d", false), "Ctrl+Shift+D");
        assert_eq!(label("alt+shift+=", false), "Alt+Shift+=");
    }

    #[test]
    fn a_new_key_is_taken_from_the_action_that_had_it() {
        let (keys, taken) = rebind(false, &Own::new(), Action::SplitRight, Chord::parse("ctrl+shift+f"));
        assert_eq!(keys, own(&[("split_right", Some("ctrl+shift+f")), ("find", None)]));
        assert_eq!(taken, Some(Action::Find));
        assert_eq!(Keys::new(false, &keys).of(Action::Find), None);
    }

    #[test]
    fn going_back_to_the_default_leaves_nothing_in_the_settings() {
        let before = own(&[("palette", Some("cmd+k")), ("clear", None)]);
        let (keys, taken) = rebind(true, &before, Action::Palette, Chord::parse("shift+cmd+p"));
        assert_eq!((keys, taken), (own(&[("clear", None)]), None));
        assert!(rebind(false, &own(&[("new_folder", Some("ctrl+n"))]), Action::NewFolder, None).0.is_empty(), "it has none by default");
        assert_eq!(rebind(false, &Own::new(), Action::ClosePane, None).0, own(&[("close_pane", None)]));
    }
}

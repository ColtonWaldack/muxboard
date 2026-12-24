//! The user's settings: `config.json` in the data folder.

use serde::{de::Error, Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::Path;

pub const FILE: &str = "config.json";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Config {
    /// Key overrides by action name, such as `"split_right": "ctrl+shift+r"`.
    /// Null removes the default binding.
    pub keymap: BTreeMap<String, Option<String>>,
    #[serde(deserialize_with = "sound")]
    pub notification_sound: Sound,
    /// The shell for new terminals, with its arguments. Empty means the system's own.
    pub shell: Vec<String>,
    /// What a new worktree can start with, besides a shell.
    pub start: Vec<Start>,
    /// The font for terminals. Empty means the system's monospaced font.
    pub font_family: String,
    pub font_size: f32,
    /// The size of the whole interface, where 1 is normal.
    pub ui_zoom: f32,
    /// How many lines each terminal keeps to scroll back to.
    pub scrollback: u32,
    pub theme: Theme,
    /// Whether the sidebar shows the colors of its folders.
    pub folder_colors: bool,
    /// The program that opens files, with its arguments. `{file}` and `{line}` stand for what
    /// was clicked. Empty means VS Code if it is there, else a plain text editor.
    pub editor: Vec<String>,
    /// Let shells report their folder and the command in progress. Applies to new terminals.
    pub shell_integration: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    Dark,
    Light,
    System,
}

/// What to play when an agent needs you. `System` is the sound that desktop notifications have.
/// The window makes the others itself, in crates/window/src/sound.rs.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Sound {
    None,
    System,
    Chime,
    Bell,
    Ping,
    Marimba,
    Pluck,
    Knock,
    Pop,
    Rise,
}

/// Up to 0.3 there was one sound, which was on or off.
fn sound<'de, D: Deserializer<'de>>(from: D) -> Result<Sound, D::Error> {
    match Value::deserialize(from)? {
        Value::Bool(true) => Ok(Sound::System),
        Value::Bool(false) => Ok(Sound::None),
        name => Sound::deserialize(name).map_err(D::Error::custom),
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Start {
    pub name: String,
    pub command: String,
}

impl Default for Config {
    fn default() -> Config {
        let start = |name: &str, command: &str| Start { name: name.into(), command: command.into() };
        Config {
            keymap: BTreeMap::new(),
            notification_sound: Sound::None,
            shell: vec![],
            start: vec![start("Claude Code", "claude"), start("Codex", "codex")],
            font_family: String::new(),
            font_size: 13.0,
            ui_zoom: 1.0,
            scrollback: 10_000,
            theme: Theme::Dark,
            folder_colors: true,
            editor: vec![],
            shell_integration: true,
        }
    }
}

impl Config {
    /// With sizes that leave the window usable.
    pub fn within_limits(self) -> Config {
        Config {
            font_size: self.font_size.clamp(6.0, 72.0),
            ui_zoom: self.ui_zoom.clamp(0.5, 3.0),
            scrollback: self.scrollback.min(100_000),
            ..self
        }
    }
}

/// Loads the settings. A missing file means defaults. A file that cannot be read also means
/// defaults, and comes with a notice for the user; the file itself is left alone.
pub fn load(dir: &Path) -> (Config, Option<String>) {
    let text = match std::fs::read_to_string(dir.join(FILE)) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return (Config::default(), None),
        Err(err) => return (Config::default(), Some(format!("{FILE} could not be read: {err}"))),
    };
    match serde_json::from_str::<Config>(text.trim_start_matches('\u{feff}')) {
        Ok(config) => (config.within_limits(), None),
        Err(err) => (Config::default(), Some(format!("{FILE} was ignored because it is not valid: {err}"))),
    }
}

/// Changes some settings and leaves the rest of the file as it is. Nothing is written if the
/// file has a mistake in it, or would get one.
pub fn change(dir: &Path, changes: Map<String, Value>) -> Result<(), String> {
    let file = dir.join(FILE);
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => "{}".to_string(),
        Err(err) => return Err(format!("{FILE} could not be read: {err}")),
    };
    let mut settings: Map<String, Value> = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|err| format!("{FILE} has a mistake in it, so nothing was changed: {err}"))?;
    settings.extend(changes);
    Config::deserialize(&settings).map_err(|err| format!("{FILE} was not changed: {err}"))?;
    let text = serde_json::to_string_pretty(&settings).map_err(|err| err.to_string())?;
    // It can be a link to where someone keeps their settings, which has to stay one.
    let file = file.canonicalize().unwrap_or(file);
    let new = file.with_extension("json.new");
    // In one step, so that nobody ever finds half of it.
    std::fs::write(&new, text)
        .and_then(|()| std::fs::rename(&new, &file))
        .map_err(|err| format!("{FILE} could not be written: {err}"))
}

/// Makes sure there is a settings file, with the defaults to start from. Returns its path.
pub fn create(dir: &Path) -> std::io::Result<std::path::PathBuf> {
    let file = dir.join(FILE);
    match std::fs::File::create_new(&file) {
        Ok(new) => serde_json::to_writer_pretty(new, &Config::default())?,
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(err) => return Err(err),
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn dir_with(name: &str, text: Option<&str>) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mb-config-{name}"));
        std::fs::create_dir_all(&dir).unwrap();
        let _ = std::fs::remove_file(dir.join(FILE));
        if let Some(text) = text {
            std::fs::write(dir.join(FILE), text).unwrap();
        }
        dir
    }

    #[test]
    fn a_missing_file_means_defaults_without_a_notice() {
        assert_eq!(load(&dir_with("missing", None)), (Config::default(), None));
    }

    #[test]
    fn keymap_entries_are_read_and_null_is_kept() {
        let dir = dir_with("keymap", Some(r#"{"keymap":{"split_right":"ctrl+shift+r","close_pane":null}}"#));
        let (config, notice) = load(&dir);
        assert_eq!(notice, None);
        assert_eq!(config.keymap["split_right"], Some("ctrl+shift+r".to_string()));
        assert_eq!(config.keymap["close_pane"], None);
    }

    #[test]
    fn settings_left_out_keep_their_defaults() {
        let (config, _) = load(&dir_with("partial", Some(r#"{"notification_sound":"bell"}"#)));
        assert_eq!(config, Config { notification_sound: Sound::Bell, ..Config::default() });
        assert!(config.shell_integration);
    }

    #[test]
    fn the_sound_is_one_of_a_list_and_can_still_be_on_or_off_as_it_was_before() {
        let read = |sound: &str| load(&dir_with("sound", Some(&format!(r#"{{"notification_sound":{sound}}}"#))));
        for (written, sound) in [(r#""marimba""#, Sound::Marimba), (r#""none""#, Sound::None), ("true", Sound::System), ("false", Sound::None)] {
            assert_eq!(read(written), (Config { notification_sound: sound, ..Config::default() }, None), "{written}");
        }
        let (_, notice) = read(r#""loud""#);
        assert!(notice.as_ref().is_some_and(|text| text.contains("loud") && text.contains("marimba")), "it says what there is: {notice:?}");
    }

    #[test]
    fn the_window_is_dark_and_its_folders_colored_unless_the_user_says_otherwise() {
        let read = |text| load(&dir_with("look", Some(text))).0;
        assert_eq!((read("{}").theme, read("{}").folder_colors), (Theme::Dark, true));
        let own = read(r#"{"theme":"system","folder_colors":false}"#);
        assert_eq!((own.theme, own.folder_colors), (Theme::System, false));
        assert_eq!(read(r#"{"theme":"light"}"#).theme, Theme::Light);
    }

    #[test]
    fn sizes_that_would_make_the_window_unusable_are_pulled_back() {
        let wild = r#"{"font_size":900,"ui_zoom":0,"scrollback":4000000000}"#;
        let (config, notice) = load(&dir_with("wild", Some(wild)));
        assert_eq!((config.font_size, config.ui_zoom, config.scrollback), (72.0, 0.5, 100_000));
        assert_eq!(notice, None);
    }

    #[test]
    fn a_settings_file_is_written_only_where_there_is_none() {
        let dir = dir_with("create", None);
        assert_eq!(create(&dir).unwrap(), dir.join(FILE));
        assert_eq!(load(&dir), (Config::default(), None));
        std::fs::write(dir.join(FILE), "{ mine").unwrap();
        create(&dir).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), "{ mine");
    }

    fn changes(json: &str) -> Map<String, Value> {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn a_change_leaves_everything_else_in_the_file() {
        let dir = dir_with("change", Some(r#"{"no_such_setting":14,"font_size":16,"shell":["bash"]}"#));
        change(&dir, changes(r#"{"font_size":18.5,"notification_sound":"chime"}"#)).unwrap();
        let (config, notice) = load(&dir);
        let shell = vec!["bash".to_string()];
        assert_eq!((config, notice), (Config { font_size: 18.5, notification_sound: Sound::Chime, shell, ..Config::default() }, None));
        assert!(std::fs::read_to_string(dir.join(FILE)).unwrap().contains("no_such_setting"));
    }

    #[test]
    fn a_change_makes_the_file_if_there_is_none_and_writes_only_itself() {
        let dir = dir_with("change-missing", None);
        change(&dir, changes(r#"{"scrollback":500}"#)).unwrap();
        assert_eq!(load(&dir).0, Config { scrollback: 500, ..Config::default() });
        assert!(!std::fs::read_to_string(dir.join(FILE)).unwrap().contains("font_size"));
    }

    #[test]
    fn a_change_that_makes_no_sense_or_a_broken_file_leaves_the_file_alone() {
        for (name, before, wanted) in [("type", r#"{"font_size":16}"#, r#"{"font_size":"big"}"#), ("broken", "{ mine", r#"{"font_size":16}"#)] {
            let dir = dir_with(&format!("change-{name}"), Some(before));
            assert!(change(&dir, changes(wanted)).is_err_and(|why| why.contains(FILE)), "{name}");
            assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), before);
        }
    }

    #[test]
    fn whoever_reads_the_file_during_a_change_sees_all_of_it() {
        let dir = dir_with("change-whole", Some(r#"{"font_size":16}"#));
        let file = dir.join(FILE);
        let done = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|scope| {
            let reader = scope.spawn(|| {
                while !done.load(std::sync::atomic::Ordering::Relaxed) {
                    // Windows can refuse to open it for a moment, but not show a part of it.
                    if let Ok(text) = std::fs::read_to_string(&file) {
                        assert!(serde_json::from_str::<Value>(&text).is_ok(), "read {text:?}");
                    }
                }
            });
            for size in 0..300 {
                change(&dir, changes(&format!(r#"{{"font_size":{}}}"#, 10 + size % 20))).unwrap();
            }
            done.store(true, std::sync::atomic::Ordering::Relaxed);
            reader.join().unwrap();
        });
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "nothing is left beside it");
    }

    #[test]
    #[cfg(unix)]
    fn a_link_to_the_settings_stays_a_link() {
        let dir = dir_with("change-link", None);
        let kept = dir_with("change-link-kept", Some("{}"));
        std::os::unix::fs::symlink(kept.join(FILE), dir.join(FILE)).unwrap();
        change(&dir, changes(r#"{"font_size":16}"#)).unwrap();
        assert!(dir.join(FILE).is_symlink());
        assert_eq!(load(&kept).0.font_size, 16.0);
    }

    #[test]
    fn unknown_settings_are_ignored() {
        let dir = dir_with("unknown", Some(r#"{"no_such_setting":14}"#));
        assert_eq!(load(&dir), (Config::default(), None));
    }

    #[test]
    fn an_invalid_file_means_defaults_and_is_reported_but_not_touched() {
        let dir = dir_with("invalid", Some("{ nope"));
        let (config, notice) = load(&dir);
        assert_eq!(config, Config::default());
        assert!(notice.is_some_and(|text| text.contains(FILE)));
        assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), "{ nope");
    }
}

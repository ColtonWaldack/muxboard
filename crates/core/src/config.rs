//! The user's settings: `config.json` in the data folder.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub const FILE: &str = "config.json";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Config {
    /// Key overrides by action name, such as `"split_right": "ctrl+shift+r"`.
    /// Null removes the default binding.
    pub keymap: BTreeMap<String, Option<String>>,
    /// Play a sound with desktop notifications.
    pub notification_sound: bool,
    /// The shell for new terminals, with its arguments. Empty means the system's own.
    pub shell: Vec<String>,
    /// Let shells report their folder and the command in progress. Applies to new terminals.
    pub shell_integration: bool,
}

impl Default for Config {
    fn default() -> Config {
        Config { keymap: BTreeMap::new(), notification_sound: false, shell: vec![], shell_integration: true }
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
    match serde_json::from_str(&text) {
        Ok(config) => (config, None),
        Err(err) => (Config::default(), Some(format!("{FILE} was ignored because it is not valid: {err}"))),
    }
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
        let (config, _) = load(&dir_with("partial", Some(r#"{"notification_sound":true}"#)));
        assert_eq!(config, Config { notification_sound: true, ..Config::default() });
        assert!(config.shell_integration);
    }

    #[test]
    fn unknown_settings_are_ignored() {
        let dir = dir_with("unknown", Some(r#"{"font_size":14}"#));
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

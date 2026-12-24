//! What the window remembers for itself from one start to the next: `window.json` in the data folder.

use muxboard_core::model::Id;
use serde::{Deserialize, Serialize};
use std::path::Path;

const FILE: &str = "window.json";

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Memo {
    /// The tab that was on screen.
    pub tab: Option<Id>,
    /// Steps that the text was made larger or smaller by, on top of the size in the settings.
    pub zoom: i32,
    /// What the last new worktree was started with.
    pub start: Option<String>,
}

impl Memo {
    /// Without a file, or with one that cannot be read, nothing is remembered.
    pub fn load(dir: &Path) -> Memo {
        let text = std::fs::read_to_string(dir.join(FILE)).unwrap_or_default();
        serde_json::from_str(&text).unwrap_or_default()
    }

    /// Losing it does no harm, so nobody is told when it cannot be written.
    pub fn save(&self, dir: &Path) {
        let _ = serde_json::to_vec(self).map(|text| std::fs::write(dir.join(FILE), text));
    }
}

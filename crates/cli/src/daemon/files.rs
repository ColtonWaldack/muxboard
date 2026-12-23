//! Finds the files that a pane's output names, so that they can be clicked.

use muxboard_core::scanner::folder_from_url;
use muxboard_core::{gitx, paths};
use serde_json::{json, Value};
use std::path::Path;

/// More names than this are not looked at in one go.
pub const MAX_NAMES: usize = 100;

/// The file or folder that `name` stands for in a pane, tried from each of `bases`.
pub fn find(name: &str, bases: &[String], home: &Path) -> Value {
    let name = if name.starts_with("file://") { folder_from_url(name).unwrap_or_default() } else { name.to_string() };
    if name.is_empty() {
        return Value::Null;
    }
    let from = |base: &String| {
        // With a base inside WSL the home folder in there is not known.
        let path = match name.strip_prefix("~/").or(name.strip_prefix("~\\")) {
            Some(rest) => home.join(rest),
            None => Path::new(base).join(gitx::native(&name, base)),
        };
        let path = gitx::plain(&path);
        let text = path.to_string_lossy().into_owned();
        // Never another computer than the one this pane is about: see `paths::host`.
        if paths::host(&text).is_some_and(|host| paths::host(base) != Some(host)) {
            return None;
        }
        let about = path.metadata().ok().filter(|about| about.is_file() || about.is_dir())?;
        Some(json!({ "path": text, "folder": about.is_dir() }))
    };
    bases.iter().find_map(from).unwrap_or_default()
}

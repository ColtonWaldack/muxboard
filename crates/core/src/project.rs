//! The project file `.muxboard.json`, and which of its versions the user has approved.
//!
//! Anyone who can commit to a repo can change this file, and what it holds gets run. So nothing
//! in it is used before the user has seen and approved that exact text.

use crate::model::Dir;
use crate::paths::same_path;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::io;
use std::path::Path;

pub const FILE: &str = ".muxboard.json";
pub const MAX_SIZE: u64 = 64 * 1024;
const TRUST_FILE: &str = "trusted.json";
/// How many approved versions are kept per repo. Worktrees on different branches may differ.
const MAX_VERSIONS: usize = 10;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct Project {
    /// Named commands for the command palette.
    pub commands: Vec<ProjectCommand>,
    pub worktree: NewWorktree,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ProjectCommand {
    pub name: String,
    pub command: String,
    /// Ask before running it.
    #[serde(default)]
    pub confirm: bool,
}

/// What happens in a worktree that muxboard has just made.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct NewWorktree {
    /// Runs in the first pane, before anything else.
    pub setup: Option<String>,
    /// More panes, each split off the one before it.
    pub layout: Vec<LayoutStep>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct LayoutStep {
    pub split: Dir,
    #[serde(default)]
    pub run: Option<String>,
}

impl NewWorktree {
    pub fn is_empty(&self) -> bool {
        *self == NewWorktree::default()
    }
}

pub fn parse(text: &str) -> Result<Project, String> {
    let project: Project = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|err| err.to_string())?;
    let mut names = BTreeSet::new();
    for ProjectCommand { name, command, .. } in &project.commands {
        if name.trim().is_empty() {
            return Err("a command has no name".into());
        }
        if command.trim().is_empty() {
            return Err(format!("the command {name} is empty"));
        }
        if !names.insert(name) {
            return Err(format!("two commands are called {name}"));
        }
    }
    let shown = project.commands.iter().flat_map(|c| [&c.name, &c.command]);
    let run = project.worktree.layout.iter().filter_map(|step| step.run.as_ref());
    if let Some(text) = shown.chain(&project.worktree.setup).chain(run).find(|text| text.chars().any(is_invisible)) {
        return Err(format!("there are invisible characters or line breaks in {:?}", text));
    }
    Ok(project)
}

/// Characters that make a command or an address something else than it seems to be when it is shown.
pub fn is_invisible(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

/// The versions of project files that the user has approved, by repo.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Trust(Vec<(String, Vec<String>)>);

impl Trust {
    /// Loads what was approved. A file that cannot be read means that nothing was.
    pub fn load(dir: &Path) -> Trust {
        let text = std::fs::read_to_string(dir.join(TRUST_FILE)).unwrap_or_default();
        serde_json::from_str(&text).unwrap_or_default()
    }

    pub fn allows(&self, root: &str, text: &str) -> bool {
        let versions = self.0.iter().filter(|(repo, _)| same_path(repo, root)).flat_map(|(_, versions)| versions);
        versions.into_iter().any(|version| version == text)
    }

    /// Approves `text` for the repo at `root` and saves that.
    pub fn allow(&mut self, dir: &Path, root: &str, text: &str) -> io::Result<()> {
        let at = self.0.iter().position(|(repo, _)| same_path(repo, root)).unwrap_or_else(|| {
            self.0.push((root.to_string(), vec![]));
            self.0.len() - 1
        });
        let versions = &mut self.0[at].1;
        versions.retain(|version| version != text);
        versions.push(text.to_string());
        versions.drain(..versions.len().saturating_sub(MAX_VERSIONS));
        let temp = dir.join(format!("{TRUST_FILE}.tmp"));
        std::fs::write(&temp, serde_json::to_vec(self)?)?;
        std::fs::rename(temp, dir.join(TRUST_FILE))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mb-project-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_full_file_is_read() {
        let project = parse(
            r#"{
                "$schema": "ignored",
                "commands": [
                    { "name": "Tests", "command": "npm test" },
                    { "name": "Reset database", "command": "npm run db:reset", "confirm": true, "icon": "ignored" }
                ],
                "worktree": {
                    "setup": "npm ci",
                    "layout": [{ "split": "right", "run": "npm run dev" }, { "split": "down" }]
                }
            }"#,
        )
        .unwrap();
        assert_eq!(project.commands.len(), 2);
        assert_eq!((project.commands[0].confirm, project.commands[1].confirm), (false, true));
        assert_eq!(project.worktree.setup.as_deref(), Some("npm ci"));
        assert_eq!(project.worktree.layout[0], LayoutStep { split: Dir::Right, run: Some("npm run dev".into()) });
        assert_eq!(project.worktree.layout[1], LayoutStep { split: Dir::Down, run: None });
    }

    #[test]
    fn everything_in_it_is_optional() {
        let project = parse("{}").unwrap();
        assert_eq!(project, Project::default());
        assert!(project.worktree.is_empty());
        assert!(parse("\u{feff}{}").is_ok(), "some editors on Windows put a mark at the start");
    }

    #[test]
    fn a_mistake_is_explained() {
        for (text, about) in [
            ("{", "line 1"),
            (r#"{"commands":[{"name":"x"}]}"#, "command"),
            (r#"{"commands":[{"name":" ","command":"x"}]}"#, "name"),
            (r#"{"commands":[{"name":"x","command":""}]}"#, "x"),
            (r#"{"commands":[{"name":"x","command":"a"},{"name":"x","command":"b"}]}"#, "two commands"),
        ] {
            let said = parse(text).unwrap_err();
            assert!(said.contains(about), "{text}: {said}");
        }
    }

    #[test]
    fn a_command_cannot_hide_part_of_itself() {
        // A line break would run a second command, and the others change what is shown.
        for hidden in ["\\n", "\\r", "\\u001b[8m", "\\u202e", "\\u2066", "\\u200b"] {
            for file in [
                format!(r#"{{"commands":[{{"name":"x","command":"ls {hidden}rm"}}]}}"#),
                format!(r#"{{"commands":[{{"name":"x{hidden}","command":"ls"}}]}}"#),
                format!(r#"{{"worktree":{{"setup":"ls {hidden}rm"}}}}"#),
                format!(r#"{{"worktree":{{"layout":[{{"split":"right","run":"ls {hidden}rm"}}]}}}}"#),
            ] {
                assert!(parse(&file).is_err_and(|said| said.contains("invisible")), "{file}");
            }
        }
    }

    #[test]
    fn only_the_approved_text_is_trusted_and_only_in_its_repo() {
        let dir = temp_dir("trust");
        let mut trust = Trust::load(&dir);
        assert!(!trust.allows("/code/app", "{}"));
        trust.allow(&dir, "/code/app", "{}").unwrap();
        let trust = Trust::load(&dir);
        assert!(trust.allows("/code/app", "{}"));
        assert!(trust.allows("/code/app/", "{}"));
        assert!(!trust.allows("/code/app", "{} "), "any edit has to be approved again");
        assert!(!trust.allows("/code/other", "{}"));
    }

    #[test]
    fn a_few_versions_stay_approved_and_the_oldest_is_dropped() {
        let dir = temp_dir("versions");
        let mut trust = Trust::default();
        for n in 0..=MAX_VERSIONS {
            trust.allow(&dir, "/code/app", &n.to_string()).unwrap();
        }
        trust.allow(&dir, "/code/app", "1").unwrap();
        assert!(!trust.allows("/code/app", "0"));
        assert!((1..=MAX_VERSIONS).all(|n| trust.allows("/code/app", &n.to_string())));
    }

    #[test]
    fn a_damaged_trust_file_trusts_nothing() {
        let dir = temp_dir("damaged");
        std::fs::write(dir.join(TRUST_FILE), "[[\"/code/app\"").unwrap();
        assert_eq!(Trust::load(&dir), Trust::default());
    }
}

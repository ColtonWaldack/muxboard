//! What the window says about a branch name before a worktree is made for it.

use crate::gitx::Branches;
use crate::search::search;
use serde::{Deserialize, Serialize};

/// A repo's branches as the daemon tells them.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Known {
    #[serde(flatten)]
    pub all: Branches,
    /// Those that are checked out somewhere, which git does only once.
    pub open: Vec<String>,
    /// None if the repo has no commits yet.
    pub current: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    pub name: String,
    pub note: String,
}

impl Known {
    pub fn is_open(&self, name: &str) -> bool {
        self.open.iter().any(|open| open == name)
    }

    /// The branches that fit what was typed, by their local names.
    pub fn suggest(&self, typed: &str) -> Vec<Suggestion> {
        let note = |name: &String| if self.is_open(name) { "has a worktree".to_string() } else { String::new() };
        let mut found: Vec<Suggestion> = self.all.local.iter().map(|name| Suggestion { name: name.clone(), note: note(name) }).collect();
        for (remote, name) in self.all.remote.iter().filter_map(|branch| branch.split_once('/')) {
            if found.iter().all(|other| other.name != name) {
                found.push(Suggestion { name: name.to_string(), note: format!("on {remote}") });
            }
        }
        // The name of the remote can be typed as well.
        let of_remote = |branch: &String| typed.strip_prefix(branch.split_once('/')?.0)?.strip_prefix('/');
        let typed = self.all.remote.iter().find_map(of_remote).unwrap_or(typed);
        let names: Vec<&str> = found.iter().map(|one| one.name.as_str()).collect();
        search(&names, typed).into_iter().map(|at| found[at].clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known() -> Known {
        let list = |names: &[&str]| names.iter().map(|name| name.to_string()).collect();
        Known {
            all: Branches {
                local: list(&["feat/receipt-ocr", "main", "fix/receipt-total"]),
                remote: list(&["origin/main", "origin/receipt-export", "fork/receipt-export"]),
            },
            open: list(&["main"]),
            current: Some("main".into()),
        }
    }

    #[test]
    fn part_of_a_name_suggests_branches_by_their_local_names() {
        let names = |typed| known().suggest(typed).into_iter().map(|one| one.name).collect::<Vec<_>>();
        let all = ["receipt-export", "feat/receipt-ocr", "fix/receipt-total"];
        assert_eq!(names("receipt"), all, "a name that starts with it wins, and nothing is listed twice");
        assert_eq!(names("origin/rec"), all, "with the remote's name in front");
        assert_eq!(names("ocr feat"), ["feat/receipt-ocr"]);
        assert_eq!(names("rtotal"), ["fix/receipt-total"]);
    }

    #[test]
    fn a_suggestion_says_where_the_branch_is() {
        let notes = |typed| known().suggest(typed).into_iter().map(|one| one.note).collect::<Vec<_>>();
        assert_eq!(notes("main"), ["has a worktree"]);
        assert_eq!(notes("export"), ["on origin"]);
        assert_eq!(notes("ocr"), [""]);
    }

    #[test]
    fn the_daemons_answer_is_read() {
        let answer = r#"{"local":["main"],"remote":["origin/x"],"open":[],"current":null}"#;
        let read: Known = serde_json::from_str(answer).unwrap();
        assert_eq!((read.all.local, read.all.remote, read.current), (vec!["main".to_string()], vec!["origin/x".to_string()], None));
    }
}

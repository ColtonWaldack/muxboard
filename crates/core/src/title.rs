//! What an agent's session is about, for naming its tab.
//!
//! Agents put it in the terminal's title, next to a mark that shows whether they are busy, and
//! put their own name there while they do not know it yet.

use crate::scanner::clean_text;
use crate::shellint::program_name;

/// Longest title taken from a prompt.
const PROMPT_CHARS: usize = 48;

/// Whether a command line starts an agent.
pub fn is_agent(command_line: &str) -> bool {
    let mut program: Option<String> = None;
    let (mut word, mut quote) = (String::new(), None);
    for c in command_line.chars().chain([' ']) {
        match quote {
            Some(open) if c == open => quote = None,
            Some(_) => word.push(c),
            None if c == '\'' || c == '"' => quote = Some(c),
            None if c.is_whitespace() || ";&|".contains(c) => {
                let variable = word.split_once('=').is_some_and(|(name, _)| !name.contains(['/', '\\']));
                if !word.is_empty() && !variable {
                    program.get_or_insert(word);
                }
                word = String::new();
                if !c.is_whitespace() {
                    program = None; // Another command follows, as in `cd app && claude`.
                }
            }
            None => word.push(c),
        }
    }
    program.is_some_and(|program| ["claude", "codex"].contains(&program_name(&program).as_str()))
}

/// The session's title in a terminal title. None for one that only names a program or a folder.
pub fn of_session(terminal_title: &str, folder: &str) -> Option<String> {
    let mark = |c: char| c.is_whitespace() || c == '*' || (!c.is_ascii() && !c.is_alphanumeric());
    let title = clean_text(terminal_title.trim_start_matches(mark));
    let here = folder.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or_default();
    let names_only = ["", "claude", "claude code", "codex", &here.to_lowercase()].contains(&title.to_lowercase().as_str());
    let drive = title.as_bytes().get(1..3).is_some_and(|start| start == b":\\" || start == b":/");
    let host = title.split_whitespace().next().is_some_and(|first| first.contains('@') && first.ends_with(':'));
    let path = title.starts_with(['/', '~']) || drive || host;
    (!names_only && !path).then_some(title)
}

/// A title made of a prompt, for agents that make none themselves.
pub fn of_prompt(prompt: &str) -> Option<String> {
    let first = clean_text(prompt.lines().find(|line| !line.trim().is_empty())?);
    if first.starts_with(['/', '!', '#']) || first.chars().count() < 4 {
        return None; // A command to the agent, or an answer to a question.
    }
    if first.chars().count() <= PROMPT_CHARS {
        return Some(first);
    }
    let cut: String = first.chars().take(PROMPT_CHARS).collect();
    let words = cut.rsplit_once(' ').map_or(cut.as_str(), |(words, _)| words);
    Some(format!("{words}…"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_is_recognised_in_a_command_line() {
        for line in [
            "claude",
            "claude --continue",
            "cd 'C:/code; x'; claude --model haiku",
            "npm ci && codex",
            "$env:X = '1'; Claude.exe -c",
            "FOO=1 BAR=2 /usr/local/bin/claude -p hi",
            r"& 'C:\Program Files\x\claude.exe'",
        ] {
            assert!(is_agent(line), "{line}");
        }
        for line in ["", "vim claude.md", "claude; ls", "echo 'x; claude'", "npm run codex-tests", "git commit -m claude"] {
            assert!(!is_agent(line), "{line}");
        }
    }

    #[test]
    fn a_session_title_comes_without_the_mark_in_front() {
        // As Claude Code 2.1 sends them.
        let folder = r"C:\code\ledger";
        assert_eq!(of_session("◑ Parsing quoted fields in CSV", folder).as_deref(), Some("Parsing quoted fields in CSV"));
        assert_eq!(of_session("✳ Größe ändern", folder).as_deref(), Some("Größe ändern"));
        assert_eq!(of_session("⠐ [WIP] \"fix\" it", folder).as_deref(), Some("[WIP] \"fix\" it"));
        assert_eq!(of_session("* 3 failing tests", folder).as_deref(), Some("3 failing tests"));
    }

    #[test]
    fn a_title_that_says_nothing_about_the_session_is_not_one() {
        for nothing in ["", "✳ Claude Code", "claude", "◑ Codex", "⠋ ledger", r"C:\Program Files\PowerShell\7\pwsh.exe", "~/code", "/home/x", "me@host: ~/code", "✳"] {
            assert_eq!(of_session(nothing, r"C:\code\ledger"), None, "{nothing:?}");
        }
    }

    #[test]
    fn a_prompt_gives_its_first_line_cut_at_a_word() {
        assert_eq!(of_prompt("  Fix the CSV export\nIt drops the header.").as_deref(), Some("Fix the CSV export"));
        let long = "Please add an import for bank statements that skips the rows we have already seen";
        assert_eq!(of_prompt(long).as_deref(), Some("Please add an import for bank statements that…"));
        assert_eq!(of_prompt(&"x".repeat(200)).unwrap().chars().count(), PROMPT_CHARS + 1);
        for nothing in ["", " \n ", "/clear", "/model opus", "!ls", "y"] {
            assert_eq!(of_prompt(nothing), None, "{nothing:?}");
        }
    }
}

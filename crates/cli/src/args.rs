//! Reads the command line. `HELP` says what there is.

use crate::hooks::Agent;
use muxboard_core::model::{Dir, Id, NeedKind};

#[derive(Debug, PartialEq)]
pub enum Command {
    Notify { pane: Option<Id>, kind: NeedKind, text: String },
    SetStatus { pane: Option<Id>, key: String, text: String },
    ClearStatus { pane: Option<Id>, key: String },
    Split { pane: Option<Id>, dir: Dir, command: Vec<String> },
    NewTab { workspace: Option<Id>, name: Option<String>, command: Vec<String> },
    RenameTab { pane: Option<Id>, name: String },
    Send { pane: Option<Id>, text: String, enter: bool },
    List { json: bool },
    InstallHooks { agent: Agent, dry_run: bool },
    UninstallHooks { agent: Agent },
    ShowHooks { agent: Agent },
    Stop,
    Daemon,
    Help,
    Version,
}

pub const HELP: &str = "\
Drives muxboard from scripts and agent hooks. Inside a pane, commands act on that pane.

Usage: muxboard <command>

  notify <text>...            Mark a pane as needing you
      --kind <kind>             permission: it waits for an answer
                                done: only until you look (the default)
  status set <key> <text>     Show a short text on a tab's row
  status clear <key>          Remove it
  split <right|down>          Split a pane, and print the new pane's number
      -- <command>...           What to run in it, instead of what the split pane runs
  tab new                     Open a tab, and print its pane's number
      --name <name>             What to call it
      --workspace <number>      The project it belongs to
      -- <command>...           What to run in it, instead of your shell
  tab rename [<name>...]      Name a pane's tab. Without a name it goes by its agent's session again
  send <text>                 Type text into a pane
      --enter                   Press Enter after it
  list                        List every pane with its number and state
      --json                    With everything there is to know
  hooks install <agent>       Add muxboard's hooks to the settings of claude or codex
      --dry-run                 Show what would be added, and change nothing
  hooks uninstall <agent>     Remove them
  hooks show <agent>          Say which are there
  stop                        End the background process, and with it every terminal
  daemon                      Run the background process that owns the terminals

  --pane <number>             The pane for notify, status, split, tab rename and send,
                              if not the one it is called from
  --                          What follows is text, even if it starts with a dash
  -h, --help                  Show this
  -V, --version               Show the version
";

/// What to do, or what is wrong with how it was asked for.
pub fn parse(args: &[String]) -> Result<Command, String> {
    let mut parts = args.splitn(2, |arg| arg == "--").map(<[String]>::to_vec);
    let mut line = Line { words: parts.next().unwrap_or_default(), rest: parts.next().unwrap_or_default() };
    if line.flag("--help") || line.flag("-h") {
        return Ok(Command::Help);
    }
    if line.flag("--version") || line.flag("-V") {
        return Ok(Command::Version);
    }
    // Options are taken out before the words around them are read.
    let command = match line.word("a command")?.as_str() {
        "help" => return Ok(Command::Help),
        "notify" => Command::Notify {
            pane: line.number("--pane")?,
            kind: match line.option("--kind")? {
                Some(kind) => choose(kind, [("done", NeedKind::Done), ("permission", NeedKind::Permission)])?,
                None => NeedKind::Done,
            },
            text: match line.words()? {
                words if words.is_empty() => return Err("expected a text".into()),
                words => words.join(" "),
            },
        },
        "status" => match line.word("set or clear")?.as_str() {
            "set" => Command::SetStatus { pane: line.number("--pane")?, key: line.word("a key")?, text: line.word("a text")? },
            "clear" => Command::ClearStatus { pane: line.number("--pane")?, key: line.word("a key")? },
            other => return Err(format!("expected set or clear, not \"{other}\"")),
        },
        "split" => Command::Split {
            pane: line.number("--pane")?,
            command: std::mem::take(&mut line.rest),
            dir: choose(line.word("right or down")?, [("right", Dir::Right), ("down", Dir::Down)])?,
        },
        "tab" => match line.word("new or rename")?.as_str() {
            "new" => Command::NewTab {
                workspace: line.number("--workspace")?,
                name: line.option("--name")?,
                command: std::mem::take(&mut line.rest),
            },
            "rename" => Command::RenameTab { pane: line.number("--pane")?, name: line.words()?.join(" ") },
            other => return Err(format!("expected new or rename, not \"{other}\"")),
        },
        "send" => Command::Send { pane: line.number("--pane")?, enter: line.flag("--enter"), text: line.word("a text")? },
        "list" => Command::List { json: line.flag("--json") },
        "hooks" => match line.word("install, uninstall or show")?.as_str() {
            "install" => Command::InstallHooks { dry_run: line.flag("--dry-run"), agent: line.agent()? },
            "uninstall" => Command::UninstallHooks { agent: line.agent()? },
            "show" => Command::ShowHooks { agent: line.agent()? },
            other => return Err(format!("expected install, uninstall or show, not \"{other}\"")),
        },
        "stop" => Command::Stop,
        "daemon" => Command::Daemon,
        other => return Err(format!("there is no command \"{other}\"")),
    };
    // Nothing may be left that was not understood.
    match line.words()?.first() {
        None => Ok(command),
        Some(word) => Err(format!("unexpected \"{word}\"")),
    }
}

fn choose<T: Copy>(given: String, [a, b]: [(&str, T); 2]) -> Result<T, String> {
    let found = [a, b].into_iter().find(|(name, _)| *name == given);
    found.map(|(_, value)| value).ok_or_else(|| format!("expected {} or {}, not \"{given}\"", a.0, b.0))
}

/// What is still to be read.
struct Line {
    words: Vec<String>,
    /// What came after `--`, where nothing is an option.
    rest: Vec<String>,
}

impl Line {
    fn flag(&mut self, name: &str) -> bool {
        let at = self.words.iter().position(|word| word == name);
        at.map(|at| self.words.remove(at)).is_some()
    }

    /// The value in `--name value` or `--name=value`.
    fn option(&mut self, name: &str) -> Result<Option<String>, String> {
        let is_it = |word: &String| word.split('=').next() == Some(name);
        let Some(at) = self.words.iter().position(is_it) else { return Ok(None) };
        if let Some((_, value)) = self.words.remove(at).split_once('=') {
            return Ok(Some(value.to_string()));
        }
        match self.words.get(at) {
            Some(value) if !is_option(value) => Ok(Some(self.words.remove(at))),
            _ => Err(format!("{name} needs a value")),
        }
    }

    fn number(&mut self, name: &str) -> Result<Option<Id>, String> {
        let Some(value) = self.option(name)? else { return Ok(None) };
        value.parse().map(Some).map_err(|_| format!("{name} needs a number, not \"{value}\""))
    }

    fn agent(&mut self) -> Result<Agent, String> {
        choose(self.word("claude or codex")?, [("claude", Agent::Claude), ("codex", Agent::Codex)])
    }

    fn word(&mut self, what: &str) -> Result<String, String> {
        match self.words.first() {
            Some(word) if is_option(word) => Err(unexpected(word)),
            Some(_) => Ok(self.words.remove(0)),
            None if self.rest.is_empty() => Err(format!("expected {what}")),
            None => Ok(self.rest.remove(0)),
        }
    }

    /// All that is left.
    fn words(&mut self) -> Result<Vec<String>, String> {
        if let Some(option) = self.words.iter().find(|word| is_option(word)) {
            return Err(unexpected(option));
        }
        Ok(self.words.drain(..).chain(self.rest.drain(..)).collect())
    }
}

fn is_option(word: &str) -> bool {
    word.len() > 1 && word.starts_with('-')
}

fn unexpected(option: &str) -> String {
    format!("unexpected \"{option}\" (text that starts with a dash goes after --)")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(line: &[&str]) -> Result<Command, String> {
        parse(&line.iter().map(|arg| arg.to_string()).collect::<Vec<_>>())
    }

    #[track_caller]
    fn reads(line: &[&str], command: Command) {
        assert_eq!(read(line), Ok(command), "{line:?}");
    }

    #[track_caller]
    fn refuses(line: &[&str], because: &str) {
        let said = read(line).expect_err(&format!("{line:?} should be refused"));
        assert!(said.contains(because), "{line:?} says: {said}");
    }

    #[test]
    fn words_become_one_text_and_options_can_be_anywhere() {
        let notify = |pane, kind, text: &str| Command::Notify { pane, kind, text: text.into() };
        reads(&["notify", "Build", "finished"], notify(None, NeedKind::Done, "Build finished"));
        reads(&["notify", "--pane", "3", "--kind", "permission", "Pick one"], notify(Some(3), NeedKind::Permission, "Pick one"));
        reads(&["notify", "Pick", "--pane=3", "one", "--kind=done"], notify(Some(3), NeedKind::Done, "Pick one"));
    }

    #[test]
    fn what_follows_two_dashes_is_never_an_option() {
        reads(&["notify", "--", "--pane", "-x"], Command::Notify { pane: None, kind: NeedKind::Done, text: "--pane -x".into() });
        reads(&["send", "--enter", "--", "--help"], Command::Send { pane: None, text: "--help".into(), enter: true });
        reads(
            &["split", "right", "--pane", "3", "--", "npm", "--help"],
            Command::Split { pane: Some(3), dir: Dir::Right, command: vec!["npm".into(), "--help".into()] },
        );
        reads(
            &["tab", "new", "--name", "Logs", "--", "tail", "--", "-f"],
            Command::NewTab { workspace: None, name: Some("Logs".into()), command: vec!["tail".into(), "--".into(), "-f".into()] },
        );
    }

    #[test]
    fn every_other_command() {
        let (tests, failing) = ("tests".to_string(), "2 failing".to_string());
        reads(&["status", "set", "tests", "2 failing"], Command::SetStatus { pane: None, key: tests.clone(), text: failing });
        reads(&["status", "set", "tests", ""], Command::SetStatus { pane: None, key: tests.clone(), text: "".into() });
        reads(&["status", "clear", "--pane", "3", "tests"], Command::ClearStatus { pane: Some(3), key: tests });
        reads(&["split", "down"], Command::Split { pane: None, dir: Dir::Down, command: vec![] });
        reads(&["tab", "new", "--workspace", "7"], Command::NewTab { workspace: Some(7), name: None, command: vec![] });
        reads(&["tab", "rename", "Fix", "it"], Command::RenameTab { pane: None, name: "Fix it".into() });
        reads(&["tab", "rename"], Command::RenameTab { pane: None, name: "".into() });
        reads(&["send", "-"], Command::Send { pane: None, text: "-".into(), enter: false });
        reads(&["list"], Command::List { json: false });
        reads(&["list", "--json"], Command::List { json: true });
        reads(&["hooks", "install", "claude", "--dry-run"], Command::InstallHooks { agent: Agent::Claude, dry_run: true });
        reads(&["hooks", "uninstall", "codex"], Command::UninstallHooks { agent: Agent::Codex });
        reads(&["hooks", "show", "codex"], Command::ShowHooks { agent: Agent::Codex });
        reads(&["stop"], Command::Stop);
        reads(&["daemon"], Command::Daemon);
    }

    #[test]
    fn help_and_version_are_found_wherever_they_are_asked_for() {
        for line in [&["--help"][..], &["-h"], &["help"], &["help", "split"], &["split", "--help"], &["tab", "-h"], &["send", "--help"]] {
            reads(line, Command::Help);
        }
        reads(&["--version"], Command::Version);
        reads(&["-V"], Command::Version);
        for name in [
            "notify", "status set", "status clear", "split", "tab new", "tab rename", "send", "list", "hooks install",
            "hooks uninstall", "hooks show", "stop",
        ] {
            assert!(HELP.contains(&format!("\n  {name}")), "{name} is not in the help");
        }
    }

    /// Nothing may happen when a part was not understood.
    #[test]
    fn a_mistake_is_named() {
        refuses(&[], "a command");
        refuses(&["nonsense"], "nonsense");
        refuses(&["--pane", "3", "list"], "--pane");
        refuses(&["notify"], "a text");
        refuses(&["notify", "--kind", "loud", "x"], "loud");
        refuses(&["notify", "--pain", "3", "x"], "--pain");
        refuses(&["notify", "--pane", "three", "x"], "three");
        refuses(&["notify", "--pane", "-1", "x"], "--pane");
        refuses(&["notify", "x", "--pane"], "--pane");
        refuses(&["notify", "--pane", "1", "--pane", "2", "x"], "--pane");
        refuses(&["tab", "new", "--name", "--workspace", "1"], "--name");
        refuses(&["tab", "new", "npm"], "npm");
        refuses(&["tab"], "new or rename");
        refuses(&["status", "set", "key"], "a text");
        refuses(&["status", "clear", "a", "b"], "b");
        refuses(&["split"], "right or down");
        refuses(&["split", "left"], "left");
        refuses(&["split", "--", "right"], "right or down");
        refuses(&["send"], "a text");
        refuses(&["send", "two", "words"], "words");
        refuses(&["list", "--json=1"], "--json=1");
        refuses(&["hooks", "install"], "claude or codex");
        refuses(&["hooks", "install", "aider"], "aider");
        refuses(&["hooks", "show", "claude", "--dry-run"], "--dry-run");
        refuses(&["stop", "now"], "now");
    }
}

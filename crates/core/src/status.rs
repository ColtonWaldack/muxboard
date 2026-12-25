//! What the sidebar and the headers say about the model.

use crate::model::{base_name, Folder, Id, Model, NeedKind, Pane, PaneState, Tab, Workspace};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowState {
    Idle,
    Working,
    /// An agent has finished and its answer has not been looked at.
    Finished,
    /// An agent cannot go on without the user.
    Needs,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub tab: Id,
    pub name: String,
    pub state: RowState,
    pub text: String,
    /// How long it has waited for the user, or empty.
    pub wait: String,
    pub chips: Vec<String>,
}

/// Part of the sidebar: a folder with its tabs, or without one the tabs outside all folders.
pub struct Section<'a> {
    pub folder: Option<&'a Folder>,
    pub rows: Vec<Row>,
}

/// The sidebar from top to bottom: the folders, then what is in none.
pub fn sections(model: &Model, now: u64) -> Vec<Section<'_>> {
    let rows = |tabs: &[Id]| tabs.iter().filter_map(|tab| row(model, *tab, now)).collect();
    let folders = model.folders.iter().map(|folder| Section { folder: Some(folder), rows: rows(&folder.tabs) });
    folders.chain([Section { folder: None, rows: rows(&model.loose) }]).collect()
}

/// All tabs in the order of the sidebar.
pub fn order(model: &Model) -> Vec<Id> {
    let known = |tab: &Id| place(model, *tab).is_some();
    model.folders.iter().flat_map(|folder| &folder.tabs).chain(&model.loose).copied().filter(known).collect()
}

/// A tab and the checkout it belongs to.
pub fn place(model: &Model, tab: Id) -> Option<(&Workspace, &Tab)> {
    model.workspaces.iter().find_map(|w| Some((w, w.tabs.iter().find(|t| t.id == tab)?)))
}

/// The folder that a tab is in.
pub fn folder_of(model: &Model, tab: Id) -> Option<&Folder> {
    model.folders.iter().find(|folder| folder.tabs.contains(&tab))
}

fn panes<'a>(model: &'a Model, tab: &Tab) -> Vec<&'a Pane> {
    tab.layout.panes().iter().filter_map(|pane| model.panes.get(pane)).collect()
}

pub fn row(model: &Model, tab: Id, now: u64) -> Option<Row> {
    let (workspace, found) = place(model, tab)?;
    let panes = panes(model, found);
    let name = model.title(tab);
    let at = place_name(workspace);
    // Where it is, unless that is already its title.
    let and = |text: String| if at == name { text } else { format!("{text} · {at}") };
    let oldest = |wanted: &dyn Fn(&PaneState) -> Option<u64>| {
        panes.iter().filter_map(|pane| Some((wanted(&pane.state)?, *pane))).min_by_key(|(since, _)| *since)
    };
    let waiting = |which: NeedKind| {
        oldest(&move |state| match state {
            PaneState::Needs { kind, since, .. } if *kind == which => Some(*since),
            _ => None,
        })
    };
    let working = |state: &PaneState| if let PaneState::Working { since } = state { Some(*since) } else { None };

    let (state, text, wait) = if let Some((since, pane)) = waiting(NeedKind::Permission) {
        (RowState::Needs, need_text(pane), wait_text(now, since))
    } else if let Some((since, pane)) = oldest(&working) {
        let text = format!("{} · working {}", command_name(&program_name(pane)), wait_text(now, since));
        (RowState::Working, and(text), String::new())
    } else if let Some((since, pane)) = waiting(NeedKind::Done) {
        (RowState::Finished, need_text(pane), wait_text(now, since))
    } else {
        let front = panes.iter().find(|pane| pane.id == found.focused_pane).or(panes.first());
        let text = match front {
            None => String::new(),
            Some(pane) if pane.dormant => "Not started".to_string(),
            Some(Pane { exit_code: Some(code), .. }) => format!("exited ({code})"),
            Some(pane) if is_agent(pane) => command_name(&program_name(pane)),
            Some(pane) => program_name(pane),
        };
        (RowState::Idle, and(text), String::new())
    };
    Some(Row { tab, name, state, text, wait, chips: found.statuses.values().cloned().collect() })
}

/// What a pane says it needs.
pub fn need_text(pane: &Pane) -> String {
    match &pane.state {
        PaneState::Needs { text, .. } if !text.is_empty() => text.clone(),
        PaneState::Needs { kind: NeedKind::Permission, .. } => "Needs your permission".to_string(),
        _ => "Waiting for you".to_string(),
    }
}

/// How many tabs need the user, and how many have only finished.
pub fn counts(model: &Model) -> (usize, usize) {
    let states: Vec<RowState> = order(model).iter().filter_map(|tab| Some(row(model, *tab, 0)?.state)).collect();
    let count = |state| states.iter().filter(|other| **other == state).count();
    (count(RowState::Needs), count(RowState::Finished))
}

/// The pane to go to next, other than the one in front: of those that need the user the one
/// waiting longest, else of those that have finished.
pub fn next_waiting(model: &Model, front: Option<Id>) -> Option<Id> {
    let waiting = model.panes.values().filter(|pane| Some(pane.id) != front).filter_map(|pane| match pane.state {
        PaneState::Needs { kind, since, .. } => Some((kind == NeedKind::Done, since, pane.id)),
        _ => None,
    });
    waiting.min().map(|(.., pane)| pane)
}

/// Longest a need can have waited and still be news.
const FRESH: u64 = 5_000;

/// What to say on the desktop about a pane.
#[derive(Debug, Clone, PartialEq)]
pub struct News {
    pub pane: Id,
    pub title: String,
    pub body: String,
}

/// What to say about panes that have just come to need the user. Remembers them in `told`.
pub fn news(model: &Model, told: &mut HashSet<(Id, u64)>, now: u64) -> Vec<News> {
    let mut news = vec![];
    for tab in order(model) {
        let Some((_, found)) = place(model, tab) else { continue };
        for pane in panes(model, found) {
            let PaneState::Needs { since, .. } = pane.state else { continue };
            if now.saturating_sub(since) > FRESH || !told.insert((pane.id, since)) {
                continue;
            }
            let title = model.title(tab);
            let title = folder_of(model, tab).map_or(title.clone(), |folder| format!("{} / {title}", folder.name));
            news.push(News { pane: pane.id, title, body: need_text(pane) });
        }
    }
    news
}

/// The branch or folder that a workspace is.
pub fn place_name(workspace: &Workspace) -> String {
    workspace.branch.clone().unwrap_or_else(|| base_name(&workspace.folder))
}

/// The panes of some tabs in which something still runs.
pub fn running<'a>(model: &'a Model, tabs: &[Id]) -> Vec<&'a Pane> {
    let found = tabs.iter().filter_map(|tab| place(model, *tab)).flat_map(|(_, tab)| panes(model, tab));
    found.filter(|pane| !pane.dormant && pane.exit_code.is_none()).collect()
}

/// A path with the home folder written as `~`, and one inside WSL as its name there.
pub fn display_path(path: &str, home: &str) -> String {
    if let Some(inside) = path.strip_prefix(r"\\wsl.localhost\") {
        let (name, rest) = inside.split_once('\\').unwrap_or((inside, ""));
        return format!("{name}:/{}", rest.replace('\\', "/"));
    }
    let same = |start: &str| if home.contains(':') { start.eq_ignore_ascii_case(home) } else { start == home };
    match path.split_at_checked(home.len()) {
        Some((start, rest)) if !home.is_empty() && same(start) && (rest.is_empty() || rest.starts_with(['/', '\\'])) => format!("~{rest}"),
        _ => path.to_string(),
    }
}

/// The tab to show after a change: the same one, or if it is gone the one listed closest to it.
pub fn nearest(before: &[Id], after: &[Id], selected: Id) -> Option<Id> {
    if after.contains(&selected) {
        return Some(selected);
    }
    let at = before.iter().position(|tab| *tab == selected)?;
    let left = |tab: &&Id| after.contains(*tab);
    before[at..].iter().find(left).or_else(|| before[..at].iter().rev().find(left)).copied()
}

/// What a pane is running, for its header: the command in progress, else its program.
pub fn program_name(pane: &Pane) -> String {
    let program = || pane.command.first().map(|program| without_exe(&base_name(program)));
    pane.running.clone().or_else(program).unwrap_or_else(|| "shell".to_string())
}

/// Whether the pane is in the old command prompt of Windows, which has quotes of its own. `shell`
/// is the user's.
pub fn is_command_prompt(pane: &Pane, shell: &[String]) -> bool {
    let program = pane.running.as_ref().or(pane.command.first()).or(shell.first());
    program.is_some_and(|program| without_exe(&base_name(program)).eq_ignore_ascii_case("cmd"))
}

/// Whether an agent runs in the pane.
pub fn is_agent(pane: &Pane) -> bool {
    let name = command_name(pane.running.as_deref().unwrap_or_default());
    name.eq_ignore_ascii_case("claude") || name.eq_ignore_ascii_case("codex")
}

fn without_exe(name: &str) -> String {
    let end = name.len().saturating_sub(4);
    let exe = name.is_char_boundary(end) && name[end..].eq_ignore_ascii_case(".exe");
    if exe { name[..end].to_string() } else { name.to_string() }
}

/// The program in a command line: its last command, without arguments, folder or `.exe`.
pub fn command_name(line: &str) -> String {
    let (mut name, mut word, mut quote) = (None::<String>, String::new(), None);
    // A quoted part is kept whole, so that a separator inside one does not count.
    let finish = |word: &mut String, name: &mut Option<String>| {
        let word = std::mem::take(word);
        let sets_variable = word.split_once('=').is_some_and(|(left, _)| {
            !left.is_empty() && left.chars().all(|c| c.is_alphanumeric() || c == '_')
        });
        if name.is_none() && !word.is_empty() && !sets_variable {
            *name = Some(word);
        }
    };
    for c in line.chars() {
        match (quote, c) {
            (Some(open), _) if c == open => quote = None,
            (Some(_), _) => word.push(c),
            (None, '\'' | '"') => quote = Some(c),
            (None, ';' | '&' | '|') => {
                word.clear();
                name = None;
            }
            (None, _) if c.is_whitespace() => finish(&mut word, &mut name),
            _ => word.push(c),
        }
    }
    finish(&mut word, &mut name);
    name.map(|name| without_exe(&base_name(&name))).filter(|name| !name.is_empty()).unwrap_or_else(|| line.to_string())
}

pub fn wait_text(now: u64, since: u64) -> String {
    match now.saturating_sub(since) / 60_000 {
        0 => "now".to_string(),
        minutes @ 1..=59 => format!("{minutes}m"),
        minutes if minutes < 24 * 60 => format!("{}h", minutes / 60),
        minutes => format!("{}d", minutes / (24 * 60)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Dir;

    const MIN: u64 = 60_000;
    const NOW: u64 = 6000 * MIN;

    /// A workspace with one tab that has as many panes as there are states.
    fn open(m: &mut Model, folder: &str, states: &[PaneState]) -> Id {
        let workspace = m.open_folder(folder, vec![]);
        let tab = m.workspaces.iter().find(|w| w.id == workspace).unwrap().active_tab;
        while place(m, tab).unwrap().1.layout.panes().len() < states.len() {
            let last = *place(m, tab).unwrap().1.layout.panes().last().unwrap();
            m.split(last, Dir::Right, None).unwrap();
        }
        for (pane, state) in place(m, tab).unwrap().1.layout.panes().into_iter().zip(states) {
            m.panes.get_mut(&pane).unwrap().state = state.clone();
        }
        tab
    }

    fn pane_of(m: &mut Model, tab: Id, n: usize) -> &mut Pane {
        let id = place(m, tab).unwrap().1.layout.panes()[n];
        m.panes.get_mut(&id).unwrap()
    }

    fn needs(minutes: u64, text: &str) -> PaneState {
        PaneState::Needs { kind: NeedKind::Permission, text: text.into(), since: NOW - minutes * MIN }
    }

    fn done(minutes: u64) -> PaneState {
        PaneState::Needs { kind: NeedKind::Done, text: String::new(), since: NOW - minutes * MIN }
    }

    fn working(minutes: u64) -> PaneState {
        PaneState::Working { since: NOW - minutes * MIN }
    }

    /// State, text and wait of the row of a tab with these panes.
    fn said(states: &[PaneState]) -> (RowState, String, String) {
        let mut m = Model::default();
        let tab = open(&mut m, "/code/app", states);
        let row = row(&m, tab, NOW).unwrap();
        assert_eq!(row.name, "app");
        (row.state, row.text, row.wait)
    }

    fn says(state: RowState, text: &str, wait: &str) -> (RowState, String, String) {
        (state, text.to_string(), wait.to_string())
    }

    #[test]
    fn the_most_urgent_pane_speaks_for_the_row() {
        use RowState::*;
        assert_eq!(said(&[PaneState::Idle, working(3), done(9), needs(1, "Allow Bash?")]), says(Needs, "Allow Bash?", "1m"));
        assert_eq!(said(&[done(9), working(3)]), says(Working, "shell · working 3m", ""));
        assert_eq!(said(&[PaneState::Idle, done(9)]), says(Finished, "Waiting for you", "9m"));
        assert_eq!(said(&[PaneState::Idle]), says(Idle, "shell", ""));
        assert_eq!(said(&[needs(2, "newer"), needs(12, "older")]), says(Needs, "older", "12m"));
        assert_eq!(said(&[needs(0, "")]), says(Needs, "Needs your permission", "now"));
    }

    #[test]
    fn an_idle_row_says_what_runs_in_the_pane_it_would_open_to() {
        let mut m = Model::default();
        let tab = open(&mut m, "/code/app", &[PaneState::Idle, PaneState::Idle]);
        pane_of(&mut m, tab, 1).running = Some("npm run dev".into());
        let text = |m: &Model| row(m, tab, NOW).unwrap().text;
        assert_eq!(text(&m), "npm run dev", "a new pane is in front");
        pane_of(&mut m, tab, 1).running = Some("claude --continue".into());
        assert_eq!(text(&m), "claude");
        pane_of(&mut m, tab, 1).exit_code = Some(3);
        assert_eq!(text(&m), "exited (3)");
        pane_of(&mut m, tab, 1).dormant = true;
        assert_eq!(text(&m), "Not started");
    }

    #[test]
    fn a_row_says_where_it_is_when_its_title_does_not() {
        let mut m = Model::default();
        let tab = open(&mut m, "/code/app", &[working(3)]);
        m.workspaces[0].branch = Some("feat/csv".into());
        assert_eq!(row(&m, tab, NOW).unwrap().text, "shell · working 3m");
        pane_of(&mut m, tab, 0).title = Some("Fixing the export".into());
        assert_eq!(row(&m, tab, NOW).unwrap().text, "shell · working 3m · feat/csv");
        pane_of(&mut m, tab, 0).state = needs(0, "Allow Bash?");
        assert_eq!(row(&m, tab, NOW).unwrap().text, "Allow Bash?", "a question gets the whole line");
    }

    #[test]
    fn the_sidebar_has_the_folders_first_and_then_what_is_in_none() {
        let mut m = Model::default();
        let tabs = ["/a", "/b", "/c"].map(|folder| open(&mut m, folder, &[PaneState::Idle]));
        let folder = m.new_folder("Reviews");
        m.move_tab(tabs[2], Some(folder), 0);
        let listed: Vec<(Option<&str>, Vec<String>)> = sections(&m, NOW)
            .into_iter()
            .map(|s| (s.folder.map(|f| f.name.as_str()), s.rows.into_iter().map(|r| r.name).collect()))
            .collect();
        assert_eq!(listed, [(Some("Reviews"), vec!["c".to_string()]), (None, vec!["a".into(), "b".into()])]);
        assert_eq!(order(&m), [tabs[2], tabs[0], tabs[1]]);
        assert_eq!(folder_of(&m, tabs[2]).unwrap().id, folder);
        assert!(folder_of(&m, tabs[0]).is_none());
    }

    #[test]
    fn a_question_comes_before_news() {
        let mut m = Model::default();
        for (folder, state) in [("/a", done(50)), ("/b", needs(2, "")), ("/c", needs(9, "")), ("/d", working(90))] {
            open(&mut m, folder, &[state]);
        }
        assert_eq!(counts(&m), (2, 1));
        let folder_with = |front| {
            let pane = next_waiting(&m, front)?;
            Some((pane, m.panes[&pane].cwd.as_str()))
        };
        let (longest, cwd) = folder_with(None).unwrap();
        assert_eq!(cwd, "/c");
        assert_eq!(folder_with(Some(longest)).unwrap().1, "/b");
        assert_eq!(next_waiting(&Model::default(), None), None);
    }

    #[test]
    fn a_pane_that_has_just_come_to_need_you_is_announced_once() {
        let mut m = Model::default();
        let tabs = [("/a", needs(0, "Allow Bash?")), ("/b", done(0)), ("/c", needs(9, "old news")), ("/d", working(0))]
            .map(|(folder, state)| open(&mut m, folder, &[state]));
        let folder = m.new_folder("Reviews");
        m.move_tab(tabs[0], Some(folder), 0);
        m.rename_tab(tabs[0], "Export");
        let mut told = HashSet::new();
        let said: Vec<_> = news(&m, &mut told, NOW).into_iter().map(|one| (one.title, one.body)).collect();
        let say = |title: &str, body: &str| (title.to_string(), body.to_string());
        assert_eq!(said, [say("Reviews / Export", "Allow Bash?"), say("b", "Waiting for you")]);
        assert!(news(&m, &mut told, NOW).is_empty());
    }

    #[test]
    fn paths_under_the_home_folder_are_shortened() {
        for (path, home, shown) in [
            ("/home/me/code", "/home/me", "~/code"),
            ("/home/me", "/home/me", "~"),
            ("/home/melissa", "/home/me", "/home/melissa"),
            ("/Home/me/x", "/home/me", "/Home/me/x"),
            (r"c:\users\Me\x", r"C:\Users\me", r"~\x"),
            (r"D:\x", r"C:\Users\me", r"D:\x"),
            (r"\\wsl.localhost\Ubuntu\home\x", r"C:\Users\me", "Ubuntu:/home/x"),
            ("/x", "", "/x"),
        ] {
            assert_eq!(display_path(path, home), shown, "{path}");
        }
    }

    #[test]
    fn when_the_tab_on_screen_goes_the_one_listed_next_takes_over() {
        let before = [1, 3, 2, 4];
        assert_eq!(nearest(&before, &[1, 2, 4], 3), Some(2));
        assert_eq!(nearest(&before, &[1, 3, 2], 4), Some(2), "the last one leaves the one above");
        assert_eq!(nearest(&before, &before, 3), Some(3), "one that is still there stays");
        assert_eq!(nearest(&before, &[], 1), None);
        assert_eq!(nearest(&before, &before, 9), None);
    }

    #[test]
    fn a_program_goes_by_its_name_alone() {
        for (line, name) in [
            ("claude --continue", "claude"),
            ("cd app && codex exec 'a; b'", "codex"),
            ("$env:X = '1'; claude", "claude"),
            ("FOO=1 BAR=2 /usr/local/bin/claude -p hi", "claude"),
            (r"& 'C:\Program Files\x\Claude.exe' -c", "Claude"),
            ("npm run dev", "npm"),
            ("  ", "  "),
        ] {
            assert_eq!(command_name(line), name, "{line}");
        }
        let mut m = Model::default();
        let tab = open(&mut m, "/a", &[PaneState::Idle]);
        pane_of(&mut m, tab, 0).command = vec![r"C:\Program Files\PowerShell\pwsh.exe".into(), "-NoLogo".into()];
        assert_eq!(program_name(pane_of(&mut m, tab, 0)), "pwsh");
    }

    #[test]
    fn waits_are_short_to_read() {
        for (minutes, text) in [(0, "now"), (1, "1m"), (59, "59m"), (150, "2h"), (3000, "2d")] {
            assert_eq!(wait_text(NOW, NOW - minutes * MIN), text);
        }
        assert_eq!(wait_text(NOW, NOW + 5), "now", "clocks can disagree");
    }
}

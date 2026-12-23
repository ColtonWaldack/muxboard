//! The commands that talk to the daemon.

use muxboard_core::ipc::{self, Client};
use muxboard_core::model::{Dir, Id, Model, NeedKind, PaneState};
use muxboard_core::paths;
use muxboard_core::protocol::{Request, PROTOCOL_VERSION};
use serde_json::Value;

type Done = Result<(), String>;

fn ask(request: Request) -> Result<Option<Value>, String> {
    let dir = paths::data_dir();
    if Client::connect_raw(&dir).is_err() {
        return Err("muxboard is not running".to_string());
    }
    let mut client = Client::connect(&dir, "cli").map_err(|err| err.to_string())?;
    client.request(request).map_err(|err| err.to_string())?
}

/// The pane or workspace a command is about: the one named, else the one it runs in.
fn target(given: Option<Id>, what: &str) -> Result<Id, String> {
    let variable = format!("MUXBOARD_{}", what.to_uppercase());
    given.or_else(|| std::env::var(variable).ok()?.parse().ok()).ok_or_else(|| {
        format!("this is not a muxboard pane, so say which {what} with --{what} (see: muxboard list)")
    })
}

fn print_new_pane(reply: Option<Value>) -> Done {
    let pane = reply.and_then(|data| data["pane"].as_u64()).ok_or("the daemon did not name the new pane")?;
    println!("{pane}");
    Ok(())
}

pub fn notify(pane: Option<Id>, kind: NeedKind, text: String) -> Done {
    ask(Request::Notify { pane: target(pane, "pane")?, kind, text }).map(drop)
}

pub fn set_status(pane: Option<Id>, key: String, text: String) -> Done {
    ask(Request::StatusSet { pane: target(pane, "pane")?, key, text }).map(drop)
}

pub fn clear_status(pane: Option<Id>, key: String) -> Done {
    ask(Request::StatusClear { pane: target(pane, "pane")?, key }).map(drop)
}

pub fn split(pane: Option<Id>, dir: Dir, command: Vec<String>) -> Done {
    let command = Some(command).filter(|command| !command.is_empty());
    print_new_pane(ask(Request::Split { pane: target(pane, "pane")?, dir, command })?)
}

pub fn new_tab(workspace: Option<Id>, name: Option<String>, command: Vec<String>) -> Done {
    print_new_pane(ask(Request::NewTab { workspace: target(workspace, "workspace")?, name, command, folder: None })?)
}

/// Names the tab that a pane is in. Without a name it goes by its agent's session again.
pub fn rename_tab(pane: Option<Id>, name: String) -> Done {
    let (_, tab) = model()?.locate(target(pane, "pane")?).ok_or("no such pane")?;
    ask(Request::RenameTab { tab, name }).map(drop)
}

fn model() -> Result<Model, String> {
    let data = ask(Request::List)?.ok_or("the daemon sent no list")?;
    serde_json::from_value(data).map_err(|err| err.to_string())
}

pub fn send(pane: Option<Id>, mut text: String, enter: bool) -> Done {
    if enter {
        text.push('\r'); // What the Enter key sends, on every platform.
    }
    ask(Request::Send { pane: target(pane, "pane")?, text }).map(drop)
}

pub fn stop() -> Done {
    let there_was = ipc::stop(&paths::data_dir(), PROTOCOL_VERSION).map_err(|err| err.to_string())?;
    println!("muxboard {}", if there_was { "has stopped" } else { "is not running" });
    Ok(())
}

pub fn list(json: bool) -> Done {
    let model = model()?;
    if json {
        println!("{}", serde_json::to_string_pretty(&model).map_err(|err| err.to_string())?);
        return Ok(());
    }
    let tabs = |tabs: &[Id], indent: &str| {
        for tab in model.workspaces.iter().flat_map(|w| &w.tabs).filter(|t| tabs.contains(&t.id)) {
            let statuses: Vec<&str> = tab.statuses.values().map(String::as_str).collect();
            println!("{indent}{}  {}", model.title(tab.id), statuses.join(", "));
            for pane in tab.layout.panes().iter().filter_map(|id| model.panes.get(id)) {
                let state = match &pane.state {
                    PaneState::Idle => "idle".to_string(),
                    PaneState::Working { .. } => "working".to_string(),
                    PaneState::Needs { text, .. } => format!("needs you: {text}"),
                };
                let ended = pane.exit_code.map(|code| format!("  exited ({code})")).unwrap_or_default();
                println!("{indent}  {:>4}  {}  {state}{ended}", pane.id, pane.cwd);
            }
        }
    };
    tabs(&model.loose, "");
    for folder in &model.folders {
        println!("{}/", folder.name);
        tabs(&folder.tabs, "  ");
    }
    Ok(())
}

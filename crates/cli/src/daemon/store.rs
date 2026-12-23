//! The saved layout: `state.json` in the data folder.

use muxboard_core::model::{Model, PaneState};
use std::io;
use std::path::Path;

const FILE: &str = "state.json";
const BACKUP: &str = "state.json.bak";
const TEMP: &str = "state.json.tmp";
/// The layout as it was before the sidebar had folders.
const OLD_LAYOUT: &str = "state-before-folders.json";

/// Loads the saved model. Returns it with a notice for the user when the file could not be
/// read; that file is kept as `state.json.bak` and the model starts empty.
pub fn load(dir: &Path) -> (Model, Option<String>) {
    let text = match std::fs::read_to_string(dir.join(FILE)) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return (Model::default(), None),
        Err(err) => return set_aside(dir, &err.to_string()),
    };
    match serde_json::from_str::<Model>(&text) {
        Ok(mut model) => {
            forget_live_state(&mut model);
            if !text.contains("\"folders\":") {
                // A copy first, because this drops rows.
                let _ = std::fs::write(dir.join(OLD_LAYOUT), &text);
                model.adopt();
            }
            model.settle();
            (model, None)
        }
        Err(err) => set_aside(dir, &err.to_string()),
    }
}

fn set_aside(dir: &Path, why: &str) -> (Model, Option<String>) {
    let _ = std::fs::rename(dir.join(FILE), dir.join(BACKUP));
    let notice =
        format!("The saved layout could not be read ({why}). It was kept as {BACKUP} and muxboard started empty.");
    (Model::default(), Some(notice))
}

/// Clears what is only true while the processes are alive. It includes what agents have said and
/// were asked, which must never reach the disk. Only the title of a session is kept: without it
/// the tabs would lose their names.
fn forget_live_state(model: &mut Model) {
    for pane in model.panes.values_mut() {
        pane.state = PaneState::Idle;
        pane.running = None;
        pane.exit_code = None;
        pane.dormant = true;
        pane.prompt = None;
    }
    for tab in model.workspaces.iter_mut().flat_map(|w| &mut w.tabs) {
        tab.statuses.clear();
    }
}

/// Saves the model by writing a temporary file and renaming it over the old one, so a crash
/// mid-write never leaves a half-written state file.
pub fn save(dir: &Path, model: &Model) -> io::Result<()> {
    let mut layout = model.clone();
    forget_live_state(&mut layout);
    let temp = dir.join(TEMP);
    std::fs::write(&temp, serde_json::to_vec(&layout)?)?;
    std::fs::rename(temp, dir.join(FILE))
}

#[cfg(test)]
mod tests {
    use super::*;
    use muxboard_core::model::{Dir, NeedKind};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn temp_dir() -> PathBuf {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!("mb-store-{}", NEXT.fetch_add(1, Ordering::SeqCst));
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample() -> Model {
        let mut model = Model::default();
        let ws = model.open_folder("/code/app", vec![]);
        let pane = model.workspaces[0].tabs[0].focused_pane;
        model.split(pane, Dir::Right, None);
        model.new_tab(ws, Some("servers".into()), vec!["npm".into(), "run".into(), "dev".into()]);
        model.panes.values_mut().for_each(|pane| pane.dormant = true);
        model
    }

    #[test]
    fn a_saved_model_loads_back_unchanged() {
        let dir = temp_dir();
        let model = sample();
        save(&dir, &model).unwrap();
        assert_eq!(load(&dir), (model, None));
    }

    #[test]
    fn loading_forgets_what_only_a_live_process_knew() {
        let dir = temp_dir();
        let mut model = sample();
        let pane = model.workspaces[0].tabs[0].focused_pane;
        let live = model.panes.get_mut(&pane).unwrap();
        live.state = PaneState::Needs { kind: NeedKind::Done, text: "waiting".into(), since: 7 };
        live.running = Some("cargo".into());
        live.exit_code = Some(1);
        live.dormant = false;
        model.workspaces[0].tabs[0].statuses.insert("tests".into(), "1 failing".into());
        save(&dir, &model).unwrap();

        let (loaded, _) = load(&dir);
        let pane = &loaded.panes[&pane];
        assert_eq!(pane.state, PaneState::Idle);
        assert_eq!(pane.running, None);
        assert_eq!(pane.exit_code, None);
        assert!(pane.dormant);
        assert!(loaded.workspaces[0].tabs[0].statuses.is_empty());
    }

    #[test]
    fn a_missing_file_gives_an_empty_model_and_no_notice() {
        assert_eq!(load(&temp_dir()), (Model::default(), None));
    }

    #[test]
    fn an_unreadable_file_is_set_aside_and_reported() {
        let dir = temp_dir();
        std::fs::write(dir.join(FILE), "{ not json").unwrap();
        let (model, notice) = load(&dir);
        assert_eq!(model, Model::default());
        assert!(notice.is_some_and(|text| text.contains(BACKUP)));
        assert_eq!(std::fs::read_to_string(dir.join(BACKUP)).unwrap(), "{ not json");
        assert!(!dir.join(FILE).exists());
    }

    #[test]
    fn saving_replaces_the_old_file_and_leaves_no_temporary_file() {
        let dir = temp_dir();
        save(&dir, &Model::default()).unwrap();
        save(&dir, &sample()).unwrap();
        assert_eq!(load(&dir).0, sample());
        assert!(!dir.join(TEMP).exists());
    }
}

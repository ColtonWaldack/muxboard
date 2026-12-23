//! Opens files in the user's editor, folders, and web addresses.
//!
//! What is opened was named by text in a terminal, so nothing here may ever run it. That rules
//! out the system's default program for a file: for a script or a program, that is to start it.

use crate::shellint::program_name;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The command that opens `path` in the editor from the settings, else in VS Code if `find`
/// finds it, else in what every system has: a plain text editor, or the file manager.
pub fn command(editor: &[String], path: &Path, line: Option<u32>, find: impl Fn(&str) -> Option<PathBuf>) -> Vec<String> {
    let mut file = path.to_string_lossy().into_owned();
    let mut argv = editor.to_vec();
    if argv.is_empty() && find("code").is_some() {
        argv.push("code".into());
    }
    if argv.is_empty() {
        let plain: &[&str] = match (path.is_dir(), std::env::consts::OS) {
            (true, "windows") => {
                // The Explorer reads what follows a comma as another argument, so show the nearest
                // folder around it that has none.
                let whole = path.ancestors().find(|path| !path.to_string_lossy().contains(','));
                file = whole.unwrap_or(path).to_string_lossy().into_owned();
                &["explorer.exe"]
            }
            (false, "windows") => &["notepad.exe"],
            // Only shows it. A program is a folder there, and opening that would start it.
            (true, "macos") => &["open", "-R"],
            (false, "macos") => &["open", "-t"],
            _ => &["xdg-open"],
        };
        return plain.iter().map(|arg| arg.to_string()).chain([file]).collect();
    }
    if argv.iter().any(|arg| arg.contains("{file}")) {
        let line = line.unwrap_or(1).to_string();
        return argv.iter().map(|arg| arg.replace("{line}", &line).replace("{file}", &file)).collect();
    }
    let at = line.map(|line| format!("{file}:{line}"));
    let program = program_name(&argv[0]);
    match (program.trim_end_matches("-insiders"), at) {
        ("code" | "cursor" | "codium" | "vscodium" | "windsurf", Some(at)) => argv.extend(["--goto".into(), at]),
        ("zed" | "subl", Some(at)) => argv.push(at),
        _ => argv.push(file),
    }
    argv
}

/// Looks for a program on PATH and, on a Mac, where Homebrew and editors put theirs: an app
/// started from the Finder has a PATH without those.
pub fn find_program(name: &str) -> Option<PathBuf> {
    let given = Path::new(name);
    if given.is_absolute() {
        return given.is_file().then(|| given.to_path_buf());
    }
    let mut folders: Vec<PathBuf> =
        std::env::var_os("PATH").map(|path| std::env::split_paths(&path).collect()).unwrap_or_default();
    if cfg!(target_os = "macos") {
        folders.extend(["/usr/local/bin", "/opt/homebrew/bin"].map(PathBuf::from));
        folders.push("/Applications/Visual Studio Code.app/Contents/Resources/app/bin".into());
    }
    let endings: &[&str] = if cfg!(windows) { &[".exe", ".cmd", ".bat", ""] } else { &[""] };
    let candidates = folders.iter().filter(|folder| folder.is_absolute());
    candidates.flat_map(|folder| endings.iter().map(move |ending| folder.join(format!("{name}{ending}")))).find(|file| file.is_file())
}

/// Opens a file, at a line if there is one, or a folder.
pub fn open_path(editor: &[String], path: &Path, line: Option<u32>) -> Result<(), String> {
    if !path.is_absolute() || !path.exists() {
        return Err(format!("There is no {}", path.display()));
    }
    start(&command(editor, path, line, find_program))
}

/// Opens a web address in the user's browser.
pub fn open_url(url: &str) -> Result<(), String> {
    start(&url_command(url)?)
}

fn url_command(url: &str) -> Result<Vec<String>, String> {
    let web = url.starts_with("https://") || url.starts_with("http://");
    if !web || url.contains(|c: char| c.is_whitespace() || c.is_control() || c == '"') {
        return Err(format!("This is not a web address: {url}"));
    }
    let program: &[&str] = match std::env::consts::OS {
        // Not through a shell or the Explorer, which both take parts of an address for their own.
        "windows" => &["rundll32.exe", "url.dll,FileProtocolHandler"],
        "macos" => &["open"],
        _ => &["xdg-open"],
    };
    Ok(program.iter().map(|arg| arg.to_string()).chain([url.to_string()]).collect())
}

fn start(argv: &[String]) -> Result<(), String> {
    let program = find_program(&argv[0]).ok_or_else(|| format!("{} was not found", argv[0]))?;
    let mut command = Command::new(program);
    command.args(&argv[1..]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000; // For editors that start through a batch file.
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn().map_err(|err| format!("{} could not be started: {err}", argv[0]))?;
    // On Unix a finished program stays in the process table until someone asks how it ended.
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(editor: &[&str], line: Option<u32>, code: bool) -> Vec<String> {
        let editor: Vec<String> = editor.iter().map(|arg| arg.to_string()).collect();
        // A file that exists, as folders are told from files by looking.
        command(&editor, &file(), line, |name| (code && name == "code").then(|| PathBuf::from("/bin/code")))
    }

    fn file() -> PathBuf {
        let file = std::env::temp_dir().join(format!("mb opener {}.txt", std::process::id()));
        std::fs::write(&file, "").unwrap();
        file
    }

    #[test]
    fn known_editors_are_told_the_line_in_their_own_way() {
        let file = file().to_string_lossy().into_owned();
        let at = format!("{file}:12");
        assert_eq!(argv(&["cursor"], Some(12), false), ["cursor", "--goto", &at]);
        assert_eq!(argv(&[r"C:\Tools\Code.exe", "--new-window"], Some(12), false), [r"C:\Tools\Code.exe", "--new-window", "--goto", &at]);
        assert_eq!(argv(&["zed"], Some(12), false), ["zed", &at]);
        assert_eq!(argv(&["zed"], None, false), ["zed", &file]);
        assert_eq!(argv(&["myedit"], Some(12), false), ["myedit", &file], "an unknown one gets just the file");
    }

    #[test]
    fn placeholders_in_the_setting_are_filled_in() {
        let file = file().to_string_lossy().into_owned();
        assert_eq!(argv(&["idea", "--line", "{line}", "{file}"], Some(3), true), ["idea", "--line", "3", &file]);
        assert_eq!(argv(&["idea", "--line", "{line}", "{file}"], None, true), ["idea", "--line", "1", &file]);
    }

    #[test]
    fn without_a_setting_it_is_vs_code_or_a_plain_text_editor() {
        let file = file().to_string_lossy().into_owned();
        assert_eq!(argv(&[], Some(2), true), ["code", "--goto", &format!("{file}:2")]);
        let plain = argv(&[], Some(2), false);
        assert_eq!(plain.last(), Some(&file));
        if cfg!(windows) {
            assert_eq!(plain[0], "notepad.exe");
        } else if cfg!(target_os = "macos") {
            assert_eq!(plain[..2], ["open", "-t"], "-t is what keeps a script from being run");
        }
    }

    #[test]
    fn a_folder_opens_in_the_editor_or_the_file_manager() {
        let folder = std::env::temp_dir();
        let shown = folder.to_string_lossy().into_owned();
        #[cfg(target_os = "macos")]
        assert_eq!(command(&[], &folder, None, |_| None), ["open", "-R", &shown], "shown, not opened");
        assert_eq!(command(&["zed".into()], &folder, None, |_| None), ["zed", &shown]);
        let manager = command(&[], &folder, None, |_| None);
        assert_eq!(manager.last(), Some(&shown));
        assert!(["explorer.exe", "open", "xdg-open"].contains(&manager[0].as_str()));
    }

    #[test]
    #[cfg(windows)]
    fn the_explorer_is_not_given_a_name_that_it_would_take_apart() {
        let folder = std::env::temp_dir().join(format!("mb-comma-{},x", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let argv = command(&[], &folder, None, |_| None);
        std::fs::remove_dir(&folder).unwrap();
        assert_eq!(argv, ["explorer.exe".to_string(), folder.parent().unwrap().to_string_lossy().into_owned()]);
    }

    #[test]
    fn only_web_addresses_go_to_the_browser() {
        assert_eq!(url_command("https://example.com/a?b=1&c").unwrap().last().unwrap(), "https://example.com/a?b=1&c");
        for other in ["file:///c:/x.exe", "javascript:alert(1)", "calc.exe", "", "https://a b", "http://x\n", "https://\"x"] {
            assert!(url_command(other).is_err(), "{other:?}");
        }
    }

    #[test]
    fn a_path_that_is_not_there_or_not_whole_is_refused() {
        assert!(open_path(&[], Path::new("notes.txt"), None).is_err());
        assert!(open_path(&[], &std::env::temp_dir().join("mb-no-such-file"), None).is_err());
    }

    #[test]
    fn programs_are_found_on_the_path() {
        assert!(find_program("git").is_some_and(|git| git.is_absolute()));
        assert_eq!(find_program("mb-no-such-program"), None);
    }
}

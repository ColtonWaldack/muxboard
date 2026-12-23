//! Shell integration: starts a shell so that it reports its folder and the command in progress.
//! The user's own startup files all run as usual. Nothing in them is changed.

use std::io;
use std::path::Path;

const FILES: [(&str, &str); 5] = [
    ("muxboard.ps1", include_str!("../shell/muxboard.ps1")),
    ("muxboard.bash", include_str!("../shell/muxboard.bash")),
    ("zsh/.zshenv", include_str!("../shell/zshenv.zsh")),
    ("wsl.sh", include_str!("../shell/wsl.sh")),
    ("bin/muxboard", include_str!("../shell/wsl-muxboard.sh")),
];

/// How to start a pane's process.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Launch {
    pub argv: Vec<String>,
    pub env: Vec<(String, String)>,
}

/// Writes the integration scripts into `dir`, replacing older ones.
pub fn write_files(dir: &Path) -> io::Result<()> {
    for (name, text) in FILES {
        let file = dir.join(name);
        std::fs::create_dir_all(file.parent().unwrap_or(dir))?;
        // A checkout on Windows may have changed the line ends, which would break the Unix shells.
        std::fs::write(&file, text.replace("\r\n", "\n"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755))?;
        }
    }
    Ok(())
}

/// Adds the integration to `argv` if it starts a shell that has one, with nothing but options
/// that leave it interactive. Anything else is started exactly as it is. `scripts` is the folder
/// from `write_files`; `variable` looks up this process's environment.
pub fn integrate(argv: Vec<String>, scripts: &Path, variable: impl Fn(&str) -> Option<String>) -> Launch {
    let args: Vec<String> = argv.iter().skip(1).map(|arg| arg.to_ascii_lowercase()).collect();
    let only = |allowed: &[&str]| args.iter().all(|arg| allowed.contains(&arg.as_str()));
    let script = |name: &str| format!("{}/{name}", scripts.to_string_lossy().replace('\\', "/"));
    let own = |name: &str, value: String| (name.to_string(), value);
    match argv.first().map(|program| program_name(program)).as_deref() {
        Some("pwsh" | "powershell") if only(&["-nologo", "-noprofile", "-noexit", "-nop", "-nol"]) => {
            // Read and run as text, because the policy on Windows may forbid running script files.
            let file = script("muxboard.ps1").replace('\'', "''");
            let run = format!("Invoke-Expression ([IO.File]::ReadAllText('{file}'))");
            Launch { argv: [argv, vec!["-NoExit".into(), "-Command".into(), run]].concat(), env: vec![] }
        }
        Some("bash") if only(&["-l", "--login", "-i"]) => {
            let login = args.iter().any(|arg| arg == "-l" || arg == "--login");
            let program = argv[0].clone();
            Launch {
                argv: vec![program, "--rcfile".into(), script("muxboard.bash"), "-i".into()],
                env: login.then(|| own("MUXBOARD_LOGIN", "1".into())).into_iter().collect(),
            }
        }
        Some("zsh") if only(&["-l", "--login", "-i"]) => {
            let before = variable("ZDOTDIR").map(|dir| own("MUXBOARD_ZDOTDIR", dir));
            Launch { argv, env: [Some(own("ZDOTDIR", script("zsh"))), before].into_iter().flatten().collect() }
        }
        Some("wsl") if wsl_only_chooses_where(&args) => {
            // -e runs it directly, not through the user's shell, which would expand the variables.
            let start = r#"[ -r "$MUXBOARD_SHELL/wsl.sh" ] && exec sh "$MUXBOARD_SHELL/wsl.sh"; exec "${SHELL:-sh}" -l"#;
            let passed = [
                variable("WSLENV").unwrap_or_default().as_str(),
                "MUXBOARD_PANE:MUXBOARD_WORKSPACE:MUXBOARD_DATA_DIR/p:MUXBOARD_SHELL/p:MUXBOARD_EXE/p:COLORTERM",
            ]
            .join(":");
            Launch {
                argv: [argv, vec!["-e".into(), "sh".into(), "-c".into(), start.into()]].concat(),
                env: vec![
                    own("MUXBOARD_SHELL", scripts.to_string_lossy().into_owned()),
                    own("WSLENV", passed.trim_start_matches(':').to_string()),
                ],
            }
        }
        _ => Launch { argv, env: vec![] },
    }
}

/// The name of a program without its folder and `.exe`, in lower case.
pub fn program_name(program: &str) -> String {
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program).to_ascii_lowercase();
    name.strip_suffix(".exe").map(str::to_string).unwrap_or(name)
}

/// Whether the arguments of wsl.exe only say which distribution, user and folder, and so leave
/// it to start an interactive shell.
fn wsl_only_chooses_where(args: &[String]) -> bool {
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-d" | "--distribution" | "-u" | "--user" | "--cd" => {
                if args.next().is_none() {
                    return false;
                }
            }
            "~" => {}
            _ => return false,
        }
    }
    true
}

/// The distribution and the path inside it, for a folder in WSL's file system.
pub fn wsl_folder(folder: &str) -> Option<(String, String)> {
    let folder = folder.replace('/', "\\");
    let (host, rest) = folder.strip_prefix("\\\\")?.split_once('\\')?;
    if !["wsl.localhost", "wsl$"].contains(&host.to_ascii_lowercase().as_str()) {
        return None;
    }
    let (distribution, path) = rest.split_once('\\').unwrap_or((rest, ""));
    let path = format!("/{}", path.trim_end_matches('\\').replace('\\', "/"));
    (!distribution.is_empty()).then(|| (distribution.to_string(), path))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCRIPTS: &str = "/data/shell";

    fn launch(argv: &[&str]) -> Launch {
        launch_with(argv, &[])
    }

    fn launch_with(argv: &[&str], variables: &[(&str, &str)]) -> Launch {
        let argv = argv.iter().map(|arg| arg.to_string()).collect();
        integrate(argv, Path::new(SCRIPTS), |name| {
            variables.iter().find(|(key, _)| *key == name).map(|(_, value)| value.to_string())
        })
    }

    fn env<'a>(launch: &'a Launch, name: &str) -> Option<&'a str> {
        launch.env.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
    }

    fn unchanged(argv: &[&str]) {
        assert_eq!(launch(argv), Launch { argv: argv.iter().map(|a| a.to_string()).collect(), env: vec![] }, "{argv:?}");
    }

    #[test]
    fn powershell_runs_the_script_after_the_profile() {
        for program in ["pwsh.exe", "powershell.exe", "C:\\Program Files\\PowerShell\\7\\pwsh.exe", "/usr/bin/pwsh", "PWSH"] {
            let started = launch(&[program, "-NoLogo"]);
            assert_eq!(started.argv[..4], [program, "-NoLogo", "-NoExit", "-Command"].map(String::from));
            assert!(started.argv[4].contains("ReadAllText('/data/shell/muxboard.ps1')"), "{:?}", started.argv);
        }
    }

    #[test]
    fn a_quote_in_the_path_does_not_end_the_powershell_string() {
        let started = integrate(vec!["pwsh".into()], Path::new("/it's/shell"), |_| None);
        assert!(started.argv[3].contains("'/it''s/shell/muxboard.ps1'"), "{:?}", started.argv);
    }

    #[test]
    fn bash_reads_our_file_which_reads_the_users() {
        assert_eq!(launch(&["bash"]).argv, ["bash", "--rcfile", "/data/shell/muxboard.bash", "-i"]);
        assert_eq!(env(&launch(&["bash"]), "MUXBOARD_LOGIN"), None);
        for login in [["/bin/bash", "-l"], ["/bin/bash", "--login"]] {
            let started = launch(&login);
            assert_eq!(started.argv, ["/bin/bash", "--rcfile", "/data/shell/muxboard.bash", "-i"]);
            assert_eq!(env(&started, "MUXBOARD_LOGIN"), Some("1"));
        }
    }

    #[test]
    fn paths_for_bash_have_forward_slashes() {
        let started = integrate(vec!["bash.exe".into()], Path::new(r"C:\data\shell"), |_| None);
        assert_eq!(started.argv[2], "C:/data/shell/muxboard.bash");
    }

    #[test]
    fn zsh_is_pointed_at_our_folder_and_remembers_the_users() {
        let started = launch_with(&["/bin/zsh", "-l"], &[("ZDOTDIR", "/home/x/.config/zsh")]);
        assert_eq!(started.argv, ["/bin/zsh", "-l"]);
        assert_eq!(env(&started, "ZDOTDIR"), Some("/data/shell/zsh"));
        assert_eq!(env(&started, "MUXBOARD_ZDOTDIR"), Some("/home/x/.config/zsh"));
        assert_eq!(env(&launch(&["zsh"]), "MUXBOARD_ZDOTDIR"), None);
    }

    #[test]
    fn wsl_starts_the_users_shell_inside_through_our_script() {
        let started = launch_with(&["wsl.exe", "-d", "Ubuntu"], &[("WSLENV", "FOO/u")]);
        assert_eq!(started.argv[..6], ["wsl.exe", "-d", "Ubuntu", "-e", "sh", "-c"].map(String::from));
        assert!(started.argv[6].contains("$MUXBOARD_SHELL/wsl.sh"), "{:?}", started.argv);
        assert_eq!(env(&started, "MUXBOARD_SHELL"), Some(SCRIPTS));
        let passed = env(&started, "WSLENV").unwrap();
        assert!(passed.starts_with("FOO/u:"), "{passed}");
        for name in ["MUXBOARD_PANE", "MUXBOARD_WORKSPACE", "MUXBOARD_DATA_DIR/p", "MUXBOARD_SHELL/p", "MUXBOARD_EXE/p"] {
            assert!(passed.split(':').any(|entry| entry == name), "{name} is missing from {passed}");
        }
        assert_eq!(launch(&["wsl"]).argv[..4], ["wsl", "-e", "sh", "-c"].map(String::from));
        assert_eq!(launch(&["wsl.exe", "-d", "Ubuntu", "--cd", "~"]).argv[..6], ["wsl.exe", "-d", "Ubuntu", "--cd", "~", "-e"].map(String::from));
    }

    #[test]
    fn anything_else_is_started_exactly_as_it_is() {
        unchanged(&["npm", "run", "dev"]);
        unchanged(&["claude"]);
        unchanged(&["/usr/bin/fish"]);
        unchanged(&["bash", "-c", "make"]);
        unchanged(&["bash", "script.sh"]);
        unchanged(&["zsh", "-c", "make"]);
        unchanged(&["pwsh", "-File", "x.ps1"]);
        unchanged(&["pwsh", "-Command", "ls"]);
        unchanged(&["wsl.exe", "-d", "Ubuntu", "--", "htop"]);
        unchanged(&["wsl.exe", "--list"]);
        unchanged(&["notbash"]);
    }

    #[test]
    fn folders_in_wsl_are_recognised_by_either_name() {
        let ubuntu = |path: &str| Some(("Ubuntu".to_string(), path.to_string()));
        assert_eq!(wsl_folder(r"\\wsl.localhost\Ubuntu\home\x\code"), ubuntu("/home/x/code"));
        assert_eq!(wsl_folder(r"\\wsl$\Ubuntu"), ubuntu("/"));
        assert_eq!(wsl_folder("//wsl.localhost/Ubuntu/home/x"), ubuntu("/home/x"));
        assert_eq!(wsl_folder(r"\\WSL.LOCALHOST\Ubuntu\home\"), ubuntu("/home"));
        assert_eq!(wsl_folder(r"C:\code"), None);
        assert_eq!(wsl_folder(r"\\server\share"), None);
        assert_eq!(wsl_folder(r"\\wsl.localhost\"), None);
    }

    #[test]
    fn the_scripts_are_written_with_unix_line_ends() {
        let dir = std::env::temp_dir().join("mb-shellint");
        let _ = std::fs::remove_dir_all(&dir);
        write_files(&dir).unwrap();
        write_files(&dir).unwrap(); // Again, over the old ones.
        for (name, _) in FILES {
            let text = std::fs::read_to_string(dir.join(name)).unwrap();
            assert!(!text.is_empty() && !text.contains('\r'), "{name}");
        }
    }
}

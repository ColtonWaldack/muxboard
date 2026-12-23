//! Where muxboard keeps its files, and what its socket is called.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

/// The data folder. `MUXBOARD_DATA_DIR` overrides the platform default, which lets tests and
/// side-by-side installs run separate daemons.
pub fn data_dir() -> PathBuf {
    resolve_data_dir(
        std::env::var_os("MUXBOARD_DATA_DIR"),
        std::env::var_os("APPDATA"),
        std::env::var_os("HOME"),
    )
}

fn resolve_data_dir(over: Option<OsString>, appdata: Option<OsString>, home: Option<OsString>) -> PathBuf {
    if let Some(dir) = over.filter(|dir| !dir.is_empty()) {
        return PathBuf::from(dir);
    }
    let home = PathBuf::from(home.unwrap_or_default());
    if cfg!(windows) {
        PathBuf::from(appdata.unwrap_or_default()).join("muxboard")
    } else if cfg!(target_os = "macos") {
        home.join("Library/Application Support/muxboard")
    } else {
        home.join(".local/share/muxboard")
    }
}

/// Creates the data folder if it is missing. On Unix nobody but its owner can look inside, even if
/// it was there before and open to others. On Windows it inherits that from the user's profile.
pub fn make_private(dir: &Path) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    only_for_owner(dir, 0o700)?;
    Ok(())
}

#[cfg(unix)]
pub fn only_for_owner(path: &Path, mode: u32) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
}

/// The daemon's named pipe on Windows. It is derived from the data folder, so two data folders
/// never share a daemon.
pub fn pipe_name(data_dir: &Path) -> String {
    format!("muxboard-{:016x}", fnv1a(data_dir.to_string_lossy().as_bytes()))
}

/// The daemon's socket file on Unix.
pub fn socket_path(data_dir: &Path) -> PathBuf {
    data_dir.join("daemon.sock")
}

/// Whether two spellings name the same folder. Compares text only, so it does not follow links.
pub fn same_path(a: &str, b: &str) -> bool {
    let plain = |path: &str| {
        if cfg!(windows) {
            path.replace('/', "\\").trim_end_matches('\\').to_lowercase()
        } else {
            path.trim_end_matches('/').to_string()
        }
    };
    plain(a) == plain(b)
}

/// Whether `path` is on another computer than `from`, a folder that the user chose.
///
/// Text in a terminal and files in a repo can name any path, and on Windows merely looking at one
/// on another computer signs in to it. So nothing may look at such a path because they named it.
pub fn leaves(path: &str, from: &str) -> bool {
    match host(path).as_deref() {
        None => false,
        // Windows has spellings that reach anything, its devices included: `\\?\`, `\\.\` and `\??\`.
        Some("?" | "." | "??") => true,
        there => there != host(from).as_deref(),
    }
}

/// The computer a path is on, such as `nas` in `\\nas\files`. None for this one, and for folders
/// inside WSL.
fn host(path: &str) -> Option<String> {
    let slash = |c: char| c == '/' || c == '\\';
    let rest = path.strip_prefix(slash)?;
    let first = rest.strip_prefix(slash).or(rest.starts_with("??").then_some(rest))?;
    let host = first.split(slash).next()?.to_lowercase();
    (!["wsl.localhost", "wsl$"].contains(&host.as_str())).then_some(host)
}

/// FNV-1a, 64 bit. Written out because the standard hasher is not stable between Rust versions,
/// and the app and the daemon must agree on the pipe name.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(s: &str) -> Option<OsString> {
        Some(OsString::from(s))
    }

    #[test]
    fn fnv1a_matches_published_test_vectors() {
        assert_eq!(fnv1a(b""), 0xcbf29ce484222325);
        assert_eq!(fnv1a(b"a"), 0xaf63dc4c8601ec8c);
        assert_eq!(fnv1a(b"foobar"), 0x85944171f73967e8);
    }

    #[test]
    fn the_override_wins_over_the_platform_default() {
        let dir = resolve_data_dir(os("/tmp/mb-test"), os("C:/Users/x/AppData/Roaming"), os("/home/x"));
        assert_eq!(dir, PathBuf::from("/tmp/mb-test"));
    }

    #[test]
    fn an_empty_override_is_ignored() {
        let dir = resolve_data_dir(os(""), os("C:/Users/x/AppData/Roaming"), os("/home/x"));
        assert!(dir.ends_with("muxboard"), "got {dir:?}");
    }

    #[cfg(windows)]
    #[test]
    fn the_windows_default_is_under_appdata() {
        let dir = resolve_data_dir(None, os(r"C:\Users\x\AppData\Roaming"), None);
        assert_eq!(dir, PathBuf::from(r"C:\Users\x\AppData\Roaming\muxboard"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_macos_default_is_under_application_support() {
        let dir = resolve_data_dir(None, None, os("/Users/x"));
        assert_eq!(dir, PathBuf::from("/Users/x/Library/Application Support/muxboard"));
    }

    #[test]
    fn paths_are_compared_the_way_the_system_does() {
        assert!(same_path("/code/app", "/code/app/"));
        assert!(!same_path("/code/app", "/code/app2"));
        assert!(same_path("/", "/"));
        assert_eq!(same_path(r"C:\Code\App", "c:/code/app/"), cfg!(windows));
        assert_eq!(same_path("/code/app", "/code/APP"), cfg!(windows));
    }

    #[test]
    fn paths_on_other_computers_are_told_apart() {
        // Windows opens every one of these over the network, or as a device.
        let elsewhere = [
            r"\\evil\share",
            "//evil.example/share",
            r"\/evil\share",
            r"\\evil@80\share",
            r"\\?\UNC\evil\share",
            r"\\.\UNC\evil\share",
            r"\??\UNC\evil\share",
            "/??/UNC/evil/share",
            r"\\.\pipe\x",
            r"\??\C:\code",
        ];
        for path in elsewhere {
            assert!(leaves(path, r"C:\code"), "{path}");
            assert!(leaves(path, r"\\nas\files"), "{path}");
        }
        assert!(leaves(r"\??\UNC\evil\share\b", r"\??\UNC\evil\share"), "nobody chooses a folder in such a spelling");
        assert!(!leaves(r"\\NAS\files\x", r"\\nas\files"), "the computer the user chose");
        for local in [r"C:\code", "/home/x", "src/a.rs", "", r"\code", r"\\wsl.localhost\Ubuntu\home", r"\\wsl$\Ubuntu"] {
            assert!(!leaves(local, r"C:\code"), "{local}");
        }
    }

    #[test]
    fn pipe_names_are_stable_and_differ_between_data_folders() {
        let a = pipe_name(Path::new("/data/one"));
        assert_eq!(a, pipe_name(Path::new("/data/one")));
        assert_ne!(a, pipe_name(Path::new("/data/two")));
        assert!(a.starts_with("muxboard-"), "got {a}");
    }
}

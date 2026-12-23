//! Finds the daemon, starting it if it is not running.

use muxboard_core::ipc::{self, Stream};
use muxboard_core::paths;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const START_TIMEOUT: Duration = Duration::from_secs(5);

pub fn connect_or_start(dir: &Path) -> io::Result<Stream> {
    if let Ok(stream) = ipc::connect_stream(dir) {
        return Ok(stream);
    }
    start_daemon(dir)?;
    let deadline = Instant::now() + START_TIMEOUT;
    loop {
        match ipc::connect_stream(dir) {
            Ok(stream) => return Ok(stream),
            Err(err) if Instant::now() >= deadline => {
                return Err(io::Error::new(err.kind(), format!("the background process did not start: {err}")));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// The `muxboard` binary that sits beside this app's own executable.
fn daemon_binary() -> io::Result<PathBuf> {
    let name = if cfg!(windows) { "muxboard.exe" } else { "muxboard" };
    let path = std::env::current_exe()?.with_file_name(name);
    if path.is_file() {
        Ok(path)
    } else {
        Err(io::Error::new(io::ErrorKind::NotFound, format!("{} is missing", path.display())))
    }
}

fn start_daemon(dir: &Path) -> io::Result<()> {
    paths::make_private(dir)?;
    let log = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("daemon.log"))?;
    let mut command = Command::new(daemon_binary()?);
    command.arg("daemon").stdin(Stdio::null()).stdout(Stdio::null()).stderr(log);
    spawn_detached(command)
}

/// Starts the daemon so that it outlives this app.
#[cfg(windows)]
fn spawn_detached(mut command: Command) -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let base = CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW;
    // Leave the app's job object where that is allowed, so that whatever ends the app's
    // process tree cannot take the daemon with it. Some jobs forbid it; then start without.
    let spawned = command.creation_flags(base | CREATE_BREAKAWAY_FROM_JOB).spawn();
    spawned.or_else(|_| command.creation_flags(base).spawn()).map(drop)
}

#[cfg(unix)]
fn spawn_detached(mut command: Command) -> io::Result<()> {
    use std::os::unix::process::CommandExt;
    // Its own process group, so a signal sent to the app's group does not reach it.
    command.process_group(0).spawn().map(drop)
}

//! What a connection may do. Any program of this account can make one, but only muxboard's own
//! window may type into terminals, read them, or run something in them.

use interprocess::local_socket::Stream;
use muxboard_core::protocol::Request;
use std::path::PathBuf;

pub const REFUSED: &str = "only muxboard's own window may do that";
/// What a client of a debug build calls itself to be treated as the window. The tests and the
/// interface checks need it, as they are other programs.
pub const STAND_IN: &str = "dev";

/// Whether any program may ask for this: to say something about a pane, to look at the list, and
/// to open a terminal without choosing what runs in it.
pub fn open_to_all(request: &Request) -> bool {
    match request {
        Request::Split { command, .. } => command.is_none(),
        Request::NewTab { command, .. } => command.is_empty(),
        Request::Hello { .. }
        | Request::Bye
        | Request::List
        | Request::Notify { .. }
        | Request::Hook { .. }
        | Request::StatusSet { .. }
        | Request::StatusClear { .. }
        | Request::RenameTab { .. }
        | Request::StopAll => true,
        _ => false,
    }
}

/// Whether the program at the other end is the window that belongs to this background process: the
/// one beside it. What a client says about itself proves nothing.
pub fn is_window(stream: &Stream) -> bool {
    let theirs = program(stream).and_then(|path| path.canonicalize().ok());
    theirs.is_some() && theirs == window()
}

fn window() -> Option<PathBuf> {
    let own = std::env::current_exe().ok()?.canonicalize().ok()?;
    own.with_file_name("muxboard-app").with_extension(std::env::consts::EXE_EXTENSION).canonicalize().ok()
}

/// The program at the other end of a connection.
#[cfg(windows)]
fn program(stream: &Stream) -> Option<PathBuf> {
    use interprocess::local_socket::prelude::*;
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    let pid = stream.peer_creds().ok()?.pid()?;
    // SAFETY: a plain call without pointers.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return None;
    }
    // SAFETY: the handle was just opened, and nothing else closes it.
    let process = unsafe { OwnedHandle::from_raw_handle(process.cast()) };
    let mut path = vec![0u16; 32 * 1024]; // The longest that a path can be.
    let mut length = path.len() as u32;
    // SAFETY: `path` has room for `length` units, and `length` becomes how many were written.
    let read = unsafe {
        QueryFullProcessImageNameW(process.as_raw_handle().cast(), PROCESS_NAME_WIN32, path.as_mut_ptr(), &mut length)
    };
    (read != 0).then(|| std::ffi::OsString::from_wide(&path[..length as usize]).into())
}

/// The program at the other end of a connection.
#[cfg(target_os = "macos")]
fn program(stream: &Stream) -> Option<PathBuf> {
    use std::os::fd::{AsFd, AsRawFd};
    use std::os::unix::ffi::OsStringExt;
    let Stream::UdSocket(socket) = stream;
    let (mut pid, mut size): (libc::pid_t, _) = (0, size_of::<libc::pid_t>() as libc::socklen_t);
    // SAFETY: the option is a pid, and `size` says how much room `pid` has.
    let failed = unsafe {
        let socket = socket.as_fd().as_raw_fd();
        libc::getsockopt(socket, libc::SOL_LOCAL, libc::LOCAL_PEERPID, (&raw mut pid).cast(), &mut size)
    };
    if failed != 0 {
        return None;
    }
    let mut path = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: `path` has the room that is stated.
    let length = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), path.len() as u32) };
    path.truncate(usize::try_from(length).ok().filter(|length| *length > 0)?);
    Some(std::ffi::OsString::from_vec(path).into())
}

/// The program at the other end of a connection.
#[cfg(not(any(windows, target_os = "macos")))]
fn program(stream: &Stream) -> Option<PathBuf> {
    use interprocess::local_socket::prelude::*;
    std::fs::read_link(format!("/proc/{}/exe", stream.peer_creds().ok()?.pid()?)).ok()
}

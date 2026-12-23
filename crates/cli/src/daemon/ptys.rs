//! Pseudo-terminals: spawning a pane's process, its I/O threads, and its replay buffer.

use super::Msg;
use muxboard_core::model::Id;
use muxboard_core::opener;
use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use std::collections::{BTreeMap, VecDeque};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::{Duration, Instant};

/// How much output each pane keeps for replay.
pub const REPLAY_BYTES: usize = 2 * 1024 * 1024;

/// The answer to the cursor position query (ESC [ 6 n).
pub const CURSOR_REPORT: &[u8] = b"\x1b[1;1R";

/// How far past a cut to look for the end of the line it landed in.
const LINE_SCAN: usize = 4096;

/// The most recent output of a pane, replayed when an app attaches.
pub struct Ring {
    buf: VecDeque<u8>,
    cap: usize,
    /// The modes that the dropped part left on or off.
    modes: Modes,
}

impl Ring {
    pub fn new(cap: usize) -> Ring {
        Ring { buf: VecDeque::new(), cap, modes: Modes::default() }
    }

    pub fn push(&mut self, data: &[u8]) {
        self.buf.extend(data);
        let excess = self.buf.len().saturating_sub(self.cap);
        if excess == 0 {
            return;
        }
        // A cut is only aligned to a line end, not to an escape sequence. A replay can
        // still start mid-sequence on a very long line; a headless terminal in the daemon would
        // fix that properly.
        let cut_inside_a_line = self.buf[excess - 1] != b'\n';
        self.modes.follow(self.buf.drain(..excess));
        if cut_inside_a_line {
            if let Some(end) = self.buf.iter().take(LINE_SCAN).position(|byte| *byte == b'\n') {
                self.modes.follow(self.buf.drain(..=end));
            }
        }
    }

    pub fn snapshot(&self) -> Vec<u8> {
        let mut all = self.modes.as_left();
        all.extend(&self.buf);
        all
    }
}

/// Follows the private modes (ESC [ ? 2004 h, or l to end it) that a stream sets. Programs set
/// most of them once, when they start: without them a replay would, for example, lose that a
/// program can tell pasted text from typed text.
#[derive(Default)]
struct Modes {
    set: BTreeMap<u16, bool>,
    /// The start of a sequence whose end has not come yet.
    partial: Vec<u8>,
}

impl Modes {
    fn follow(&mut self, dropped: impl Iterator<Item = u8>) {
        for byte in dropped {
            match (self.partial.len(), byte) {
                (_, 0x1b) => self.partial = vec![byte],
                (1, b'[') | (2, b'?') | (3..=40, b'0'..=b'9' | b';') => self.partial.push(byte),
                (4.., b'h' | b'l') => {
                    let numbers = String::from_utf8_lossy(&self.partial[3..]).into_owned();
                    self.set.extend(numbers.split(';').filter_map(|n| Some((n.parse().ok()?, byte == b'h'))));
                    self.partial.clear();
                }
                (1, b'c') => *self = Modes::default(), // A full reset.
                (0, _) => {}
                _ => self.partial.clear(),
            }
        }
    }

    /// What brings a fresh terminal to where the dropped part left it.
    fn as_left(&self) -> Vec<u8> {
        let set = self.set.iter().map(|(mode, on)| format!("\x1b[?{mode}{}", if *on { 'h' } else { 'l' }));
        [set.collect::<String>().as_bytes(), &self.partial].concat()
    }
}

/// A running process in a pseudo-terminal. Dropping it ends the process.
pub struct Pty {
    // Both are Some until drop, which has to release them in a set order.
    master: Option<Box<dyn MasterPty + Send>>,
    input: Option<Sender<Vec<u8>>>,
    killer: Box<dyn ChildKiller + Send + Sync>,
}

/// Whether Windows runs this program through cmd.exe, which reads some characters in the arguments
/// as its own.
fn is_batch(program: &str) -> bool {
    let found = opener::find_program(program).unwrap_or_else(|| program.into());
    found.extension().is_some_and(|kind| kind.eq_ignore_ascii_case("cmd") || kind.eq_ignore_ascii_case("bat"))
}

impl Pty {
    /// Starts `argv` and three threads: one sends
    /// its output to the daemon, one reports its exit, and one writes what is typed, so that
    /// a process that stops reading can never stall the daemon.
    pub fn spawn(
        pane: Id,
        argv: &[String],
        cwd: &Path,
        env: &[(String, String)],
        events: Sender<Msg>,
    ) -> Result<Pty, String> {
        if argv.is_empty() {
            return Err("there is nothing to run".into());
        }
        if cfg!(windows) && is_batch(&argv[0]) && argv[1..].iter().any(|arg| arg.contains(['&', '|', '<', '>', '^', '%', '"', '\r', '\n'])) {
            return Err(format!("{} is a batch file, and Windows would run parts of these arguments as commands", argv[0]));
        }
        let size = PtySize { rows: 24, cols: 80, pixel_width: 0, pixel_height: 0 };
        let pair = native_pty_system().openpty(size).map_err(|err| err.to_string())?;
        let mut builder = CommandBuilder::new(&argv[0]);
        builder.args(&argv[1..]);
        builder.cwd(cwd);
        for (key, value) in env {
            builder.env(key, value);
        }
        let mut child =
            pair.slave.spawn_command(builder).map_err(|err| format!("could not start {}: {err}", argv[0]))?;
        drop(pair.slave);
        #[cfg(windows)]
        super::job::hold_children();
        let killer = child.clone_killer();
        let mut reader = pair.master.try_clone_reader().map_err(|err| err.to_string())?;
        let mut writer = pair.master.take_writer().map_err(|err| err.to_string())?;

        let output = events.clone();
        thread::spawn(move || {
            let mut buf = [0u8; 8192];
            // Reads to the end even once the daemon has stopped listening: Windows can hold up
            // closing a console until its last output has been taken.
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let _ = output.send(Msg::Output { pane, data: buf[..n].to_vec() });
            }
        });
        thread::spawn(move || {
            let code = child.wait().map(|status| status.exit_code() as i32).unwrap_or(-1);
            let _ = events.send(Msg::Exited { pane, code });
        });
        let (input, typed) = mpsc::channel::<Vec<u8>>();
        thread::spawn(move || {
            while let Ok(data) = typed.recv() {
                if writer.write_all(&data).and_then(|()| writer.flush()).is_err() {
                    break;
                }
            }
        });
        Ok(Pty { master: Some(pair.master), input: Some(input), killer })
    }

    pub fn write(&self, data: Vec<u8>) {
        if let Some(input) = &self.input {
            let _ = input.send(data);
        }
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        if let Some(master) = &self.master {
            let _ = master.resize(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 });
        }
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        let _ = self.killer.kill();
        // A console host that is still starting waits for the cursor position and cannot be
        // closed until it gets one. Nobody else will answer now, so do it here. Closing the
        // input then ends the writer thread, after it has written this.
        self.write(CURSOR_REPORT.to_vec());
        self.input = None;
        // Closing a Windows pseudo-console can block until its host process lets go. That must
        // never happen on the daemon's thread, so it is handed to a thread of its own.
        if let Some(master) = self.master.take() {
            CLOSING.fetch_add(1, Ordering::SeqCst);
            thread::spawn(move || {
                drop(master);
                CLOSING.fetch_sub(1, Ordering::SeqCst);
            });
        }
    }
}

/// Terminals whose console is still being closed.
static CLOSING: AtomicUsize = AtomicUsize::new(0);

/// Waits for every dropped terminal's console to close, for at most `limit`. Call before the
/// process exits: on Windows a console that is still closing then would stay behind for good.
pub fn wait_until_closed(limit: Duration) {
    let deadline = Instant::now() + limit;
    while CLOSING.load(Ordering::SeqCst) > 0 && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
}

/// The user's own shell.
pub fn default_shell() -> Vec<String> {
    if cfg!(windows) {
        let on_path = |exe: &str| {
            std::env::var_os("PATH")
                .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(exe).is_file()))
        };
        vec![if on_path("pwsh.exe") { "pwsh.exe" } else { "powershell.exe" }.to_string()]
    } else {
        vec![std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_string()), "-l".to_string()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ring(cap: usize, chunks: &[&str]) -> String {
        let mut ring = Ring::new(cap);
        for chunk in chunks {
            ring.push(chunk.as_bytes());
        }
        String::from_utf8(ring.snapshot()).unwrap()
    }

    #[test]
    fn keeps_everything_while_under_the_cap() {
        assert_eq!(ring(100, &["abc", "def"]), "abcdef");
    }

    #[test]
    fn drops_the_oldest_bytes_once_over_the_cap() {
        assert_eq!(ring(4, &["abc", "def"]), "cdef");
    }

    #[test]
    fn a_cut_inside_a_line_also_drops_the_rest_of_that_line() {
        // Replaying half a line could start in the middle of an escape sequence.
        assert_eq!(ring(8, &["aaaa\nbbbb\ncc"]), "bbbb\ncc");
    }

    #[test]
    fn a_cut_at_a_line_end_keeps_the_next_line_whole() {
        assert_eq!(ring(7, &["aaaa\nbbbb\ncc"]), "bbbb\ncc");
    }

    #[test]
    fn modes_that_were_set_in_the_dropped_part_stay_set() {
        // A program such as Claude Code sets these once, when it starts.
        assert_eq!(ring(6, &["\x1b[?2004h\x1b[?25l\n", "abcdef"]), "\x1b[?25l\x1b[?2004habcdef");
        assert_eq!(ring(6, &["\x1b[?1049;1000h", "\x1b[?1000l\n", "abcdef"]), "\x1b[?1000l\x1b[?1049habcdef");
        assert_eq!(ring(6, &["\x1b[?2004h\x1bc\n", "abcdef"]), "abcdef", "a full reset ends them");
        assert_eq!(ring(100, &["\x1b[?2004h", "abc"]), "\x1b[?2004habc", "nothing was dropped");
    }

    #[test]
    fn a_mode_that_is_cut_in_the_middle_is_put_back_together() {
        assert_eq!(ring(7, &["xx\x1b[?20", "04habcd"]), "\x1b[?2004habcd");
    }

    #[test]
    fn a_single_chunk_larger_than_the_cap_keeps_its_tail() {
        assert_eq!(ring(3, &["abcdefgh"]), "fgh");
    }
}

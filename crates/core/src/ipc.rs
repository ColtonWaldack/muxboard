//! The daemon's local socket: listening on it, and a small client for it.

use crate::paths;
use crate::protocol::{read_frame, version_spoken, write_frame, Envelope, Frame, Request, ServerMsg, PROTOCOL_VERSION};
pub use interprocess::local_socket::Stream;
use interprocess::local_socket::{prelude::*, Listener, ListenerOptions, Name};
use serde_json::Value;
use std::collections::VecDeque;
use std::io::{self, BufReader, Read, Write};
use std::path::Path;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A handle on a connection. Clone it to read on one thread and write on another.
#[derive(Clone)]
pub struct Half(Arc<Stream>);

impl Half {
    pub fn pair(stream: Stream) -> (Half, Half) {
        let half = Half(Arc::new(stream));
        (half.clone(), half)
    }
}

impl Read for Half {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        (&*self.0).read(buf)
    }
}

impl Write for Half {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        (&*self.0).write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        (&*self.0).flush()
    }
}

/// Long, because git in a folder inside WSL can take this long on a busy machine.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

fn name(data_dir: &Path) -> io::Result<Name<'static>> {
    #[cfg(windows)]
    {
        use interprocess::local_socket::GenericNamespaced;
        paths::pipe_name(data_dir).to_ns_name::<GenericNamespaced>()
    }
    #[cfg(unix)]
    {
        use interprocess::local_socket::GenericFilePath;
        paths::socket_path(data_dir).to_fs_name::<GenericFilePath>()
    }
}

/// Opens a connection to the daemon, with no handshake.
pub fn connect_stream(data_dir: &Path) -> io::Result<Stream> {
    let stream = Stream::connect(name(data_dir)?)?;
    #[cfg(windows)]
    {
        use std::os::windows::io::AsHandle;
        let Stream::NamedPipe(pipe) = &stream;
        if !crate::peer::is_ours(pipe.as_handle())? {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "another account on this computer has taken muxboard's pipe"));
        }
    }
    Ok(stream)
}

/// Creates the daemon's socket, reachable only by the current user.
pub fn listen(data_dir: &Path) -> io::Result<Listener> {
    let options = ListenerOptions::new().name(name(data_dir)?);
    #[cfg(windows)]
    let options = {
        use interprocess::os::windows::local_socket::ListenerOptionsExt;
        use interprocess::os::windows::security_descriptor::SecurityDescriptor;
        // Full access for the pipe's owner and nobody else. The default named-pipe ACL also
        // lets other accounts connect.
        let owner_only = SecurityDescriptor::deserialize(widestring::u16cstr!("D:P(A;;GA;;;OW)"))?;
        options.security_descriptor(owner_only)
    };
    let listener = options.create_sync()?;
    // macOS cannot do this before the socket has its name. Until it is done, the folder is what
    // keeps others out: see `paths::make_private`.
    #[cfg(unix)]
    paths::only_for_owner(&paths::socket_path(data_dir), 0o600)?;
    Ok(listener)
}

/// Ends the daemon of this data folder and everything in its terminals, whichever version of the
/// protocol it speaks, and waits until it is gone. Returns whether there was one.
pub fn stop(data_dir: &Path, version: u32) -> io::Result<bool> {
    let Ok(mut client) = Client::connect_raw(data_dir) else { return Ok(false) };
    let hello = |version| Request::Hello { version, client: "stop".to_string() };
    if let Err(why) = client.request(hello(version))? {
        // Saying hello in its own version is enough, because this one request never changed.
        let spoken = version_spoken(&why).ok_or_else(|| io::Error::other(why))?;
        client.request(hello(spoken))?.map_err(io::Error::other)?;
    }
    let _ = client.request(Request::StopAll); // It may be gone before it answers.
    drop(client);
    let deadline = Instant::now() + REQUEST_TIMEOUT;
    while connect_stream(data_dir).is_ok() {
        if Instant::now() > deadline {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "the background process does not end"));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(true)
}

impl Drop for Client {
    /// Says goodbye. The reader thread is blocked in a read and holds the connection open, and
    /// named pipes have no read timeout, so the daemon's answer is what wakes it up to close.
    fn drop(&mut self) {
        let _ = self.send(&Frame::control(&Envelope { id: 0, request: Request::Bye }));
    }
}

/// A connection to the daemon. A background thread reads frames so that waits can time out.
pub struct Client {
    writer: Half,
    frames: Receiver<Frame>,
    inbox: VecDeque<Frame>,
    next_id: u64,
}

impl Client {
    /// Connects without the hello handshake.
    pub fn connect_raw(data_dir: &Path) -> io::Result<Client> {
        let (reader, writer) = Half::pair(connect_stream(data_dir)?);
        let (tx, frames) = mpsc::channel();
        std::thread::spawn(move || {
            let goodbye = Frame::control(&ServerMsg::Bye);
            let mut reader = BufReader::new(reader);
            while let Ok(frame) = read_frame(&mut reader) {
                // The daemon's goodbye ends this thread, which lets the connection close.
                if frame == goodbye || tx.send(frame).is_err() {
                    break;
                }
            }
        });
        Ok(Client { writer, frames, inbox: VecDeque::new(), next_id: 0 })
    }

    /// Connects and says hello. Fails if the daemon speaks another protocol version.
    pub fn connect(data_dir: &Path, client: &str) -> io::Result<Client> {
        let mut conn = Client::connect_raw(data_dir)?;
        let hello = Request::Hello { version: PROTOCOL_VERSION, client: client.to_string() };
        conn.request(hello)?.map_err(io::Error::other)?;
        Ok(conn)
    }

    pub fn send(&mut self, frame: &Frame) -> io::Result<()> {
        write_frame(&mut self.writer, frame)
    }

    /// Sends a request and waits for its reply. Other frames that arrive meanwhile are kept
    /// for `recv`. The inner result is the daemon's answer: reply data, or its error text.
    pub fn request(&mut self, request: Request) -> io::Result<Result<Option<Value>, String>> {
        self.next_id += 1;
        let id = self.next_id;
        self.send(&Frame::control(&Envelope { id, request }))?;
        let deadline = Instant::now() + REQUEST_TIMEOUT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let frame = self.frames.recv_timeout(left).map_err(|err| match err {
                RecvTimeoutError::Timeout => io::Error::new(io::ErrorKind::TimedOut, "no reply from the daemon"),
                RecvTimeoutError::Disconnected => {
                    io::Error::new(io::ErrorKind::ConnectionAborted, "the daemon closed the connection")
                }
            })?;
            match frame.parse::<ServerMsg>() {
                Some(ServerMsg::Reply { id: got, ok, error, data }) if got == id => {
                    return Ok(if ok { Ok(data) } else { Err(error.unwrap_or_else(|| "request failed".into())) });
                }
                _ => self.inbox.push_back(frame),
            }
        }
    }

    /// The next frame that was not a reply, or None once `timeout` passes.
    pub fn recv(&mut self, timeout: Duration) -> Option<Frame> {
        if let Some(frame) = self.inbox.pop_front() {
            return Some(frame);
        }
        self.frames.recv_timeout(timeout).ok()
    }
}

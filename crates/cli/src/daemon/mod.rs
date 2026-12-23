//! The background process. One thread owns all state and handles one message at a time;
//! every other thread only sends it messages.

mod clients;

use muxboard_core::ipc::{self, Client};
use muxboard_core::paths;
use muxboard_core::protocol::{Envelope, Frame, Request, ServerMsg, PROTOCOL_VERSION};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::time::{Duration, Instant};

/// How long a daemon with nothing to do waits for its first client before giving up.
const STARTUP_GRACE: Duration = Duration::from_secs(30);

pub enum Msg {
    Connected { client: u64, out: SyncSender<Frame> },
    Frame { client: u64, frame: Frame },
    Gone { client: u64 },
}

struct ClientState {
    out: SyncSender<Frame>,
    hello: bool,
}

struct Daemon {
    #[allow(dead_code)]
    dir: PathBuf,
    clients: HashMap<u64, ClientState>,
    started: Instant,
    had_client: bool,
}

type Answer = Result<Option<Value>, String>;

pub fn run() -> io::Result<()> {
    let dir = paths::data_dir();
    create_private_dir(&dir)?;
    if Client::connect_raw(&dir).is_ok() {
        return Err(io::Error::new(io::ErrorKind::AddrInUse, "already running for this data folder"));
    }
    // Nothing answered, so a socket file left here belongs to a daemon that died.
    #[cfg(unix)]
    let _ = std::fs::remove_file(paths::socket_path(&dir));
    let listener = ipc::listen(&dir)?;
    let (tx, rx) = mpsc::channel();
    clients::accept_loop(listener, tx);
    let daemon = Daemon { dir, clients: HashMap::new(), started: Instant::now(), had_client: false };
    daemon.run(rx);
    Ok(())
}

fn create_private_dir(dir: &Path) -> io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir)
}

impl Daemon {
    fn run(mut self, rx: Receiver<Msg>) {
        loop {
            match rx.recv_timeout(Duration::from_millis(250)) {
                Ok(msg) => self.handle(msg),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            if self.should_exit() {
                return;
            }
        }
    }

    /// True once nothing is running and nobody is connected. A connection that never said
    /// hello (such as another daemon checking whether this one is alive) does not count.
    fn should_exit(&self) -> bool {
        let idle = !self.clients.values().any(|c| c.hello);
        idle && (self.had_client || self.started.elapsed() > STARTUP_GRACE)
    }

    fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Connected { client, out } => {
                self.clients.insert(client, ClientState { out, hello: false });
            }
            Msg::Gone { client } => {
                self.clients.remove(&client);
            }
            Msg::Frame { client, frame } => match frame {
                Frame::Control(_) => match frame.parse::<Envelope>() {
                    Some(Envelope { id, request }) => {
                        let answer = self.request(client, request);
                        self.reply(client, id, answer);
                    }
                    None => self.drop_client(client),
                },
                Frame::Input { .. } | Frame::Output { .. } => {}
            },
        }
    }

    fn request(&mut self, client: u64, request: Request) -> Answer {
        let Some(state) = self.clients.get_mut(&client) else { return Err("unknown client".into()) };
        if let Request::Hello { version, .. } = request {
            if version != PROTOCOL_VERSION {
                return Err(format!(
                    "protocol version mismatch: the daemon speaks {PROTOCOL_VERSION}, the client {version}"
                ));
            }
            state.hello = true;
            self.had_client = true;
            return Ok(Some(json!({ "version": PROTOCOL_VERSION })));
        }
        if !state.hello {
            return Err("say hello first".into());
        }
        Err("not supported yet".into())
    }

    fn reply(&mut self, client: u64, id: u64, answer: Answer) {
        let (ok, data, error) = match answer {
            Ok(data) => (true, data, None),
            Err(error) => (false, None, Some(error)),
        };
        self.send(client, Frame::control(&ServerMsg::Reply { id, ok, error, data }));
    }

    /// Queues a frame for a client. A client whose queue is full or closed is dropped.
    fn send(&mut self, client: u64, frame: Frame) {
        let delivered = self.clients.get(&client).is_some_and(|c| c.out.try_send(frame).is_ok());
        if !delivered {
            self.drop_client(client);
        }
    }

    fn drop_client(&mut self, client: u64) {
        self.clients.remove(&client);
    }
}

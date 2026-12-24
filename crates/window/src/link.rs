//! The connection to the background process. Two threads carry the frames, so that the window never
//! waits for the socket.

use async_channel::{unbounded, Receiver};
use muxboard_core::ipc::Half;
use muxboard_core::launch::connect_or_start;
use muxboard_core::model::{Id, Model};
use muxboard_core::protocol::{read_frame, write_frame, Envelope, Frame, Request, ServerMsg, PROTOCOL_VERSION};
use serde_json::Value;
use std::io::{self, BufReader};
use std::path::Path;
use std::sync::mpsc::{channel, Sender};

/// The background process knows its window by the name of the program, which this one does not have
/// yet. A debug build of it lets a stand-in through.
const CLIENT: &str = if cfg!(debug_assertions) { "dev" } else { "app" };

pub enum Arrived {
    Model(Model),
    Output { pane: Id, data: Vec<u8> },
    /// Everything a pane has printed that is still known.
    Replay { pane: Id, data: Vec<u8> },
    Reply { id: u64, answer: Result<Value, String> },
    Lost,
}

pub struct Link {
    frames: Sender<Frame>,
    last_id: u64,
}

impl Link {
    /// Connects to the background process of a data folder, and starts it if there is none.
    pub fn open(dir: &Path) -> io::Result<(Link, Receiver<Arrived>)> {
        let (reader, mut writer) = Half::pair(connect_or_start(dir)?);
        let mut reader = BufReader::new(reader);
        let hello = Request::Hello { version: PROTOCOL_VERSION, client: CLIENT.to_string() };
        write_frame(&mut writer, &Frame::control(&Envelope { id: 0, request: hello }))?;
        match read_frame(&mut reader)?.parse::<ServerMsg>() {
            Some(ServerMsg::Reply { ok: true, .. }) => {}
            Some(ServerMsg::Reply { error, .. }) => {
                return Err(io::Error::other(error.unwrap_or_else(|| "the background process refused the connection".into())));
            }
            _ => return Err(io::Error::other("unexpected answer from the background process")),
        }

        let (arrived, inbox) = unbounded();
        std::thread::spawn(move || {
            while let Ok(frame) = read_frame(&mut reader) {
                let news = match frame {
                    Frame::Output { pane, data } => Arrived::Output { pane, data },
                    Frame::Replay { pane, data } => Arrived::Replay { pane, data },
                    Frame::Input { .. } => continue,
                    control => match control.parse::<ServerMsg>() {
                        Some(ServerMsg::Model { model }) => Arrived::Model(model),
                        Some(ServerMsg::Reply { id, ok, error, data }) => {
                            let answer = if ok { Ok(data.unwrap_or_default()) } else { Err(error.unwrap_or_default()) };
                            Arrived::Reply { id, answer }
                        }
                        Some(ServerMsg::Bye) => return,
                        None => continue,
                    },
                };
                if arrived.send_blocking(news).is_err() {
                    return;
                }
            }
            let _ = arrived.send_blocking(Arrived::Lost);
        });
        let (frames, outbox) = channel::<Frame>();
        std::thread::spawn(move || {
            for frame in outbox {
                if write_frame(&mut writer, &frame).is_err() {
                    return;
                }
            }
            let _ = write_frame(&mut writer, &Frame::control(&Envelope { id: 0, request: Request::Bye }));
        });
        Ok((Link { frames, last_id: 0 }, inbox))
    }

    /// Sends a request. Its reply comes with the number this returns.
    pub fn send(&mut self, request: Request) -> u64 {
        self.last_id += 1;
        let _ = self.frames.send(Frame::control(&Envelope { id: self.last_id, request }));
        self.last_id
    }

    /// Types into a pane.
    pub fn write(&self, pane: Id, data: Vec<u8>) {
        let _ = self.frames.send(Frame::Input { pane, data });
    }
}

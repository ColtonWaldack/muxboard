//! Socket accept loop and the per-client reader and writer threads.

use super::{access, Msg};
use interprocess::local_socket::{prelude::*, Listener};
use muxboard_core::ipc::Half;
use muxboard_core::protocol::{read_frame, write_frame, Frame};
use std::io::BufReader;
use std::sync::mpsc::{self, Sender};
use std::thread;

/// Frames queued for one client before it is treated as stuck and dropped.
const QUEUE: usize = 2048;

pub fn accept_loop(listener: Listener, tx: Sender<Msg>) {
    thread::spawn(move || {
        let mut next_client = 0u64;
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            next_client += 1;
            let client = next_client;
            let window = access::is_window(&stream);
            let (reader, mut writer) = Half::pair(stream);
            let (out, queued) = mpsc::sync_channel::<Frame>(QUEUE);
            if tx.send(Msg::Connected { client, window, out }).is_err() {
                return;
            }
            let events = tx.clone();
            thread::spawn(move || {
                let mut reader = BufReader::new(reader);
                while let Ok(frame) = read_frame(&mut reader) {
                    if events.send(Msg::Frame { client, frame }).is_err() {
                        return;
                    }
                }
                let _ = events.send(Msg::Gone { client });
            });
            // Ends when the daemon drops the client's queue or the socket breaks.
            thread::spawn(move || {
                while let Ok(frame) = queued.recv() {
                    if write_frame(&mut writer, &frame).is_err() {
                        break;
                    }
                }
            });
        }
    });
}

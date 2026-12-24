//! Carries frames between the webview and the daemon's socket.

use muxboard_core::ipc::Half;
use muxboard_core::model::Id;
use muxboard_core::paths;
use muxboard_core::protocol::{read_frame, write_frame, Envelope, Frame, Request, ServerMsg, PROTOCOL_VERSION};
use std::io::BufReader;
use std::sync::Mutex;
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::State;

const KIND_OUTPUT: u8 = 2;
const KIND_REPLAY: u8 = 4;

#[derive(Default)]
pub struct Bridge {
    writer: Mutex<Option<Half>>,
}

/// Terminal bytes as the webview receives them: kind byte, pane id as little-endian u32, data.
fn pack(kind: u8, pane: Id, data: &[u8]) -> Vec<u8> {
    let mut packed = Vec::with_capacity(5 + data.len());
    packed.push(kind);
    packed.extend_from_slice(&pane.to_le_bytes());
    packed.extend_from_slice(data);
    packed
}

/// Connects to the daemon, starting it if needed, and streams everything it sends into
/// `channel`: control messages as JSON, terminal bytes as binary.
#[tauri::command(async)]
pub fn connect(channel: Channel<InvokeResponseBody>, bridge: State<'_, Bridge>) -> Result<(), String> {
    // The page was reloaded: say goodbye on the old connection so the daemon and the old
    // reader thread both let go of it.
    if let Some(mut old) = bridge.writer.lock().unwrap().take() {
        let _ = write_frame(&mut old, &Frame::control(&Envelope { id: 0, request: Request::Bye }));
    }
    let dir = paths::data_dir();
    let stream = muxboard_core::launch::connect_or_start(&dir).map_err(|err| err.to_string())?;
    let (reader, mut writer) = Half::pair(stream);
    let mut reader = BufReader::new(reader);

    let hello = Request::Hello { version: PROTOCOL_VERSION, client: "app".to_string() };
    write_frame(&mut writer, &Frame::control(&Envelope { id: 0, request: hello })).map_err(|err| err.to_string())?;
    match read_frame(&mut reader).map_err(|err| err.to_string())?.parse::<ServerMsg>() {
        Some(ServerMsg::Reply { ok: true, .. }) => {}
        Some(ServerMsg::Reply { error, .. }) => {
            return Err(error.unwrap_or_else(|| "the background process refused the connection".to_string()));
        }
        _ => return Err("unexpected answer from the background process".to_string()),
    }
    *bridge.writer.lock().unwrap() = Some(writer);

    std::thread::spawn(move || {
        let goodbye = Frame::control(&ServerMsg::Bye);
        while let Ok(frame) = read_frame(&mut reader) {
            if frame == goodbye {
                return;
            }
            let body = match frame {
                Frame::Control(json) => InvokeResponseBody::Json(json),
                Frame::Output { pane, data } => InvokeResponseBody::Raw(pack(KIND_OUTPUT, pane, &data)),
                Frame::Replay { pane, data } => InvokeResponseBody::Raw(pack(KIND_REPLAY, pane, &data)),
                Frame::Input { .. } => continue,
            };
            if channel.send(body).is_err() {
                return;
            }
        }
        let _ = channel.send(InvokeResponseBody::Json(r#"{"type":"disconnected"}"#.to_string()));
    });
    Ok(())
}

fn send(bridge: &Bridge, frame: Frame) -> Result<(), String> {
    let mut writer = bridge.writer.lock().unwrap();
    let writer = writer.as_mut().ok_or("not connected to the background process")?;
    write_frame(writer, &frame).map_err(|err| err.to_string())
}

// `request` and `write` are deliberately not async: Tauri runs them one at a time and in
// order, which keeps typed characters in the order they were typed.

/// Forwards one request, already in the daemon's JSON form. The reply comes through the channel.
#[tauri::command]
pub fn request(json: String, bridge: State<'_, Bridge>) -> Result<(), String> {
    send(&bridge, Frame::Control(json))
}

/// Types text into a pane.
#[tauri::command]
pub fn write(pane: Id, data: String, bridge: State<'_, Bridge>) -> Result<(), String> {
    send(&bridge, Frame::Input { pane, data: data.into_bytes() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_bytes_are_packed_as_kind_then_pane_then_data() {
        assert_eq!(pack(KIND_REPLAY, 0x0102_0304, b"hi"), [4, 4, 3, 2, 1, b'h', b'i']);
    }
}

//! The wire format between the daemon and its clients (the app and the CLI).
//!
//! Frame: u32 little-endian payload length, one kind byte, payload.
//! Control payloads are JSON. Output, input and replay payloads are a u32 pane id then raw bytes.

use crate::attention::AgentEvent;
use crate::model::{Dir, FolderColor, Id, Model, NeedKind};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::io::{self, Read, Write};

pub const PROTOCOL_VERSION: u32 = 9;
pub const MAX_FRAME: usize = 16 * 1024 * 1024;

const KIND_CONTROL: u8 = 1;
const KIND_OUTPUT: u8 = 2;
const KIND_INPUT: u8 = 3;
const KIND_REPLAY: u8 = 4;

#[derive(Debug, Clone, PartialEq)]
pub enum Frame {
    Control(String),
    Output { pane: Id, data: Vec<u8> },
    Input { pane: Id, data: Vec<u8> },
    /// A pane's earlier output, sent once when a client attaches. It is separate from
    /// `Output` because a terminal must not answer the queries inside it a second time.
    Replay { pane: Id, data: Vec<u8> },
}

impl Frame {
    pub fn control(message: &impl Serialize) -> Frame {
        Frame::Control(serde_json::to_string(message).expect("protocol messages serialise"))
    }

    /// Parses a control frame's JSON. None for other frame kinds or JSON of another shape.
    pub fn parse<T: DeserializeOwned>(&self) -> Option<T> {
        match self {
            Frame::Control(json) => serde_json::from_str(json).ok(),
            _ => None,
        }
    }
}

pub fn write_frame(w: &mut impl Write, frame: &Frame) -> io::Result<()> {
    let (kind, pane, data): (u8, Option<Id>, &[u8]) = match frame {
        Frame::Control(json) => (KIND_CONTROL, None, json.as_bytes()),
        Frame::Output { pane, data } => (KIND_OUTPUT, Some(*pane), data),
        Frame::Input { pane, data } => (KIND_INPUT, Some(*pane), data),
        Frame::Replay { pane, data } => (KIND_REPLAY, Some(*pane), data),
    };
    let len = data.len() + if pane.is_some() { 4 } else { 0 };
    if len > MAX_FRAME {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "frame too large"));
    }
    // One buffer and one write, so a frame is never interleaved with another.
    let mut buf = Vec::with_capacity(5 + len);
    buf.extend_from_slice(&(len as u32).to_le_bytes());
    buf.push(kind);
    if let Some(pane) = pane {
        buf.extend_from_slice(&pane.to_le_bytes());
    }
    buf.extend_from_slice(data);
    w.write_all(&buf)
}

pub fn read_frame(r: &mut impl Read) -> io::Result<Frame> {
    let invalid = |why: &str| io::Error::new(io::ErrorKind::InvalidData, why.to_string());
    let mut header = [0u8; 5];
    r.read_exact(&mut header)?;
    let len = u32::from_le_bytes([header[0], header[1], header[2], header[3]]) as usize;
    if len > MAX_FRAME {
        return Err(invalid("frame length over the limit"));
    }
    let mut payload = vec![0u8; len];
    r.read_exact(&mut payload)?;
    match header[4] {
        KIND_CONTROL => {
            String::from_utf8(payload).map(Frame::Control).map_err(|_| invalid("control frame is not UTF-8"))
        }
        kind @ (KIND_OUTPUT | KIND_INPUT | KIND_REPLAY) => {
            if len < 4 {
                return Err(invalid("frame too short for a pane id"));
            }
            let pane = Id::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
            let data = payload.split_off(4);
            Ok(match kind {
                KIND_OUTPUT => Frame::Output { pane, data },
                KIND_INPUT => Frame::Input { pane, data },
                _ => Frame::Replay { pane, data },
            })
        }
        _ => Err(invalid("unknown frame kind")),
    }
}

/// What a client can ask for. The daemon refuses most of it to any program but the window: see
/// `access` in the daemon.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    Hello { version: u32, client: String },
    /// The client is about to close. The daemon answers with `ServerMsg::Bye` and nothing more.
    Bye,
    Subscribe,
    Attach { pane: Id },
    Detach { pane: Id },
    StopAll,
    OpenFolder {
        path: String,
        #[serde(default)]
        command: Vec<String>,
    },
    /// Opens a tab where the workspace is. It is shown in `folder`, or outside every folder, or
    /// else after the active tab.
    NewTab {
        workspace: Id,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        command: Vec<String>,
        #[serde(default)]
        folder: Option<Id>,
        #[serde(default)]
        outside: bool,
    },
    CloseTab { tab: Id },
    /// Names a tab. With an empty name it goes by its agent's session again.
    RenameTab { tab: Id, name: String },
    /// Puts a tab into a folder of the sidebar, or without one outside all of them.
    MoveTab {
        tab: Id,
        #[serde(default)]
        folder: Option<Id>,
        index: usize,
    },
    NewFolder { name: String },
    RenameFolder { folder: Id, name: String },
    MoveFolder { folder: Id, index: usize },
    CollapseFolder { folder: Id, collapsed: bool },
    ColorFolder { folder: Id, color: FolderColor },
    /// Removes a folder and keeps its tabs.
    DeleteFolder { folder: Id },
    /// Closes every tab in a folder.
    CloseFolder { folder: Id },
    Split {
        pane: Id,
        dir: Dir,
        #[serde(default)]
        command: Option<Vec<String>>,
    },
    ClosePane { pane: Id },
    RestartPane { pane: Id },
    SetRatio { tab: Id, path: Vec<u8>, ratio: f32 },
    Resize { pane: Id, cols: u16, rows: u16 },
    Focus {
        #[serde(default)]
        pane: Option<Id>,
        window_focused: bool,
    },
    /// Marks a pane as needing the user.
    Notify { pane: Id, kind: NeedKind, text: String },
    /// Something an agent's hook reported, with the prompt if it was one.
    Hook {
        pane: Id,
        event: AgentEvent,
        #[serde(default)]
        prompt: Option<String>,
    },
    /// Shows a short text on the row of the pane's tab, under a key of the caller's choice.
    StatusSet { pane: Id, key: String, text: String },
    StatusClear { pane: Id, key: String },
    /// Replies with the whole model.
    List,
    /// Replies with a repo's branches, the most recently used first, and the current one.
    Branches { repo: Id },
    /// Replies with the repo's checkouts that are not open, for choosing one to open.
    Worktrees { repo: Id },
    /// Opens the worktree of a branch, and adds one if the branch is checked out nowhere. `start`
    /// is typed into its shell once that is ready, unless it was open already.
    WorktreeCreate {
        repo: Id,
        branch: String,
        base: String,
        #[serde(default)]
        start: Option<String>,
    },
    /// Closes a workspace and deletes its worktree. When that would lose work, nothing happens
    /// without `force` and the reply says why.
    WorktreeRemove {
        workspace: Id,
        #[serde(default)]
        force: bool,
    },
    /// Replies with the project file for a workspace and whether the user has approved it.
    Project { workspace: Id },
    /// Approves the project file, if `content` is what it still says.
    TrustProject { workspace: Id, content: String },
    /// Runs a command from the project file in a tab of its own.
    RunCommand { workspace: Id, name: String },
    /// Says how much of a pane's `Output` the client has dealt with since the last time. It gets
    /// no reply. A client that falls too far behind is sent nothing more of that pane until it
    /// has caught up, and then a `Replay`, so that neither side piles up output.
    Ack { pane: Id, bytes: usize },
    /// Forgets a pane's output above the part that is on screen.
    ClearHistory { pane: Id },
    /// Replies with the user's settings as they are now.
    Settings,
    /// Changes some of the settings and replies like `Settings`.
    ChangeSettings { changes: Map<String, Value> },
    /// Makes sure there is a settings file and replies with its path.
    SettingsFile,
    /// Replies with the agents that can report to muxboard, and which of them do.
    Agents,
    /// Adds muxboard's hooks to an agent's own settings, or takes them out. Replies like `Agents`.
    ConnectAgent { agent: String, on: bool },
    /// Finds which of these names, as they stand in a pane's output, are files or folders.
    FindPaths { pane: Id, names: Vec<String> },
}

/// What a daemon answers to a client that speaks another version.
pub fn version_mismatch(client: u32) -> String {
    format!("protocol version mismatch: the daemon speaks {PROTOCOL_VERSION}, the client {client}")
}

/// The version of the daemon that gave this answer. None if it is about something else.
pub fn version_spoken(answer: &str) -> Option<u32> {
    let (_, rest) = answer.split_once("the daemon speaks ")?;
    rest.split(',').next()?.trim().parse().ok()
}

/// A request plus the id its reply will echo.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Envelope {
    pub id: u64,
    #[serde(flatten)]
    pub request: Request,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMsg {
    Reply {
        id: u64,
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        data: Option<serde_json::Value>,
    },
    /// The whole model, sent to subscribers after any change.
    Model { model: Model },
    /// The last frame a client receives after it said `Bye`.
    Bye,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn round_trip(frame: Frame) -> Frame {
        let mut bytes = Vec::new();
        write_frame(&mut bytes, &frame).unwrap();
        read_frame(&mut Cursor::new(bytes)).unwrap()
    }

    /// Hands out one byte per read call, like a slow socket.
    struct Trickle(Cursor<Vec<u8>>);
    impl Read for Trickle {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let n = buf.len().min(1);
            self.0.read(&mut buf[..n])
        }
    }

    #[test]
    fn control_frame_round_trips() {
        let frame = Frame::Control(r#"{"type":"subscribe"}"#.to_string());
        assert_eq!(round_trip(frame.clone()), frame);
    }

    #[test]
    fn output_frame_round_trips_with_binary_data() {
        let frame = Frame::Output { pane: 7, data: vec![0, 0x1b, b']', 0xff, b'\n'] };
        assert_eq!(round_trip(frame.clone()), frame);
    }

    #[test]
    fn replay_frame_round_trips() {
        let frame = Frame::Replay { pane: 4, data: b"earlier output\r\n".to_vec() };
        assert_eq!(round_trip(frame.clone()), frame);
    }

    #[test]
    fn input_frame_round_trips_when_empty() {
        let frame = Frame::Input { pane: u32::MAX, data: vec![] };
        assert_eq!(round_trip(frame.clone()), frame);
    }

    #[test]
    fn wire_layout_is_length_then_kind_then_payload() {
        let mut bytes = Vec::new();
        write_frame(&mut bytes, &Frame::Output { pane: 2, data: b"hi".to_vec() }).unwrap();
        assert_eq!(bytes, [6, 0, 0, 0, 2, 2, 0, 0, 0, b'h', b'i']);
    }

    #[test]
    fn a_frame_split_across_many_reads_is_reassembled() {
        let frame = Frame::Output { pane: 3, data: b"hello world".to_vec() };
        let mut bytes = Vec::new();
        write_frame(&mut bytes, &frame).unwrap();
        assert_eq!(read_frame(&mut Trickle(Cursor::new(bytes))).unwrap(), frame);
    }

    #[test]
    fn frames_are_read_in_the_order_written() {
        let mut bytes = Vec::new();
        write_frame(&mut bytes, &Frame::Input { pane: 1, data: b"a".to_vec() }).unwrap();
        write_frame(&mut bytes, &Frame::Input { pane: 1, data: b"b".to_vec() }).unwrap();
        let mut reader = Cursor::new(bytes);
        assert_eq!(read_frame(&mut reader).unwrap(), Frame::Input { pane: 1, data: b"a".to_vec() });
        assert_eq!(read_frame(&mut reader).unwrap(), Frame::Input { pane: 1, data: b"b".to_vec() });
    }

    #[test]
    fn a_length_over_the_limit_is_rejected_before_reading_the_payload() {
        let mut header = ((MAX_FRAME + 1) as u32).to_le_bytes().to_vec();
        header.push(KIND_CONTROL);
        let err = read_frame(&mut Cursor::new(header)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn writing_a_payload_over_the_limit_is_refused() {
        let frame = Frame::Output { pane: 1, data: vec![0; MAX_FRAME] };
        let err = write_frame(&mut Vec::new(), &frame).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn an_unknown_kind_is_rejected() {
        let err = read_frame(&mut Cursor::new(vec![0, 0, 0, 0, 9])).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn an_output_frame_too_short_for_a_pane_id_is_rejected() {
        let err = read_frame(&mut Cursor::new(vec![2, 0, 0, 0, KIND_OUTPUT, 1, 2])).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn a_stream_that_ends_mid_frame_is_an_eof_error() {
        let mut bytes = Vec::new();
        write_frame(&mut bytes, &Frame::Control("{}".into())).unwrap();
        bytes.pop();
        let err = read_frame(&mut Cursor::new(bytes)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn a_request_is_flat_json_with_its_id_beside_the_type() {
        let json = r#"{"id":7,"type":"split","pane":3,"dir":"right"}"#;
        let parsed: Envelope = Frame::Control(json.into()).parse().unwrap();
        assert_eq!(parsed, Envelope { id: 7, request: Request::Split { pane: 3, dir: Dir::Right, command: None } });
    }

    #[test]
    fn a_daemon_of_another_version_can_be_told_apart() {
        assert_eq!(version_spoken(&version_mismatch(1)), Some(PROTOCOL_VERSION));
        // Word for word what the versions before this one say.
        let old = "protocol version mismatch: the daemon speaks 2, the client 4";
        assert_eq!(version_spoken(old), Some(2));
        assert_eq!(version_spoken("say hello first"), None);
    }

    #[test]
    fn a_reply_omits_empty_fields() {
        let reply = ServerMsg::Reply { id: 7, ok: true, error: None, data: None };
        assert_eq!(Frame::control(&reply), Frame::Control(r#"{"type":"reply","id":7,"ok":true}"#.into()));
    }

    #[test]
    fn a_model_snapshot_with_panes_survives_the_trip_to_a_client() {
        let mut model = Model::default();
        model.open_folder("/code/app", vec![]);
        let sent = ServerMsg::Model { model };
        assert_eq!(Frame::control(&sent).parse::<ServerMsg>(), Some(sent));
    }

    #[test]
    fn parse_returns_none_for_a_non_control_frame() {
        let frame = Frame::Output { pane: 1, data: b"{}".to_vec() };
        assert_eq!(frame.parse::<Envelope>(), None);
    }
}

//! Session messages exchanged over the encrypted channel.
//!
//! Every message belongs to a [`Stream`]; the writer drains streams in
//! priority order so input never waits behind frames or file data.

use serde::{Deserialize, Serialize};

/// Wire protocol version announced in discovery. 1.x (Python) is version 1.
pub const PROTO_VERSION: u16 = 2;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Mode {
    RemoteControl,
    FileTransfer,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum RejectReason {
    Declined,
    Busy,
    IncompatibleVersion,
}

/// Priority class of a message; lower value is sent first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum Stream {
    Control = 0,
    Clipboard = 1,
    Frame = 2,
    File = 3,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MonitorInfo {
    pub id: u32,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub primary: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Codec {
    Jpeg,
}

/// Why the controlled side accepts no input.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ViewOnlyReason {
    User,
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Quality {
    Auto,
    High,
    Low,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Msg {
    Request {
        mode: Mode,
        device_name: String,
        os: String,
    },
    Answer {
        accepted: bool,
        reason: Option<RejectReason>,
        os: String,
    },
    /// Coordinates are normalized to 0..=1 within the given monitor.
    MouseMove {
        monitor: u32,
        x: f32,
        y: f32,
    },
    MouseButton {
        button: MouseButton,
        down: bool,
    },
    Scroll {
        dx: f32,
        dy: f32,
    },
    /// Physical key as a USB HID usage; the target applies its own layout.
    Key {
        hid_usage: u16,
        down: bool,
    },
    Clipboard {
        text: String,
    },
    Monitors(Vec<MonitorInfo>),
    SelectMonitor {
        id: u32,
    },
    Frame {
        monitor: u32,
        codec: Codec,
        width: u32,
        height: u32,
        data: Vec<u8>,
    },
    FileOffer {
        id: u32,
        name: String,
        size: u64,
    },
    FileData {
        id: u32,
        bytes: Vec<u8>,
    },
    FileEnd {
        id: u32,
    },
    FileCancel {
        id: u32,
    },
    Bye,
    /// Keep-alive the writer sends when idle; never reaches the app.
    /// Appended last: postcard encodes variants by index.
    Ping,
    ViewOnly {
        reason: Option<ViewOnlyReason>,
    },
    Quality(Quality),
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("malformed message: {0}")]
pub struct DecodeError(String);

impl Msg {
    pub fn stream(&self) -> Stream {
        match self {
            Msg::Clipboard { .. } => Stream::Clipboard,
            Msg::Frame { .. } => Stream::Frame,
            Msg::FileOffer { .. }
            | Msg::FileData { .. }
            | Msg::FileEnd { .. }
            | Msg::FileCancel { .. } => Stream::File,
            _ => Stream::Control,
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        // Serializing an owned enum into a Vec cannot fail.
        postcard::to_allocvec(self).expect("postcard serialization of Msg")
    }

    pub fn decode(bytes: &[u8]) -> Result<Msg, DecodeError> {
        postcard::from_bytes(bytes).map_err(|e| DecodeError(e.to_string()))
    }
}

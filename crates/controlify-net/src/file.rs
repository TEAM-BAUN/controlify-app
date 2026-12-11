//! File transfer: `send_file` streams a file over a session; `FileSink`
//! writes incoming files into a directory.
//!
//! Incoming data goes to `<name>.part` and is renamed when the offered size
//! has arrived. Cancel, disconnect, overflow or a short file delete the `.part`.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::chunk::CHUNK_PAYLOAD;
use crate::msg::{Msg, Stream};
use crate::session::Session;

const FALLBACK_NAME: &str = "received-file";
/// File messages allowed to wait in the session queue while sending.
const SEND_WINDOW: usize = 8;
/// Incoming transfers open at once; further offers are refused.
const MAX_ACTIVE: usize = 8;
/// How often a sender waiting on a stalled peer checks for cancel.
const CANCEL_POLL: Duration = Duration::from_millis(100);

fn session_err(e: crate::session::SendError) -> io::Error {
    io::Error::new(io::ErrorKind::BrokenPipe, e)
}

pub fn send_file(
    session: &Session,
    id: u32,
    path: &Path,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64, u64),
) -> io::Result<()> {
    let mut file = File::open(path)?;
    let total = file.metadata()?.len();
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| FALLBACK_NAME.into());
    session
        .send(Msg::FileOffer {
            id,
            name,
            size: total,
        })
        .map_err(session_err)?;

    let mut sent = 0u64;
    let mut buf = vec![0u8; CHUNK_PAYLOAD];
    loop {
        let ready = session
            .wait_queue_below_timeout(Stream::File, SEND_WINDOW, CANCEL_POLL)
            .map_err(session_err)?;
        if cancel.load(Ordering::SeqCst) {
            return session.send(Msg::FileCancel { id }).map_err(session_err);
        }
        if !ready {
            continue;
        }
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        session
            .send(Msg::FileData {
                id,
                bytes: buf[..n].to_vec(),
            })
            .map_err(session_err)?;
        sent += n as u64;
        progress(sent, total);
    }
    if total == 0 {
        progress(0, 0);
    }
    session.send(Msg::FileEnd { id }).map_err(session_err)
}

#[derive(Debug, Clone, PartialEq)]
pub enum FileEvent {
    Started { id: u32, name: String, size: u64 },
    Progress { id: u32, received: u64 },
    Saved { id: u32, path: PathBuf },
    Cancelled { id: u32 },
}

struct Incoming {
    file: File,
    /// Cleaned offered name, before numbering.
    name: String,
    part: PathBuf,
    target: PathBuf,
    size: u64,
    received: u64,
}

pub struct FileSink {
    dir: PathBuf,
    active: HashMap<u32, Incoming>,
}

/// Longest stored name in bytes; leaves room for `-N` and `.part`.
const MAX_NAME: usize = 200;
const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Characters a peer could use to hide or reorder text: controls,
/// zero-width and direction marks, bidi embeddings, overrides and isolates,
/// the Arabic letter mark and the BOM. Stripped from every peer-supplied
/// name (file names here, device names in the app).
pub fn is_unsafe_char(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{200B}'..='\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2066}'..='\u{2069}'
                | '\u{061C}'
                | '\u{FEFF}'
        )
}

/// Makes a peer-supplied name safe on every OS: final path component only,
/// no control/format characters or Windows-forbidden characters, no trailing
/// dots or spaces, no reserved device names, at most `MAX_NAME` bytes.
fn clean_name(name: &str) -> String {
    let base = Path::new(name)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut cleaned: String = base
        .chars()
        .filter(|&c| !is_unsafe_char(c))
        .map(|c| if "<>:\"/\\|?*".contains(c) { '_' } else { c })
        .collect();
    cleaned.truncate(cleaned.trim_end_matches(['.', ' ']).len());
    if cleaned.is_empty() || cleaned.chars().all(|c| c == '.') {
        return FALLBACK_NAME.into();
    }
    let stem = cleaned.split('.').next().unwrap_or_default().trim_end();
    if RESERVED.iter().any(|r| r.eq_ignore_ascii_case(stem)) {
        cleaned.insert(0, '_');
    }
    shorten(&cleaned)
}

/// Cuts the stem on a char boundary so the whole name fits `MAX_NAME`, keeping a short extension.
fn shorten(name: &str) -> String {
    if name.len() <= MAX_NAME {
        return name.into();
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && e.len() <= 16 => (s, format!(".{e}")),
        _ => (name, String::new()),
    };
    let mut end = MAX_NAME - ext.len();
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{ext}", &stem[..end])
}

fn numbered(name: &str, n: u32) -> String {
    if n == 0 {
        return name.into();
    }
    match name.rsplit_once('.') {
        Some((base, ext)) if !base.is_empty() => format!("{base}-{n}.{ext}"),
        _ => format!("{name}-{n}"),
    }
}

impl FileSink {
    pub fn new(dir: PathBuf) -> FileSink {
        FileSink {
            dir,
            active: HashMap::new(),
        }
    }

    pub fn handle(&mut self, msg: &Msg) -> Option<FileEvent> {
        match msg {
            Msg::FileOffer { id, name, size } => Some(self.offer(*id, name, *size)),
            Msg::FileData { id, bytes } => self.data(*id, bytes),
            Msg::FileEnd { id } => self.end(*id),
            Msg::FileCancel { id } => self
                .discard(*id)
                .then_some(FileEvent::Cancelled { id: *id }),
            _ => None,
        }
    }

    pub fn abort_all(&mut self) {
        let ids: Vec<u32> = self.active.keys().copied().collect();
        for id in ids {
            self.discard(id);
        }
    }

    fn offer(&mut self, id: u32, name: &str, size: u64) -> FileEvent {
        self.discard(id);
        if self.active.len() >= MAX_ACTIVE {
            return FileEvent::Cancelled { id };
        }
        let clean = clean_name(name);
        let Some((file, part, target)) = self.reserve(&clean) else {
            return FileEvent::Cancelled { id };
        };
        let name = target
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.active.insert(
            id,
            Incoming {
                file,
                name: clean,
                part,
                target,
                size,
                received: 0,
            },
        );
        FileEvent::Started { id, name, size }
    }

    /// Picks the first free `name`, `name-1`, … whose final file and `.part`
    /// do not exist and are not reserved by another transfer.
    fn reserve(&self, name: &str) -> Option<(File, PathBuf, PathBuf)> {
        let taken: HashSet<&PathBuf> = self.active.values().map(|t| &t.target).collect();
        for n in 0..10_000 {
            let target = self.dir.join(numbered(name, n));
            let part = self.dir.join(format!("{}.part", numbered(name, n)));
            if taken.contains(&target) || target.exists() {
                continue;
            }
            if let Ok(file) = OpenOptions::new().write(true).create_new(true).open(&part) {
                return Some((file, part, target));
            }
        }
        None
    }

    /// First `name`, `name-1`, … that does not exist and is not reserved by another transfer.
    fn free_target(&self, name: &str) -> Option<PathBuf> {
        let taken: HashSet<&PathBuf> = self.active.values().map(|t| &t.target).collect();
        (0..10_000)
            .map(|n| self.dir.join(numbered(name, n)))
            .find(|p| !taken.contains(p) && !p.exists())
    }

    fn data(&mut self, id: u32, bytes: &[u8]) -> Option<FileEvent> {
        let t = self.active.get_mut(&id)?;
        let received = t.received + bytes.len() as u64;
        if received > t.size || t.file.write_all(bytes).is_err() {
            self.discard(id);
            return Some(FileEvent::Cancelled { id });
        }
        t.received = received;
        Some(FileEvent::Progress { id, received })
    }

    fn end(&mut self, id: u32) -> Option<FileEvent> {
        let t = self.active.remove(&id)?;
        let complete = t.received == t.size && t.file.sync_all().is_ok();
        drop(t.file);
        // The reserved name may have appeared since the offer; take the next free one.
        let target = if t.target.exists() {
            self.free_target(&t.name)
        } else {
            Some(t.target)
        };
        if complete
            && let Some(target) = target
            && fs::rename(&t.part, &target).is_ok()
        {
            return Some(FileEvent::Saved { id, path: target });
        }
        let _ = fs::remove_file(&t.part);
        Some(FileEvent::Cancelled { id })
    }

    /// Drops a transfer and deletes its `.part`; false if `id` was not active.
    fn discard(&mut self, id: u32) -> bool {
        let Some(t) = self.active.remove(&id) else {
            return false;
        };
        drop(t.file);
        let _ = fs::remove_file(&t.part);
        true
    }
}

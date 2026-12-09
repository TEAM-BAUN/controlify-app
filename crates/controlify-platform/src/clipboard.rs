//! Text clipboard sync. arboard has no change notification, so the local
//! clipboard is polled; text received from the peer is remembered so it is
//! not sent back.

use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::PlatformError;

/// Equals controlify-net's session limit for `Msg::Clipboard`.
pub const MAX_CLIPBOARD_TEXT: usize = 1_048_576;
const POLL_INTERVAL: Duration = Duration::from_millis(500);

pub trait ClipboardBackend {
    fn get_text(&mut self) -> Option<String>;
    fn set_text(&mut self, text: &str) -> Result<(), PlatformError>;
}

pub struct ClipboardSync<B> {
    backend: B,
    seen: Option<String>,
}

impl<B: ClipboardBackend> ClipboardSync<B> {
    /// Text already on the clipboard at start is not sent.
    pub fn new(mut backend: B) -> Self {
        let seen = backend.get_text();
        ClipboardSync { backend, seen }
    }

    /// Text copied locally since the last poll or apply, if it fits the limit.
    pub fn poll(&mut self) -> Option<String> {
        let current = self.backend.get_text();
        if current == self.seen {
            return None;
        }
        self.seen.clone_from(&current);
        current.filter(|t| t.len() <= MAX_CLIPBOARD_TEXT)
    }

    pub fn apply_remote(&mut self, text: &str) -> Result<(), PlatformError> {
        self.backend.set_text(text)?;
        self.seen = Some(text.to_owned());
        Ok(())
    }
}

struct Arboard(arboard::Clipboard);

impl ClipboardBackend for Arboard {
    fn get_text(&mut self) -> Option<String> {
        self.0.get_text().ok()
    }

    fn set_text(&mut self, text: &str) -> Result<(), PlatformError> {
        self.0
            .set_text(text)
            .map_err(|e| PlatformError::Clipboard(e.to_string()))
    }
}

enum Command {
    Apply(String),
    Stop,
}

/// Owns one long-lived system clipboard (on Linux the owning process must
/// stay alive for pasted text to remain available) and polls it.
pub struct ClipboardThread {
    commands: Sender<Command>,
    thread: Option<JoinHandle<()>>,
}

impl ClipboardThread {
    /// `on_local_change` receives text copied on this machine; the app sends
    /// it as `Msg::Clipboard`.
    pub fn start(
        mut on_local_change: impl FnMut(String) + Send + 'static,
    ) -> Result<ClipboardThread, PlatformError> {
        let (commands, rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let thread = thread::spawn(move || {
            let clipboard = match arboard::Clipboard::new() {
                Ok(c) => {
                    let _ = ready_tx.send(Ok(()));
                    c
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(PlatformError::Clipboard(e.to_string())));
                    return;
                }
            };
            let mut sync = ClipboardSync::new(Arboard(clipboard));
            loop {
                match rx.recv_timeout(POLL_INTERVAL) {
                    Ok(Command::Apply(text)) => {
                        if let Err(e) = sync.apply_remote(&text) {
                            log::warn!("{e}");
                        }
                    }
                    Ok(Command::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                    Err(RecvTimeoutError::Timeout) => {
                        if let Some(text) = sync.poll() {
                            on_local_change(text);
                        }
                    }
                }
            }
        });
        let ready = ready_rx
            .recv()
            .unwrap_or_else(|_| Err(PlatformError::Clipboard("clipboard thread died".into())));
        if let Err(e) = ready {
            let _ = thread.join();
            return Err(e);
        }
        Ok(ClipboardThread {
            commands,
            thread: Some(thread),
        })
    }

    /// Puts text received from the peer on the local clipboard.
    pub fn apply_remote(&self, text: String) {
        let _ = self.commands.send(Command::Apply(text));
    }

    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        let _ = self.commands.send(Command::Stop);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for ClipboardThread {
    fn drop(&mut self) {
        self.shutdown();
    }
}

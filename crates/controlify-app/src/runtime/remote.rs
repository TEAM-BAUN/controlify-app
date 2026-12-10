//! Remote-control session: frames and monitors to the viewer, input to the
//! target, clipboard both ways.
//!
//! Frames bypass the coordinator: the viewer's session forwarder puts them in
//! a one-slot [`FrameMailbox`] (latest wins), a decoder thread turns them into
//! BGRA in the shared frame slot, and only the slot's empty → full change
//! reaches the coordinator. A fast target therefore cannot grow memory.

use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

use controlify_net::msg::{Msg, Quality, ViewOnlyReason};
use controlify_net::session::Session;
use controlify_platform::clipboard::ClipboardThread;
use controlify_platform::input::InputThread;
use controlify_platform::jpeg::{self, Bgra};
use controlify_platform::quality::QualitySetting;
use controlify_platform::streamer::{FrameStreamer, StreamerEvent};

use super::connect::State;
use super::{Coordinator, Input, RuntimeCommand, RuntimeEvent};

/// Decoded frame waiting for the UI; shared with every `Runtime` handle.
pub(super) type FrameSlot = Arc<Mutex<Option<Bgra>>>;

/// JPEG bytes from the viewer's session to its decoder, newest only.
#[derive(Default)]
pub(super) struct FrameMailbox {
    mail: Mutex<Mail>,
    ready: Condvar,
}

#[derive(Default)]
struct Mail {
    /// Generation of the session whose decoder runs.
    open: Option<u64>,
    jpeg: Option<Vec<u8>>,
}

impl FrameMailbox {
    /// Whether frames of `generation` go here (its decoder runs).
    pub(super) fn accepts(&self, generation: u64) -> bool {
        self.mail.lock().unwrap().open == Some(generation)
    }

    /// Replaces any waiting frame; dropped if `generation`'s decoder is gone.
    pub(super) fn put(&self, generation: u64, jpeg: Vec<u8>) {
        let mut mail = self.mail.lock().unwrap();
        if mail.open == Some(generation) {
            mail.jpeg = Some(jpeg);
            self.ready.notify_one();
        }
    }

    fn open(&self, generation: u64) {
        *self.mail.lock().unwrap() = Mail {
            open: Some(generation),
            jpeg: None,
        };
    }

    fn close(&self) {
        *self.mail.lock().unwrap() = Mail::default();
        self.ready.notify_all();
    }

    /// Blocks for the next frame; `None` once `generation` is closed.
    fn take(&self, generation: u64) -> Option<Vec<u8>> {
        let mut mail = self.mail.lock().unwrap();
        loop {
            if mail.open != Some(generation) {
                return None;
            }
            if let Some(jpeg) = mail.jpeg.take() {
                return Some(jpeg);
            }
            mail = self.ready.wait(mail).unwrap();
        }
    }
}

/// Threads of the running remote-control session.
pub(super) struct Remote {
    viewer: bool,
    streamer: Option<FrameStreamer>,
    input: Option<InputThread>,
    /// Target: no input injection on this machine.
    unsupported: bool,
    /// Target: the user turned input off.
    view_only: bool,
    clipboard: Option<ClipboardThread>,
    decoder: Option<JoinHandle<()>>,
}

impl Remote {
    /// A view-only target (by choice or unsupported) takes nothing from the
    /// viewer, clipboard included; the viewer always takes the target's.
    fn accepts_peer_clipboard(&self) -> bool {
        self.viewer || !(self.view_only || self.unsupported)
    }
}

fn quality_setting(q: Quality) -> QualitySetting {
    match q {
        Quality::Auto => QualitySetting::Auto,
        Quality::High => QualitySetting::High,
        Quality::Low => QualitySetting::Low,
    }
}

/// Input the viewer may send; anything else from the UI is dropped.
fn is_input(msg: &Msg) -> bool {
    matches!(
        msg,
        Msg::MouseMove { .. }
            | Msg::MouseButton { .. }
            | Msg::Scroll { .. }
            | Msg::Key { .. }
            | Msg::SelectMonitor { .. }
    )
}

impl Coordinator {
    pub(super) fn active(&self) -> Option<(u64, Session)> {
        match &self.state {
            State::Active {
                generation,
                session,
            } => Some((*generation, session.clone())),
            _ => None,
        }
    }

    /// Called right after `SessionStarted` of a remote-control session.
    pub(super) fn start_remote(&mut self, viewer: bool) {
        let Some((generation, session)) = self.active() else {
            return;
        };
        let mut remote = Remote {
            viewer,
            streamer: None,
            input: None,
            unsupported: false,
            view_only: false,
            clipboard: None,
            decoder: None,
        };
        if viewer {
            remote.decoder = Some(self.start_decoder(generation));
            let _ = session.send(Msg::Quality(self.opts.quality.clone()));
        } else {
            let hooks = self.opts.platform.clone();
            let tx = self.tx.clone();
            let capture = hooks.capture.clone();
            remote.streamer = Some(FrameStreamer::start(
                session.clone(),
                move || capture(),
                None,
                QualitySetting::Auto,
                move |event| {
                    let _ = tx.send(Input::Streamer { generation, event });
                },
            ));
            if hooks.can_inject {
                // Monitors follow from the streamer's first `Monitors` event.
                match InputThread::start_with(move || (hooks.input)(), Vec::new()) {
                    Ok(input) => remote.input = Some(input),
                    Err(e) => log::warn!("input unavailable: {e}"),
                }
            }
            if remote.input.is_none() {
                remote.unsupported = true;
                let _ = session.send(Msg::ViewOnly {
                    reason: Some(ViewOnlyReason::Unsupported),
                });
            }
        }
        if self.opts.platform.clipboard {
            let peer = session.clone();
            match ClipboardThread::start(move |text| {
                let _ = peer.send(Msg::Clipboard { text });
            }) {
                Ok(c) => remote.clipboard = Some(c),
                Err(e) => log::warn!("clipboard unavailable: {e}"),
            }
        }
        let clipboard = remote.clipboard.is_some();
        self.remote = Some(remote);
        if clipboard {
            self.emit(RuntimeEvent::ClipboardActive(true));
        }
    }

    fn start_decoder(&self, generation: u64) -> JoinHandle<()> {
        let (frames, slot, tx) = (
            self.frames.clone(),
            self.frame_slot.clone(),
            self.tx.clone(),
        );
        *slot.lock().unwrap() = None;
        frames.open(generation);
        thread::spawn(move || {
            while let Some(data) = frames.take(generation) {
                match jpeg::decode(&data) {
                    Ok(frame) => {
                        let was_empty = slot.lock().unwrap().replace(frame).is_none();
                        if was_empty && tx.send(Input::FrameReady { generation }).is_err() {
                            return;
                        }
                    }
                    Err(e) => log::debug!("frame skipped: {e}"),
                }
            }
        })
    }

    /// Stops the session's threads: streamer, input (releases held keys),
    /// clipboard, decoder.
    pub(super) fn stop_remote(&mut self) {
        let Some(mut remote) = self.remote.take() else {
            return;
        };
        if let Some(s) = remote.streamer.take() {
            s.stop();
        }
        if let Some(i) = remote.input.take() {
            i.stop();
        }
        if let Some(c) = remote.clipboard.take() {
            c.stop();
        }
        if let Some(d) = remote.decoder.take() {
            self.frames.close();
            let _ = d.join();
            *self.frame_slot.lock().unwrap() = None;
        }
    }

    /// A message of the active session, after the request/answer exchange.
    pub(super) fn on_remote_msg(&mut self, msg: Msg) {
        let Some(remote) = &self.remote else {
            return;
        };
        match msg {
            Msg::Clipboard { text } => {
                if let Some(c) = remote
                    .clipboard
                    .as_ref()
                    .filter(|_| remote.accepts_peer_clipboard())
                {
                    c.apply_remote(text);
                }
            }
            // Viewer side.
            Msg::Monitors(list) if remote.viewer => self.emit(RuntimeEvent::Monitors(list)),
            Msg::ViewOnly { reason } if remote.viewer => self.emit(RuntimeEvent::ViewOnly(reason)),
            // Arrived before the decoder opened the mailbox.
            Msg::Frame { data, .. } if remote.viewer => {
                if let Some(generation) = self.state.generation() {
                    self.frames.put(generation, data);
                }
            }
            // Target side.
            Msg::SelectMonitor { id } if !remote.viewer => {
                if let Some(s) = &remote.streamer {
                    s.select_monitor(id);
                }
            }
            Msg::Quality(q) if !remote.viewer => {
                if let Some(s) = &remote.streamer {
                    s.set_quality(quality_setting(q));
                }
            }
            msg if !remote.viewer && is_input(&msg) => {
                if let (Some(input), false) = (&remote.input, remote.view_only) {
                    input.send(msg);
                }
            }
            _ => {}
        }
    }

    pub(super) fn remote_command(&mut self, cmd: RuntimeCommand) {
        let viewer = self.remote.as_ref().map(|r| r.viewer);
        let session = self.active().map(|(_, s)| s);
        // A pick in the viewer lasts for its session only; the start quality
        // changes only through Settings.
        if let RuntimeCommand::SetDefaultQuality(q) = &cmd {
            self.opts.quality = q.clone();
        }
        match cmd {
            RuntimeCommand::Input(msg) => {
                if let (Some(true), Some(s)) = (viewer, session)
                    && is_input(&msg)
                {
                    let _ = s.send(msg);
                }
            }
            RuntimeCommand::SetQuality(q) | RuntimeCommand::SetDefaultQuality(q) => {
                if let (Some(true), Some(s)) = (viewer, session) {
                    let _ = s.send(Msg::Quality(q));
                }
            }
            RuntimeCommand::SetViewOnly(on) => {
                let (Some(remote), Some(s)) = (self.remote.as_mut(), session) else {
                    return;
                };
                if remote.viewer || remote.unsupported {
                    return;
                }
                remote.view_only = on;
                if on && let Some(i) = &remote.input {
                    i.release();
                }
                let _ = s.send(Msg::ViewOnly {
                    reason: on.then_some(ViewOnlyReason::User),
                });
            }
            _ => {}
        }
    }

    pub(super) fn on_streamer(&mut self, event: StreamerEvent) {
        match event {
            StreamerEvent::Monitors(list) => {
                if let Some(i) = self.remote.as_ref().and_then(|r| r.input.as_ref()) {
                    i.set_monitors(list);
                }
            }
            StreamerEvent::Failed(e) => self.emit(RuntimeEvent::StreamFailed(e.to_string())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn remote(viewer: bool, view_only: bool, unsupported: bool) -> Remote {
        Remote {
            viewer,
            streamer: None,
            input: None,
            unsupported,
            view_only,
            clipboard: None,
            decoder: None,
        }
    }

    #[test]
    fn target_ignores_peer_clipboard_while_view_only() {
        assert!(remote(false, false, false).accepts_peer_clipboard());
        assert!(!remote(false, true, false).accepts_peer_clipboard());
        assert!(!remote(false, false, true).accepts_peer_clipboard());
        // The viewer always takes the target's clipboard.
        assert!(remote(true, false, false).accepts_peer_clipboard());
    }
}

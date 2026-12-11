//! File-transfer session: both sides send and receive.
//!
//! The initiator's outgoing IDs are odd and the target's even, so a
//! `FileCancel` tells by its ID whether it stops my send or the peer's.
//! One sender thread works through the outgoing queue in order; incoming
//! files go through a [`FileSink`] on the coordinator thread. The
//! coordinator's map of outgoing IDs is the authority on what is still
//! running: a cancel emits `Cancelled` and removes the entry at once, and
//! sender-thread updates for an ID no longer in the map are dropped, so every
//! file gets exactly one terminal event. Once `FileEnd` is queued a cancel is
//! ignored and the file ends as `Sent`.
//!
//! Incoming file messages are bounded by [`FileBacklog`]: the session
//! forwarder waits while `BACKLOG` of them are unhandled, so a slow disk
//! stalls the sender through TCP instead of buffering the file in memory.

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use controlify_net::file::{FileEvent, FileSink, send_file};
use controlify_net::msg::{Msg, Stream};
use controlify_net::session::Session;

use super::{Coordinator, Input, RuntimeEvent};

/// Progress events per file are at most one per this interval.
const PROGRESS_EVERY: Duration = Duration::from_millis(100);
/// How often the sender, waiting for its last chunks to go out, checks for cancel.
const CANCEL_POLL: Duration = Duration::from_millis(100);
/// Incoming file messages (≤ 60 KiB each) forwarded but not yet handled.
const BACKLOG: usize = 32;

/// Counts incoming file messages between the session forwarder and the
/// coordinator, for the session whose file transfer runs.
#[derive(Default)]
pub(super) struct FileBacklog {
    /// Open generation and its unhandled message count.
    state: Mutex<(Option<u64>, usize)>,
    room: Condvar,
}

impl FileBacklog {
    /// Forwarder, before passing on a file message: waits while
    /// `generation`'s backlog is full, then counts the message. Messages of a
    /// session whose backlog is not open pass uncounted.
    pub(super) fn admit(&self, generation: u64) {
        let mut s = self.state.lock().unwrap();
        while s.0 == Some(generation) && s.1 >= BACKLOG {
            s = self.room.wait(s).unwrap();
        }
        if s.0 == Some(generation) {
            s.1 += 1;
        }
    }

    /// Coordinator, after handling a file message of `generation`.
    pub(super) fn release(&self, generation: u64) {
        let mut s = self.state.lock().unwrap();
        if s.0 == Some(generation) {
            s.1 = s.1.saturating_sub(1);
            self.room.notify_all();
        }
    }

    fn open(&self, generation: u64) {
        *self.state.lock().unwrap() = (Some(generation), 0);
    }

    /// Wakes every waiting forwarder; nothing is counted until the next open.
    fn close(&self) {
        *self.state.lock().unwrap() = (None, 0);
        self.room.notify_all();
    }
}

const RUNNING: u8 = 0;
const CANCELLED: u8 = 1;
const END_QUEUED: u8 = 2;

/// One outgoing file, shared by the coordinator and the sender thread.
#[derive(Default)]
struct Outgoing {
    /// `RUNNING`, then `CANCELLED` (coordinator) or `END_QUEUED` (sender).
    phase: AtomicU8,
    /// What `send_file` watches; also set for every file at session end.
    flag: AtomicBool,
}

impl Outgoing {
    /// Coordinator: false once the end is queued (the file ends as `Sent`).
    fn cancel(&self) -> bool {
        let won = self
            .phase
            .compare_exchange(RUNNING, CANCELLED, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok();
        if won {
            self.flag.store(true, Ordering::SeqCst);
        }
        won
    }

    /// Sender, after `send_file` returned: false if cancelled first.
    fn end_queued(&self) -> bool {
        self.phase
            .compare_exchange(RUNNING, END_QUEUED, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum FileUpdate {
    Queued {
        id: u32,
        name: String,
        size: u64,
        outgoing: bool,
    },
    Progress {
        id: u32,
        done: u64,
    },
    /// Incoming file complete.
    Saved {
        id: u32,
        path: PathBuf,
    },
    /// Outgoing file complete.
    Sent {
        id: u32,
    },
    Cancelled {
        id: u32,
    },
    Failed {
        id: u32,
        error: String,
    },
}

impl FileUpdate {
    pub fn id(&self) -> u32 {
        match self {
            FileUpdate::Queued { id, .. }
            | FileUpdate::Progress { id, .. }
            | FileUpdate::Saved { id, .. }
            | FileUpdate::Sent { id }
            | FileUpdate::Cancelled { id }
            | FileUpdate::Failed { id, .. } => *id,
        }
    }
}

struct Job {
    id: u32,
    path: PathBuf,
    file: Arc<Outgoing>,
}

/// State of the running file-transfer session.
pub(super) struct Files {
    /// 1 for the initiator (odd IDs), 0 for the target (even IDs).
    parity: u32,
    next_id: u32,
    sink: FileSink,
    /// Outgoing files queued or sending.
    outgoing: HashMap<u32, Arc<Outgoing>>,
    jobs: Sender<Job>,
    /// Last `Progress` emitted per incoming file.
    incoming_progress: HashMap<u32, Option<Instant>>,
}

impl Files {
    fn is_mine(&self, id: u32) -> bool {
        id % 2 == self.parity
    }
}

/// True when `last` is unset or older than `PROGRESS_EVERY`; then stamps it.
fn due(last: &mut Option<Instant>) -> bool {
    let now = Instant::now();
    if last.is_some_and(|t| now.duration_since(t) < PROGRESS_EVERY) {
        return false;
    }
    *last = Some(now);
    true
}

/// Waits until the File queue is written out. `send_file` returns once
/// `FileEnd` is queued; without this an End session right after `Sent` would
/// put `Bye` (Control stream) ahead of the file's last chunks. It does not
/// mean the peer saved the file: the protocol has no receipt.
fn drain(session: &Session, cancel: &AtomicBool) -> io::Result<()> {
    while !cancel.load(Ordering::SeqCst) {
        match session.wait_queue_below_timeout(Stream::File, 1, CANCEL_POLL) {
            Ok(true) => break,
            Ok(false) => {}
            Err(e) => return Err(io::Error::new(io::ErrorKind::BrokenPipe, e)),
        }
    }
    Ok(())
}

fn sender_thread(
    session: Session,
    generation: u64,
    tx: Sender<Input>,
    jobs: mpsc::Receiver<Job>,
) -> impl FnOnce() {
    move || {
        let report = |update| {
            let _ = tx.send(Input::File { generation, update });
        };
        for job in jobs {
            // Cancelled while queued: the coordinator already reported it.
            if job.file.flag.load(Ordering::SeqCst) {
                continue;
            }
            let mut last = None;
            let result = send_file(&session, job.id, &job.path, &job.file.flag, |done, _| {
                if due(&mut last) {
                    report(FileUpdate::Progress { id: job.id, done });
                }
            });
            // `Ok` after a cancel means `FileCancel` went out instead of `FileEnd`.
            if result.is_ok() && !job.file.end_queued() {
                continue;
            }
            let result = result.and_then(|()| drain(&session, &job.file.flag));
            // Session end (`stop_files` sets every flag); its events are stale.
            if job.file.flag.load(Ordering::SeqCst) {
                continue;
            }
            match result {
                Ok(()) => report(FileUpdate::Sent { id: job.id }),
                Err(e) => {
                    // The offer may be out: let the peer drop its `.part`.
                    let _ = session.send(Msg::FileCancel { id: job.id });
                    report(FileUpdate::Failed {
                        id: job.id,
                        error: e.to_string(),
                    });
                }
            }
        }
    }
}

impl Coordinator {
    /// Called right after `SessionStarted` of a file-transfer session.
    pub(super) fn start_files(&mut self, initiator: bool) {
        let Some((generation, session)) = self.active() else {
            return;
        };
        let (jobs, rx) = mpsc::channel();
        thread::spawn(sender_thread(session, generation, self.tx.clone(), rx));
        self.file_backlog.open(generation);
        let parity = u32::from(initiator);
        self.files = Some(Files {
            parity,
            next_id: if initiator { 1 } else { 2 },
            sink: FileSink::new(self.opts.downloads.clone()),
            outgoing: HashMap::new(),
            jobs,
            incoming_progress: HashMap::new(),
        });
    }

    /// Deletes every `.part` and cancels every outgoing file. The sender
    /// thread ends on its own; its late updates carry an old generation.
    pub(super) fn stop_files(&mut self) {
        let Some(mut files) = self.files.take() else {
            return;
        };
        self.file_backlog.close();
        files.sink.abort_all();
        for file in files.outgoing.values() {
            file.flag.store(true, Ordering::SeqCst);
        }
    }

    pub(super) fn send_files(&mut self, paths: Vec<PathBuf>) {
        let Some(files) = &mut self.files else {
            return;
        };
        let mut updates = Vec::new();
        for path in paths {
            let id = files.next_id;
            files.next_id = files.next_id.wrapping_add(2);
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let size = path.metadata().map(|m| m.len()).unwrap_or(0);
            updates.push(FileUpdate::Queued {
                id,
                name,
                size,
                outgoing: true,
            });
            if !path.is_file() {
                updates.push(FileUpdate::Failed {
                    id,
                    error: "not a file".into(),
                });
                continue;
            }
            let file = Arc::new(Outgoing::default());
            files.outgoing.insert(id, file.clone());
            let _ = files.jobs.send(Job { id, path, file });
        }
        for update in updates {
            self.emit(RuntimeEvent::File(update));
        }
    }

    pub(super) fn cancel_file(&mut self, id: u32) {
        let (Some((_, session)), Some(files)) = (self.active(), &mut self.files) else {
            return;
        };
        if files.is_mine(id) {
            return self.cancel_outgoing_file(id);
        }
        let _ = session.send(Msg::FileCancel { id });
        if let Some(event) = files.sink.handle(&Msg::FileCancel { id }) {
            self.on_sink_event(event);
        }
    }

    /// Sets the flag (`send_file` then tells the peer) and reports the
    /// cancel. An ID that already ended, or whose `FileEnd` is queued, is
    /// ignored: that file ends as `Sent`.
    fn cancel_outgoing_file(&mut self, id: u32) {
        let Some(files) = &mut self.files else {
            return;
        };
        if !files.outgoing.get(&id).is_some_and(|f| f.cancel()) {
            return;
        }
        files.outgoing.remove(&id);
        self.emit(RuntimeEvent::File(FileUpdate::Cancelled { id }));
    }

    /// A file message of the active session.
    pub(super) fn on_file_msg(&mut self, msg: Msg) {
        let Some(files) = &mut self.files else {
            return;
        };
        let id = match &msg {
            Msg::FileOffer { id, .. }
            | Msg::FileData { id, .. }
            | Msg::FileEnd { id }
            | Msg::FileCancel { id } => *id,
            _ => return,
        };
        if files.is_mine(id) {
            // The peer cancels my send; nothing else may use my IDs.
            if matches!(msg, Msg::FileCancel { .. }) {
                self.cancel_outgoing_file(id);
            }
            return;
        }
        let refusable = !matches!(msg, Msg::FileCancel { .. });
        let Some(event) = files.sink.handle(&msg) else {
            return;
        };
        // Refused offer, overflow or write error: stop the sender.
        if refusable
            && matches!(event, FileEvent::Cancelled { .. })
            && let Some((_, session)) = self.active()
        {
            let _ = session.send(Msg::FileCancel { id });
        }
        self.on_sink_event(event);
    }

    fn on_sink_event(&mut self, event: FileEvent) {
        let Some(files) = &mut self.files else {
            return;
        };
        let update = match event {
            FileEvent::Started { id, name, size } => FileUpdate::Queued {
                id,
                name,
                size,
                outgoing: false,
            },
            FileEvent::Progress { id, received } => {
                if !due(files.incoming_progress.entry(id).or_default()) {
                    return;
                }
                FileUpdate::Progress { id, done: received }
            }
            FileEvent::Saved { id, path } => FileUpdate::Saved { id, path },
            FileEvent::Cancelled { id } => FileUpdate::Cancelled { id },
        };
        if matches!(
            update,
            FileUpdate::Saved { .. } | FileUpdate::Cancelled { .. }
        ) {
            files.incoming_progress.remove(&update.id());
        }
        self.emit(RuntimeEvent::File(update));
    }

    /// An update from the sender thread of the current session.
    pub(super) fn on_sender_update(&mut self, update: FileUpdate) {
        let Some(files) = &mut self.files else {
            return;
        };
        let id = update.id();
        if !files.outgoing.contains_key(&id) {
            return;
        }
        if !matches!(update, FileUpdate::Progress { .. }) {
            files.outgoing.remove(&id);
        }
        self.emit(RuntimeEvent::File(update));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_after_end_queued_is_ignored() {
        let o = Outgoing::default();
        assert!(o.end_queued());
        assert!(!o.cancel(), "the end is queued: the file ends as Sent");
        assert!(!o.flag.load(Ordering::SeqCst));

        let o = Outgoing::default();
        assert!(o.cancel());
        assert!(o.flag.load(Ordering::SeqCst));
        assert!(!o.end_queued(), "a cancelled file never reports Sent");
    }

    #[test]
    fn backlog_blocks_at_the_bound_until_released_or_closed() {
        let backlog = Arc::new(FileBacklog::default());
        backlog.open(7);
        for _ in 0..BACKLOG {
            backlog.admit(7);
        }
        let b = backlog.clone();
        let waiter = thread::spawn(move || b.admit(7));
        thread::sleep(Duration::from_millis(100));
        assert!(
            !waiter.is_finished(),
            "admit must wait while the backlog is full"
        );
        backlog.release(6); // another session's message frees nothing
        thread::sleep(Duration::from_millis(50));
        assert!(!waiter.is_finished());
        backlog.release(7);
        waiter.join().unwrap();

        let b = backlog.clone();
        let waiter = thread::spawn(move || b.admit(7));
        thread::sleep(Duration::from_millis(50));
        assert!(!waiter.is_finished());
        backlog.close();
        waiter.join().unwrap();
        // Closed: nothing waits.
        backlog.admit(7);
    }

    #[test]
    fn progress_is_throttled() {
        let mut last = None;
        assert!(due(&mut last), "the first progress is always due");
        assert!(!due(&mut last));
        last = Some(Instant::now() - PROGRESS_EVERY);
        assert!(due(&mut last));
    }
}

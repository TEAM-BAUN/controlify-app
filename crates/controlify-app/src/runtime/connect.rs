//! Request/answer flow: connection states and their transitions.

use std::mem;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::sync::mpsc::{Receiver, Sender};
use std::thread;
use std::time::Instant;

use controlify_net::identity::device_id;
use controlify_net::listener::Incoming;
use controlify_net::msg::{Mode, Msg, RejectReason, Stream};
use controlify_net::session::{Session, SessionEvent};

use super::files::FileBacklog;
use super::remote::FrameMailbox;
use super::{Coordinator, Failure, Input, Requester, RuntimeEvent, Target};
use crate::address::parse_address;
use crate::sanitize::{display_name, os_name};

pub(super) enum State {
    Idle,
    /// Requester: connecting (`session` is `None`) or waiting for the answer.
    Outgoing {
        generation: u64,
        name: String,
        addr: String,
        mode: Mode,
        session: Option<Session>,
        answer_by: Option<Instant>,
    },
    /// Requester: the target accepted; the user compares the codes. The
    /// requester sends nothing and starts nothing until it is confirmed.
    /// The target's `Monitors` and `ViewOnly` are kept (they are sent once)
    /// and replayed on confirm; anything else is dropped.
    Confirming {
        generation: u64,
        session: Session,
        peer: Requester,
        mode: Mode,
        confirm_by: Instant,
        held: Vec<Msg>,
    },
    /// Target: handshake done, waiting for the `Request`.
    IncomingPending {
        generation: u64,
        session: Session,
        id: String,
        ip: IpAddr,
        request_by: Instant,
    },
    /// Target: the user is asked.
    IncomingDialog {
        generation: u64,
        session: Session,
        from: Requester,
        ip: IpAddr,
        mode: Mode,
    },
    Active {
        generation: u64,
        session: Session,
    },
}

impl State {
    pub(super) fn generation(&self) -> Option<u64> {
        match self {
            State::Idle => None,
            State::Outgoing { generation, .. }
            | State::Confirming { generation, .. }
            | State::IncomingPending { generation, .. }
            | State::IncomingDialog { generation, .. }
            | State::Active { generation, .. } => Some(*generation),
        }
    }

    pub(super) fn session(&self) -> Option<&Session> {
        match self {
            State::Idle => None,
            State::Outgoing { session, .. } => session.as_ref(),
            State::Confirming { session, .. }
            | State::IncomingPending { session, .. }
            | State::IncomingDialog { session, .. }
            | State::Active { session, .. } => Some(session),
        }
    }

    pub(super) fn deadline(&self) -> Option<Instant> {
        match self {
            State::Outgoing { answer_by, .. } => *answer_by,
            State::Confirming { confirm_by, .. } => Some(*confirm_by),
            State::IncomingPending { request_by, .. } => Some(*request_by),
            _ => None,
        }
    }
}

/// A peer picked from discovery must prove its announced id in the handshake;
/// announcements are unauthenticated, so anyone could claim the address.
fn identity_matches(expected: Option<&str>, remote_public: &[u8; 32]) -> bool {
    expected.is_none_or(|id| device_id(remote_public) == id)
}

/// Feeds a session's events to the coordinator, tagged with `generation`.
/// Frames skip the unbounded coordinator channel once the viewer's decoder
/// runs (before that they go on, and close the session if they come before
/// the answer). File messages wait for room in the backlog, so a slow disk
/// stops this loop, then the session's reader, then the sender.
fn forward_session(
    tx: &Sender<Input>,
    events: Receiver<SessionEvent>,
    generation: u64,
    frames: &FrameMailbox,
    files: &FileBacklog,
) {
    for event in events {
        let event = match event {
            SessionEvent::Msg(Msg::Frame { data, .. }) if frames.accepts(generation) => {
                frames.put(generation, data);
                continue;
            }
            event => event,
        };
        if let SessionEvent::Msg(m) = &event
            && m.stream() == Stream::File
        {
            files.admit(generation);
        }
        if tx.send(Input::Session { generation, event }).is_err() {
            return;
        }
    }
}

fn reply(session: &Session, reason: Option<RejectReason>) {
    let _ = session.send(Msg::Answer {
        accepted: reason.is_none(),
        reason,
        os: std::env::consts::OS.into(),
    });
}

impl Coordinator {
    fn next_generation(&mut self) -> u64 {
        self.generation += 1;
        self.generation
    }

    /// Every `Connect` ends in exactly one `Waiting` or `RequestFailed`.
    pub(super) fn connect(&mut self, target: Target, mode: Mode) {
        // `expected` is the discovered id the handshake must prove.
        let (name, addr, host, port, expected) = match target {
            Target::Peer(id) => match self.peers.get(&id) {
                None => return self.fail(id.clone(), Failure::Unreachable { addr: id }),
                Some(p) if !p.compatible => {
                    return self.fail(display_name(&p.name), Failure::Incompatible);
                }
                Some(p) => (
                    display_name(&p.name),
                    SocketAddr::new(p.ip, p.port).to_string(),
                    p.ip.to_string(),
                    p.port,
                    Some(id),
                ),
            },
            Target::Address(input) => {
                let input = input.trim().to_owned();
                match parse_address(&input) {
                    Ok((host, port)) => (input.clone(), input, host, port, None),
                    Err(_) => {
                        return self.fail(input.clone(), Failure::Unreachable { addr: input });
                    }
                }
            }
        };
        match self.state {
            State::Idle => {}
            // Nobody has been asked yet; the user's own request wins.
            State::IncomingPending { .. } => self.drop_unapproved(false),
            _ => return self.fail(name, Failure::Busy),
        }
        let generation = self.next_generation();
        self.set_state(State::Outgoing {
            generation,
            name,
            addr,
            mode: mode.clone(),
            session: None,
            answer_by: None,
        });

        let (tx, identity, frames, files) = (
            self.tx.clone(),
            self.opts.identity.clone(),
            self.frames.clone(),
            self.file_backlog.clone(),
        );
        let request = Msg::Request {
            mode,
            device_name: self.opts.device_name.clone(),
            os: std::env::consts::OS.into(),
        };
        thread::spawn(move || {
            // Name resolution may block, so it runs here, not on the coordinator.
            let connected = (host.as_str(), port)
                .to_socket_addrs()
                .into_iter()
                .flatten()
                .find_map(|a| Session::connect(a, &identity).ok());
            let connected = match connected {
                Some((session, _))
                    if !identity_matches(expected.as_deref(), &session.remote_public()) =>
                {
                    session.close();
                    None
                }
                c => c,
            };
            let Some((session, events)) = connected else {
                let _ = tx.send(Input::ConnectFailed { generation });
                return;
            };
            let _ = session.send(request);
            if tx
                .send(Input::Connected {
                    generation,
                    session,
                })
                .is_err()
            {
                return;
            }
            // Same thread, same channel: events always follow `Connected`.
            forward_session(&tx, events, generation, &frames, &files);
        });
    }

    fn fail(&mut self, name: String, failure: Failure) {
        self.emit(RuntimeEvent::RequestFailed { name, failure });
    }

    pub(super) fn on_connected(&mut self, generation: u64, new: Session) {
        match &mut self.state {
            State::Outgoing {
                generation: g,
                name,
                mode,
                session: slot @ None,
                answer_by,
                ..
            } if *g == generation => {
                *answer_by = Some(Instant::now() + self.opts.timing.answer_timeout);
                let event = RuntimeEvent::Waiting {
                    name: name.clone(),
                    mode: mode.clone(),
                    sas: new.sas(),
                };
                *slot = Some(new);
                self.emit(event);
            }
            // Cancelled meanwhile.
            _ => new.close(),
        }
    }

    pub(super) fn on_connect_failed(&mut self, generation: u64) {
        if self.state.generation() != Some(generation) {
            return;
        }
        if let State::Outgoing { name, addr, .. } = mem::replace(&mut self.state, State::Idle) {
            self.set_state(State::Idle);
            self.fail(name, Failure::Unreachable { addr });
        }
    }

    pub(super) fn cancel_outgoing(&mut self) {
        if let State::Outgoing { session, .. } = &self.state {
            if let Some(s) = session {
                s.close();
            }
            self.set_state(State::Idle);
        }
    }

    pub(super) fn on_incoming(&mut self, (session, events): Incoming) {
        let Some(peer) = session.peer_addr() else {
            return session.close();
        };
        // IPv4-mapped IPv6 must match the plain IPv4 entry.
        let ip = peer.ip().to_canonical();
        let id = device_id(&session.remote_public());
        let now = Instant::now();
        // A declined device or IP is turned away silently.
        let reason = if self.declined.is_ignored(&id, ip, now) {
            RejectReason::Declined
        } else if !matches!(self.state, State::Idle | State::IncomingPending { .. })
            || self.listener.is_none()
        {
            RejectReason::Busy
        } else {
            // A newer connection replaces one that never sent its `Request`.
            self.drop_unapproved(false);
            let generation = self.next_generation();
            let (tx, frames, files) = (
                self.tx.clone(),
                self.frames.clone(),
                self.file_backlog.clone(),
            );
            thread::spawn(move || forward_session(&tx, events, generation, &frames, &files));
            return self.set_state(State::IncomingPending {
                generation,
                session,
                id,
                ip,
                request_by: now + self.opts.timing.request_wait,
            });
        };
        reply(&session, Some(reason));
        session.close();
    }

    pub(super) fn answer(&mut self, request: u64, accept: bool) {
        if !matches!(self.state, State::IncomingDialog { generation, .. } if generation == request)
        {
            return;
        }
        let State::IncomingDialog {
            generation,
            session,
            from,
            ip,
            mode,
        } = mem::replace(&mut self.state, State::Idle)
        else {
            unreachable!()
        };
        if accept {
            reply(&session, None);
            self.set_state(State::Active {
                generation,
                session,
            });
            self.visibility.session_started();
            self.emit(RuntimeEvent::SessionStarted {
                mode: mode.clone(),
                initiator: false,
                peer: from,
            });
            self.start_mode(&mode, false);
        } else {
            reply(&session, Some(RejectReason::Declined));
            session.close();
            self.declined.decline(&from.id, ip, Instant::now());
            self.set_state(State::Idle);
        }
    }

    pub(super) fn confirm(&mut self, request: u64, accept: bool) {
        if !matches!(self.state, State::Confirming { generation, .. } if generation == request) {
            return;
        }
        let State::Confirming {
            generation,
            session,
            peer,
            mode,
            held,
            ..
        } = mem::replace(&mut self.state, State::Idle)
        else {
            unreachable!()
        };
        if !accept {
            session.close();
            self.set_state(State::Idle);
            return self.emit(RuntimeEvent::ConfirmCancelled);
        }
        self.set_state(State::Active {
            generation,
            session,
        });
        self.visibility.session_started();
        self.emit(RuntimeEvent::SessionStarted {
            mode: mode.clone(),
            initiator: true,
            peer,
        });
        self.start_mode(&mode, true);
        for msg in held {
            self.on_remote_msg(msg);
        }
    }

    /// Only called for events of the current session.
    pub(super) fn on_session_event(&mut self, event: SessionEvent) {
        let state = mem::replace(&mut self.state, State::Idle);
        let next = match (state, event) {
            (
                State::Outgoing {
                    name,
                    mode,
                    session: Some(session),
                    generation,
                    ..
                },
                SessionEvent::Msg(Msg::Answer {
                    accepted: true, os, ..
                }),
            ) => {
                let peer = Requester {
                    id: device_id(&session.remote_public()),
                    name,
                    os: os_name(&os).into(),
                    ip: session.peer_addr().map(|a| a.ip().to_canonical()),
                };
                self.emit(RuntimeEvent::ConfirmCode {
                    request: generation,
                    name: peer.name.clone(),
                    mode: mode.clone(),
                    sas: session.sas(),
                });
                State::Confirming {
                    generation,
                    session,
                    peer,
                    mode,
                    confirm_by: Instant::now() + self.opts.timing.answer_timeout,
                    held: Vec::new(),
                }
            }
            (
                State::Outgoing {
                    name,
                    session: Some(session),
                    ..
                },
                SessionEvent::Msg(Msg::Answer { reason, .. }),
            ) => {
                session.close();
                let failure = match reason {
                    Some(RejectReason::Busy) => Failure::Busy,
                    Some(RejectReason::IncompatibleVersion) => Failure::Incompatible,
                    Some(RejectReason::Declined) | None => Failure::Declined,
                };
                self.set_state(State::Idle);
                return self.fail(name, failure);
            }
            // Only an `Answer` may come before approval.
            (
                State::Outgoing {
                    name,
                    session: Some(session),
                    ..
                },
                SessionEvent::Msg(_),
            ) => {
                session.close();
                self.set_state(State::Idle);
                return self.fail(name, Failure::Lost);
            }
            (State::Outgoing { name, .. }, SessionEvent::Closed { .. }) => {
                self.set_state(State::Idle);
                return self.fail(name, Failure::Lost);
            }
            (State::Confirming { peer, .. }, SessionEvent::Closed { .. }) => {
                self.set_state(State::Idle);
                return self.fail(peer.name, Failure::Lost);
            }
            // Nothing from the target is used before the code is confirmed.
            (
                State::Confirming {
                    generation,
                    session,
                    peer,
                    mode,
                    confirm_by,
                    mut held,
                },
                SessionEvent::Msg(msg @ (Msg::Monitors(_) | Msg::ViewOnly { .. })),
            ) => {
                held.retain(|m| mem::discriminant(m) != mem::discriminant(&msg));
                held.push(msg);
                State::Confirming {
                    generation,
                    session,
                    peer,
                    mode,
                    confirm_by,
                    held,
                }
            }
            (
                State::IncomingPending {
                    generation,
                    session,
                    id,
                    ip,
                    ..
                },
                SessionEvent::Msg(Msg::Request {
                    mode,
                    device_name,
                    os,
                }),
            ) => {
                let from = Requester {
                    id,
                    name: display_name(&device_name),
                    os: os_name(&os).into(),
                    ip: Some(ip),
                };
                self.emit(RuntimeEvent::Incoming {
                    request: generation,
                    from: from.clone(),
                    mode: mode.clone(),
                    sas: session.sas(),
                });
                State::IncomingDialog {
                    generation,
                    session,
                    from,
                    ip,
                    mode,
                }
            }
            // Before approval only one `Request` is accepted.
            (State::IncomingPending { session, .. }, _) => {
                session.close();
                State::Idle
            }
            (State::IncomingDialog { session, .. }, event) => {
                if let SessionEvent::Msg(_) = event {
                    session.close();
                }
                // The dialog is on screen, so it must be dismissed.
                self.emit(RuntimeEvent::IncomingCancelled);
                State::Idle
            }
            (State::Active { .. }, SessionEvent::Closed { by_peer }) => {
                return self.end_session(by_peer);
            }
            (state @ State::Active { .. }, SessionEvent::Msg(msg)) => {
                self.set_state(state);
                return if msg.stream() == Stream::File {
                    self.on_file_msg(msg)
                } else {
                    self.on_remote_msg(msg)
                };
            }
            (state, _) => state,
        };
        self.set_state(next);
    }

    /// Closes a target-side session the user has not approved. The dialog
    /// state only when `dialog_too`, and then the dialog is dismissed.
    pub(super) fn drop_unapproved(&mut self, dialog_too: bool) {
        match &self.state {
            State::IncomingPending { session, .. } => {
                session.close();
                self.set_state(State::Idle);
            }
            State::IncomingDialog { session, .. } if dialog_too => {
                session.close();
                self.set_state(State::Idle);
                self.emit(RuntimeEvent::IncomingCancelled);
            }
            _ => {}
        }
    }

    pub(super) fn end_session_locally(&mut self) {
        if let State::Active { session, .. } = &self.state {
            session.close();
            self.end_session(false);
        }
    }

    /// Starts the mode's part of a session that just started. Files travel
    /// only in file-transfer sessions (the spec opens the file window there).
    fn start_mode(&mut self, mode: &Mode, initiator: bool) {
        match mode {
            Mode::RemoteControl => self.start_remote(initiator),
            Mode::FileTransfer => self.start_files(initiator),
        }
    }

    fn end_session(&mut self, by_peer: bool) {
        self.stop_remote();
        self.stop_files();
        self.set_state(State::Idle);
        self.visibility.session_ended();
        self.emit(RuntimeEvent::SessionEnded { by_peer });
        self.stop_receiving(true);
    }

    /// Answer timeout, code-check timeout and request wait.
    pub(super) fn check_state_deadline(&mut self, now: Instant) {
        if !self.state.deadline().is_some_and(|d| now >= d) {
            return;
        }
        let state = mem::replace(&mut self.state, State::Idle);
        self.set_state(State::Idle);
        if let Some(session) = state.session() {
            session.close();
        }
        match state {
            // It connected and never asked: ignore its IP like a decline.
            State::IncomingPending { id, ip, .. } => self.declined.decline(&id, ip, now),
            State::Outgoing { name, .. } => self.fail(name, Failure::NoAnswer),
            State::Confirming { .. } => self.emit(RuntimeEvent::ConfirmCancelled),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovered_peer_must_prove_its_id() {
        let key = [7u8; 32];
        let id = device_id(&key);
        assert!(identity_matches(Some(&id), &key));
        assert!(!identity_matches(Some(&id), &[8u8; 32]));
        assert!(!identity_matches(Some(""), &key));
        // A typed address has no expected id.
        assert!(identity_matches(None, &key));
    }
}

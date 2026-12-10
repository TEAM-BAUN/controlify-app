//! Runtime test harness: starts a runtime on loopback (no UDP discovery)
//! and collects its events for `wait_for` / `assert_none`.
#![allow(dead_code)] // each test binary uses a different subset

use std::net::SocketAddr;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use controlify_app::runtime::{
    PlatformHooks, Runtime, RuntimeCommand, RuntimeEvent, RuntimeOptions, Target, Timing,
};
use controlify_net::identity::{Identity, device_id};
use controlify_net::msg::{Mode, Quality};
use tempfile::TempDir;

/// Generous bound for events that must arrive.
pub const WAIT: Duration = Duration::from_secs(5);

/// Short timings so window and timeout tests finish quickly.
pub fn short_timing() -> Timing {
    Timing {
        answer_timeout: Duration::from_millis(500),
        request_wait: Duration::from_millis(300),
        receive_window: Duration::from_secs(1),
        decline_ignore: Duration::from_millis(700),
    }
}

pub struct TestPeer {
    pub runtime: Runtime,
    pub id: String,
    pub downloads: TempDir,
    events: Receiver<RuntimeEvent>,
    /// Every event seen so far, in order.
    pub log: Vec<RuntimeEvent>,
    /// Lock it to stall the coordinator at its next event (a slow consumer).
    pub hold: Arc<Mutex<()>>,
}

impl TestPeer {
    pub fn start(timing: Timing) -> TestPeer {
        TestPeer::start_with(|o| o.timing = timing)
    }

    /// Starts with `short_timing`, disabled platform hooks and a temp
    /// downloads dir; `edit` adjusts the options first.
    pub fn start_with(edit: impl FnOnce(&mut RuntimeOptions)) -> TestPeer {
        let identity = Identity::generate();
        let id = device_id(&identity.public());
        let downloads = tempfile::tempdir().expect("temp downloads dir");
        let mut opts = RuntimeOptions {
            identity,
            device_name: format!("peer-{id}"),
            downloads: downloads.path().to_path_buf(),
            discovery: false,
            platform: PlatformHooks::disabled(),
            timing: short_timing(),
            quality: Quality::Auto,
        };
        edit(&mut opts);
        let (tx, events) = mpsc::channel();
        let hold = Arc::new(Mutex::new(()));
        let gate = hold.clone();
        let runtime = Runtime::start(opts, move |e| {
            let _held = gate.lock();
            let _ = tx.send(e);
        })
        .expect("runtime starts");
        TestPeer {
            runtime,
            id,
            downloads,
            events,
            log: Vec::new(),
            hold,
        }
    }

    pub fn send(&self, cmd: RuntimeCommand) {
        self.runtime.send(cmd);
    }

    /// Next event matching `pred`; earlier events are skipped (still logged).
    /// Panics after `timeout`.
    pub fn wait_for(
        &mut self,
        timeout: Duration,
        mut pred: impl FnMut(&RuntimeEvent) -> bool,
    ) -> RuntimeEvent {
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.events.recv_timeout(left) {
                Ok(e) => {
                    self.log.push(e.clone());
                    if pred(&e) {
                        return e;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    panic!(
                        "no matching event within {timeout:?}; seen: {:#?}",
                        self.log
                    )
                }
                Err(RecvTimeoutError::Disconnected) => {
                    panic!("runtime stopped; seen: {:#?}", self.log)
                }
            }
        }
    }

    /// The next event within `timeout`, if any (logged).
    pub fn next(&mut self, timeout: Duration) -> Option<RuntimeEvent> {
        let e = self.events.recv_timeout(timeout).ok()?;
        self.log.push(e.clone());
        Some(e)
    }

    /// Panics if an event matching `pred` arrives within `period`.
    pub fn assert_none(&mut self, period: Duration, mut pred: impl FnMut(&RuntimeEvent) -> bool) {
        let deadline = Instant::now() + period;
        while let Ok(e) = self
            .events
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            self.log.push(e.clone());
            assert!(!pred(&e), "unexpected event {e:?}; seen: {:#?}", self.log);
        }
    }

    /// Turns receiving on and returns the loopback address of the listener.
    pub fn receive(&mut self) -> SocketAddr {
        self.send(RuntimeCommand::SetReceiving(true));
        match self.wait_for(WAIT, |e| {
            matches!(e, RuntimeEvent::Receiving { on: true, .. })
        }) {
            RuntimeEvent::Receiving {
                addr: Some(addr), ..
            } => SocketAddr::from(([127, 0, 0, 1], addr.port())),
            e => panic!("receiving without an address: {e:?}"),
        }
    }
}

impl Drop for TestPeer {
    fn drop(&mut self) {
        self.runtime.send(RuntimeCommand::Shutdown);
    }
}

/// Requester: waits for the code check after the target accepted and
/// confirms it.
pub fn confirm(peer: &mut TestPeer) {
    let RuntimeEvent::ConfirmCode { request, .. } =
        peer.wait_for(WAIT, |e| matches!(e, RuntimeEvent::ConfirmCode { .. }))
    else {
        unreachable!()
    };
    peer.send(RuntimeCommand::ConfirmCode {
        request,
        accept: true,
    });
}

/// `initiator` asks `target` for a `mode` session, the target accepts, the
/// initiator confirms the code, and both report `SessionStarted`.
pub fn start_session(initiator: &mut TestPeer, target: &mut TestPeer, mode: Mode) {
    let addr = target.receive();
    initiator.send(RuntimeCommand::Connect {
        target: Target::Address(addr.to_string()),
        mode,
    });
    let RuntimeEvent::Incoming { request, .. } =
        target.wait_for(WAIT, |e| matches!(e, RuntimeEvent::Incoming { .. }))
    else {
        unreachable!()
    };
    target.send(RuntimeCommand::Answer {
        request,
        accept: true,
    });
    confirm(initiator);
    for peer in [initiator, target] {
        peer.wait_for(WAIT, |e| matches!(e, RuntimeEvent::SessionStarted { .. }));
    }
}

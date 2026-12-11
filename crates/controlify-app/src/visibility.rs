//! Receive-window and decline-ignore policy. Pure: callers inject `Instant`s.

use std::net::IpAddr;
use std::time::{Duration, Instant};

/// How long "Receive requests" stays on.
pub const RECEIVE_WINDOW: Duration = Duration::from_secs(600);
/// How long a declined device (id or source IP) is ignored.
pub const DECLINE_IGNORE: Duration = Duration::from_secs(60);

pub struct Visibility {
    window: Duration,
    /// `Some` while on; the instant the window ends.
    until: Option<Instant>,
    in_session: bool,
}

impl Visibility {
    pub fn new(window: Duration) -> Self {
        Self {
            window,
            until: None,
            in_session: false,
        }
    }

    pub fn turn_on(&mut self, now: Instant) {
        self.until = Some(now + self.window);
    }

    pub fn turn_off(&mut self) {
        self.until = None;
    }

    pub fn session_started(&mut self) {
        self.in_session = true;
    }

    /// Any session end turns receiving off, however much window is left.
    pub fn session_ended(&mut self) {
        self.in_session = false;
        self.until = None;
    }

    pub fn is_on(&self) -> bool {
        self.until.is_some()
    }

    /// When `tick` will next turn receiving off; `None` while off or in a session.
    pub fn deadline(&self) -> Option<Instant> {
        self.until.filter(|_| !self.in_session)
    }

    /// True when this call turned receiving off. An expiry during a session
    /// waits for `session_ended`.
    pub fn tick(&mut self, now: Instant) -> bool {
        match self.until {
            Some(t) if now >= t && !self.in_session => {
                self.until = None;
                true
            }
            _ => false,
        }
    }
}

pub struct DeclineList {
    ignore: Duration,
    entries: Vec<(String, IpAddr, Instant)>,
}

impl DeclineList {
    pub fn new(ignore: Duration) -> Self {
        Self {
            ignore,
            entries: Vec::new(),
        }
    }

    pub fn decline(&mut self, id: &str, ip: IpAddr, now: Instant) {
        self.prune(now);
        self.entries.push((id.to_owned(), ip, now));
    }

    pub fn is_ignored(&mut self, id: &str, ip: IpAddr, now: Instant) -> bool {
        self.prune(now);
        self.entries.iter().any(|(i, a, _)| i == id || *a == ip)
    }

    fn prune(&mut self, now: Instant) {
        let ignore = self.ignore;
        self.entries
            .retain(|(_, _, at)| now.saturating_duration_since(*at) < ignore);
    }
}

use std::collections::BTreeMap;
use std::net::{SocketAddr, UdpSocket};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use controlify_net::discovery::{Announce, Discovery, PeerInfo, PeerStatus};
use controlify_net::msg::PROTO_VERSION;

type Peers = BTreeMap<String, PeerInfo>;

fn me(id: &str, port: u16) -> Announce {
    Announce {
        proto: PROTO_VERSION,
        id: id.into(),
        name: format!("Device {id}"),
        os: "macOS".into(),
        port,
        status: PeerStatus::Available,
    }
}

fn local(port: u16) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], port))
}

/// Waits until `pred` holds for an emitted list, or panics after `timeout`.
fn wait_for(rx: &Receiver<Peers>, timeout: Duration, pred: impl Fn(&Peers) -> bool) -> Peers {
    let deadline = Instant::now() + timeout;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let peers = rx.recv_timeout(left).expect("condition not met in time");
        if pred(&peers) {
            return peers;
        }
    }
}

#[test]
fn two_instances_see_each_other() {
    let (pa, pb) = (45_111, 45_112);
    let (a, arx) = Discovery::start_on(pa, local(pb), me("aaaa", 1), true).unwrap();
    let (_b, brx) = Discovery::start_on(pb, local(pa), me("bbbb", 2), true).unwrap();

    let seen_by_a = wait_for(&arx, Duration::from_secs(5), |p| p.contains_key("bbbb"));
    let b = &seen_by_a["bbbb"];
    assert_eq!(
        (b.port, b.name.as_str(), b.compatible),
        (2, "Device bbbb", true)
    );
    wait_for(&brx, Duration::from_secs(5), |p| p.contains_key("aaaa"));

    a.set_status(PeerStatus::Busy);
    wait_for(&brx, Duration::from_secs(2), |p| {
        p.get("aaaa").map(|i| i.status) == Some(PeerStatus::Busy)
    });
}

#[test]
fn peer_expires() {
    let (pa, pb) = (45_121, 45_122);
    let (a, _arx) = Discovery::start_on(pa, local(pb), me("aaaa", 1), true).unwrap();
    let (_b, brx) = Discovery::start_on(pb, local(pa), me("bbbb", 2), true).unwrap();
    wait_for(&brx, Duration::from_secs(5), |p| p.contains_key("aaaa"));
    a.stop();
    wait_for(&brx, Duration::from_millis(4_500), |p| {
        !p.contains_key("aaaa")
    });
}

#[test]
fn garbage_announce_ignored() {
    let (pa, nowhere) = (45_131, 45_139);
    let (_a, arx) = Discovery::start_on(pa, local(nowhere), me("aaaa", 1), true).unwrap();
    let raw = UdpSocket::bind("127.0.0.1:0").unwrap();
    raw.send_to(b"not json", local(pa)).unwrap();
    // Larger than the 4096-byte read buffer (macOS caps datagrams near 9216).
    raw.send_to(&[b'{'; 9_000], local(pa)).unwrap();
    raw.send_to(br#"{"id": 5}"#, local(pa)).unwrap();
    assert!(arx.recv_timeout(Duration::from_millis(1_500)).is_err());
}

#[test]
fn incompatible_flagged() {
    let (pa, nowhere) = (45_141, 45_149);
    let (_a, arx) = Discovery::start_on(pa, local(nowhere), me("aaaa", 1), true).unwrap();
    let mut old = me("old1", 9);
    old.proto = 1;
    let raw = UdpSocket::bind("127.0.0.1:0").unwrap();
    raw.send_to(&serde_json::to_vec(&old).unwrap(), local(pa))
        .unwrap();
    let peers = wait_for(&arx, Duration::from_secs(2), |p| p.contains_key("old1"));
    assert!(!peers["old1"].compatible);
}

#[test]
fn own_announce_ignored() {
    let pa = 45_151;
    // Targets its own port: it must not list itself.
    let (_a, arx) = Discovery::start_on(pa, local(pa), me("aaaa", 1), true).unwrap();
    assert!(arx.recv_timeout(Duration::from_millis(1_500)).is_err());
}

fn flood(port: u16, announces: impl Iterator<Item = Announce>) {
    let raw = UdpSocket::bind("127.0.0.1:0").unwrap();
    for a in announces {
        raw.send_to(&serde_json::to_vec(&a).unwrap(), local(port))
            .unwrap();
    }
}

/// Collects every list emitted within `window`, returning the count and the last one.
fn drain(rx: &Receiver<Peers>, window: Duration) -> (usize, Peers) {
    let deadline = Instant::now() + window;
    let (mut count, mut last) = (0, Peers::new());
    while let Ok(p) = rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        count += 1;
        last = p;
    }
    (count, last)
}

#[test]
fn per_ip_cap_enforced() {
    use controlify_net::discovery::MAX_PEERS_PER_IP;
    let (pa, nowhere) = (45_161, 45_169);
    let (_a, arx) = Discovery::start_on(pa, local(nowhere), me("aaaa", 1), true).unwrap();
    // One source IP claiming many ids cannot crowd out other peers.
    flood(pa, (0..100).map(|i| me(&format!("p{i}"), 1)));
    let (count, last) = drain(&arx, Duration::from_millis(1_500));
    assert_eq!(last.len(), MAX_PEERS_PER_IP);
    // Throttled to one list per tick, not one per packet.
    assert!(count <= 8, "{count} lists emitted for one burst");
}

#[test]
fn long_fields_rejected() {
    let (pa, nowhere) = (45_171, 45_179);
    let (_a, arx) = Discovery::start_on(pa, local(nowhere), me("aaaa", 1), true).unwrap();
    let mut long = me("long", 1);
    long.name = "n".repeat(200);
    flood(pa, std::iter::once(long));
    assert!(arx.recv_timeout(Duration::from_millis(1_500)).is_err());
}

#[test]
fn set_status_after_stop_is_silent() {
    let (pa, pb) = (45_155, 45_156);
    let watcher = UdpSocket::bind(local(pb)).unwrap();
    watcher
        .set_read_timeout(Some(Duration::from_millis(500)))
        .unwrap();
    let (a, _arx) = Discovery::start_on(pa, local(pb), me("aaaa", 1), true).unwrap();
    a.stop();
    // Let the announce thread see the flag; earlier announces say Available.
    std::thread::sleep(Duration::from_millis(1_200));
    a.set_status(PeerStatus::Busy);
    let mut buf = [0u8; 4096];
    while let Ok(n) = watcher.recv(&mut buf) {
        let got: Announce = serde_json::from_slice(&buf[..n]).unwrap();
        assert_eq!(got.status, PeerStatus::Available, "announced after stop");
    }
}

#[test]
fn hidden_discovery_sends_nothing() {
    let (pa, pb) = (45_115, 45_116);
    let (a, _arx) = Discovery::start_on(pa, local(pb), me("aaaa", 1), false).unwrap();
    let (_b, brx) = Discovery::start_on(pb, local(pa), me("bbbb", 2), true).unwrap();
    let deadline = Instant::now() + Duration::from_millis(2_500);
    while let Ok(peers) = brx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        assert!(!peers.contains_key("aaaa"), "hidden instance announced");
    }
    a.set_announcing(true);
    wait_for(&brx, Duration::from_millis(2_500), |p| {
        p.contains_key("aaaa")
    });
}

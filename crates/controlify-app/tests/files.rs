mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use common::{TestPeer, WAIT, start_session};
use controlify_app::runtime::{FileUpdate, RuntimeCommand, RuntimeEvent};
use controlify_net::msg::Mode;
use tempfile::TempDir;

/// Large enough that a debug-build transfer is still running when the test
/// acts on its first progress.
const BIG: u64 = 64 * 1024 * 1024;

/// A file-transfer session: `a` asked, `b` accepted.
fn pair() -> (TestPeer, TestPeer) {
    let mut a = TestPeer::start_with(|_| {});
    let mut b = TestPeer::start_with(|_| {});
    start_session(&mut a, &mut b, Mode::FileTransfer);
    (a, b)
}

fn write_file(dir: &TempDir, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.path().join(name);
    fs::write(&path, bytes).unwrap();
    path
}

/// Sparse, so it costs no disk space on the sending side.
fn big_file(dir: &TempDir) -> PathBuf {
    let path = dir.path().join("big.bin");
    fs::File::create(&path).unwrap().set_len(BIG).unwrap();
    path
}

fn file(e: &RuntimeEvent) -> Option<&FileUpdate> {
    match e {
        RuntimeEvent::File(u) => Some(u),
        _ => None,
    }
}

/// Sends `path` and returns the outgoing ID from `Queued`.
fn send(peer: &mut TestPeer, path: PathBuf) -> u32 {
    peer.send(RuntimeCommand::SendFiles(vec![path]));
    match peer.wait_for(WAIT, |e| {
        matches!(file(e), Some(FileUpdate::Queued { outgoing: true, .. }))
    }) {
        RuntimeEvent::File(FileUpdate::Queued { id, .. }) => id,
        _ => unreachable!(),
    }
}

/// The receiver's incoming ID, once its first progress arrived.
fn wait_incoming_progress(peer: &mut TestPeer) -> u32 {
    match peer.wait_for(WAIT, |e| {
        matches!(file(e), Some(FileUpdate::Progress { .. }))
    }) {
        RuntimeEvent::File(FileUpdate::Progress { id, .. }) => id,
        _ => unreachable!(),
    }
}

/// The first terminal update for `id`.
fn wait_end(peer: &mut TestPeer, id: u32) -> FileUpdate {
    let e = peer.wait_for(WAIT, |e| {
        matches!(
            file(e),
            Some(
                FileUpdate::Saved { id: i, .. }
                    | FileUpdate::Sent { id: i }
                    | FileUpdate::Cancelled { id: i }
                    | FileUpdate::Failed { id: i, .. }
            ) if *i == id
        )
    });
    file(&e).unwrap().clone()
}

fn entries(dir: &Path) -> Vec<String> {
    fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

fn has_part(dir: &Path) -> bool {
    entries(dir).iter().any(|n| n.ends_with(".part"))
}

#[test]
fn send_file_both_directions() {
    let (mut a, mut b) = pair();
    let src = tempfile::tempdir().unwrap();
    // Several chunks each, different content.
    let a_bytes: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    let b_bytes: Vec<u8> = (0..200_000u32).map(|i| (i % 241) as u8).collect();
    let a_path = write_file(&src, "a.txt", &a_bytes);
    let b_path = write_file(&src, "b.txt", &b_bytes);

    let a_id = send(&mut a, a_path);
    let b_id = send(&mut b, b_path);
    assert_eq!(a_id % 2, 1, "the initiator's IDs are odd");
    assert_eq!(b_id % 2, 0, "the target's IDs are even");

    for (peer, sent, got, bytes) in [
        (&mut a, a_id, b_id, &b_bytes),
        (&mut b, b_id, a_id, &a_bytes),
    ] {
        // `Sent` and `Saved` may come in either order.
        let (mut was_sent, mut saved) = (false, None);
        peer.wait_for(WAIT, |e| {
            match file(e) {
                Some(FileUpdate::Sent { id }) if *id == sent => was_sent = true,
                Some(FileUpdate::Saved { id, path }) if *id == got => saved = Some(path.clone()),
                Some(FileUpdate::Cancelled { .. } | FileUpdate::Failed { .. }) => {
                    panic!("transfer ended early: {e:?}")
                }
                _ => {}
            }
            was_sent && saved.is_some()
        });
        let path = saved.unwrap();
        assert_eq!(&fs::read(&path).unwrap(), bytes);
        assert_eq!(path.parent(), Some(peer.downloads.path()));
    }
    assert_eq!(entries(a.downloads.path()), ["b.txt"]);
    assert_eq!(entries(b.downloads.path()), ["a.txt"]);
}

#[test]
fn receiver_cancel_stops_sender() {
    let (mut a, mut b) = pair();
    let src = tempfile::tempdir().unwrap();
    let id = send(&mut a, big_file(&src));
    assert_eq!(wait_incoming_progress(&mut b), id);
    b.send(RuntimeCommand::CancelFile(id));

    assert_eq!(wait_end(&mut b, id), FileUpdate::Cancelled { id });
    assert_eq!(wait_end(&mut a, id), FileUpdate::Cancelled { id });
    assert!(entries(b.downloads.path()).is_empty());
    // Nothing more arrives for the cancelled file.
    b.assert_none(Duration::from_millis(300), |e| file(e).is_some());
    assert!(entries(b.downloads.path()).is_empty());
}

#[test]
fn sender_cancel_deletes_part() {
    let (mut a, mut b) = pair();
    let src = tempfile::tempdir().unwrap();
    let id = send(&mut a, big_file(&src));
    wait_incoming_progress(&mut b);
    assert!(has_part(b.downloads.path()));
    a.send(RuntimeCommand::CancelFile(id));

    assert_eq!(wait_end(&mut a, id), FileUpdate::Cancelled { id });
    assert_eq!(wait_end(&mut b, id), FileUpdate::Cancelled { id });
    assert!(entries(b.downloads.path()).is_empty());
    a.assert_none(Duration::from_millis(300), |e| file(e).is_some());
}

#[test]
fn session_end_mid_transfer_cleans_part() {
    let (mut a, mut b) = pair();
    let src = tempfile::tempdir().unwrap();
    send(&mut a, big_file(&src));
    wait_incoming_progress(&mut b);
    assert!(has_part(b.downloads.path()));
    a.send(RuntimeCommand::EndSession);

    b.wait_for(WAIT, |e| {
        matches!(e, RuntimeEvent::SessionEnded { by_peer: true })
    });
    assert!(entries(b.downloads.path()).is_empty());
}

#[test]
fn shutdown_mid_transfer_cleans_part() {
    let (mut a, mut b) = pair();
    let src = tempfile::tempdir().unwrap();
    send(&mut a, big_file(&src));
    wait_incoming_progress(&mut b);
    assert!(has_part(b.downloads.path()));
    b.send(RuntimeCommand::Shutdown);

    // Shutdown emits nothing; poll the folder.
    let deadline = Instant::now() + WAIT;
    while !entries(b.downloads.path()).is_empty() {
        assert!(Instant::now() < deadline, "the .part outlived shutdown");
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn refused_offer_stops_sender() {
    let mut a = TestPeer::start_with(|_| {});
    // The sink cannot create a `.part` in a folder that does not exist.
    let mut b = TestPeer::start_with(|o| o.downloads = o.downloads.join("missing"));
    start_session(&mut a, &mut b, Mode::FileTransfer);
    let src = tempfile::tempdir().unwrap();
    let id = send(&mut a, big_file(&src));

    assert_eq!(wait_end(&mut b, id), FileUpdate::Cancelled { id });
    assert_eq!(wait_end(&mut a, id), FileUpdate::Cancelled { id });
}

#[test]
fn slow_receiver_stalls_sender() {
    let (mut a, mut b) = pair();
    let src = tempfile::tempdir().unwrap();
    let id = send(&mut a, big_file(&src));
    wait_incoming_progress(&mut b);
    // B's coordinator stops at its next event, as with a slow disk.
    let hold = b.hold.clone();
    let held = hold.lock().unwrap();

    // The bounded backlog fills, B's session stops reading and TCP stalls A.
    let deadline = Instant::now() + Duration::from_secs(15);
    let (mut quiet_since, mut done) = (Instant::now(), 0);
    while quiet_since.elapsed() < Duration::from_secs(1) {
        assert!(Instant::now() < deadline, "the sender never stalled");
        if let Some(RuntimeEvent::File(FileUpdate::Progress { done: d, .. })) =
            a.next(Duration::from_millis(50))
        {
            (quiet_since, done) = (Instant::now(), d);
        }
    }
    assert!(done < BIG / 2, "stalled only after {done} bytes");

    drop(held);
    let asked = Instant::now();
    b.send(RuntimeCommand::CancelFile(id));
    assert_eq!(wait_end(&mut b, id), FileUpdate::Cancelled { id });
    assert!(
        asked.elapsed() < Duration::from_secs(1),
        "cancel waited {:?} behind queued file data",
        asked.elapsed()
    );
    assert_eq!(wait_end(&mut a, id), FileUpdate::Cancelled { id });
    assert!(entries(b.downloads.path()).is_empty());
}

#[test]
fn directory_is_rejected() {
    let (mut a, mut b) = pair();
    let src = tempfile::tempdir().unwrap();
    let id = send(&mut a, src.path().to_path_buf());
    assert_eq!(
        wait_end(&mut a, id),
        FileUpdate::Failed {
            id,
            error: "not a file".into()
        }
    );
    b.assert_none(Duration::from_millis(300), |e| file(e).is_some());
}

/// What quit relies on: `shutdown` returns once the runtime has cleaned up.
#[test]
fn shutdown_returns_after_the_part_is_gone() {
    let (mut a, mut b) = pair();
    let src = tempfile::tempdir().unwrap();
    send(&mut a, big_file(&src));
    wait_incoming_progress(&mut b);
    assert!(has_part(b.downloads.path()));
    assert!(b.runtime.shutdown(Duration::from_secs(1)));
    assert!(entries(b.downloads.path()).is_empty());
    // Already stopped: returns at once.
    assert!(b.runtime.shutdown(Duration::from_secs(1)));
}

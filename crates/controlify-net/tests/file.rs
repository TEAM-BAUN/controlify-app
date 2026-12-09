use std::fs;
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::thread;
use std::time::Duration;

use controlify_net::file::{FileEvent, FileSink, is_unsafe_char, send_file};
use controlify_net::identity::Identity;
use controlify_net::msg::Msg;
use controlify_net::secure::{handshake_initiator, handshake_responder};
use controlify_net::session::{Session, SessionEvent};

fn offer(id: u32, name: &str, size: u64) -> Msg {
    Msg::FileOffer {
        id,
        name: name.into(),
        size,
    }
}

fn data(id: u32, bytes: &[u8]) -> Msg {
    Msg::FileData {
        id,
        bytes: bytes.to_vec(),
    }
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

fn receive_whole(sink: &mut FileSink, id: u32, name: &str, content: &[u8]) -> Option<FileEvent> {
    sink.handle(&offer(id, name, content.len() as u64));
    if !content.is_empty() {
        sink.handle(&data(id, content));
    }
    sink.handle(&Msg::FileEnd { id })
}

#[test]
fn loopback_transfer() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (s, _) = listener.accept().unwrap();
        Session::from_channel(handshake_responder(s, &Identity::generate()).unwrap())
    });
    let (a, _arx) = Session::from_channel(
        handshake_initiator(TcpStream::connect(addr).unwrap(), &Identity::generate()).unwrap(),
    );
    let (_b, brx) = server.join().unwrap();

    let src_dir = tempfile::tempdir().unwrap();
    let src = src_dir.path().join("photo.bin");
    let content: Vec<u8> = (0..1_000_000u32).map(|i| (i * 7 % 256) as u8).collect();
    fs::write(&src, &content).unwrap();

    let sender = thread::spawn(move || {
        let mut last = (0, 0);
        send_file(&a, 1, &src, &AtomicBool::new(false), |s, t| last = (s, t)).unwrap();
        last
    });

    let dst = tempfile::tempdir().unwrap();
    let mut sink = FileSink::new(dst.path().to_path_buf());
    let saved = loop {
        match brx.recv_timeout(Duration::from_secs(5)).unwrap() {
            SessionEvent::Msg(m) => {
                if let Some(FileEvent::Saved { path, .. }) = sink.handle(&m) {
                    break path;
                }
            }
            SessionEvent::Closed { .. } => panic!("closed early"),
        }
    };
    assert_eq!(sender.join().unwrap(), (1_000_000, 1_000_000));
    assert_eq!(fs::read(&saved).unwrap(), content);
    assert_eq!(names(dst.path()), vec!["photo.bin"]);
}

#[test]
fn name_collision_numbers() {
    let dir = tempfile::tempdir().unwrap();
    let mut sink = FileSink::new(dir.path().to_path_buf());
    for id in 0..3 {
        receive_whole(&mut sink, id, "a.txt", b"hi");
    }
    assert_eq!(names(dir.path()), vec!["a-1.txt", "a-2.txt", "a.txt"]);
}

#[test]
fn hostile_names_stay_in_dir() {
    let dir = tempfile::tempdir().unwrap();
    let mut sink = FileSink::new(dir.path().to_path_buf());
    for (id, name) in ["../../x.txt", "", ".."].iter().enumerate() {
        match receive_whole(&mut sink, id as u32, name, b"z") {
            Some(FileEvent::Saved { path, .. }) => assert_eq!(path.parent(), Some(dir.path())),
            other => panic!("expected Saved, got {other:?}"),
        }
    }
    assert_eq!(
        names(dir.path()),
        vec!["received-file", "received-file-1", "x.txt"]
    );
}

#[test]
fn cancel_removes_part() {
    let dir = tempfile::tempdir().unwrap();
    let mut sink = FileSink::new(dir.path().to_path_buf());
    sink.handle(&offer(4, "big.iso", 100));
    sink.handle(&data(4, &[1; 40]));
    assert_eq!(names(dir.path()), vec!["big.iso.part"]);
    assert_eq!(
        sink.handle(&Msg::FileCancel { id: 4 }),
        Some(FileEvent::Cancelled { id: 4 })
    );
    assert!(names(dir.path()).is_empty());
}

#[test]
fn abort_on_disconnect_removes_part() {
    let dir = tempfile::tempdir().unwrap();
    let mut sink = FileSink::new(dir.path().to_path_buf());
    sink.handle(&offer(5, "a.bin", 100));
    sink.handle(&offer(6, "b.bin", 100));
    sink.handle(&data(5, &[1; 10]));
    sink.abort_all();
    assert!(names(dir.path()).is_empty());
}

#[test]
fn overflow_aborts() {
    let dir = tempfile::tempdir().unwrap();
    let mut sink = FileSink::new(dir.path().to_path_buf());
    sink.handle(&offer(7, "c.txt", 10));
    assert_eq!(
        sink.handle(&data(7, &[0; 20])),
        Some(FileEvent::Cancelled { id: 7 })
    );
    assert!(names(dir.path()).is_empty());
}

#[test]
fn short_file_at_end_is_cancelled() {
    let dir = tempfile::tempdir().unwrap();
    let mut sink = FileSink::new(dir.path().to_path_buf());
    sink.handle(&offer(8, "d.txt", 10));
    sink.handle(&data(8, &[0; 4]));
    assert_eq!(
        sink.handle(&Msg::FileEnd { id: 8 }),
        Some(FileEvent::Cancelled { id: 8 })
    );
    assert!(names(dir.path()).is_empty());
}

#[test]
fn zero_byte_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut sink = FileSink::new(dir.path().to_path_buf());
    let saved = receive_whole(&mut sink, 9, "empty.txt", b"");
    assert!(matches!(saved, Some(FileEvent::Saved { id: 9, .. })));
    assert_eq!(fs::read(dir.path().join("empty.txt")).unwrap(), b"");
}

#[test]
fn send_file_cancel_sends_file_cancel() {
    let (a, b) = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (s, _) = listener.accept().unwrap();
            handshake_responder(s, &Identity::generate()).unwrap()
        });
        let c = handshake_initiator(TcpStream::connect(addr).unwrap(), &Identity::generate());
        (c.unwrap(), server.join().unwrap())
    };
    let (a, _arx) = Session::from_channel(a);
    let (_b, brx) = Session::from_channel(b);
    let src_dir = tempfile::tempdir().unwrap();
    let src = src_dir.path().join("x.bin");
    fs::write(&src, vec![0u8; 500_000]).unwrap();

    let cancel = AtomicBool::new(true);
    send_file(&a, 3, &src, &cancel, |_, _| {}).unwrap();
    let mut got = vec![];
    while let Ok(SessionEvent::Msg(m)) = brx.recv_timeout(Duration::from_millis(500)) {
        got.push(m);
    }
    assert!(matches!(got.first(), Some(Msg::FileOffer { id: 3, .. })));
    assert_eq!(got.last(), Some(&Msg::FileCancel { id: 3 }));
}

fn saved_name(sink: &mut FileSink, id: u32, name: &str) -> String {
    match receive_whole(sink, id, name, b"x") {
        Some(FileEvent::Saved { path, .. }) => {
            path.file_name().unwrap().to_string_lossy().into_owned()
        }
        other => panic!("expected Saved for {name:?}, got {other:?}"),
    }
}

#[test]
fn unsafe_characters_cleaned() {
    let dir = tempfile::tempdir().unwrap();
    let mut sink = FileSink::new(dir.path().to_path_buf());
    // Right-to-left override would show "invoice\u{202E}gpj.exe" as "invoiceexe.jpg".
    let rtlo = saved_name(&mut sink, 1, "invoice\u{202E}gpj.exe");
    assert!(!rtlo.contains('\u{202E}'), "{rtlo:?}");
    assert!(rtlo.ends_with(".exe"));
    // ':' would create an NTFS alternate data stream on Windows.
    assert!(!saved_name(&mut sink, 2, "a.txt:hidden").contains(':'));
    assert!(
        !saved_name(&mut sink, 3, "\u{7}bell\u{0}.txt")
            .chars()
            .any(char::is_control)
    );
    assert_eq!(saved_name(&mut sink, 4, "notes. . "), "notes");
    let long = saved_name(&mut sink, 5, &format!("{}.pdf", "é".repeat(300)));
    assert!(
        long.len() <= 200 && long.ends_with(".pdf"),
        "{} bytes",
        long.len()
    );
}

#[test]
fn bidi_and_invisible_characters_stripped() {
    let dir = tempfile::tempdir().unwrap();
    let mut sink = FileSink::new(dir.path().to_path_buf());
    // The shown name (`Started`) and the saved name must match.
    assert_eq!(
        sink.handle(&offer(1, "a\u{202E}gpj.exe", 1)),
        Some(FileEvent::Started {
            id: 1,
            name: "agpj.exe".into(),
            size: 1
        })
    );
    sink.handle(&data(1, b"x"));
    sink.handle(&Msg::FileEnd { id: 1 });
    assert_eq!(names(dir.path()), vec!["agpj.exe"]);
    // Arabic letter mark and LRM/RLM reorder text as well.
    assert_eq!(
        saved_name(&mut sink, 2, "b\u{061C}c\u{200E}d\u{200F}.txt"),
        "bcd.txt"
    );
    // A name made only of invisible characters falls back.
    assert_eq!(
        saved_name(&mut sink, 3, "\u{200B}\u{FEFF}\u{061C}"),
        "received-file"
    );
}

#[test]
fn unsafe_char_predicate() {
    for c in [
        '\u{0}', '\u{1F}', '\u{7F}', '\u{9B}', '\u{200B}', '\u{200F}', '\u{202A}', '\u{202E}',
        '\u{2066}', '\u{2069}', '\u{061C}', '\u{FEFF}',
    ] {
        assert!(is_unsafe_char(c), "{c:?}");
    }
    for c in ['a', 'ğ', ' ', '.', '\u{2010}', '\u{2065}', '\u{202F}'] {
        assert!(!is_unsafe_char(c), "{c:?}");
    }
}

#[test]
fn windows_reserved_names_renamed() {
    let dir = tempfile::tempdir().unwrap();
    let mut sink = FileSink::new(dir.path().to_path_buf());
    for (id, name) in ["CON", "con.txt", "LPT1.log", "Nul"].iter().enumerate() {
        let saved = saved_name(&mut sink, id as u32, name);
        let stem = saved.split('.').next().unwrap().to_ascii_uppercase();
        assert!(!["CON", "LPT1", "NUL"].contains(&stem.as_str()), "{saved}");
    }
}

#[test]
fn cancel_while_peer_stalled_returns_quickly() {
    use std::sync::Arc;
    use std::sync::atomic::Ordering;
    use std::time::Instant;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (s, _) = listener.accept().unwrap();
        Session::from_channel(handshake_responder(s, &Identity::generate()).unwrap())
    });
    let (a, _arx) = Session::from_channel(
        handshake_initiator(TcpStream::connect(addr).unwrap(), &Identity::generate()).unwrap(),
    );
    // The peer keeps its receiver but never drains it, so its reader stalls.
    let (_b, _brx) = server.join().unwrap();
    let src_dir = tempfile::tempdir().unwrap();
    let src = src_dir.path().join("big.bin");
    // Larger than the loopback buffers plus every queue in between.
    fs::File::create(&src)
        .unwrap()
        .set_len(64 * 1024 * 1024)
        .unwrap();

    let cancel = Arc::new(AtomicBool::new(false));
    let (done_tx, done) = std::sync::mpsc::channel();
    let c = cancel.clone();
    thread::spawn(move || {
        let result = send_file(&a, 9, &src, &c, |_, _| {});
        let _ = done_tx.send(result.is_ok());
    });
    thread::sleep(Duration::from_secs(1));
    cancel.store(true, Ordering::SeqCst);
    let cancelled_at = Instant::now();
    let ok = done
        .recv_timeout(Duration::from_secs(2))
        .expect("send_file did not return after cancel");
    assert!(ok);
    assert!(
        cancelled_at.elapsed() < Duration::from_millis(300),
        "returned {:?} after cancel",
        cancelled_at.elapsed()
    );
}

#[test]
fn late_collision_gets_numbered_name() {
    let dir = tempfile::tempdir().unwrap();
    let mut sink = FileSink::new(dir.path().to_path_buf());
    sink.handle(&offer(1, "report.txt", 5));
    sink.handle(&data(1, b"hello"));
    // Another program creates the reserved name before the transfer ends.
    fs::write(dir.path().join("report.txt"), b"theirs").unwrap();
    let expected = dir.path().join("report-1.txt");
    assert_eq!(
        sink.handle(&Msg::FileEnd { id: 1 }),
        Some(FileEvent::Saved {
            id: 1,
            path: expected.clone()
        })
    );
    assert_eq!(fs::read(&expected).unwrap(), b"hello");
    assert_eq!(fs::read(dir.path().join("report.txt")).unwrap(), b"theirs");
}

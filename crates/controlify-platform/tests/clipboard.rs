use std::sync::{Arc, Mutex};

use controlify_platform::PlatformError;
use controlify_platform::clipboard::{ClipboardBackend, ClipboardSync, MAX_CLIPBOARD_TEXT};

#[derive(Clone, Default)]
struct Memory(Arc<Mutex<Option<String>>>);

impl Memory {
    fn with(text: &str) -> Self {
        Memory(Arc::new(Mutex::new(Some(text.into()))))
    }
    fn set(&self, text: &str) {
        *self.0.lock().unwrap() = Some(text.into());
    }
    fn get(&self) -> Option<String> {
        self.0.lock().unwrap().clone()
    }
}

impl ClipboardBackend for Memory {
    fn get_text(&mut self) -> Option<String> {
        self.get()
    }
    fn set_text(&mut self, text: &str) -> Result<(), PlatformError> {
        self.set(text);
        Ok(())
    }
}

#[test]
fn initial_text_not_sent() {
    let mut sync = ClipboardSync::new(Memory::with("x"));
    assert_eq!(sync.poll(), None);
}

#[test]
fn local_change_sent_once() {
    let mem = Memory::with("x");
    let mut sync = ClipboardSync::new(mem.clone());
    mem.set("hello");
    assert_eq!(sync.poll(), Some("hello".into()));
    assert_eq!(sync.poll(), None);
}

#[test]
fn remote_text_not_echoed() {
    let mem = Memory::default();
    let mut sync = ClipboardSync::new(mem.clone());
    sync.apply_remote("from peer").unwrap();
    assert_eq!(mem.get(), Some("from peer".into()));
    assert_eq!(sync.poll(), None);
}

#[test]
fn no_ping_pong() {
    let (ma, mb) = (Memory::default(), Memory::default());
    let (mut a, mut b) = (
        ClipboardSync::new(ma.clone()),
        ClipboardSync::new(mb.clone()),
    );
    ma.set("shared");
    let mut transfers = 0;
    for _ in 0..10 {
        if let Some(t) = a.poll() {
            b.apply_remote(&t).unwrap();
            transfers += 1;
        }
        if let Some(t) = b.poll() {
            a.apply_remote(&t).unwrap();
            transfers += 1;
        }
    }
    assert_eq!(transfers, 1);
    assert_eq!(mb.get(), Some("shared".into()));
}

#[test]
fn oversized_text_not_sent() {
    let mem = Memory::default();
    let mut sync = ClipboardSync::new(mem.clone());
    mem.set(&"a".repeat(MAX_CLIPBOARD_TEXT + 1));
    assert_eq!(sync.poll(), None);
    mem.set(&"b".repeat(MAX_CLIPBOARD_TEXT));
    assert_eq!(sync.poll().map(|t| t.len()), Some(MAX_CLIPBOARD_TEXT));
}

#[test]
#[ignore = "touches the real clipboard"]
fn clipboard_thread_round_trip() {
    use controlify_platform::clipboard::ClipboardThread;
    let before = arboard::Clipboard::new().unwrap().get_text().ok();
    let thread = ClipboardThread::start(|_| {}).unwrap();
    thread.apply_remote("controlify-test".into());
    std::thread::sleep(std::time::Duration::from_millis(200));
    let got = arboard::Clipboard::new().unwrap().get_text().unwrap();
    if let Some(text) = before {
        thread.apply_remote(text);
    }
    thread.stop();
    assert_eq!(got, "controlify-test");
}

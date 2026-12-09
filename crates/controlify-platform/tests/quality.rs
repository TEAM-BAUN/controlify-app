use std::time::Duration;

use controlify_platform::quality::{FRAME_INTERVAL, QualityController, QualitySetting};

const SLOW: Duration = Duration::from_millis(80);
const FAST: Duration = Duration::from_millis(1);

fn feed(q: &mut QualityController, waited: Duration, n: usize) {
    for _ in 0..n {
        q.on_sent(waited);
    }
}

#[test]
fn fixed_settings_ignore_network() {
    let mut high = QualityController::new(QualitySetting::High);
    feed(&mut high, SLOW, 30);
    assert_eq!((high.quality(), high.downscale()), (85, false));
    let mut low = QualityController::new(QualitySetting::Low);
    feed(&mut low, FAST, 200);
    assert_eq!((low.quality(), low.downscale()), (45, true));
}

#[test]
fn auto_steps_down_after_three_slow_sends() {
    let mut q = QualityController::new(QualitySetting::Auto);
    assert_eq!(q.quality(), 70);
    feed(&mut q, SLOW, 3);
    assert_eq!(q.quality(), 60);
}

#[test]
fn single_slow_send_does_nothing() {
    let mut q = QualityController::new(QualitySetting::Auto);
    q.on_sent(SLOW);
    q.on_sent(FRAME_INTERVAL / 2);
    q.on_sent(SLOW);
    q.on_sent(SLOW);
    assert_eq!(q.quality(), 70);
}

#[test]
fn auto_reaches_floor_then_downscales() {
    let mut q = QualityController::new(QualitySetting::Auto);
    feed(&mut q, SLOW, 9);
    assert_eq!((q.quality(), q.downscale()), (40, false));
    feed(&mut q, SLOW, 3);
    assert_eq!((q.quality(), q.downscale()), (40, true));
}

#[test]
fn auto_recovers_after_sixty_fast_sends() {
    let mut q = QualityController::new(QualitySetting::Auto);
    feed(&mut q, SLOW, 12);
    feed(&mut q, FAST, 59);
    assert!(q.downscale());
    feed(&mut q, FAST, 1);
    assert_eq!((q.quality(), q.downscale()), (40, false));
    feed(&mut q, FAST, 60);
    assert_eq!(q.quality(), 45);
    feed(&mut q, FAST, 60 * 20);
    assert_eq!(q.quality(), 80);
}

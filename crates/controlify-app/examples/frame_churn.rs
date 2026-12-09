//! Gate A (Plan 3, Task 2): does resident memory stay flat while a new
//! 2560x1600 frame replaces the old one every 33 ms?
//!
//! `cargo run --release -p controlify-app --example frame_churn`
//! Keep the window visible: an occluded window paints nothing and the numbers
//! mean nothing then. Prints RSS and counted renders every 10 s, quits at 120 s
//! (or after the number of seconds given as the first argument).

use std::sync::Arc;
use std::time::{Duration, Instant};

use controlify_app::ui::{assets::AppAssets, theme};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Bounds, ObjectFit, RenderImage, TitlebarOptions, Window, WindowBounds, WindowOptions, div,
    img, px, size,
};
use image::{Frame, RgbaImage};
use smallvec::smallvec;

const WIDTH: u32 = 2560;
const HEIGHT: u32 = 1600;
const PERIOD: Duration = Duration::from_millis(33);
const REPORT: Duration = Duration::from_secs(10);

struct Churn {
    frame: Option<Arc<RenderImage>>,
    built: u64,
    renders: u64,
}

impl Churn {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let run = Duration::from_secs(
            std::env::args()
                .nth(1)
                .and_then(|s| s.parse().ok())
                .unwrap_or(120),
        );
        cx.spawn_in(window, async move |this, cx| {
            let start = Instant::now();
            let mut next_report = start + REPORT;
            let mut next_frame = start;
            let (mut last_built, mut last_renders) = (0, 0);
            println!("t_s rss_mib frames_built_per_s renders_per_s");
            loop {
                next_frame += PERIOD;
                let wait = next_frame.saturating_duration_since(Instant::now());
                cx.background_executor().timer(wait).await;
                let alive = this.update_in(cx, |this, window, cx| {
                    let old = this.frame.replace(Arc::new(solid_frame(this.built)));
                    this.built += 1;
                    if let Some(old) = old {
                        cx.drop_image(old, Some(window));
                    }
                    cx.notify();
                    (this.built, this.renders)
                });
                let Ok((built, renders)) = alive else { break };
                let now = Instant::now();
                if now >= next_report {
                    let secs = REPORT.as_secs_f64();
                    println!(
                        "{:>3} {:>7.1} {:>5.1} {:>5.1}",
                        now.duration_since(start).as_secs(),
                        rss_kib() as f64 / 1024.0,
                        (built - last_built) as f64 / secs,
                        (renders - last_renders) as f64 / secs,
                    );
                    (last_built, last_renders) = (built, renders);
                    next_report += REPORT;
                }
                if now.duration_since(start) >= run {
                    let _ = cx.update(|_, cx| cx.quit());
                    break;
                }
            }
        })
        .detach();
        Self {
            frame: None,
            built: 0,
            renders: 0,
        }
    }
}

/// A BGRA frame of one color that changes every frame.
fn solid_frame(n: u64) -> RenderImage {
    let v = (n % 256) as u8;
    let bytes = [v, 255 - v, 128, 255].repeat((WIDTH * HEIGHT) as usize);
    let buffer = RgbaImage::from_raw(WIDTH, HEIGHT, bytes).expect("buffer size matches");
    RenderImage::new(smallvec![Frame::new(buffer)])
}

fn rss_kib() -> u64 {
    std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0)
}

impl Render for Churn {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        div()
            .size_full()
            .bg(theme::AppColors::get(cx).viewer_background())
            .when_some(self.frame.clone(), |el, frame| {
                el.child(img(frame).size_full().object_fit(ObjectFit::Contain))
            })
    }
}

fn main() {
    gpui_kit::application()
        .with_assets(AppAssets)
        .run(|cx: &mut App| {
            gpui_kit::init(cx);
            theme::apply(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1280.), px(800.)),
                    cx,
                ))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Gate A: frame churn".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| Churn::new(window, cx))
            })
            .detach_and_log_err(cx);
        });
}

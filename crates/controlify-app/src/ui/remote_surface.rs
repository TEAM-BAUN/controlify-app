//! The remote screen in the viewer: the newest frame, letterboxed, and the
//! mouse and keyboard input that goes back to the controlled side.
//!
//! Keys come from `RawKeyListener` (physical keys) while the surface has
//! focus and the window is active. Where it cannot start (Wayland, test
//! windows) GPUI key events are mapped on a US layout instead.
//!
//! gpui-kit's `Root` binds Tab and Shift+Tab to focus moves, and a bound key
//! never reaches `on_key_down`. The surface binds both itself (the deeper
//! context wins), so focus stays and, on the fallback path, Tab is sent.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use controlify_net::msg::{MouseButton as WireButton, Msg};
use controlify_platform::geometry::Letterbox;
use controlify_platform::keymap::hid_from_os;
use controlify_platform::rawkeys::{RawKey, RawKeyListener};
use futures::StreamExt as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Bounds, Context, DispatchPhase, Entity, FocusHandle, Focusable, Global, KeyBinding,
    KeyDownEvent, KeyUpEvent, ModifiersChangedEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ObjectFit, Pixels, Point, ScrollEvent, Subscription, Task, TestSupportExt as _,
    Window, actions, canvas, div, img, px,
};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use crate::input_tracker::{InputTracker, default_swap, fallback_hid, modifier_hids, scroll_lines};
use crate::runtime::RuntimeCommand;
use crate::text::{Text, fill, t};
use crate::ui::model::{AppModel, FrameSlot};
use crate::ui::theme::AppColors;
use crate::ui::widgets::notice::{NoticeKind, notice};

actions!(remote_surface, [RemoteTab, RemoteTabPrev]);

const KEY_CONTEXT: &str = "RemoteSurface";

/// How long the surface waits for the first frame before it says why one
/// may not come (the other side may lack Screen Recording; it cannot tell).
pub const NO_FRAME_NOTICE: Duration = Duration::from_secs(5);
const HID_TAB: u16 = 0x2B;

/// Marks the surface's key bindings as registered (once per app).
struct KeysBound;

impl Global for KeysBound {}

fn bind_keys(cx: &mut App) {
    if cx.has_global::<KeysBound>() {
        return;
    }
    cx.set_global(KeysBound);
    cx.bind_keys([
        KeyBinding::new("tab", RemoteTab, Some(KEY_CONTEXT)),
        KeyBinding::new("shift-tab", RemoteTabPrev, Some(KEY_CONTEXT)),
    ]);
}

pub struct RemoteSurface {
    model: Entity<AppModel>,
    slot: Entity<FrameSlot>,
    focus: FocusHandle,
    tracker: InputTracker,
    swap: bool,
    /// The monitor the frames show; mouse input needs it.
    monitor: Option<u32>,
    /// The surface's window bounds, recorded by a canvas each frame.
    bounds: Rc<Cell<Bounds<Pixels>>>,
    /// Focused, window active and input allowed; gates the raw listener.
    active: Arc<AtomicBool>,
    /// `None`: GPUI key events are used instead.
    raw_keys: Option<RawKeyListener>,
    /// No frame came within [`NO_FRAME_NOTICE`] of opening.
    frame_late: bool,
    _frame_timer: Task<()>,
    _raw_loop: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl RemoteSurface {
    pub fn new(model: Entity<AppModel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        bind_keys(cx);
        let slot = model.read(cx).frame_slot();
        let peer_os = model.read(cx).session().map(|s| s.peer().os.clone());
        let swap = default_swap(std::env::consts::OS, peer_os.as_deref());
        let focus = cx.focus_handle();
        let subscriptions = vec![
            // Frames redraw only this view.
            cx.observe(&slot, |_, _, cx| cx.notify()),
            cx.observe_in(&model, window, |this, _, window, cx| {
                let model = this.model.read(cx);
                if model.session().is_none() || model.view_only().is_some() {
                    this.release(cx);
                }
                this.update_active(window, cx);
            }),
            cx.on_focus(&focus, window, |this, window, cx| {
                this.update_active(window, cx)
            }),
            cx.on_blur(&focus, window, |this, window, cx| {
                this.release(cx);
                this.update_active(window, cx);
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() {
                    this.release(cx);
                }
                this.update_active(window, cx);
            }),
        ];
        // Window close drops this view: nothing may stay held on the target.
        cx.on_release(|this, cx| this.release(cx)).detach();

        let active = Arc::new(AtomicBool::new(false));
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<RawKey>();
        let raw_keys = start_raw_keys(window, active.clone(), move |key| {
            // X11 calls this from its own thread.
            let _ = tx.unbounded_send(key);
        });
        let raw_loop = raw_keys.is_some().then(|| {
            cx.spawn(async move |this, cx| {
                while let Some(key) = rx.next().await {
                    if this.update(cx, |this, cx| this.raw_key(key, cx)).is_err() {
                        break;
                    }
                }
            })
        });
        let frame_timer = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(NO_FRAME_NOTICE).await;
            let _ = this.update(cx, |this, cx| {
                this.frame_late = true;
                cx.notify();
            });
        });
        RemoteSurface {
            model,
            slot,
            focus,
            tracker: InputTracker::new(swap),
            swap,
            monitor: None,
            bounds: Rc::new(Cell::new(Bounds::default())),
            active,
            raw_keys,
            frame_late: false,
            _frame_timer: frame_timer,
            _raw_loop: raw_loop,
            _subscriptions: subscriptions,
        }
    }

    /// True when keys come from GPUI on a US layout (no raw listener).
    pub fn fallback_keys(&self) -> bool {
        self.raw_keys.is_none()
    }

    pub fn swap(&self) -> bool {
        self.swap
    }

    pub fn set_swap(&mut self, swap: bool) {
        self.swap = swap;
        self.tracker.set_swap(swap);
    }

    pub fn set_monitor(&mut self, monitor: Option<u32>) {
        self.monitor = monitor;
    }

    /// Sends a key-up or button-up for everything held.
    pub fn release(&mut self, cx: &mut App) {
        let model = self.model.read(cx);
        for msg in self.tracker.release_all() {
            model.send(RuntimeCommand::Input(msg));
        }
    }

    fn update_active(&mut self, window: &Window, cx: &App) {
        let on =
            self.focus.is_focused(window) && window.is_window_active() && self.input_allowed(cx);
        self.active.store(on, Ordering::Relaxed);
    }

    fn input_allowed(&self, cx: &App) -> bool {
        let model = self.model.read(cx);
        model.session().is_some() && model.view_only().is_none()
    }

    fn send(&self, msg: Msg, cx: &App) {
        if self.input_allowed(cx) {
            self.model.read(cx).send(RuntimeCommand::Input(msg));
        }
    }

    fn key(&mut self, hid: u16, down: bool, cx: &mut App) {
        if !self.input_allowed(cx) {
            return;
        }
        if let Some(msg) = self.tracker.key(hid, down) {
            self.send(msg, cx);
        }
    }

    fn raw_key(&mut self, key: RawKey, cx: &mut Context<Self>) {
        // A down queued before blur must not arrive after `release`.
        if key.down && !self.active.load(Ordering::Relaxed) {
            return;
        }
        if let Some(hid) = hid_from_os(key.code) {
            self.key(hid, key.down, cx);
        }
    }

    /// 0..=1 within the frame; `None` on the bars or without a frame.
    /// With `clamp`, a point off the image maps to the nearest image edge.
    fn normalized(&self, position: Point<Pixels>, clamp: bool, cx: &App) -> Option<(f32, f32)> {
        let frame = self.slot.read(cx).frame()?;
        let size = frame.size(0);
        let bounds = self.bounds.get();
        let local = position - bounds.origin;
        let (x, y) = (local.x.as_f32(), local.y.as_f32());
        let image = Letterbox::fit(
            (size.width.0.max(0) as u32, size.height.0.max(0) as u32),
            (bounds.size.width.as_f32(), bounds.size.height.as_f32()),
        );
        if !clamp {
            return image.to_normalized(x, y);
        }
        (image.width > 0.0 && image.height > 0.0).then(|| {
            (
                ((x - image.x) / image.width).clamp(0.0, 1.0),
                ((y - image.y) / image.height).clamp(0.0, 1.0),
            )
        })
    }

    /// Sends a move to `position` if it is on the image; false otherwise.
    /// Never deduplicated: the target's own pointer may have moved since.
    fn move_to(&self, position: Point<Pixels>, clamp: bool, cx: &App) -> bool {
        let (Some(monitor), Some((x, y))) = (self.monitor, self.normalized(position, clamp, cx))
        else {
            return false;
        };
        self.send(Msg::MouseMove { monitor, x, y }, cx);
        true
    }

    /// Hover over the surface; drags go through [`Self::drag`].
    fn mouse_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.tracker.buttons_held() {
            self.move_to(ev.position, false, cx);
        }
    }

    /// Any move in the window while a button is held: past the image edge
    /// the remote pointer stays pinned to that edge instead of stopping.
    fn drag(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.tracker.buttons_held() {
            self.move_to(ev.position, true, cx);
        }
    }

    fn mouse_down(&mut self, ev: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(button) = wire_button(ev.button) else {
            return;
        };
        if self.input_allowed(cx)
            && self.move_to(ev.position, false, cx)
            && let Some(msg) = self.tracker.button(button, true)
        {
            self.send(msg, cx);
        }
    }

    /// Ups are never gated on position: a press must always be released.
    fn mouse_up(&mut self, ev: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(msg) = wire_button(ev.button).and_then(|b| self.tracker.button(b, false)) {
            self.send(msg, cx);
        }
    }

    fn scroll(&mut self, ev: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.move_to(ev.position, false, cx) {
            let (dx, dy) = scroll_lines(ev.delta);
            self.send(Msg::Scroll { dx, dy }, cx);
        }
    }

    fn key_down(&mut self, ev: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(hid) = fallback_hid(&ev.keystroke.key) {
            self.key(hid, true, cx);
            cx.stop_propagation();
        }
    }

    /// Tab or Shift+Tab (Shift is tracked as a modifier). Handling the
    /// action keeps focus on the surface; the raw listener already sent the
    /// key (or swallowed it), so only the fallback path sends it here. The
    /// key-up comes through `key_up`.
    fn tab(&mut self, cx: &mut Context<Self>) {
        if self.fallback_keys() {
            self.key(HID_TAB, true, cx);
        }
    }

    fn key_up(&mut self, ev: &KeyUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(hid) = fallback_hid(&ev.keystroke.key) {
            self.key(hid, false, cx);
            cx.stop_propagation();
        }
    }

    fn modifiers_changed(
        &mut self,
        ev: &ModifiersChangedEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.focus.is_focused(window) {
            return;
        }
        // The tracker drops repeated downs and ups of keys not held.
        for (hid, down) in modifier_hids(&ev.modifiers) {
            self.key(hid, down, cx);
        }
    }
}

impl RemoteSurface {
    /// Before the first frame: "Waiting for the screen…", then after
    /// [`NO_FRAME_NOTICE`] a notice with the likely cause.
    fn render_waiting(&self, cx: &App) -> impl IntoElement {
        let theme = cx.theme();
        let content = if self.frame_late {
            let name = self
                .model
                .read(cx)
                .session()
                .map(|s| s.peer().name.clone())
                .unwrap_or_default();
            div()
                .id("no-screen")
                .test_support()
                .w(px(420.))
                .child(notice(
                    "no-screen-alert",
                    NoticeKind::Warning,
                    fill(t(cx, Text::NoScreenTitle), &[("name", &name)]),
                    Some(t(cx, Text::NoScreenHint).into()),
                    cx,
                ))
        } else {
            div().id("waiting-for-screen").test_support().child(
                h_flex()
                    .gap_2()
                    .text_sm()
                    .line_height(px(20.))
                    .text_color(theme.muted_foreground)
                    .child(Spinner::new().color(theme.muted_foreground))
                    .child(t(cx, Text::WaitingForScreen)),
            )
        };
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .child(content)
    }
}

impl Focusable for RemoteSurface {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for RemoteSurface {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let frame = self.slot.read(cx).frame().cloned();
        let waiting = frame.is_none().then(|| self.render_waiting(cx));
        let bounds = self.bounds.clone();
        let fallback = self.fallback_keys();
        let this = cx.entity().downgrade();
        div()
            .id("remote-surface")
            .test_support()
            .track_focus(&self.focus)
            .key_context(KEY_CONTEXT)
            .on_action(cx.listener(|this, _: &RemoteTab, _, cx| this.tab(cx)))
            .on_action(cx.listener(|this, _: &RemoteTabPrev, _, cx| this.tab(cx)))
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(AppColors::get(cx).viewer_background())
            .children(frame.map(|frame| img(frame).size_full().object_fit(ObjectFit::Contain)))
            .children(waiting)
            .child(
                canvas(
                    move |b, _, _| bounds.set(b),
                    move |_, _, window, _| {
                        // Window-wide, so a drag off the surface still moves.
                        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                            if phase == DispatchPhase::Bubble {
                                let _ = this.update(cx, |s, cx| s.drag(ev, cx));
                            }
                        });
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_any_mouse_down(cx.listener(Self::mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up(MouseButton::Right, cx.listener(Self::mouse_up))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Right, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Middle, cx.listener(Self::mouse_up))
            .on_scroll(cx.listener(Self::scroll))
            .when(fallback, |this| {
                this.on_key_down(cx.listener(Self::key_down))
                    .on_key_up(cx.listener(Self::key_up))
                    .on_modifiers_changed(cx.listener(Self::modifiers_changed))
            })
    }
}

fn wire_button(button: MouseButton) -> Option<WireButton> {
    match button {
        MouseButton::Left => Some(WireButton::Left),
        MouseButton::Right => Some(WireButton::Right),
        MouseButton::Middle => Some(WireButton::Middle),
        _ => None,
    }
}

/// `None` where the OS has no listener for this window (Wayland, test
/// windows); the caller falls back to GPUI key events.
fn start_raw_keys(
    window: &Window,
    active: Arc<AtomicBool>,
    on_key: impl FnMut(RawKey) + Send + 'static,
) -> Option<RawKeyListener> {
    let handle = HasWindowHandle::window_handle(window).ok()?.as_raw();
    let display = window.display_handle().ok()?.as_raw();
    RawKeyListener::start(handle, display, active, on_key)
        .inspect_err(|err| log::info!("physical keys unavailable, using the US layout: {err}"))
        .ok()
}

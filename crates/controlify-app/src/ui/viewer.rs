//! The remote-control viewer (Figma `13:364`; view-only header `13:420`).
//! The header reads [`AppModel`]; the remote screen and its input are a
//! [`RemoteSurface`], which alone redraws per frame.

use std::time::Duration;

use controlify_net::msg::{MonitorInfo, Msg, Quality, ViewOnlyReason};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::select::{Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme, Icon, IndexPath, Sizable as _, StyledExt as _, TITLE_BAR_HEIGHT, TitleBar, h_flex,
    v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Context, Entity, Focusable as _, Pixels, SharedString, StyleRefinement, Subscription,
    Task, TestSupportExt as _, Window, div, px,
};

use crate::runtime::RuntimeCommand;
use crate::text::{I18n, Lang, Text, fill, t};
use crate::ui::WindowManager;
use crate::ui::main_window::chip;
use crate::ui::model::{AppModel, WindowIntent};
use crate::ui::remote_surface::RemoteSurface;
use crate::ui::theme::MONO_FONT;
use crate::ui::widgets::notice::{NoticeKind, notice};

#[derive(Clone)]
struct MonitorItem {
    label: SharedString,
    id: u32,
}

impl SelectItem for MonitorItem {
    type Value = u32;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &u32 {
        &self.id
    }
}

#[derive(Clone)]
pub(crate) struct QualityItem {
    label: SharedString,
    quality: Quality,
}

impl SelectItem for QualityItem {
    type Value = Quality;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &Quality {
        &self.quality
    }
}

/// The full-width Quality box (Figma 140 px) grows to fit its longest
/// "Quality: <label>" in the current language ("Kalite: Otomatik").
fn quality_width(window: &Window, cx: &App) -> Pixels {
    // The Select's chrome: 2 × 10 px padding, 2 × 1 px border, 4 px gap, 16 px caret.
    const CHROME: Pixels = px(42.);
    let style = window.text_style();
    let size = gpui_kit::rems(0.875).to_pixels(window.rem_size());
    let prefix = format!("{}: ", t(cx, Text::Quality));
    let widest = quality_items(cx)
        .into_iter()
        .map(|q| {
            let text: SharedString = format!("{prefix}{}", q.label).into();
            let run = style.to_run(text.len());
            window
                .text_system()
                .shape_line(text, size, &[run], None)
                .width
        })
        .fold(px(0.), Pixels::max);
    (widest + CHROME).ceil().max(px(140.))
}

/// Auto, High, Low in the current language (also the Settings default).
pub(crate) fn quality_items(cx: &App) -> Vec<QualityItem> {
    [
        (Quality::Auto, Text::QualityAuto),
        (Quality::High, Text::QualityHigh),
        (Quality::Low, Text::QualityLow),
    ]
    .map(|(quality, label)| QualityItem {
        label: t(cx, label).into(),
        quality,
    })
    .to_vec()
}

pub struct ViewerWindow {
    model: Entity<AppModel>,
    surface: Entity<RemoteSurface>,
    header: Entity<ViewerHeader>,
    _subscriptions: Vec<Subscription>,
}

impl ViewerWindow {
    pub fn new(model: Entity<AppModel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let surface = cx.new(|cx| RemoteSurface::new(model.clone(), window, cx));
        let header = cx.new(|cx| ViewerHeader::new(model.clone(), surface.clone(), window, cx));
        // Replaces the handler `WindowManager` registered: held keys are
        // released before the session ends, while input still reaches the target.
        let close_surface = surface.downgrade();
        let close_model = model.downgrade();
        window.on_window_should_close(cx, move |_, cx| {
            let _ = close_surface.update(cx, |s, cx| s.release(cx));
            let _ = close_model.update(cx, |m, cx| m.end_session(cx));
            true
        });
        // Keys go to the remote screen from the start.
        let focus = surface.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        let subscriptions = vec![cx.observe(&model, |_, _, cx| cx.notify())];
        ViewerWindow {
            model,
            surface,
            header,
            _subscriptions: subscriptions,
        }
    }

    /// The title bar and toolbar (tests count its renders).
    pub fn header(&self) -> &Entity<ViewerHeader> {
        &self.header
    }

    /// A notice in the band under the toolbar (Figma "Notice").
    fn notice_band(id: &'static str, notice: impl IntoElement) -> impl IntoElement {
        div()
            .id(id)
            .test_support()
            .flex_none()
            .px_3()
            .py_2()
            .child(notice)
    }
}

/// The title bar and toolbar. Rendered cached with a fixed height, so a
/// frame (which redraws the window) does not rebuild it; it renders again
/// only when notified (model changes, the 1 s timer, its own controls).
/// Its render must not read the surface or the frame slot: an entity read
/// during render invalidates the cache whenever that entity notifies.
pub struct ViewerHeader {
    model: Entity<AppModel>,
    surface: Entity<RemoteSurface>,
    monitor_select: Entity<SelectState<Vec<MonitorItem>>>,
    quality_select: Entity<SelectState<Vec<QualityItem>>>,
    /// The monitor list the select shows.
    monitors: Vec<MonitorInfo>,
    /// The monitor shown; primary until the user picks another.
    monitor: Option<u32>,
    /// Mirrors the surface's Cmd/Ctrl swap, so render does not read it.
    swap: bool,
    /// The language the quality items are labeled in.
    lang: Lang,
    /// The model's default quality last copied into the select; a pick
    /// made here is not overwritten until Settings changes the default.
    default_quality: Quality,
    renders: usize,
    /// Redraws the session timer once a second.
    _tick: Task<()>,
    _subscriptions: Vec<Subscription>,
}

/// A session window's title bar: `title` centered, Settings on the right.
pub fn session_title_bar(model: &Entity<AppModel>, title: String, cx: &App) -> TitleBar {
    let model = model.clone();
    TitleBar::new()
        .child(
            div()
                .flex_1()
                .flex()
                .justify_center()
                .text_xs()
                .font_medium()
                .text_color(cx.theme().muted_foreground)
                .truncate()
                .child(title),
        )
        .child(
            div().pr_3().child(
                Button::new("settings")
                    .ghost()
                    .small()
                    .icon(IconName::Settings)
                    .tooltip(t(cx, Text::Settings))
                    .accessibility_label(t(cx, Text::Settings))
                    .on_click(move |_, _, cx| {
                        WindowManager::execute(vec![WindowIntent::OpenSettings], &model, cx)
                    }),
            ),
        )
}

/// Below this window width the swap switch, the clipboard state and the
/// View only tag drop their text (a tooltip keeps it), Quality drops its
/// prefix, the dividers go and the gaps tighten, so End session fits at the
/// 640 px minimum in every language.
const COMPACT_TOOLBAR_BELOW: Pixels = px(1100.);

/// Title bar plus the 48 px toolbar.
fn header_height() -> Pixels {
    TITLE_BAR_HEIGHT + px(48.)
}

impl ViewerHeader {
    fn new(
        model: Entity<AppModel>,
        surface: Entity<RemoteSurface>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let qualities = quality_items(cx);
        let start = model.read(cx).config().quality.clone();
        let selected = qualities
            .iter()
            .position(|q| q.quality == start)
            .map(IndexPath::new);
        let quality_select = cx.new(|cx| SelectState::new(qualities, selected, window, cx));
        let monitor_select = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let subscriptions = vec![
            cx.subscribe_in(
                &quality_select,
                window,
                |this, _, ev: &SelectEvent<Vec<QualityItem>>, _, cx| {
                    if let SelectEvent::Confirm(Some(q)) = ev {
                        this.model
                            .read(cx)
                            .send(RuntimeCommand::SetQuality(q.clone()));
                    }
                },
            ),
            cx.subscribe_in(
                &monitor_select,
                window,
                |this, _, ev: &SelectEvent<Vec<MonitorItem>>, _, cx| {
                    if let SelectEvent::Confirm(Some(id)) = ev
                        && this.monitor != Some(*id)
                    {
                        let id = *id;
                        this.monitor = Some(id);
                        this.surface.update(cx, |s, _| s.set_monitor(Some(id)));
                        let cmd = RuntimeCommand::Input(Msg::SelectMonitor { id });
                        this.model.read(cx).send(cmd);
                    }
                },
            ),
            cx.observe_in(&model, window, |this, _, window, cx| {
                this.sync_monitors(window, cx);
                // `set_selected_value` emits no `Confirm`: nothing is sent twice.
                let quality = this.model.read(cx).config().quality.clone();
                if quality != this.default_quality {
                    this.quality_select.update(cx, |state, cx| {
                        state.set_selected_value(&quality, window, cx)
                    });
                    this.default_quality = quality;
                }
                let lang = cx.global::<I18n>().0;
                if lang != this.lang {
                    this.lang = lang;
                    let items = quality_items(cx);
                    this.quality_select
                        .update(cx, |state, cx| state.set_items(items, window, cx));
                }
                cx.notify();
            }),
        ];
        let tick = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        let swap = surface.read(cx).swap();
        let mut this = ViewerHeader {
            model,
            surface,
            monitor_select,
            quality_select,
            monitors: Vec::new(),
            monitor: None,
            swap,
            lang: cx.global::<I18n>().0,
            default_quality: start,
            renders: 0,
            _tick: tick,
            _subscriptions: subscriptions,
        };
        this.sync_monitors(window, cx);
        this
    }

    /// Follows the target's monitor list: a monitor that is gone falls back
    /// to the primary one, as the target's streamer does.
    fn sync_monitors(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let monitors = self.model.read(cx).monitors().to_vec();
        if monitors == self.monitors {
            return;
        }
        if !monitors.iter().any(|m| Some(m.id) == self.monitor) {
            self.monitor = monitors
                .iter()
                .find(|m| m.primary)
                .or(monitors.first())
                .map(|m| m.id);
        }
        let items = monitors
            .iter()
            .enumerate()
            .map(|(i, m)| MonitorItem {
                label: format!(
                    "{} · {} × {}",
                    fill(t(cx, Text::DisplayN), &[("n", &(i + 1).to_string())]),
                    m.width,
                    m.height
                )
                .into(),
                id: m.id,
            })
            .collect();
        let selected = self.monitor;
        self.monitor_select.update(cx, |state, cx| {
            state.set_items(items, window, cx);
            if let Some(id) = selected {
                state.set_selected_value(&id, window, cx);
            }
        });
        self.surface.update(cx, |s, _| s.set_monitor(selected));
        self.monitors = monitors;
    }

    /// The quality the select shows.
    pub fn quality(&self, cx: &App) -> Option<Quality> {
        self.quality_select.read(cx).selected_value().cloned()
    }

    /// How many times this view rendered (tests).
    pub fn render_count(&self) -> usize {
        self.renders
    }

    fn end_session(&mut self, cx: &mut Context<Self>) {
        // Releases first: after `EndSession` the runtime drops input.
        self.surface.update(cx, |s, cx| s.release(cx));
        self.model.update(cx, |m, cx| m.end_session(cx));
    }

    fn render_title_bar(&self, name: &str, cx: &App) -> impl IntoElement {
        session_title_bar(
            &self.model,
            format!("{name} — {}", t(cx, Text::RemoteControl)),
            cx,
        )
    }

    /// The peer name and the Display select shrink first; every other
    /// control keeps its size, so End session is always reachable.
    fn render_toolbar(
        &self,
        name: &str,
        compact: bool,
        quality_w: Pixels,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let model = self.model.read(cx);
        let theme = cx.theme();
        let view_only = model.view_only().is_some();
        let unsupported = model.view_only() == Some(&ViewOnlyReason::Unsupported);
        let clipboard = model.clipboard_active();
        let elapsed = model.session_clock(cx);
        let swap = self.swap;
        let divider = || div().flex_none().w(px(1.)).h_5().bg(theme.border);
        h_flex()
            .map(|this| if compact { this.gap_2() } else { this.gap_3() })
            .flex_none()
            .h_12()
            .px_3()
            .bg(theme.title_bar)
            .border_b_1()
            .border_color(theme.border)
            .child(
                // Grows to push the controls right; shrinks with the Display
                // select, and inside it only the name gives way.
                h_flex()
                    .flex_grow_1()
                    .min_w_0()
                    .gap_2()
                    .child(
                        Icon::new(IconName::Monitor)
                            .size_4()
                            .flex_none()
                            .text_color(theme.muted_foreground),
                    )
                    .child(
                        div()
                            .id("peer-name")
                            .test_support()
                            .min_w_0()
                            .text_sm()
                            .font_medium()
                            .truncate()
                            .child(name.to_owned()),
                    )
                    .when_some(elapsed, |this, elapsed| {
                        this.child(
                            h_flex()
                                .id("session-timer")
                                .test_support()
                                .flex_none()
                                .gap_1()
                                .text_color(theme.muted_foreground)
                                .child(Icon::new(IconName::Timer).size_4())
                                .child(div().text_xs().font_family(MONO_FONT).child(elapsed)),
                        )
                    })
                    .when(view_only, |this| {
                        let label = t(cx, Text::ViewOnly);
                        this.child(
                            div()
                                .id("view-only")
                                .test_support()
                                .flex_none()
                                .aria_label(label)
                                .when(compact, |this| this.tooltip(tooltip(label)))
                                .child(
                                    chip(theme.muted, theme.muted_foreground)
                                        .child(Icon::new(IconName::Eye).xsmall())
                                        .when(!compact, |this| this.child(label)),
                                ),
                        )
                    }),
            )
            // `Select`'s own width styles its trigger; its root fills the
            // parent, so a sized box keeps it from taking the whole row. The
            // Display box shrinks to `min_w` well before the peer name does.
            .when(self.monitors.len() > 1, |this| {
                this.child(
                    div().flex_shrink(8.).min_w(px(96.)).w(px(212.)).child(
                        Select::new(&self.monitor_select)
                            .id("monitor")
                            .accessibility_label(t(cx, Text::Display)),
                    ),
                )
            })
            .child(
                div().flex_none().w(quality_w).child(
                    Select::new(&self.quality_select)
                        .id("quality")
                        .when(!compact, |this| {
                            this.title_prefix(format!("{}: ", t(cx, Text::Quality)))
                        })
                        .accessibility_label(t(cx, Text::Quality)),
                ),
            )
            .when(!compact && (!unsupported || clipboard), |this| {
                this.child(divider())
            })
            .when(!unsupported, |this| {
                this.child(
                    Switch::new("swap")
                        .flex_none()
                        .checked(swap)
                        .map(|this| {
                            let label = t(cx, Text::MapCmdToCtrl);
                            if compact {
                                this.accessibility_label(label).tooltip(label)
                            } else {
                                this.label(label)
                            }
                        })
                        .text_xs()
                        .on_change(cx.listener(|this, on: &bool, _, cx| {
                            this.swap = *on;
                            this.surface.update(cx, |s, _| s.set_swap(*on));
                            cx.notify();
                        })),
                )
            })
            .when(clipboard, |this| {
                let label = t(cx, Text::ClipboardSynced);
                this.child(
                    h_flex()
                        .id("clipboard-synced")
                        .test_support()
                        .flex_none()
                        .aria_label(label)
                        .when(compact, |this| this.tooltip(tooltip(label)))
                        .gap_1()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(
                            Icon::new(IconName::ClipboardCheck)
                                .size_4()
                                .text_color(theme.success),
                        )
                        .when(!compact, |this| this.child(label)),
                )
            })
            .when(!compact, |this| this.child(divider()))
            .child(
                Button::new("end-session")
                    .flex_none()
                    .danger()
                    .label(t(cx, Text::EndSession))
                    .on_click(cx.listener(|this, _, _, cx| this.end_session(cx))),
            )
    }
}

/// A plain-text tooltip for an element that shows only an icon.
fn tooltip(text: &'static str) -> impl Fn(&mut Window, &mut App) -> gpui_kit::AnyView {
    move |window, cx| Tooltip::new(text).build(window, cx)
}

impl Render for ViewerHeader {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        // The header is cached, but a cached view renders again when its
        // bounds change, so a resize reaches this.
        let compact = window.viewport_size().width < COMPACT_TOOLBAR_BELOW;
        let quality_w = if compact {
            px(112.)
        } else {
            quality_width(window, cx)
        };
        // The window outlives its session until `SessionEnded` closes it.
        let name = self
            .model
            .read(cx)
            .session()
            .map(|s| s.peer().name.clone())
            .unwrap_or_default();
        v_flex()
            .w_full()
            .flex_none()
            .child(self.render_title_bar(&name, cx))
            .child(self.render_toolbar(&name, compact, quality_w, cx))
    }
}

impl Render for ViewerWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let model = self.model.read(cx);
        let (name, os) = model
            .session()
            .map(|s| (s.peer().name.clone(), s.peer().os.clone()))
            .unwrap_or_default();
        let unsupported = model.view_only() == Some(&ViewOnlyReason::Unsupported);
        let fallback_notice = model.view_only().is_none() && self.surface.read(cx).fallback_keys();
        let unsupported_alert = unsupported.then(|| {
            let (title, hint) = if os == "linux" {
                (
                    fill(t(cx, Text::ViewOnlyWaylandTitle), &[("name", &name)]),
                    t(cx, Text::ViewOnlyWaylandHint).to_owned(),
                )
            } else {
                (
                    t(cx, Text::ViewOnly).to_owned(),
                    fill(t(cx, Text::ViewOnlyNoInput), &[("name", &name)]),
                )
            };
            notice(
                "view-only-alert",
                NoticeKind::Info,
                title,
                Some(hint.into()),
                cx,
            )
        });
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                self.header.clone().cached(
                    StyleRefinement::default()
                        .w_full()
                        .h(header_height())
                        .flex_none(),
                ),
            )
            .children(
                unsupported_alert.map(|alert| Self::notice_band("view-only-unsupported", alert)),
            )
            .when(fallback_notice, |this| {
                this.child(Self::notice_band(
                    "us-layout",
                    notice(
                        "us-layout-alert",
                        NoticeKind::Info,
                        t(cx, Text::UsKeyboardLayout),
                        None,
                        cx,
                    ),
                ))
            })
            .child(div().flex_1().min_h_0().child(self.surface.clone()))
    }
}

//! The session notifier (Figma `13:469` remote control with the Windows
//! note, `13:498` file transfer): the small always-on-top window the
//! controlled side sees, and the target of a file session.

use std::time::Duration;

use controlify_net::msg::Mode;
use controlify_platform::permissions::Limitation;
use gpui_kit::assets::IconName;
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    Context, Entity, Pixels, Subscription, Task, TestSupportExt as _, Window, div, px, size,
};

use crate::runtime::RuntimeCommand;
use crate::text::{Text, t};
use crate::ui::model::AppModel;
use crate::ui::theme::MONO_FONT;
use crate::ui::widgets::icon_tile::icon_tile;
use crate::ui::widgets::notice::{NoticeKind, notice};
use crate::ui::widgets::status_dot::status_dot;

/// The height the window opens at for `mode`: Figma's file layout, plus the
/// View-only row, the platform note and the screen notice when shown, each
/// allowing wrapped lines. The window then fits itself to its content on the
/// first frame (`NotifierWindow::fit`), and again when a notice appears.
pub fn notifier_height(mode: &Mode, model: &AppModel) -> Pixels {
    let caps = model.capabilities();
    let mut height = 148.;
    if *mode == Mode::RemoteControl {
        if caps.input {
            height += 76.;
        }
        if caps.note.is_some() {
            height += 80.;
        }
        if model.screen_not_shared() {
            height += 120.;
        }
    }
    px(height)
}

pub struct NotifierWindow {
    model: Entity<AppModel>,
    mode: Mode,
    /// The state this side asked for; only this window changes it.
    view_only: bool,
    /// Redraws the session timer once a second.
    _tick: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl NotifierWindow {
    pub fn new(
        model: Entity<AppModel>,
        mode: Mode,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let tick = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        let subscriptions = vec![cx.observe(&model, |_, _, cx| cx.notify())];
        NotifierWindow {
            model,
            mode,
            view_only: false,
            _tick: tick,
            _subscriptions: subscriptions,
        }
    }

    /// Resizes the window to the content's natural height, measured in
    /// prepaint, so wrapped text (Turkish, a long note) never clips End
    /// session. Width and text wrapping are fixed, so this settles at once.
    fn fit(content_height: Pixels, window: &mut Window, cx: &mut gpui_kit::App) {
        let viewport = window.viewport_size();
        if (viewport.height - content_height).abs() > px(0.5) {
            window.defer(cx, move |window, _| {
                window.resize(size(viewport.width, content_height))
            });
        }
    }

    fn set_view_only(&mut self, on: bool, cx: &mut Context<Self>) {
        self.view_only = on;
        self.model.read(cx).send(RuntimeCommand::SetViewOnly(on));
        cx.notify();
    }
}

impl Render for NotifierWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let model = self.model.read(cx);
        let theme = cx.theme();
        // The window outlives its session until `SessionEnded` closes it.
        let name = model
            .session()
            .map(|s| s.peer().name.clone())
            .unwrap_or_default();
        let clock = model.session_clock(cx).unwrap_or_default();
        let caps = model.capabilities();
        let remote = self.mode == Mode::RemoteControl;
        let (title, line) = if remote {
            (Text::RemoteControl, Text::IsControlling)
        } else {
            (Text::FileTransfer, Text::IsExchangingFiles)
        };
        let note = caps.note.filter(|_| remote).map(|note| {
            let (kind, text) = match note {
                Limitation::WindowsElevatedWindows => {
                    (NoticeKind::Warning, Text::ElevatedWindowsNote)
                }
                Limitation::WaylandViewOnly => (NoticeKind::Info, Text::WaylandViewOnlyNote),
            };
            div()
                .id("limitation")
                .test_support()
                .flex_none()
                .child(notice("limitation-alert", kind, t(cx, text), None, cx))
        });
        // The viewer only hears that no frame comes; this side knows why.
        let screen = (remote && model.screen_not_shared()).then(|| {
            let hint = if cfg!(target_os = "macos") {
                Text::ScreenRecordingNeeded
            } else {
                Text::CaptureFailedHint
            };
            div()
                .id("screen-not-shared")
                .test_support()
                .flex_none()
                .child(notice(
                    "screen-not-shared-alert",
                    NoticeKind::Error,
                    t(cx, Text::ScreenNotShared),
                    Some(t(cx, hint).into()),
                    cx,
                ))
        });
        // Figma type: 12/16 small text, 14/20 for the peer name.
        let content = v_flex()
            .flex_none()
            .w_full()
            .p_4()
            .gap_3()
            .line_height(px(16.))
            .on_prepaint(|bounds, window, cx| Self::fit(bounds.size.height, window, cx))
            .child(
                h_flex()
                    .flex_none()
                    .gap_2()
                    .child(status_dot(theme.success))
                    .child(div().text_xs().font_medium().child(t(cx, title)))
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("timer")
                            .test_support()
                            .aria_label(clock.clone())
                            .text_xs()
                            .font_family(MONO_FONT)
                            .text_color(theme.muted_foreground)
                            .child(clock),
                    ),
            )
            .child(
                h_flex()
                    .flex_none()
                    .gap_3()
                    .child(
                        icon_tile(IconName::Laptop, px(32.), theme.radius)
                            .bg(theme.muted)
                            .text_color(theme.muted_foreground),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_sm()
                                    .line_height(px(20.))
                                    .font_medium()
                                    .truncate()
                                    .child(name),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .truncate()
                                    .child(t(cx, line)),
                            ),
                    ),
            )
            .children(screen)
            .children(note)
            // A target that cannot inject is view-only already.
            .when(remote && caps.input, |this| {
                this.child(
                    h_flex()
                        .flex_none()
                        .gap_3()
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_0p5()
                                .text_xs()
                                .child(div().font_medium().child(t(cx, Text::ViewOnly)))
                                .child(
                                    div()
                                        .text_color(theme.muted_foreground)
                                        .child(t(cx, Text::StopInputHint)),
                                ),
                        )
                        .child(
                            Switch::new("view-only")
                                .checked(self.view_only)
                                .accessibility_label(t(cx, Text::ViewOnly))
                                .on_change(cx.listener(|this, on: &bool, _, cx| {
                                    this.set_view_only(*on, cx)
                                })),
                        ),
                )
            })
            .child(
                Button::new("end-session")
                    .danger()
                    .w_full()
                    .flex_none()
                    .label(t(cx, Text::EndSession))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.model.update(cx, |m, cx| m.end_session(cx))
                    })),
            );
        div()
            .size_full()
            .bg(theme.popover)
            .text_color(theme.foreground)
            .child(content)
    }
}

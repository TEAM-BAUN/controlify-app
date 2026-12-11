//! The request dialogs over the main window: incoming request (Figma
//! `8:292`), waiting for an answer (`12:295`) and the request results
//! (`12:317` declined, `12:333` busy, `12:352` unreachable). Connecting and
//! the code check after an accept have no Figma frame and reuse the waiting
//! layout.
//!
//! `MainWindow` opens one when [`AppModel::overlay`] changes and closes it
//! when the overlay changes again. Every button and key only sends an intent
//! to the model; no dialog closes itself, so a dialog never outlives the
//! overlay it shows.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use controlify_net::msg::Mode;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{Dialog, DialogId};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Div, Entity, Hsla, SharedString, TestSupportExt as _, Window, div, px,
};

use crate::runtime::{Failure, Requester};
use crate::text::{Text, fill, t};
use crate::ui::main_window::{display_id, os_name};
use crate::ui::model::{AppModel, Overlay};
use crate::ui::theme::MONO_FONT;
use crate::ui::widgets::icon_tile::icon_tile;
use crate::ui::widgets::sas_code::SasCode;

/// Figma `derived/danger_tint` and `derived/warning_tint`.
const RESULT_TINT: f32 = 0.14;

/// How long Allow stays disabled after the incoming dialog opens, so a click
/// aimed at a dialog that just closed cannot land on a new request's Allow.
pub const ALLOW_ARM_DELAY: Duration = Duration::from_secs(1);

/// Opens the incoming-request dialog for the overlay on screen; `None` when
/// the overlay is not `Incoming`.
///
/// Esc declines; clicks outside do nothing. Enter never activates a button
/// (`on_ok` takes it and does nothing); Space activates only a focused
/// button. Focus starts on the dialog body, so neither button is focused
/// until the user tabs to it (Decline first). Allow is disabled, and out of
/// the tab order, for [`ALLOW_ARM_DELAY`]; Decline and Esc work at once.
pub fn open_incoming(
    window: &mut Window,
    cx: &mut App,
    model: &Entity<AppModel>,
) -> Option<DialogId> {
    let Overlay::Incoming {
        request,
        from,
        mode,
        sas,
    } = model.read(cx).overlay().clone()
    else {
        return None;
    };
    let body_focus = cx.focus_handle();
    let focus_pending = Cell::new(true);
    let armed = Rc::new(Cell::new(false));
    let timer_armed = armed.clone();
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        cx.background_executor().timer(ALLOW_ARM_DELAY).await;
        timer_armed.set(true);
        // Root rebuilds the dialog only when the window draws again.
        let _ = handle.update(cx, |_, window, _| window.refresh());
    })
    .detach();
    let model = model.clone();
    Some(window.open_dialog(cx, move |dialog, window, cx| {
        if focus_pending.replace(false) {
            // Keeps the dialog's initial focus off its first button.
            body_focus.focus(window, cx);
        }
        let name = from.name.as_str();
        let (title, hint) = match mode {
            Mode::RemoteControl => (Text::AllowControl, Text::AllowControlHint),
            Mode::FileTransfer => (Text::AllowFiles, Text::AllowFilesHint),
        };
        let theme = cx.theme();
        let on_cancel = model.clone();
        let on_decline = model.clone();
        let on_allow = model.clone();
        let allow_armed = armed.clone();
        shell(dialog, cx)
            .on_cancel(move |_, _, cx| {
                answer_for(&on_cancel, request, false, cx);
                false
            })
            .child(
                v_flex()
                    .id("incoming-body")
                    .track_focus(&body_focus)
                    .gap_4()
                    .child(dialog_title(fill(t(cx, title), &[("name", name)])))
                    .child(requester(&from, cx))
                    .child(
                        div()
                            .text_sm()
                            .line_height(px(20.))
                            .text_color(theme.muted_foreground)
                            .child(t(cx, hint)),
                    )
                    .child(verification(
                        &sas,
                        fill(t(cx, Text::VerificationCodeHint), &[("name", name)]),
                        cx,
                    )),
            )
            .footer(
                v_flex()
                    .gap_4()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(esc_hint(Text::EscDeclines, cx))
                            .child(div().flex_1())
                            .child(
                                Button::new("decline")
                                    .secondary()
                                    .label(t(cx, Text::Decline))
                                    .on_click(move |_, _, cx| {
                                        answer_for(&on_decline, request, false, cx)
                                    }),
                            )
                            // Secondary like Decline (Figma): Allow is never
                            // the dialog's default action.
                            .child(
                                Button::new("allow")
                                    .secondary()
                                    .label(t(cx, Text::Allow))
                                    .disabled(!armed.get())
                                    .on_click(move |_, _, cx| {
                                        if allow_armed.get() {
                                            answer_for(&on_allow, request, true, cx);
                                        }
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .line_height(px(16.))
                            .text_color(theme.muted_foreground)
                            .child(t(cx, Text::DeclineHint)),
                    ),
            )
    }))
}

/// Opens the waiting-for-an-answer dialog; `None` when the overlay is not
/// `Waiting`. Esc and Cancel cancel the request.
pub fn open_waiting(
    window: &mut Window,
    cx: &mut App,
    model: &Entity<AppModel>,
) -> Option<DialogId> {
    let Overlay::Waiting { name, mode, sas } = model.read(cx).overlay().clone() else {
        return None;
    };
    let model = model.clone();
    Some(window.open_dialog(cx, move |dialog, _, cx| {
        let theme = cx.theme();
        let hint = match mode {
            Mode::RemoteControl => Text::WaitingControlHint,
            Mode::FileTransfer => Text::WaitingFilesHint,
        };
        let on_cancel = model.clone();
        let on_click = model.clone();
        shell(dialog, cx)
            .on_cancel(move |_, _, cx| {
                on_cancel.update(cx, |m, cx| m.cancel_outgoing(cx));
                false
            })
            .child(
                v_flex()
                    .gap_4()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Spinner::new()
                                    .icon(IconName::LoaderCircle)
                                    .color(theme.muted_foreground),
                            )
                            .child(dialog_title(fill(
                                t(cx, Text::WaitingFor),
                                &[("name", &name)],
                            ))),
                    )
                    .child(
                        div()
                            .text_sm()
                            .line_height(px(20.))
                            .text_color(theme.muted_foreground)
                            .child(fill(t(cx, hint), &[("name", &name)])),
                    )
                    .child(verification(&sas, t(cx, Text::WaitingCodeHint), cx)),
            )
            .footer(
                h_flex()
                    .gap_2()
                    .child(esc_hint(Text::EscCancels, cx))
                    .child(div().flex_1())
                    .child(
                        Button::new("cancel")
                            .secondary()
                            .label(t(cx, Text::Cancel))
                            .on_click(move |_, _, cx| {
                                on_click.update(cx, |m, cx| m.cancel_outgoing(cx))
                            }),
                    ),
            )
    }))
}

/// Opens "Connecting to {name}…" while the request is being sent; `None`
/// when the overlay is not `Connecting`. Esc and Cancel cancel it.
pub fn open_connecting(
    window: &mut Window,
    cx: &mut App,
    model: &Entity<AppModel>,
) -> Option<DialogId> {
    let Overlay::Connecting { name } = model.read(cx).overlay().clone() else {
        return None;
    };
    let model = model.clone();
    Some(window.open_dialog(cx, move |dialog, _, cx| {
        let theme = cx.theme();
        let on_cancel = model.clone();
        let on_click = model.clone();
        shell(dialog, cx)
            .on_cancel(move |_, _, cx| {
                on_cancel.update(cx, |m, cx| m.cancel_outgoing(cx));
                false
            })
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Spinner::new()
                            .icon(IconName::LoaderCircle)
                            .color(theme.muted_foreground),
                    )
                    .child(dialog_title(fill(
                        t(cx, Text::ConnectingTo),
                        &[("name", &name)],
                    ))),
            )
            .footer(
                h_flex()
                    .gap_2()
                    .child(esc_hint(Text::EscCancels, cx))
                    .child(div().flex_1())
                    .child(
                        Button::new("cancel")
                            .secondary()
                            .label(t(cx, Text::Cancel))
                            .on_click(move |_, _, cx| {
                                on_click.update(cx, |m, cx| m.cancel_outgoing(cx))
                            }),
                    ),
            )
    }))
}

/// Opens the code check after the target accepted; `None` when the overlay
/// is not `Confirming`. Nothing reaches the target until "Codes match"; Esc
/// and Cancel close the session.
pub fn open_confirm(
    window: &mut Window,
    cx: &mut App,
    model: &Entity<AppModel>,
) -> Option<DialogId> {
    let Overlay::Confirming {
        request, name, sas, ..
    } = model.read(cx).overlay().clone()
    else {
        return None;
    };
    let model = model.clone();
    Some(window.open_dialog(cx, move |dialog, _, cx| {
        let on_cancel = model.clone();
        let on_reject = model.clone();
        let on_match = model.clone();
        shell(dialog, cx)
            .on_cancel(move |_, _, cx| {
                confirm_for(&on_cancel, request, false, cx);
                false
            })
            .child(
                v_flex()
                    .gap_4()
                    .child(dialog_title(t(cx, Text::CheckTheCode).to_owned()))
                    .child(verification(
                        &sas,
                        fill(t(cx, Text::SameCodeQuestion), &[("name", &name)]),
                        cx,
                    )),
            )
            .footer(
                h_flex()
                    .gap_2()
                    .child(esc_hint(Text::EscCancels, cx))
                    .child(div().flex_1())
                    .child(
                        Button::new("cancel")
                            .secondary()
                            .label(t(cx, Text::Cancel))
                            .on_click(move |_, _, cx| confirm_for(&on_reject, request, false, cx)),
                    )
                    .child(
                        Button::new("codes-match")
                            .primary()
                            .label(t(cx, Text::CodesMatch))
                            .on_click(move |_, _, cx| confirm_for(&on_match, request, true, cx)),
                    ),
            )
    }))
}

/// Opens the result of a failed request; `None` when the overlay is not
/// `Result`. Esc, OK and Cancel dismiss it; Try again dismisses it and sends
/// the request again.
///
/// No answer, connection lost and an incompatible version use the declined
/// layout with their own strings.
pub fn open_result(
    window: &mut Window,
    cx: &mut App,
    model: &Entity<AppModel>,
) -> Option<DialogId> {
    let Overlay::Result { name, failure } = model.read(cx).overlay().clone() else {
        return None;
    };
    let model = model.clone();
    Some(window.open_dialog(cx, move |dialog, _, cx| {
        let theme = cx.theme();
        let named = |text| fill(t(cx, text), &[("name", &name)]);
        let (icon, color, title, hint, retry) = match &failure {
            Failure::Declined => (
                IconName::CircleX,
                theme.danger,
                named(Text::Declined),
                t(cx, Text::DeclinedHint).to_owned(),
                false,
            ),
            Failure::NoAnswer => (
                IconName::CircleX,
                theme.danger,
                named(Text::NoAnswer),
                t(cx, Text::NoAnswerHint).to_owned(),
                false,
            ),
            Failure::Lost => (
                IconName::CircleX,
                theme.danger,
                named(Text::ConnectionLost),
                t(cx, Text::ConnectionLostHint).to_owned(),
                false,
            ),
            Failure::Incompatible => (
                IconName::CircleX,
                theme.danger,
                t(cx, Text::UpdateRequired).to_owned(),
                named(Text::PeerNeedsUpdate),
                false,
            ),
            Failure::Busy => (
                IconName::TriangleAlert,
                theme.warning,
                named(Text::PeerBusy),
                t(cx, Text::PeerBusyHint).to_owned(),
                true,
            ),
            Failure::Unreachable { addr } => (
                IconName::CircleX,
                theme.danger,
                fill(t(cx, Text::Unreachable), &[("address", addr)]),
                t(cx, Text::UnreachableHint).to_owned(),
                true,
            ),
        };
        let on_cancel = model.clone();
        shell(dialog, cx)
            .on_cancel(move |_, _, cx| {
                on_cancel.update(cx, |m, cx| m.dismiss_result(cx));
                false
            })
            .child(
                v_flex().gap_4().child(tinted_tile(icon, color, cx)).child(
                    v_flex().gap_1().child(dialog_title(title)).child(
                        div()
                            .text_sm()
                            .line_height(px(20.))
                            .text_color(theme.muted_foreground)
                            .child(hint),
                    ),
                ),
            )
            .footer(result_actions(&model, retry, cx))
    }))
}

/// The surface every request dialog shares (Figma: 440 px, padding and gap
/// from the spacing scale, popover color, radius xl). Enter does nothing:
/// keyboard users act with a focused button.
fn shell(dialog: Dialog, cx: &App) -> Dialog {
    let theme = cx.theme();
    dialog
        .w(px(440.))
        .centered()
        .close_button(false)
        .overlay_closable(false)
        .on_ok(|_, _, _| false)
        .p_6()
        .gap_4()
        .bg(theme.popover)
        .text_color(theme.popover_foreground)
        .rounded(theme.radius_tokens().xl)
}

/// Figma "Title" (18/24 semibold). Every text here sets Figma's line height
/// (body 14/20, small 12/16): GPUI's default is about 1.6× the font size. gpui-kit's `Dialog::title` is 16 px and
/// cannot sit below an icon tile or beside a spinner, so the title is text in
/// the body.
fn dialog_title(text: String) -> Div {
    div()
        .text_lg()
        .line_height(px(24.))
        .font_semibold()
        .child(text)
}

/// Name, OS, device ID and IP of the requesting computer.
fn requester(from: &Requester, cx: &App) -> Div {
    let theme = cx.theme();
    let mono = |text: String| div().font_family(MONO_FONT).child(text);
    h_flex()
        .gap_3()
        .p_3()
        .bg(theme.group_box)
        .border_1()
        .border_color(theme.border)
        .rounded(theme.radius_lg)
        // shortcut: requests carry no device kind, so every requester shows
        // a laptop (Figma); pick the icon once the protocol sends one.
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
                        .child(from.name.clone()),
                )
                .child(
                    h_flex()
                        .gap_1()
                        .text_xs()
                        .line_height(px(16.))
                        .text_color(theme.muted_foreground)
                        .child(os_name(&from.os, cx))
                        .child("·")
                        .child(mono(display_id(&from.id)))
                        .when_some(from.ip, |this, ip| {
                            this.child("·").child(mono(ip.to_string()))
                        }),
                ),
        )
}

/// "Verification code", the grouped code and the hint below it.
fn verification(code: &str, hint: impl Into<SharedString>, cx: &App) -> Div {
    let theme = cx.theme();
    let code = SasCode::new(code);
    let label = SharedString::from(code.text().to_owned());
    v_flex()
        .gap_2()
        .child(
            div()
                .text_xs()
                .line_height(px(16.))
                .font_medium()
                .text_color(theme.muted_foreground)
                .child(t(cx, Text::VerificationCode)),
        )
        .child(
            div()
                .id("code")
                .test_support()
                .aria_label(label)
                .child(code),
        )
        .child(
            div()
                .text_xs()
                .line_height(px(16.))
                .text_color(theme.muted_foreground)
                .child(hint.into()),
        )
}

/// `[Esc] declines` / `[Esc] cancels`.
fn esc_hint(action: Text, cx: &App) -> Div {
    let theme = cx.theme();
    h_flex()
        .gap_1()
        .child(
            Kbd::label(t(cx, Text::KeyEsc))
                .h_5()
                .px_1()
                .bg(theme.muted)
                .border_1()
                .border_color(theme.input)
                .rounded(theme.radius_tokens().sm)
                .font_family(MONO_FONT),
        )
        .child(
            div()
                .text_xs()
                .line_height(px(16.))
                .text_color(theme.muted_foreground)
                .child(t(cx, action)),
        )
}

fn tinted_tile(icon: IconName, color: Hsla, cx: &App) -> Div {
    icon_tile(icon, px(32.), cx.theme().radius)
        .bg(color.opacity(RESULT_TINT))
        .text_color(color)
}

/// OK alone, or Cancel and Try again when sending again can help.
fn result_actions(model: &Entity<AppModel>, retry: bool, cx: &App) -> AnyElement {
    let dismiss = model.clone();
    let row = h_flex().gap_2().child(div().flex_1());
    if !retry {
        return row
            .child(
                Button::new("ok")
                    .primary()
                    .label(t(cx, Text::Ok))
                    .on_click(move |_, _, cx| dismiss.update(cx, |m, cx| m.dismiss_result(cx))),
            )
            .into_any_element();
    }
    let again = model.clone();
    row.child(
        Button::new("cancel")
            .secondary()
            .label(t(cx, Text::Cancel))
            .on_click(move |_, _, cx| dismiss.update(cx, |m, cx| m.dismiss_result(cx))),
    )
    .child(
        Button::new("try-again")
            .primary()
            .label(t(cx, Text::TryAgain))
            .on_click(move |_, _, cx| {
                again.update(cx, |m, cx| {
                    m.dismiss_result(cx);
                    m.connect(cx);
                })
            }),
    )
    .into_any_element()
}

/// Answers `request` only while it is still the one on screen, so a click
/// on a dialog that is leaving never answers the request that replaced it.
pub fn answer_for(model: &Entity<AppModel>, request: u64, accept: bool, cx: &mut App) {
    model.update(cx, |m, cx| {
        if matches!(m.overlay(), Overlay::Incoming { request: r, .. } if *r == request) {
            m.answer(accept, cx);
        }
    });
}

/// Confirms or rejects the code check `request` only while it is still the
/// one on screen.
pub fn confirm_for(model: &Entity<AppModel>, request: u64, accept: bool, cx: &mut App) {
    model.update(cx, |m, cx| {
        if matches!(m.overlay(), Overlay::Confirming { request: r, .. } if *r == request) {
            m.confirm_code(accept, cx);
        }
    });
}

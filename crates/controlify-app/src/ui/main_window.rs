//! The main window (Figma `19:653` not receiving, `7:2` receiving, `7:163`
//! receiving with no devices). Reads [`AppModel`] and sends intents to it;
//! owns only the address input and the device list state.

use std::time::Duration;

use controlify_net::msg::Mode;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::dialog::DialogId;
use gpui_kit::component::input::{self, Input, InputEvent, InputState};
use gpui_kit::component::list::{List, ListDelegate, ListEvent, ListItem, ListState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme, Disableable as _, Icon, IndexPath, Sizable as _, StyledExt as _, TitleBar,
    WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Entity, Hsla, SharedString, Subscription, Task,
    TestSupportExt as _, WeakEntity, Window, div, px,
};

use crate::address::parse_address;
use crate::config::clean_device_name;
use crate::runtime::PeerView;
use crate::text::{I18n, Lang, Text, fill, t};
use crate::ui::WindowManager;
use crate::ui::model::{AppModel, EndNotice, Overlay, WindowIntent};
use crate::ui::request_dialogs::{
    open_confirm, open_connecting, open_incoming, open_result, open_waiting,
};
use crate::ui::theme::{MONO_FONT, dim_disabled_primary};
use crate::ui::widgets::icon_tile::icon_tile;
use crate::ui::widgets::notice::{NoticeKind, notice};
use crate::ui::widgets::status_dot::status_dot;
use crate::update::release_page;

/// Keys the update notice, so a later one replaces it.
struct UpdateNotice;

/// Figma `derived/success_tint` and `derived/warning_tint`.
const STATUS_TINT: f32 = 0.14;
/// Figma `derived/info_tint` (#2d3c59 over the group box).
const INFO_TINT: f32 = 0.25;

pub struct MainWindow {
    model: Entity<AppModel>,
    address: Entity<InputState>,
    devices: Entity<ListState<DeviceList>>,
    /// The overlay the open request dialog shows, and that dialog.
    shown: Overlay,
    dialog: Option<DialogId>,
    /// The language the address placeholder was set in.
    lang: Lang,
    /// Redraws the receiving countdown once a second.
    _tick: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl MainWindow {
    pub fn new(model: Entity<AppModel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let address =
            cx.new(|cx| InputState::new(window, cx).placeholder(t(cx, Text::AddressPlaceholder)));
        let devices = cx.new(|cx| {
            ListState::new(
                DeviceList {
                    model: model.downgrade(),
                    peers: Vec::new(),
                    selected: None,
                },
                window,
                cx,
            )
        });
        let subscriptions = vec![
            cx.subscribe_in(&address, window, |this, state, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let text = state.read(cx).value().to_string();
                    this.model.update(cx, |m, cx| m.set_address(text, cx));
                }
            }),
            // A click on a row the model refused (busy, incompatible) moved
            // the list's own selection; put it back.
            cx.subscribe_in(&devices, window, |this, _, _: &ListEvent, window, cx| {
                this.sync(window, cx)
            }),
            cx.observe_in(&model, window, |this, _, window, cx| {
                this.sync(window, cx);
                this.sync_overlay(window, cx);
                this.sync_update(window, cx);
                this.sync_end_notice(window, cx);
                cx.notify();
            }),
        ];
        // Closing the main window quits on every OS; the runtime bridge sends
        // `Shutdown` when the app quits.
        let quit = model.downgrade();
        window.on_window_should_close(cx, move |_, cx| {
            let _ = quit.update(cx, |m, cx| m.quit(cx));
            true
        });
        let tick = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let alive = this.update(cx, |this, cx| {
                    if this.model.read(cx).receiving() {
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        });
        WindowManager::set_main(window.window_handle(), cx);
        let mut this = MainWindow {
            model,
            address,
            devices,
            shown: Overlay::None,
            dialog: None,
            lang: cx.global::<I18n>().0,
            _tick: tick,
            _subscriptions: subscriptions,
        };
        this.sync(window, cx);
        // The window's Root, which hosts dialogs, does not exist yet.
        cx.defer_in(window, |this, window, cx| {
            this.sync_overlay(window, cx);
            this.sync_update(window, cx);
        });
        this
    }

    /// Shows the dialog for the model's overlay. A changed overlay (answered,
    /// cancelled, or replaced by another request) closes the old dialog
    /// first, so no dialog stays bound to a request that is gone.
    fn sync_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let overlay = self.model.read(cx).overlay();
        if *overlay == self.shown {
            return;
        }
        self.shown = overlay.clone();
        if let Some(id) = self.dialog.take() {
            window.close_dialog_by_id(id, cx);
        }
        self.dialog = match self.shown {
            Overlay::None => None,
            Overlay::Incoming { .. } => open_incoming(window, cx, &self.model),
            Overlay::Connecting { .. } => open_connecting(window, cx, &self.model),
            Overlay::Waiting { .. } => open_waiting(window, cx, &self.model),
            Overlay::Confirming { .. } => open_confirm(window, cx, &self.model),
            Overlay::Result { .. } => open_result(window, cx, &self.model),
        };
    }

    /// Announces a newer release found by the update check (this run or an
    /// earlier one), once per version.
    fn sync_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(version) = self.model.update(cx, |m, _| m.take_update_notice()) else {
            return;
        };
        let title = fill(t(cx, Text::VersionAvailable), &[("version", &version)]);
        window.push_notification(
            Notification::info(title)
                .id::<UpdateNotice>()
                .action(|_, _, cx| {
                    Button::new("view-release")
                        .primary()
                        .small()
                        .label(t(cx, Text::ViewRelease))
                        .on_click(|_, _, cx| cx.open_url(&release_page()))
                }),
            cx,
        );
    }

    /// Says that the other side ended the session, and where the files it
    /// sent were saved, since the session windows close without a word.
    fn sync_end_notice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(notice) = self.model.update(cx, |m, _| m.take_end_notice()) else {
            return;
        };
        let title = fill(t(cx, Text::PeerEndedSession), &[("name", notice.name())]);
        let downloads = self.model.read(cx).downloads().display().to_string();
        let saved = match notice.saved() {
            0 => None,
            1 => Some(fill(t(cx, Text::OneFileSavedTo), &[("path", &downloads)])),
            n => Some(fill(
                t(cx, Text::FilesSavedTo),
                &[("n", &n.to_string()), ("path", &downloads)],
            )),
        };
        let notification = match saved {
            Some(message) => Notification::info(message).title(title),
            None => Notification::info(title),
        };
        window.push_notification(notification.id::<EndNotice>(), cx);
    }

    /// Copies the model's peers, selection and typed address into the list
    /// and the input.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The placeholder is kept in the input's state.
        let lang = cx.global::<I18n>().0;
        if lang != self.lang {
            self.lang = lang;
            let placeholder = t(cx, Text::AddressPlaceholder);
            self.address.update(cx, |input, cx| {
                input.set_placeholder(placeholder, window, cx)
            });
        }
        let model = self.model.read(cx);
        let peers = model.peers().to_vec();
        let selected = model.selected().map(str::to_owned);
        let typed = model.address_input().to_owned();
        let row = selected
            .as_ref()
            .and_then(|id| peers.iter().position(|p| &p.id == id))
            .map(IndexPath::new);
        self.devices.update(cx, |state, cx| {
            let list = state.delegate_mut();
            list.peers = peers;
            list.selected = selected;
            state.set_selected_index(row, window, cx);
            cx.notify();
        });
        // Selecting a device clears the typed address.
        if self.address.read(cx).value() != typed {
            self.address
                .update(cx, |input, cx| input.set_value(typed, window, cx));
        }
    }

    fn render_title_bar(&self, cx: &App) -> impl IntoElement {
        let model = self.model.clone();
        TitleBar::new()
            .child(
                div()
                    .flex_1()
                    .flex()
                    .justify_center()
                    .text_xs()
                    .font_medium()
                    .text_color(cx.theme().muted_foreground)
                    // The product name is not translated.
                    .child("Controlify"),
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

    fn render_this_device(&self, cx: &App) -> impl IntoElement {
        let model = self.model.read(cx);
        let theme = cx.theme();
        let name = clean_device_name(&model.config().device_name)
            .unwrap_or_else(|| "Controlify".to_owned());
        let id = model.device_id().map(display_id);
        let addr = model
            .addr()
            .filter(|_| model.receiving())
            .map(|a| a.to_string());
        v_flex()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(t(cx, Text::ThisDevice)),
            )
            .child(div().text_lg().font_semibold().child(name))
            .child(
                h_flex()
                    .gap_1()
                    .when_some(id, |this, id| {
                        this.child(mono_tag(id.clone(), cx)).child(
                            Clipboard::new("copy-id")
                                .value(id)
                                .tooltip(t(cx, Text::CopyId))
                                .accessibility_label(t(cx, Text::CopyId)),
                        )
                    })
                    .when_some(addr, |this, addr| {
                        this.child(div().w(px(1.)).h_4().mx_0p5().bg(theme.border))
                            .child(mono_tag(addr.clone(), cx))
                            .child(
                                Clipboard::new("copy-address")
                                    .value(addr)
                                    .tooltip(t(cx, Text::CopyAddress))
                                    .accessibility_label(t(cx, Text::CopyAddress)),
                            )
                    }),
            )
    }

    fn render_receive(&self, cx: &App) -> impl IntoElement {
        let model = self.model.read(cx);
        let theme = cx.theme();
        let receiving = model.receiving();
        // A session keeps receiving on past the window: no countdown then.
        let countdown = model
            .receiving_left()
            .filter(|left| !left.is_zero() && model.session().is_none());
        let tag = match countdown {
            Some(left) => {
                let secs = left.as_secs();
                let time = format!("{}:{:02}", secs / 60, secs % 60);
                tint_tag(theme.info, INFO_TINT)
                    .child(Icon::new(IconName::Timer).xsmall())
                    .child(
                        div()
                            .id("receive-countdown")
                            .test_support()
                            .child(fill(t(cx, Text::VisibleFor), &[("time", &time)])),
                    )
            }
            None if receiving => tint_tag(theme.info, INFO_TINT).child(
                div()
                    .id("receive-on")
                    .test_support()
                    .child(t(cx, Text::ReceiveOn)),
            ),
            None => chip(theme.muted, theme.muted_foreground).child(t(cx, Text::ReceiveOff)),
        };
        let hint = if receiving {
            Text::ReceiveOnHint
        } else {
            Text::ReceiveOffHint
        };
        let handle = self.model.clone();
        h_flex()
            .gap_3()
            .px_4()
            .py_3()
            .bg(theme.group_box)
            .border_1()
            .border_color(theme.border)
            .rounded(theme.radius_lg)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .font_medium()
                                    .child(t(cx, Text::ReceiveRequests)),
                            )
                            .child(tag),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(t(cx, hint)),
                    ),
            )
            .child(
                Switch::new("receive")
                    .checked(receiving)
                    .disabled(model.is_offline())
                    .accessibility_label(t(cx, Text::ReceiveRequests))
                    .on_change(move |on, _, cx| {
                        handle.update(cx, |m, cx| m.set_receiving(*on, cx));
                    }),
            )
    }

    fn render_nearby(&self, cx: &App) -> impl IntoElement {
        let model = self.model.read(cx);
        let theme = cx.theme();
        let count = model.peers().len();
        v_flex()
            .flex_1()
            .min_h_0()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(t(cx, Text::NearbyDevices)),
                    )
                    .when(count > 0, |this| {
                        this.child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(count.to_string()),
                        )
                    })
                    .child(div().flex_1())
                    .when(!model.is_offline(), |this| {
                        this.child(
                            h_flex()
                                .gap_1()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(
                                    Spinner::new()
                                        .icon(IconName::LoaderCircle)
                                        .color(theme.muted_foreground),
                                )
                                .child(t(cx, Text::Scanning)),
                        )
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .p_1()
                    .bg(theme.group_box)
                    .border_1()
                    .border_color(theme.border)
                    .rounded(theme.radius_lg)
                    .child(List::new(&self.devices)),
            )
    }

    fn render_address(&self, cx: &App) -> impl IntoElement {
        let model = self.model.read(cx);
        let theme = cx.theme();
        let typed = model.address_input();
        let invalid = !typed.is_empty() && parse_address(typed).is_err();
        let (id, color, text) = if invalid {
            ("address-error", theme.danger, Text::InvalidAddress)
        } else {
            (
                "address-hint",
                theme.muted_foreground,
                Text::ConnectByAddressHint,
            )
        };
        v_flex()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .font_medium()
                    .child(t(cx, Text::ConnectByAddress)),
            )
            .child(
                Input::new(&self.address)
                    .id("address")
                    .prefix(Icon::new(IconName::Globe).text_color(theme.muted_foreground))
                    // gpui-component's own menu labels have no Turkish locale.
                    .context_menu(|menu, _, cx| {
                        menu.menu(t(cx, Text::Cut), Box::new(input::Cut))
                            .menu(t(cx, Text::Copy), Box::new(input::Copy))
                            .menu(t(cx, Text::Paste), Box::new(input::Paste))
                            .separator()
                            .menu(t(cx, Text::SelectAll), Box::new(input::SelectAll))
                    }),
            )
            .child(
                div()
                    .id(id)
                    .test_support()
                    .text_xs()
                    .text_color(color)
                    .child(t(cx, text)),
            )
    }

    fn render_footer(&self, cx: &App) -> impl IntoElement {
        let model = self.model.read(cx);
        let theme = cx.theme();
        let mode_index = match model.mode() {
            Mode::RemoteControl => 0,
            Mode::FileTransfer => 1,
        };
        let on_mode = self.model.clone();
        let on_connect = self.model.clone();
        h_flex()
            .gap_3()
            .px_6()
            .py_3()
            .bg(theme.title_bar)
            .border_t_1()
            .border_color(theme.border)
            .child(
                TabBar::new("mode")
                    .segmented()
                    .selected_index(mode_index)
                    .on_click(move |ix, _, cx| {
                        let mode = if *ix == 0 {
                            Mode::RemoteControl
                        } else {
                            Mode::FileTransfer
                        };
                        on_mode.update(cx, |m, cx| m.set_mode(mode, cx));
                    })
                    .child(mode_tab(
                        IconName::MousePointer2,
                        t(cx, Text::RemoteControl),
                    ))
                    .child(mode_tab(IconName::Folder, t(cx, Text::FileTransfer))),
            )
            .child(div().flex_1())
            .child(self.render_target(cx))
            .child(
                Button::new("connect")
                    .primary()
                    .label(t(cx, Text::Connect))
                    .disabled(!model.can_connect())
                    .when(!model.can_connect(), |b| dim_disabled_primary(b, cx))
                    .on_click(move |_, _, cx| on_connect.update(cx, |m, cx| m.connect(cx))),
            )
    }

    /// The selected device, the typed address, or "No device selected".
    fn render_target(&self, cx: &App) -> AnyElement {
        let model = self.model.read(cx);
        let theme = cx.theme();
        let peer = model
            .selected()
            .and_then(|id| model.peers().iter().find(|p| p.id == id));
        let typed = model.address_input();
        let (name, detail): (SharedString, Option<SharedString>) = match peer {
            Some(peer) => (peer.name.clone().into(), Some(display_id(&peer.id).into())),
            None if parse_address(typed).is_ok() => {
                return div()
                    .text_xs()
                    .font_family(MONO_FONT)
                    .child(typed.to_owned())
                    .into_any_element();
            }
            None => {
                return div()
                    .text_xs()
                    .font_medium()
                    .text_color(theme.muted_foreground)
                    .child(t(cx, Text::NoDeviceSelected))
                    .into_any_element();
            }
        };
        v_flex()
            .items_end()
            .text_xs()
            .child(div().font_medium().child(name))
            .children(detail.map(|id| {
                div()
                    .font_family(MONO_FONT)
                    .text_color(theme.muted_foreground)
                    .child(id)
            }))
            .into_any_element()
    }
}

impl Render for MainWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let offline = self.model.read(cx).is_offline();
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.render_title_bar(cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .p_6()
                    .gap_6()
                    .when(offline, |this| {
                        this.child(div().id("offline").test_support().child(notice(
                            "offline-alert",
                            NoticeKind::Error,
                            t(cx, Text::OfflineTitle),
                            Some(t(cx, Text::OfflineHint).into()),
                            cx,
                        )))
                    })
                    .child(self.render_this_device(cx))
                    .child(self.render_receive(cx))
                    .child(self.render_nearby(cx))
                    .child(self.render_address(cx)),
            )
            .child(self.render_footer(cx))
    }
}

/// The device list's rows; mirrors the model through [`MainWindow::sync`].
struct DeviceList {
    model: WeakEntity<AppModel>,
    peers: Vec<PeerView>,
    selected: Option<String>,
}

impl ListDelegate for DeviceList {
    type Item = ListItem;

    fn items_count(&self, _: usize, _: &App) -> usize {
        self.peers.len()
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        let peer = self.peers.get(ix.row)?;
        let selected = self.selected.as_deref() == Some(peer.id.as_str());
        Some(device_row(peer, selected, cx))
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        v_flex()
            .id("no-devices")
            .test_support()
            .size_full()
            .items_center()
            .justify_center()
            .gap_3()
            .p_8()
            .child(
                icon_tile(IconName::WifiOff, px(40.), theme.radius_lg)
                    .bg(theme.muted)
                    .text_color(theme.muted_foreground),
            )
            .child(
                v_flex()
                    .items_center()
                    .gap_1()
                    .max_w(px(340.))
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(t(cx, Text::NoDevices)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_center()
                            .text_color(theme.muted_foreground)
                            .child(t(cx, Text::NoDevicesHint)),
                    ),
            )
    }

    /// Clicks and arrow keys land here; busy and incompatible devices are
    /// not selected.
    fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) {
        let Some(peer) = ix.and_then(|ix| self.peers.get(ix.row)) else {
            return;
        };
        if !selectable(peer) || self.selected.as_ref() == Some(&peer.id) {
            return;
        }
        let id = peer.id.clone();
        let _ = self.model.update(cx, |m, cx| m.select_peer(id, cx));
    }
}

/// A mode segment with icon and label (Figma `6:112`). `Tab::icon` makes an
/// icon-only tab and `Tab::prefix` sits outside the segment's fill, so both
/// go in as one child; the label stays the tab's accessible name.
fn mode_tab(icon: IconName, label: &'static str) -> Tab {
    Tab::new().aria_label(label).child(
        h_flex()
            .gap_2()
            .child(Icon::new(icon).size_4())
            .child(label),
    )
}

fn selectable(peer: &PeerView) -> bool {
    peer.compatible && !peer.busy
}

fn device_row(peer: &PeerView, selected: bool, cx: &App) -> ListItem {
    let theme = cx.theme();
    let status = if !peer.compatible {
        chip(theme.muted, theme.muted_foreground)
            .child(status_dot(theme.muted_foreground))
            .child(t(cx, Text::UpdateRequired))
    } else if peer.busy {
        tint_tag(theme.warning, STATUS_TINT)
            .child(status_dot(theme.warning))
            .child(t(cx, Text::Busy))
    } else {
        tint_tag(theme.success, STATUS_TINT)
            .child(status_dot(theme.success))
            .child(t(cx, Text::Available))
    };
    let selected = selected && selectable(peer);
    ListItem::new(ElementId::Name(format!("device-{}", peer.id).into()))
        .disabled(!selectable(peer))
        .accessibility_label(peer.name.clone())
        .h(px(52.))
        .px_3()
        .py_2()
        .rounded(theme.radius / 2.)
        .when(selected, |this| {
            this.border_1().border_color(theme.list_active_border)
        })
        .child(
            h_flex()
                .w_full()
                .gap_3()
                // shortcut: peers do not report a device kind, so every row
                // shows a monitor; add a laptop icon once discovery sends one.
                .child(
                    icon_tile(IconName::Monitor, px(32.), theme.radius)
                        .bg(if selected {
                            theme.secondary_hover
                        } else {
                            theme.muted
                        })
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
                                .font_medium()
                                .truncate()
                                .child(peer.name.clone()),
                        )
                        .child(
                            h_flex()
                                .gap_1()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(os_name(&peer.os, cx))
                                .child("·")
                                .child(div().font_family(MONO_FONT).child(display_id(&peer.id))),
                        ),
                )
                .child(status),
        )
}

/// A status or value chip (Figma "Tag"): 20 px tall, fully rounded.
pub(crate) fn chip(bg: Hsla, fg: Hsla) -> Tag {
    Tag::custom(bg, fg, bg)
        .rounded_full()
        .h_5()
        .px_2()
        .py_0()
        .gap_1()
}

fn tint_tag(color: Hsla, alpha: f32) -> Tag {
    chip(color.opacity(alpha), color)
}

fn mono_tag(text: String, cx: &App) -> Tag {
    chip(cx.theme().muted, cx.theme().foreground).child(div().font_family(MONO_FONT).child(text))
}

pub(crate) fn os_name(os: &str, cx: &App) -> &'static str {
    // Product names are not translated.
    match os {
        "macos" => "macOS",
        "windows" => "Windows",
        "linux" => "Linux",
        _ => t(cx, Text::OsOther),
    }
}

/// `R3MZ8KPT` → `R3MZ-8KPT`; anything else unchanged.
pub fn display_id(id: &str) -> String {
    match (id.len(), id.get(..4), id.get(4..)) {
        (8, Some(head), Some(tail)) => format!("{head}-{tail}"),
        _ => id.to_owned(),
    }
}

pub mod assets;
pub mod bridge;
pub mod main_window;
pub mod model;
pub mod request_dialogs;
pub mod theme;
pub mod widgets {
    pub mod icon_tile;
    pub mod sas_code;
    pub mod status_dot;
}

use std::mem;

use controlify_net::msg::Mode;
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyWindowHandle, App, Bounds, Entity, Global, Pixels, SharedString, Size, TitlebarOptions,
    Window, WindowBounds, WindowKind, WindowOptions, div, px, size,
};

use crate::text::{Text, t};
use model::{AppModel, WindowIntent};

/// Holds the handles of every secondary window and executes
/// [`WindowIntent`]s. Lives as a GPUI global.
#[derive(Default)]
pub struct WindowManager {
    session: Vec<AnyWindowHandle>,
    permissions: Option<AnyWindowHandle>,
    settings: Option<AnyWindowHandle>,
}

impl Global for WindowManager {}

#[derive(Clone, Copy)]
enum Slot {
    Session,
    Permissions,
    Settings,
}

impl WindowManager {
    pub fn execute(intents: Vec<WindowIntent>, model: &Entity<AppModel>, cx: &mut App) {
        for intent in intents {
            match intent {
                WindowIntent::OpenViewer => open(
                    Slot::Session,
                    Text::RemoteControl,
                    size(px(1280.), px(800.)),
                    WindowKind::Normal,
                    model,
                    cx,
                ),
                WindowIntent::OpenFiles => open(
                    Slot::Session,
                    Text::FileTransfer,
                    size(px(1000.), px(700.)),
                    WindowKind::Normal,
                    model,
                    cx,
                ),
                WindowIntent::OpenNotifier(mode) => {
                    let (label, height) = match mode {
                        Mode::RemoteControl => (Text::RemoteControl, 274.),
                        Mode::FileTransfer => (Text::FileTransfer, 144.),
                    };
                    // Stays above other apps; Gate B: PopUp on every OS.
                    let kind = WindowKind::PopUp;
                    open(
                        Slot::Session,
                        label,
                        size(px(340.), px(height)),
                        kind,
                        model,
                        cx,
                    )
                }
                WindowIntent::CloseSessionWindows => {
                    let handles = mem::take(&mut cx.default_global::<WindowManager>().session);
                    for handle in handles {
                        // Already closed by the user: nothing to do.
                        let _ = handle.update(cx, |_, window, _| window.remove_window());
                    }
                }
                WindowIntent::OpenPermissions => open(
                    Slot::Permissions,
                    Text::Permissions,
                    size(px(560.), px(480.)),
                    WindowKind::Normal,
                    model,
                    cx,
                ),
                WindowIntent::OpenSettings => open(
                    Slot::Settings,
                    Text::General,
                    size(px(560.), px(480.)),
                    WindowKind::Normal,
                    model,
                    cx,
                ),
            }
        }
    }

    fn single(&mut self, slot: Slot) -> Option<&mut Option<AnyWindowHandle>> {
        match slot {
            Slot::Session => None,
            Slot::Permissions => Some(&mut self.permissions),
            Slot::Settings => Some(&mut self.settings),
        }
    }
}

/// shortcut: every window is a placeholder until Tasks 15–18 replace them.
fn open(
    slot: Slot,
    label: Text,
    window_size: Size<Pixels>,
    kind: WindowKind,
    model: &Entity<AppModel>,
    cx: &mut App,
) {
    // A permissions or settings window that is still open comes to the front.
    if let Some(Some(handle)) = cx.default_global::<WindowManager>().single(slot).copied()
        && handle
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
    {
        return;
    }
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            window_size,
            cx,
        ))),
        titlebar: Some(TitlebarOptions {
            title: Some("Controlify".into()),
            ..Default::default()
        }),
        kind,
        ..Default::default()
    };
    let label: SharedString = t(cx, label).into();
    let model = model.downgrade();
    gpui_kit::open_window(options, cx, move |window, cx| {
        let handle = window.window_handle();
        if let Some(single) = cx.default_global::<WindowManager>().single(slot) {
            *single = Some(handle);
        } else if model
            .upgrade()
            .is_none_or(|m| m.read(cx).session().is_none())
        {
            // The session ended while this window was opening.
            window.defer(cx, |window, _| window.remove_window());
        } else {
            cx.default_global::<WindowManager>().session.push(handle);
            window.on_window_should_close(cx, move |_, cx| {
                let _ = model.update(cx, |m, cx| m.end_session(cx));
                true
            });
        }
        cx.new(|_| Placeholder::new(label))
    })
    .detach_and_log_err(cx);
}

/// A centered label; stands in for windows that are not built yet.
pub struct Placeholder {
    label: SharedString,
}

impl Placeholder {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Placeholder {
            label: label.into(),
        }
    }
}

impl Render for Placeholder {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(cx.theme().background)
            .text_color(cx.theme().muted_foreground)
            .font_family(theme::MONO_FONT)
            .child(self.label.clone())
    }
}

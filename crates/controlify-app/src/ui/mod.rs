pub mod assets;
pub mod bridge;
pub mod file_window;
pub mod main_window;
pub mod model;
pub mod notifier;
pub mod remote_surface;
pub mod request_dialogs;
pub mod theme;
pub mod viewer;
pub mod widgets {
    pub mod icon_tile;
    pub mod sas_code;
    pub mod status_dot;
}

use std::mem;

use gpui_kit::component::{ActiveTheme, TitleBar};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyWindowHandle, App, Bounds, Entity, Global, Pixels, SharedString, Size, TitlebarOptions,
    Window, WindowBounds, WindowKind, WindowOptions, div, px, size,
};

use crate::text::{Text, t};
use file_window::FileWindow;
use model::{AppModel, WindowIntent};
use notifier::{NotifierWindow, notifier_height};
use viewer::ViewerWindow;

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
                WindowIntent::OpenViewer => {
                    let options = WindowOptions {
                        window_min_size: Some(size(px(640.), px(400.))),
                        ..TitleBar::window_options()
                    };
                    open(
                        Slot::Session,
                        options,
                        size(px(1280.), px(800.)),
                        model,
                        cx,
                        |model, window, cx| cx.new(|cx| ViewerWindow::new(model, window, cx)),
                    )
                }
                WindowIntent::OpenFiles => {
                    let options = WindowOptions {
                        window_min_size: Some(size(px(720.), px(480.))),
                        ..TitleBar::window_options()
                    };
                    open(
                        Slot::Session,
                        options,
                        size(px(1000.), px(700.)),
                        model,
                        cx,
                        |model, window, cx| cx.new(|cx| FileWindow::new(model, window, cx)),
                    )
                }
                WindowIntent::OpenNotifier(mode) => {
                    let height = notifier_height(&mode, model.read(cx).capabilities());
                    let options = WindowOptions {
                        titlebar: Some(TitlebarOptions {
                            title: Some("Controlify".into()),
                            ..Default::default()
                        }),
                        // Stays above other apps; Gate B: PopUp on every OS.
                        kind: WindowKind::PopUp,
                        is_resizable: false,
                        ..Default::default()
                    };
                    open(
                        Slot::Session,
                        options,
                        size(px(340.), height),
                        model,
                        cx,
                        move |model, window, cx| {
                            cx.new(|cx| NotifierWindow::new(model, mode, window, cx))
                        },
                    )
                }
                WindowIntent::CloseSessionWindows => {
                    let handles = mem::take(&mut cx.default_global::<WindowManager>().session);
                    for handle in handles {
                        // Already closed by the user: nothing to do.
                        let _ = handle.update(cx, |_, window, _| window.remove_window());
                    }
                }
                WindowIntent::OpenPermissions => placeholder(
                    Slot::Permissions,
                    Text::Permissions,
                    size(px(560.), px(480.)),
                    WindowKind::Normal,
                    model,
                    cx,
                ),
                WindowIntent::OpenSettings => placeholder(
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

/// shortcut: the permissions and settings windows are placeholders until
/// Task 18 replaces them.
fn placeholder(
    slot: Slot,
    label: Text,
    window_size: Size<Pixels>,
    kind: WindowKind,
    model: &Entity<AppModel>,
    cx: &mut App,
) {
    let options = WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some("Controlify".into()),
            ..Default::default()
        }),
        kind,
        ..Default::default()
    };
    let label: SharedString = t(cx, label).into();
    open(slot, options, window_size, model, cx, move |_, _, cx| {
        cx.new(|_| Placeholder::new(label))
    });
}

/// Opens `build`'s view centered at `window_size`. A session window closes
/// itself if its session ended while it was opening; its OS close button
/// ends the session.
fn open<V: Render>(
    slot: Slot,
    options: WindowOptions,
    window_size: Size<Pixels>,
    model: &Entity<AppModel>,
    cx: &mut App,
    build: impl FnOnce(Entity<AppModel>, &mut Window, &mut App) -> Entity<V> + 'static,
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
        ..options
    };
    let model = model.clone();
    gpui_kit::open_window(options, cx, move |window, cx| {
        let handle = window.window_handle();
        if let Some(single) = cx.default_global::<WindowManager>().single(slot) {
            *single = Some(handle);
        } else if model.read(cx).session().is_none() {
            // The session ended while this window was opening.
            window.defer(cx, |window, _| window.remove_window());
        } else {
            cx.default_global::<WindowManager>().session.push(handle);
            // A view may register its own handler, which replaces this one.
            let model = model.downgrade();
            window.on_window_should_close(cx, move |_, cx| {
                let _ = model.update(cx, |m, cx| m.end_session(cx));
                true
            });
        }
        build(model, window, cx)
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

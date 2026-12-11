//! Connects the runtime thread to the GPUI app: runtime events reach
//! [`AppModel::apply`] on the main thread, and the resulting window intents
//! go to the [`WindowManager`]. Quitting waits (up to 1 s) for the runtime to
//! release held keys and delete partial downloads.

use std::io;
use std::time::Duration;

use controlify_platform::jpeg::Bgra;
use futures::StreamExt;
use futures::channel::mpsc;
use gpui_kit::{App, WeakEntity};

use crate::runtime::{Runtime, RuntimeCommand, RuntimeOptions};
use crate::ui::WindowManager;
use crate::ui::model::{AppModel, RuntimePort};

/// How long quitting waits for the runtime's teardown.
const QUIT_WAIT: Duration = Duration::from_secs(1);

pub struct RuntimeBridge {
    runtime: Runtime,
}

impl RuntimeBridge {
    /// Starts the runtime and the event loop feeding `model`. The runtime
    /// gets `Shutdown` when the app quits.
    pub fn start(
        opts: RuntimeOptions,
        model: WeakEntity<AppModel>,
        cx: &mut App,
    ) -> io::Result<RuntimeBridge> {
        let (tx, mut rx) = mpsc::unbounded();
        let runtime = Runtime::start(opts, move |ev| {
            let _ = tx.unbounded_send(ev);
        })?;
        cx.spawn(async move |cx| {
            while let Some(ev) = rx.next().await {
                // Windows open after the update: their views may read the model.
                let Ok((intents, model)) = model.update(cx, |m, cx| {
                    let mut intents = Vec::new();
                    m.apply(ev, &mut intents, cx);
                    (intents, cx.entity())
                }) else {
                    break;
                };
                cx.update(|cx| WindowManager::execute(intents, &model, cx));
            }
        })
        .detach();
        let quit = runtime.clone();
        cx.on_app_quit(move |_| {
            // Blocks here: GPUI polls quit futures for only 200 ms, and the
            // teardown (key-ups to the injector, `.part` deletion) must end
            // before the process does.
            if !quit.shutdown(QUIT_WAIT) {
                log::warn!("runtime did not stop within {QUIT_WAIT:?}");
            }
            async {}
        })
        .detach();
        Ok(RuntimeBridge { runtime })
    }
}

impl RuntimePort for RuntimeBridge {
    fn send(&self, cmd: RuntimeCommand) {
        self.runtime.send(cmd);
    }

    fn take_frame(&self) -> Option<Bgra> {
        self.runtime.take_frame()
    }
}

/// Stands in when the runtime could not start: the main window still opens,
/// and every command is dropped.
pub struct Offline;

impl RuntimePort for Offline {
    fn send(&self, cmd: RuntimeCommand) {
        log::warn!("runtime not running, dropped {cmd:?}");
    }

    fn take_frame(&self) -> Option<Bgra> {
        None
    }

    fn is_offline(&self) -> bool {
        true
    }
}

//! The file transfer window (Figma `14:441`), on both sides of a file
//! session: a drop zone and the outgoing files on the left, the received
//! files on the right.

use std::time::{Duration, Instant};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::{ActiveTheme, Icon, Sizable as _, StyledExt as _, WindowExt as _};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Context, ElementId, Entity, ExternalPaths, PathPromptOptions, Subscription, Task,
    TestSupportExt as _, Window, div, px,
};

use crate::runtime::RuntimeCommand;
use crate::text::{Text, fill, t};
use crate::ui::main_window::display_id;
use crate::ui::model::{AppModel, FileRow, FileState};
use crate::ui::theme::MONO_FONT;
use crate::ui::viewer::session_title_bar;
use crate::ui::widgets::icon_tile::icon_tile;

pub struct FileWindow {
    model: Entity<AppModel>,
    /// Redraws the session timer and the rates once a second.
    _tick: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl FileWindow {
    pub fn new(model: Entity<AppModel>, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let tick = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        let subscriptions = vec![cx.observe(&model, |_, _, cx| cx.notify())];
        FileWindow {
            model,
            _tick: tick,
            _subscriptions: subscriptions,
        }
    }

    fn drop_paths(&mut self, paths: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        if self.model.read(cx).send_paths(paths.paths()) > 0 {
            let note = Notification::warning(t(cx, Text::FoldersNotSent)).id::<FileWindow>();
            window.push_notification(note, cx);
        }
    }

    fn choose_files(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = chosen.await {
                let _ = this.update(cx, |this, cx| this.model.read(cx).send_paths(&paths));
            }
        })
        .detach();
    }

    fn render_header(&self, name: &str, cx: &mut Context<Self>) -> impl IntoElement {
        let model = self.model.read(cx);
        let theme = cx.theme();
        let id = model
            .session()
            .map(|s| display_id(&s.peer().id))
            .unwrap_or_default();
        let clock = model.session_clock(cx).unwrap_or_default();
        h_flex()
            .flex_none()
            .gap_3()
            .px_6()
            .py_4()
            .border_b_1()
            .border_color(theme.border)
            .child(
                icon_tile(IconName::Monitor, px(32.), theme.radius)
                    .bg(theme.muted)
                    .text_color(theme.muted_foreground),
            )
            .child(
                v_flex()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .truncate()
                            .child(name.to_owned()),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(div().font_family(MONO_FONT).child(id))
                            .child("·")
                            .child(
                                div()
                                    .id("timer")
                                    .test_support()
                                    .aria_label(clock.clone())
                                    .font_family(MONO_FONT)
                                    .child(clock),
                            ),
                    ),
            )
            .child(div().flex_1())
            .child(
                Button::new("end-session")
                    .danger()
                    .label(t(cx, Text::EndSession))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.model.update(cx, |m, cx| m.end_session(cx))
                    })),
            )
    }

    fn render_send(&self, name: &str, now: Instant, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let rows: Vec<&FileRow> = self
            .model
            .read(cx)
            .files()
            .iter()
            .filter(|f| f.outgoing())
            .collect();
        let left = rows
            .iter()
            .filter(|f| *f.state() == FileState::Active)
            .count();
        let count = (!rows.is_empty()).then(|| {
            fill(
                t(cx, Text::LeftOfTotal),
                &[
                    ("left", &left.to_string()),
                    ("total", &rows.len().to_string()),
                ],
            )
        });
        let drop_zone = v_flex()
            .id("drop-zone")
            .test_support()
            .flex_none()
            .w_full()
            .items_center()
            .gap_3()
            .p_6()
            .bg(theme.group_box)
            .border_1()
            .border_dashed()
            .border_color(theme.input)
            .rounded(theme.radius_lg)
            .drag_over::<ExternalPaths>(|style, _, _, cx| {
                style
                    .border_color(cx.theme().primary)
                    .bg(cx.theme().list_hover)
            })
            .on_drop(cx.listener(Self::drop_paths))
            .child(
                icon_tile(IconName::Upload, px(40.), theme.radius)
                    .bg(theme.muted)
                    .text_color(theme.muted_foreground),
            )
            .child(
                v_flex()
                    .items_center()
                    .gap_0p5()
                    .child(div().text_sm().font_medium().child(t(cx, Text::DropFiles)))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(t(cx, Text::DropFilesHint)),
                    ),
            )
            .child(
                Button::new("choose-files")
                    .secondary()
                    .label(t(cx, Text::ChooseFiles))
                    .on_click(cx.listener(|this, _, _, cx| this.choose_files(cx))),
            );
        let list = file_list("outgoing", &rows, now, &self.model, cx);
        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .gap_3()
            .child(section_header(
                "send-count",
                fill(t(cx, Text::SendTo), &[("name", name)]),
                count,
                cx,
            ))
            .child(drop_zone)
            .children(list)
    }

    fn render_received(
        &self,
        name: &str,
        now: Instant,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let model = self.model.read(cx);
        let rows: Vec<&FileRow> = model.files().iter().filter(|f| !f.outgoing()).collect();
        // Only files that arrived; active, failed and cancelled ones do not count.
        let saved = rows
            .iter()
            .filter(|f| matches!(f.state(), FileState::Saved(_)))
            .count();
        let count = match saved {
            0 => None,
            1 => Some(t(cx, Text::OneFile).to_owned()),
            n => Some(fill(t(cx, Text::FileCount), &[("n", &n.to_string())])),
        };
        let note = fill(
            t(cx, Text::SavedToHint),
            &[("path", &model.downloads().display().to_string())],
        );
        let list = file_list("incoming", &rows, now, &self.model, cx);
        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .gap_3()
            .child(section_header(
                "received-count",
                fill(t(cx, Text::ReceivedFrom), &[("name", name)]),
                count,
                cx,
            ))
            .children(list)
            .child(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(note),
            )
    }
}

impl Render for FileWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The window outlives its session until `SessionEnded` closes it.
        let name = self
            .model
            .read(cx)
            .session()
            .map(|s| s.peer().name.clone())
            .unwrap_or_default();
        let now = cx.background_executor().now();
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(session_title_bar(
                &self.model,
                format!("{name} — {}", t(cx, Text::FileTransfer)),
                cx,
            ))
            .child(self.render_header(&name, cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .gap_6()
                    .p_6()
                    .child(self.render_send(&name, now, cx))
                    .child(self.render_received(&name, now, cx)),
            )
    }
}

fn section_header(
    count_id: &'static str,
    title: String,
    count: Option<String>,
    cx: &App,
) -> impl IntoElement {
    h_flex()
        .flex_none()
        .gap_2()
        .child(div().text_sm().font_semibold().truncate().child(title))
        .children(count.map(|count| {
            div()
                .id(count_id)
                .test_support()
                .aria_label(count.clone())
                .flex_none()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(count)
        }))
}

/// The rows in a bordered, scrolling box; `None` without rows.
/// shortcut: plain `ListItem`s, not a `List`: `List` measures one row and
/// gives every row its height, but active rows are taller than done ones.
fn file_list(
    id: &'static str,
    rows: &[&FileRow],
    now: Instant,
    model: &Entity<AppModel>,
    cx: &App,
) -> Option<impl IntoElement> {
    let theme = cx.theme();
    (!rows.is_empty()).then(|| {
        v_flex()
            .id(id)
            .test_support()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .p_1()
            .gap_0p5()
            .bg(theme.group_box)
            .border_1()
            .border_color(theme.border)
            .rounded(theme.radius_lg)
            .children(rows.iter().map(|row| file_row(row, now, model, cx)))
    })
}

/// A size in decimal units, as file managers show it: `214 KB`, `1.2 GB`.
pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64 / 1000.;
    let mut unit = 0;
    while value >= 999.5 && unit < UNITS.len() - 1 {
        value /= 1000.;
        unit += 1;
    }
    if value < 9.95 {
        format!("{value:.1} {}", UNITS[unit])
    } else {
        format!("{value:.0} {}", UNITS[unit])
    }
}

/// The check of a sent or saved file.
fn done_check(id: u32, cx: &App) -> impl IntoElement {
    div()
        .id(ElementId::Name(format!("done-{id}").into()))
        .test_support()
        .flex_none()
        .child(
            Icon::new(IconName::CircleCheck)
                .size_4()
                .text_color(cx.theme().success),
        )
}

fn file_row(row: &FileRow, now: Instant, model: &Entity<AppModel>, cx: &App) -> ListItem {
    let theme = cx.theme();
    let id = row.id();
    let size = format_size(row.size());
    let queued = row.outgoing() && row.done() == 0;
    let (status, failed) = match row.state() {
        FileState::Active if queued => (format!("{} · {size}", t(cx, Text::FileQueued)), false),
        FileState::Active => {
            let mut status = fill(
                t(cx, Text::DoneOfTotal),
                &[("done", &format_size(row.done())), ("total", &size)],
            );
            if let Some(rate) = row.rate(now) {
                let rate = fill(t(cx, Text::PerSecond), &[("rate", &format_size(rate))]);
                status = format!("{status} · {rate}");
            }
            (status, false)
        }
        FileState::Sent => (format!("{} · {size}", t(cx, Text::FileSent)), false),
        FileState::Saved(_) => (format!("{} · {size}", t(cx, Text::FileReceived)), false),
        FileState::Cancelled => (t(cx, Text::FileCancelled).to_owned(), true),
        FileState::Failed(error) => (format!("{} · {error}", t(cx, Text::FileFailed)), true),
    };
    let progress = (*row.state() == FileState::Active && !queued).then(|| {
        let percent = if row.size() == 0 {
            0.
        } else {
            row.done() as f32 / row.size() as f32 * 100.
        };
        Progress::new(ElementId::Name(format!("progress-{id}").into()))
            .xsmall()
            .value(percent)
            .accessibility_label(row.name().to_owned())
    });
    let trailing = match row.state() {
        FileState::Active => {
            let model = model.clone();
            Some(
                Button::new(ElementId::Name(format!("cancel-{id}").into()))
                    .ghost()
                    .small()
                    .icon(IconName::X)
                    .tooltip(t(cx, Text::Cancel))
                    .accessibility_label(t(cx, Text::Cancel))
                    .on_click(move |_, _, cx| model.read(cx).send(RuntimeCommand::CancelFile(id)))
                    .into_any_element(),
            )
        }
        FileState::Sent => Some(done_check(id, cx).into_any_element()),
        FileState::Saved(path) => {
            let model = model.clone();
            let path = path.clone();
            Some(
                h_flex()
                    .gap_2()
                    .child(done_check(id, cx))
                    .child(
                        Button::new(ElementId::Name(format!("reveal-{id}").into()))
                            .ghost()
                            .icon(IconName::FolderOpen)
                            .label(t(cx, Text::ShowInFolder))
                            .on_click(move |_, _, cx| {
                                model.update(cx, |m, cx| m.reveal(&path, cx))
                            }),
                    )
                    .into_any_element(),
            )
        }
        FileState::Cancelled | FileState::Failed(_) => None,
    };
    ListItem::new(ElementId::Name(format!("file-{id}").into()))
        .px_3()
        .py_2()
        .rounded(theme.radius / 2.)
        .child(
            h_flex()
                .w_full()
                .gap_3()
                .child(
                    icon_tile(IconName::File, px(32.), theme.radius)
                        .bg(theme.muted)
                        .text_color(theme.muted_foreground),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(
                            div()
                                .text_sm()
                                .font_medium()
                                .truncate()
                                .child(row.name().to_owned()),
                        )
                        .children(progress)
                        .child(
                            div()
                                .id(ElementId::Name(format!("status-{id}").into()))
                                .test_support()
                                .aria_label(status.clone())
                                .text_xs()
                                .truncate()
                                .text_color(if failed {
                                    theme.danger
                                } else {
                                    theme.muted_foreground
                                })
                                .child(status),
                        ),
                )
                .children(trailing),
        )
}

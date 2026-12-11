//! The settings window (Figma `14:693`, permissions row `19:883`). Every
//! change goes through [`AppModel`], which saves the config.
//!
//! Built from plain groups, not gpui-kit `Settings`: that one always adds a
//! resizable sidebar and a search box whose placeholder is reset from
//! gpui-component's own locale (no Turkish) on every render.

use controlify_net::msg::Quality;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{self, Input, InputEvent, InputState};
use gpui_kit::component::link::Link;
use gpui_kit::component::select::{Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, IndexPath, StyledExt as _, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, SharedString, Subscription, TestSupportExt as _, Window,
    div, px,
};

use crate::text::{Lang, Text, fill, t};
use crate::ui::WindowManager;
use crate::ui::model::{AppModel, WindowIntent};
use crate::ui::viewer::{QualityItem, quality_items};
use crate::update::{CURRENT, release_page, self_updates};

/// Figma's control column.
const CONTROL_WIDTH: f32 = 240.;

#[derive(Clone)]
struct LangItem {
    label: SharedString,
    lang: Lang,
}

impl SelectItem for LangItem {
    type Value = Lang;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &Lang {
        &self.lang
    }
}

pub struct SettingsWindow {
    model: Entity<AppModel>,
    device_name: Entity<InputState>,
    language: Entity<SelectState<Vec<LangItem>>>,
    quality: Entity<SelectState<Vec<QualityItem>>>,
    /// The language the quality items are labeled in.
    lang: Lang,
    _subscriptions: Vec<Subscription>,
}

impl SettingsWindow {
    pub fn new(model: Entity<AppModel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let config = model.read(cx).config().clone();
        let device_name =
            cx.new(|cx| InputState::new(window, cx).default_value(config.device_name.clone()));
        // Language names are written in their own language.
        let langs = [
            (Lang::En, Text::LanguageEnglish),
            (Lang::Tr, Text::LanguageTurkish),
        ]
        .map(|(lang, label)| LangItem {
            label: t(cx, label).into(),
            lang,
        })
        .to_vec();
        let selected = langs.iter().position(|l| l.lang == config.lang);
        let language =
            cx.new(|cx| SelectState::new(langs, selected.map(IndexPath::new), window, cx));
        let qualities = quality_items(cx);
        let selected = qualities.iter().position(|q| q.value() == &config.quality);
        let quality =
            cx.new(|cx| SelectState::new(qualities, selected.map(IndexPath::new), window, cx));
        let subscriptions = vec![
            cx.subscribe_in(&device_name, window, |this, _, event, window, cx| {
                // Each commit restarts Discovery, so not on every keystroke.
                if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    this.commit_name(window, cx);
                }
            }),
            cx.subscribe_in(
                &language,
                window,
                |this, _, ev: &SelectEvent<Vec<LangItem>>, _, cx| {
                    if let SelectEvent::Confirm(Some(lang)) = ev {
                        let lang = *lang;
                        this.model.update(cx, |m, cx| m.set_lang(lang, cx));
                    }
                },
            ),
            cx.subscribe_in(
                &quality,
                window,
                |this, _, ev: &SelectEvent<Vec<QualityItem>>, _, cx| {
                    if let SelectEvent::Confirm(Some(q)) = ev {
                        let q: Quality = q.clone();
                        this.model.update(cx, |m, cx| m.set_default_quality(q, cx));
                    }
                },
            ),
            cx.observe_in(&model, window, |this, model, window, cx| {
                let lang = model.read(cx).config().lang;
                if lang != this.lang {
                    this.lang = lang;
                    let items = quality_items(cx);
                    this.quality
                        .update(cx, |state, cx| state.set_items(items, window, cx));
                }
                cx.notify();
            }),
        ];
        // A name typed but not confirmed is kept when the window closes.
        let this = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            let _ = this.update(cx, |this, cx| this.commit_name(window, cx));
            true
        });
        SettingsWindow {
            model,
            device_name,
            language,
            quality,
            lang: config.lang,
            _subscriptions: subscriptions,
        }
    }

    /// Saves the typed name; an empty one is refused. Either way the input
    /// then shows the saved name.
    fn commit_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.device_name.read(cx).value().to_string();
        self.model.update(cx, |m, cx| m.set_device_name(&typed, cx));
        let saved = self.model.read(cx).config().device_name.clone();
        if typed != saved {
            self.device_name
                .update(cx, |input, cx| input.set_value(saved, window, cx));
        }
    }

    fn render_about(&self, cx: &App) -> AnyElement {
        let model = self.model.read(cx);
        let theme = cx.theme();
        let version = div()
            .text_sm()
            .line_height(px(20.))
            .font_medium()
            .child(fill(t(cx, Text::AppVersion), &[("version", CURRENT)]));
        // The Store updates the app: no last check and no Check now.
        if !self_updates() {
            return div().px_4().py_3().child(version).into_any_element();
        }
        let hint = if let Some(version) = model.update_available() {
            div()
                .id("version-available")
                .test_support()
                .text_xs()
                .line_height(px(16.))
                .child(
                    Link::new("release-link")
                        .href(release_page())
                        .child(fill(t(cx, Text::VersionAvailable), &[("version", version)])),
                )
                .into_any_element()
        } else {
            let text = if model.update_failed() {
                t(cx, Text::UpdateCheckFailed).to_owned()
            } else {
                last_checked(model.config().last_update_check, cx)
            };
            div()
                .text_xs()
                .line_height(px(16.))
                .text_color(theme.muted_foreground)
                .child(text)
                .into_any_element()
        };
        let handle = self.model.clone();
        h_flex()
            .gap_4()
            .px_4()
            .py_3()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(version)
                    .child(hint),
            )
            .child(
                Button::new("check-now")
                    .secondary()
                    .label(t(cx, Text::CheckNow))
                    .loading(model.update_checking())
                    .on_click(move |_, _, cx| {
                        handle.update(cx, |m, cx| m.check_for_updates(cx));
                    }),
            )
            .into_any_element()
    }
}

/// "Up to date · last checked today at 09:41" in local time; an older day
/// shows its date.
fn last_checked(at: Option<u64>, cx: &App) -> String {
    let Some(at) = at else {
        return t(cx, Text::NotCheckedYet).to_owned();
    };
    let tz = jiff::tz::TimeZone::system();
    let Ok(when) = jiff::Timestamp::from_second(at as i64) else {
        return t(cx, Text::NotCheckedYet).to_owned();
    };
    let when = when.to_zoned_datetime(tz.clone());
    if when.date() == jiff::Timestamp::now().to_zoned_datetime(tz).date() {
        let time = when.strftime("%H:%M").to_string();
        fill(t(cx, Text::UpToDateToday), &[("time", &time)])
    } else {
        let date = when.strftime("%Y-%m-%d %H:%M").to_string();
        fill(t(cx, Text::UpToDateOn), &[("date", &date)])
    }
}

/// Inputs and selects fill their parent; this gives them Figma's width.
fn field(control: impl IntoElement) -> Div {
    div().w(px(CONTROL_WIDTH)).child(control)
}

/// A label column (title and optional hint) and a control.
fn row(title: Text, hint: Option<Text>, control: impl IntoElement, cx: &App) -> AnyElement {
    h_flex()
        .gap_4()
        .px_4()
        .py_3()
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
                        .child(t(cx, title)),
                )
                .when_some(hint, |this, hint| {
                    this.child(
                        div()
                            .text_xs()
                            .line_height(px(16.))
                            .text_color(cx.theme().muted_foreground)
                            .child(t(cx, hint)),
                    )
                }),
        )
        .child(div().flex_none().child(control))
        .into_any_element()
}

/// A heading over a bordered group whose rows are divided by lines.
fn section(heading: Text, rows: Vec<AnyElement>, cx: &App) -> Div {
    let theme = cx.theme();
    let last = rows.len().saturating_sub(1);
    v_flex()
        .gap_2()
        .child(
            div()
                .text_sm()
                .line_height(px(20.))
                .font_semibold()
                .child(t(cx, heading)),
        )
        .child(
            v_flex()
                .bg(theme.group_box)
                .border_1()
                .border_color(theme.border)
                .rounded(theme.radius_lg)
                .overflow_hidden()
                .children(rows.into_iter().enumerate().map(|(i, row)| {
                    div()
                        .when(i < last, |this| {
                            this.border_b_1().border_color(theme.border)
                        })
                        .child(row)
                })),
        )
}

impl Render for SettingsWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let model = self.model.read(cx);
        let check_updates = model.config().check_updates;
        let mut general = vec![
            row(
                Text::DeviceName,
                Some(Text::DeviceNameHint),
                field(
                    Input::new(&self.device_name)
                        .id("device-name")
                        // gpui-component's own menu labels have no Turkish locale.
                        .context_menu(|menu, _, cx| {
                            menu.menu(t(cx, Text::Cut), Box::new(input::Cut))
                                .menu(t(cx, Text::Copy), Box::new(input::Copy))
                                .menu(t(cx, Text::Paste), Box::new(input::Paste))
                                .separator()
                                .menu(t(cx, Text::SelectAll), Box::new(input::SelectAll))
                        }),
                ),
                cx,
            ),
            row(
                Text::Language,
                None,
                field(
                    Select::new(&self.language)
                        .id("language")
                        .accessibility_label(t(cx, Text::Language)),
                ),
                cx,
            ),
        ];
        // The guide exists only on macOS.
        if cfg!(target_os = "macos") {
            let handle = self.model.clone();
            general.push(row(
                Text::Permissions,
                Some(Text::PermissionsSettingsHint),
                Button::new("open-guide")
                    .secondary()
                    .label(t(cx, Text::OpenGuide))
                    .on_click(move |_, _, cx| {
                        WindowManager::execute(vec![WindowIntent::OpenPermissions], &handle, cx)
                    }),
                cx,
            ));
        }
        let quality = row(
            Text::DefaultQuality,
            Some(Text::DefaultQualityHint),
            field(
                Select::new(&self.quality)
                    .id("quality")
                    .accessibility_label(t(cx, Text::DefaultQuality)),
            ),
            cx,
        );
        let handle = self.model.clone();
        let updates = self_updates().then(|| {
            row(
                Text::CheckForUpdates,
                Some(Text::CheckForUpdatesHint),
                Switch::new("check-updates")
                    .checked(check_updates)
                    .accessibility_label(t(cx, Text::CheckForUpdates))
                    .on_change(move |on, _, cx| {
                        handle.update(cx, |m, cx| m.set_check_updates(*on, cx));
                    }),
                cx,
            )
        });
        v_flex()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(
                TitleBar::new().child(
                    div()
                        .flex_1()
                        .flex()
                        .justify_center()
                        .text_xs()
                        .line_height(px(16.))
                        .font_medium()
                        .text_color(theme.muted_foreground)
                        .child(t(cx, Text::Settings)),
                ),
            )
            .child(
                v_flex()
                    .id("settings-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_6()
                    .gap_6()
                    .child(section(Text::General, general, cx))
                    .child(section(Text::RemoteControl, vec![quality], cx))
                    .children(updates.map(|updates| section(Text::Updates, vec![updates], cx)))
                    .child(section(Text::About, vec![self.render_about(cx)], cx)),
            )
    }
}

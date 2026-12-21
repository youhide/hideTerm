//! The About window: the version, who makes hideTerm, and where to find and
//! support it.

use std::sync::Arc;

use gpui::{
    App, ClickEvent, Context, FocusHandle, Global, Hsla, Image, ImageFormat, IntoElement,
    KeyDownEvent, ParentElement, Render, Styled, TitlebarOptions, Window, WindowBounds,
    WindowHandle, WindowOptions, div, img, point, prelude::*, px, size,
};

use crate::app_state::AppState;
use crate::terminal_view::to_hsla;

pub const AUTHOR: &str = "Youri Theodora Kopoulos Kirchner Mattar";
const AUTHOR_PAGE: &str = "https://github.com/youhide";
const REPOSITORY: &str = "https://github.com/youhide/hideTerm";
const SPONSOR: &str = "https://github.com/sponsors/youhide";
/// The documentation, on the website.
pub const DOCS: &str = "https://youhide.github.io/hideTerm/docs/";

/// Opens the About window, or brings it to the front if it is open.
pub fn open(cx: &mut App) {
    // After the event: asked from the About window itself, GPUI holds that
    // window while it handles the event, and could not bring it forward.
    cx.defer(open_now);
}

fn open_now(cx: &mut App) {
    if let Some(handle) = cx.try_global::<OpenAbout>().map(|open| open.0)
        && handle
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
    {
        return;
    }
    let bounds = gpui::Bounds::centered(None, size(px(380.), px(460.)), cx);
    let handle = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("About hideTerm".into()),
                appears_transparent: true,
                traffic_light_position: Some(point(px(12.), px(12.))),
            }),
            is_resizable: false,
            is_minimizable: false,
            app_id: Some("hideterm".into()),
            icon: crate::icon::window_icon(),
            ..Default::default()
        },
        |window, cx| cx.new(|cx| AboutWindow::new(window, cx)),
    );
    cx.spawn(async move |cx| match handle.await {
        Ok(handle) => cx.update(|cx| cx.set_global(OpenAbout(handle))),
        Err(error) => log::error!("could not open the About window: {error:#}"),
    })
    .detach();
}

/// The About window, while it is open.
struct OpenAbout(WindowHandle<AboutWindow>);

impl Global for OpenAbout {}

struct AboutWindow {
    focus_handle: FocusHandle,
    icon: Arc<Image>,
}

impl AboutWindow {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        // The keys go to the window from the start, so Cmd-W closes it.
        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);
        cx.observe_window_appearance(window, |_, _, cx| cx.notify())
            .detach();
        Self {
            focus_handle,
            icon: Arc::new(Image::from_bytes(
                ImageFormat::Png,
                crate::icon::PNG.to_vec(),
            )),
        }
    }
}

/// The colors of the default profile's theme, as the settings window uses.
struct Colors {
    window: Hsla,
    text: Hsla,
    muted: Hsla,
    faint: Hsla,
    border: Hsla,
    hover: Hsla,
    accent: Hsla,
    on_accent: Hsla,
}

impl Colors {
    fn of(window: &Window, cx: &App) -> Self {
        let state = cx.global::<AppState>();
        let theme = state.theme(&state.default_profile(), window.appearance());
        let (bg, fg) = (theme.background, theme.foreground);
        // The accent, and the text and icon on it, read on any theme.
        let accent = theme.palette[4].readable_on(bg, 3.);
        let on_accent = accent.ink();
        Self {
            window: to_hsla(bg),
            text: to_hsla(fg),
            muted: to_hsla(bg.mix(fg, 0.62).readable_on(bg, 3.)),
            faint: to_hsla(bg.mix(fg, 0.38)),
            border: to_hsla(bg.mix(fg, 0.16)),
            hover: to_hsla(bg.mix(fg, 0.11)),
            accent: to_hsla(accent),
            on_accent: to_hsla(on_accent),
        }
    }
}

/// The title bar's place where hideTerm draws it (Windows, and Linux when
/// the compositor draws none): an area to drag the window by and a close
/// button like the main window's. macOS keeps its own buttons.
fn title_bar(window: &Window, colors: &Colors) -> impl IntoElement {
    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .h(px(32.))
        .flex()
        .child(crate::chrome::drag_area(
            "about-drag",
            div().flex_1().h_full(),
        ))
        .child(crate::chrome::caption_buttons(
            window,
            crate::chrome::Captions {
                minimize: false,
                maximize: false,
                text: colors.muted,
                hover: colors.hover,
            },
            crate::close_window,
        ))
}

fn open_url(url: &'static str) -> impl Fn(&ClickEvent, &mut Window, &mut App) {
    move |_, _, cx| cx.open_url(url)
}

impl Render for AboutWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = Colors::of(window, cx);
        let version = crate::update::current_version();
        let button = |id: &'static str, label: &'static str, primary: bool| {
            div()
                .id(id)
                .flex()
                .items_center()
                .justify_center()
                .gap_1p5()
                .when(primary, |button| {
                    button.child(crate::icons::icon(
                        crate::icons::Icon::Heart,
                        px(13.),
                        colors.on_accent,
                    ))
                })
                .w(px(96.))
                .h(px(32.))
                .rounded_md()
                .cursor_pointer()
                .text_sm()
                .font_weight(gpui::FontWeight::MEDIUM)
                .when(primary, |button| {
                    button
                        .bg(colors.accent)
                        .text_color(colors.on_accent)
                        .hover(|style| style.opacity(0.88))
                })
                .when(!primary, |button| {
                    button
                        .border_1()
                        .border_color(colors.border)
                        .hover(|style| style.bg(colors.hover))
                })
                .child(label)
        };

        div()
            .key_context("About")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|_, event: &KeyDownEvent, window, cx| {
                let keystroke = &event.keystroke;
                let secondary = if cfg!(target_os = "macos") {
                    keystroke.modifiers.platform
                } else {
                    keystroke.modifiers.control
                };
                if (secondary && keystroke.key == "w") || keystroke.key == "escape" {
                    cx.stop_propagation();
                    crate::close_window(window, cx);
                }
            }))
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .bg(colors.window)
            .text_color(colors.text)
            .font_family(".SystemUIFont")
            .relative()
            .pt(px(44.))
            .px(px(32.))
            .when(crate::chrome::draws_captions(window, true), |about| {
                about.child(title_bar(window, &colors))
            })
            .child(img(self.icon.clone()).size(px(112.)))
            .child(
                div()
                    .mt(px(14.))
                    .text_size(px(28.))
                    .font_weight(gpui::FontWeight::BOLD)
                    .child("hideTerm"),
            )
            .child(
                div()
                    .mt_1()
                    .text_sm()
                    .text_color(colors.muted)
                    .child(format!("Version {version}")),
            )
            .child(
                div()
                    .mt(px(14.))
                    .text_sm()
                    .text_center()
                    .text_color(colors.muted)
                    .child("A fast terminal for macOS, Windows and Linux."),
            )
            .child(
                div()
                    .mt(px(20.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_0p5()
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.faint)
                            .child("Made with care by"),
                    )
                    .child(
                        div()
                            .id("about-author")
                            .text_sm()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_center()
                            .cursor_pointer()
                            .hover(|style| style.text_color(colors.accent))
                            .on_click(open_url(AUTHOR_PAGE))
                            .child(AUTHOR),
                    ),
            )
            .child(
                div()
                    .mt(px(24.))
                    .flex()
                    .gap_2()
                    .child(button("about-docs", "Docs", false).on_click(open_url(DOCS)))
                    .child(
                        button("about-repository", "GitHub", false).on_click(open_url(REPOSITORY)),
                    )
                    .child(button("about-sponsor", "Sponsor", true).on_click(open_url(SPONSOR))),
            )
            .child(
                div()
                    .mt_auto()
                    .mb(px(18.))
                    .text_xs()
                    .text_color(colors.faint)
                    .child("Free and open source · MIT or Apache-2.0"),
            )
    }
}

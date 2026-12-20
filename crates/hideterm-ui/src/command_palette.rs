//! The command palette: type part of a command's name, pick it, run it.
//! Also switches themes and opens tabs of other profiles.

use std::ops::Range;

use gpui::{
    ClickEvent, Context, ElementInputHandler, EntityInputHandler, EventEmitter, FocusHandle,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, Pixels, Render, SharedString,
    UTF16Selection, Window, canvas, div, prelude::*, px,
};

use crate::app_state::AppState;
use crate::keys::{COMMANDS, Command};
use crate::workspace::Chrome;

/// How many matches are listed at once, at most.
const MAX_VISIBLE_ITEMS: usize = 12;
/// The height of a listed match, and of the query line plus margins.
const ITEM_HEIGHT: f32 = 35.;
const CHROME_HEIGHT: f32 = 60. + 50. + 24.;
const WIDTH: f32 = 560.;

/// Something the palette can run.
#[derive(Clone)]
pub enum PaletteItem {
    Command(&'static Command),
    /// Switch to a theme for this session.
    Theme(String),
    /// Open a tab of a profile.
    Profile(String),
}

impl PaletteItem {
    fn label(&self) -> String {
        match self {
            Self::Command(command) => command.title.to_owned(),
            Self::Theme(name) => format!("Theme: {name}"),
            Self::Profile(name) => format!("New Tab with Profile: {name}"),
        }
    }
}

pub enum PaletteEvent {
    Run(PaletteItem),
    Dismissed,
}

pub struct CommandPalette {
    chrome: Chrome,
    focus_handle: FocusHandle,
    query: String,
    items: Vec<(PaletteItem, String, Option<String>)>,
    /// Indices into `items` that match the query, best first.
    matches: Vec<usize>,
    selected: usize,
    /// How many matches fit in the window.
    visible_items: usize,
}

impl EventEmitter<PaletteEvent> for CommandPalette {}

impl CommandPalette {
    pub fn new(chrome: Chrome, cx: &mut Context<Self>) -> Self {
        let state = cx.global::<AppState>();
        let shortcuts = crate::keys::shortcuts(cx);
        let mut items: Vec<(PaletteItem, String, Option<String>)> = COMMANDS
            .iter()
            .filter(|command| command.name != "command_palette")
            .map(|command| {
                let item = PaletteItem::Command(command);
                let label = item.label();
                (item, label, shortcuts.get(command.name).cloned())
            })
            .collect();
        for profile in state.config.profile_names() {
            let item = PaletteItem::Profile(profile.to_owned());
            items.push((item.clone(), item.label(), None));
        }
        for theme in state.config.theme_names() {
            let item = PaletteItem::Theme(theme);
            items.push((item.clone(), item.label(), None));
        }
        let mut palette = Self {
            chrome,
            focus_handle: cx.focus_handle(),
            query: String::new(),
            items,
            matches: Vec::new(),
            selected: 0,
            visible_items: MAX_VISIBLE_ITEMS,
        };
        palette.filter();
        palette
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus_handle
    }

    fn filter(&mut self) {
        let mut scored: Vec<(i32, usize)> = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, (_, label, _))| Some((fuzzy_score(&self.query, label)?, i)))
            .collect();
        // Best score first; ties keep the list's order.
        scored.sort_by_key(|&(score, i)| (-score, i));
        self.matches = scored.into_iter().map(|(_, i)| i).collect();
        self.selected = 0;
    }

    fn run(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(&item) = self.matches.get(index) {
            cx.emit(PaletteEvent::Run(self.items[item].0.clone()));
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let modifiers = event.keystroke.modifiers;
        if modifiers.control || modifiers.platform || modifiers.alt {
            return;
        }
        match event.keystroke.key.as_str() {
            "escape" => cx.emit(PaletteEvent::Dismissed),
            "enter" => self.run(self.selected, cx),
            "up" => {
                self.selected = self.selected.saturating_sub(1);
                cx.notify();
            }
            "down" => {
                self.selected = (self.selected + 1).min(self.matches.len().saturating_sub(1));
                cx.notify();
            }
            "backspace" => {
                self.query.pop();
                self.filter();
                cx.notify();
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    /// The matches shown, scrolled so the selected one is visible.
    fn visible(&self) -> Range<usize> {
        let start = self
            .selected
            .saturating_sub(self.visible_items - 1)
            .min(self.matches.len().saturating_sub(self.visible_items));
        start..(start + self.visible_items).min(self.matches.len())
    }
}

impl EntityInputHandler for CommandPalette {
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let end = self.query.encode_utf16().count();
        Some(UTF16Selection {
            range: end..end,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        None
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {}

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        if !text.is_empty() {
            self.query.push_str(&text);
            self.filter();
            cx.notify();
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        _: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        bounds: gpui::Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<gpui::Bounds<Pixels>> {
        Some(bounds)
    }

    fn character_index_for_point(
        &mut self,
        _: gpui::Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

impl Render for CommandPalette {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let height = f32::from(window.viewport_size().height);
        self.visible_items = (((height - CHROME_HEIGHT) / ITEM_HEIGHT).floor().max(1.) as usize)
            .min(MAX_VISIBLE_ITEMS);
        let chrome = self.chrome;
        let entity = cx.entity();
        let focus_handle = self.focus_handle.clone();
        let query: SharedString = if self.query.is_empty() {
            "Type a command, theme or profile…".into()
        } else {
            self.query.clone().into()
        };
        let rows = self.visible().map(|i| {
            let (_, label, shortcut) = &self.items[self.matches[i]];
            let selected = i == self.selected;
            div()
                .id(("palette-item", i))
                .flex()
                .items_center()
                .justify_between()
                .gap_4()
                .px_3()
                .py_1p5()
                .rounded_md()
                .when(selected, |row| row.bg(chrome.hover))
                .hover(|row| row.bg(chrome.hover))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.run(i, cx)))
                .child(div().text_color(chrome.text).child(label.clone()))
                .children(
                    shortcut
                        .clone()
                        .map(|keys| div().text_xs().text_color(chrome.muted_text).child(keys)),
                )
        });
        let empty = self.matches.is_empty();

        // A backdrop over the whole window; clicking it closes the palette.
        div()
            .absolute()
            .inset_0()
            .flex()
            .justify_center()
            .items_start()
            .pt(px(60.))
            .bg(gpui::black().opacity(0.25))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _: &MouseDownEvent, _, cx| cx.emit(PaletteEvent::Dismissed)),
            )
            .child(
                div()
                    .id("command-palette")
                    .track_focus(&self.focus_handle)
                    .on_key_down(cx.listener(Self::on_key_down))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .w(px(WIDTH))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .rounded_lg()
                    .border_1()
                    .border_color(chrome.divider)
                    .bg(chrome.bar.opacity(1.))
                    .shadow_lg()
                    .text_sm()
                    .child(
                        div()
                            .relative()
                            .flex()
                            .items_center()
                            .px_3()
                            .py_2()
                            .border_b_1()
                            .border_color(chrome.divider)
                            .when(!self.query.is_empty(), |row| {
                                row.child(div().text_color(chrome.text).child(query.clone()))
                            })
                            .child(div().w(px(1.5)).h(px(16.)).bg(chrome.accent))
                            .when(self.query.is_empty(), |row| {
                                row.child(div().text_color(chrome.muted_text).child(query))
                            })
                            .child(
                                canvas(
                                    |_, _, _| {},
                                    move |bounds, _, window, cx| {
                                        window.handle_input(
                                            &focus_handle,
                                            ElementInputHandler::new(bounds, entity),
                                            cx,
                                        );
                                    },
                                )
                                .absolute()
                                .size_full(),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .p_1()
                            .children(rows)
                            .when(empty, |list| {
                                list.child(
                                    div()
                                        .px_3()
                                        .py_2()
                                        .text_color(chrome.muted_text)
                                        .child("Nothing matches"),
                                )
                            }),
                    ),
            )
    }
}

/// How well `query` matches `text`: its characters must appear in order,
/// ignoring case. Matches at word starts and in a row score higher. `None`
/// if it does not match at all.
pub fn fuzzy_score(query: &str, text: &str) -> Option<i32> {
    let text: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
    let mut score = 0;
    let mut position = 0;
    let mut previous: Option<usize> = None;
    for q in query.chars().flat_map(char::to_lowercase) {
        if q.is_whitespace() {
            continue;
        }
        let found = text[position..].iter().position(|&c| c == q)? + position;
        score += 1;
        let word_start = found == 0 || !text[found - 1].is_alphanumeric();
        if word_start {
            score += 8;
        }
        if previous.is_some_and(|p| p + 1 == found) {
            score += 5;
        }
        // Earlier matches are slightly better.
        score -= (found as i32).min(20) / 4;
        previous = Some(found);
        position = found + 1;
    }
    Some(score)
}

#[cfg(test)]
mod tests {
    use super::fuzzy_score;

    #[test]
    fn matches_in_order_ignoring_case() {
        assert!(fuzzy_score("nt", "New Tab").is_some());
        assert!(fuzzy_score("NEWTAB", "New Tab").is_some());
        assert!(fuzzy_score("tn", "New Tab").is_none());
        assert!(fuzzy_score("", "anything").is_some());
    }

    #[test]
    fn word_starts_and_runs_score_higher() {
        let split = fuzzy_score("sr", "Split Right").unwrap();
        let scattered = fuzzy_score("sr", "Close Scrollback").unwrap();
        assert!(split > scattered);
        let run = fuzzy_score("tab", "New Tab").unwrap();
        let spread = fuzzy_score("tab", "Theme: Tokyo Night Ab").unwrap_or(i32::MIN);
        assert!(run > spread);
    }
}

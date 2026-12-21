//! Every command the user can run, its name in the config file, and the keys
//! bound to it.

use std::collections::HashMap;
use std::rc::Rc;

use gpui::{Action, App, Global, KeyBinding, KeyBindingContextPredicate, actions};

use crate::app_state::AppState;

actions!(
    hideterm,
    [
        Quit,
        About,
        OpenDocs,
        NewWindow,
        OpenSettings,
        OpenConfig,
        ReloadConfig,
        CheckForUpdates,
        Hide,
        HideOthers,
        ShowAll,
        IncreaseFontSize,
        DecreaseFontSize,
        ResetFontSize,
    ]
);

actions!(
    workspace,
    [
        NewTab,
        RenameTab,
        ClosePane,
        CloseTab,
        NextTab,
        PreviousTab,
        SelectTab1,
        SelectTab2,
        SelectTab3,
        SelectTab4,
        SelectTab5,
        SelectTab6,
        SelectTab7,
        SelectTab8,
        SelectLastTab,
        SplitRight,
        SplitDown,
        FocusPaneLeft,
        FocusPaneRight,
        FocusPaneUp,
        FocusPaneDown,
        FocusNextPane,
        FocusPreviousPane,
        ResizePaneLeft,
        ResizePaneRight,
        ResizePaneUp,
        ResizePaneDown,
        EqualizePanes,
        ToggleZoom,
        ToggleCommandPalette,
        MergeAllWindows,
    ]
);

actions!(
    terminal,
    [
        Copy,
        Paste,
        SelectAll,
        ClearScrollback,
        Find,
        FindNext,
        FindPrevious,
        PreviousPrompt,
        NextPrompt,
        SelectLastOutput,
        InstantReplay,
        QuickSelect
    ]
);

/// Where a command's keys work.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Anywhere in the application.
    App,
    /// In a window's tabs and panes.
    Workspace,
    /// In a terminal pane.
    Terminal,
}

impl Scope {
    /// The key context to bind in.
    pub fn context(self) -> Option<&'static str> {
        match self {
            Self::App => None,
            Self::Workspace => Some(crate::workspace::KEY_CONTEXT),
            Self::Terminal => Some(crate::terminal_view::KEY_CONTEXT),
        }
    }
}

/// A command: what the config file calls it, what the command palette shows,
/// and the action it runs.
pub struct Command {
    pub name: &'static str,
    pub title: &'static str,
    pub scope: Scope,
    pub action: fn() -> Box<dyn Action>,
}

macro_rules! command {
    ($name:literal, $title:literal, $scope:ident, $action:expr) => {
        Command {
            name: $name,
            title: $title,
            scope: Scope::$scope,
            action: || Box::new($action),
        }
    };
}

/// Every command, in the order the command palette lists them.
pub const COMMANDS: &[Command] = &[
    command!("new_tab", "New Tab", Workspace, NewTab),
    command!("new_window", "New Window", App, NewWindow),
    command!("split_right", "Split Right", Workspace, SplitRight),
    command!("split_down", "Split Down", Workspace, SplitDown),
    command!("close_pane", "Close Pane", Workspace, ClosePane),
    command!("close_tab", "Close Tab", Workspace, CloseTab),
    command!("rename_tab", "Rename Tab", Workspace, RenameTab),
    command!(
        "merge_all_windows",
        "Merge All Windows",
        Workspace,
        MergeAllWindows
    ),
    command!("next_tab", "Next Tab", Workspace, NextTab),
    command!("previous_tab", "Previous Tab", Workspace, PreviousTab),
    command!("select_tab_1", "Go to Tab 1", Workspace, SelectTab1),
    command!("select_tab_2", "Go to Tab 2", Workspace, SelectTab2),
    command!("select_tab_3", "Go to Tab 3", Workspace, SelectTab3),
    command!("select_tab_4", "Go to Tab 4", Workspace, SelectTab4),
    command!("select_tab_5", "Go to Tab 5", Workspace, SelectTab5),
    command!("select_tab_6", "Go to Tab 6", Workspace, SelectTab6),
    command!("select_tab_7", "Go to Tab 7", Workspace, SelectTab7),
    command!("select_tab_8", "Go to Tab 8", Workspace, SelectTab8),
    command!(
        "select_last_tab",
        "Go to Last Tab",
        Workspace,
        SelectLastTab
    ),
    command!(
        "focus_pane_left",
        "Focus Pane Left",
        Workspace,
        FocusPaneLeft
    ),
    command!(
        "focus_pane_right",
        "Focus Pane Right",
        Workspace,
        FocusPaneRight
    ),
    command!("focus_pane_up", "Focus Pane Above", Workspace, FocusPaneUp),
    command!(
        "focus_pane_down",
        "Focus Pane Below",
        Workspace,
        FocusPaneDown
    ),
    command!(
        "focus_next_pane",
        "Focus Next Pane",
        Workspace,
        FocusNextPane
    ),
    command!(
        "focus_previous_pane",
        "Focus Previous Pane",
        Workspace,
        FocusPreviousPane
    ),
    command!(
        "resize_pane_left",
        "Move Divider Left",
        Workspace,
        ResizePaneLeft
    ),
    command!(
        "resize_pane_right",
        "Move Divider Right",
        Workspace,
        ResizePaneRight
    ),
    command!("resize_pane_up", "Move Divider Up", Workspace, ResizePaneUp),
    command!(
        "resize_pane_down",
        "Move Divider Down",
        Workspace,
        ResizePaneDown
    ),
    command!(
        "equalize_panes",
        "Make Panes the Same Size",
        Workspace,
        EqualizePanes
    ),
    command!("toggle_zoom", "Zoom Pane", Workspace, ToggleZoom),
    command!("copy", "Copy", Terminal, Copy),
    command!("paste", "Paste", Terminal, Paste),
    command!("select_all", "Select All", Terminal, SelectAll),
    command!("find", "Find", Terminal, Find),
    command!("find_next", "Find Next (Older)", Terminal, FindNext),
    command!(
        "find_previous",
        "Find Previous (Newer)",
        Terminal,
        FindPrevious
    ),
    command!(
        "previous_prompt",
        "Jump to Previous Command",
        Terminal,
        PreviousPrompt
    ),
    command!("next_prompt", "Jump to Next Command", Terminal, NextPrompt),
    command!(
        "select_last_output",
        "Copy Last Command's Output",
        Terminal,
        SelectLastOutput
    ),
    command!("instant_replay", "Instant Replay", Terminal, InstantReplay),
    command!("quick_select", "Quick Select", Terminal, QuickSelect),
    command!(
        "clear_scrollback",
        "Clear Scrollback",
        Terminal,
        ClearScrollback
    ),
    command!(
        "increase_font_size",
        "Make Text Bigger",
        App,
        IncreaseFontSize
    ),
    command!(
        "decrease_font_size",
        "Make Text Smaller",
        App,
        DecreaseFontSize
    ),
    command!("reset_font_size", "Reset Text Size", App, ResetFontSize),
    command!(
        "command_palette",
        "Command Palette",
        Workspace,
        ToggleCommandPalette
    ),
    command!("about", "About hideTerm", App, About),
    command!("open_docs", "Documentation", App, OpenDocs),
    command!("open_settings", "Settings", App, OpenSettings),
    command!("open_config", "Open Settings File", App, OpenConfig),
    command!("reload_config", "Reload Settings", App, ReloadConfig),
    command!(
        "check_for_updates",
        "Check for Updates",
        App,
        CheckForUpdates
    ),
    #[cfg(target_os = "macos")]
    command!("hide", "Hide hideTerm", App, Hide),
    #[cfg(target_os = "macos")]
    command!("hide_others", "Hide Others", App, HideOthers),
    #[cfg(target_os = "macos")]
    command!("show_all", "Show All", App, ShowAll),
    command!("quit", "Quit hideTerm", App, Quit),
];

/// The keys bound out of the box, as `(keys, command name)`.
fn default_bindings() -> &'static [(&'static str, &'static str)] {
    if cfg!(target_os = "macos") {
        &[
            ("cmd-t", "new_tab"),
            ("cmd-n", "new_window"),
            ("cmd-d", "split_right"),
            ("cmd-shift-d", "split_down"),
            ("cmd-w", "close_pane"),
            ("cmd-shift-w", "close_tab"),
            ("cmd-shift-]", "next_tab"),
            ("cmd-shift-[", "previous_tab"),
            ("ctrl-tab", "next_tab"),
            ("ctrl-shift-tab", "previous_tab"),
            ("cmd-1", "select_tab_1"),
            ("cmd-2", "select_tab_2"),
            ("cmd-3", "select_tab_3"),
            ("cmd-4", "select_tab_4"),
            ("cmd-5", "select_tab_5"),
            ("cmd-6", "select_tab_6"),
            ("cmd-7", "select_tab_7"),
            ("cmd-8", "select_tab_8"),
            ("cmd-9", "select_last_tab"),
            ("cmd-alt-left", "focus_pane_left"),
            ("cmd-alt-right", "focus_pane_right"),
            ("cmd-alt-up", "focus_pane_up"),
            ("cmd-alt-down", "focus_pane_down"),
            ("cmd-]", "focus_next_pane"),
            ("cmd-[", "focus_previous_pane"),
            ("cmd-ctrl-left", "resize_pane_left"),
            ("cmd-ctrl-right", "resize_pane_right"),
            ("cmd-ctrl-up", "resize_pane_up"),
            ("cmd-ctrl-down", "resize_pane_down"),
            ("cmd-ctrl-=", "equalize_panes"),
            ("cmd-shift-enter", "toggle_zoom"),
            ("cmd-c", "copy"),
            ("cmd-v", "paste"),
            ("cmd-a", "select_all"),
            ("cmd-k", "clear_scrollback"),
            ("cmd-f", "find"),
            ("cmd-g", "find_next"),
            ("cmd-shift-g", "find_previous"),
            ("cmd-shift-up", "previous_prompt"),
            ("cmd-shift-down", "next_prompt"),
            ("cmd-shift-a", "select_last_output"),
            ("cmd-alt-b", "instant_replay"),
            ("cmd-shift-space", "quick_select"),
            ("cmd-=", "increase_font_size"),
            ("cmd-+", "increase_font_size"),
            ("cmd--", "decrease_font_size"),
            ("cmd-0", "reset_font_size"),
            ("cmd-shift-p", "command_palette"),
            ("cmd-,", "open_settings"),
            ("cmd-h", "hide"),
            ("cmd-alt-h", "hide_others"),
            ("cmd-q", "quit"),
        ]
    } else {
        // Ctrl alone belongs to the programs in the terminal, so hideTerm's
        // own keys take Shift or Alt as well.
        &[
            ("ctrl-shift-t", "new_tab"),
            ("ctrl-shift-n", "new_window"),
            ("ctrl-shift-e", "split_right"),
            ("ctrl-shift-o", "split_down"),
            ("ctrl-shift-w", "close_pane"),
            ("ctrl-shift-q", "close_tab"),
            ("ctrl-tab", "next_tab"),
            ("ctrl-shift-tab", "previous_tab"),
            ("ctrl-pagedown", "next_tab"),
            ("ctrl-pageup", "previous_tab"),
            ("alt-1", "select_tab_1"),
            ("alt-2", "select_tab_2"),
            ("alt-3", "select_tab_3"),
            ("alt-4", "select_tab_4"),
            ("alt-5", "select_tab_5"),
            ("alt-6", "select_tab_6"),
            ("alt-7", "select_tab_7"),
            ("alt-8", "select_tab_8"),
            ("alt-9", "select_last_tab"),
            ("ctrl-alt-left", "focus_pane_left"),
            ("ctrl-alt-right", "focus_pane_right"),
            ("ctrl-alt-up", "focus_pane_up"),
            ("ctrl-alt-down", "focus_pane_down"),
            ("ctrl-shift-]", "focus_next_pane"),
            ("ctrl-shift-[", "focus_previous_pane"),
            ("ctrl-alt-shift-left", "resize_pane_left"),
            ("ctrl-alt-shift-right", "resize_pane_right"),
            ("ctrl-alt-shift-up", "resize_pane_up"),
            ("ctrl-alt-shift-down", "resize_pane_down"),
            ("ctrl-alt-=", "equalize_panes"),
            ("ctrl-shift-x", "toggle_zoom"),
            ("ctrl-shift-c", "copy"),
            ("ctrl-shift-v", "paste"),
            ("shift-insert", "paste"),
            ("ctrl-shift-a", "select_all"),
            ("ctrl-shift-k", "clear_scrollback"),
            ("ctrl-shift-f", "find"),
            ("f3", "find_next"),
            ("shift-f3", "find_previous"),
            ("ctrl-shift-up", "previous_prompt"),
            ("ctrl-shift-down", "next_prompt"),
            ("ctrl-alt-shift-a", "select_last_output"),
            ("ctrl-shift-b", "instant_replay"),
            ("ctrl-shift-space", "quick_select"),
            ("ctrl-=", "increase_font_size"),
            ("ctrl-+", "increase_font_size"),
            ("ctrl--", "decrease_font_size"),
            ("ctrl-0", "reset_font_size"),
            ("ctrl-shift-p", "command_palette"),
            ("ctrl-,", "open_settings"),
            // Ctrl-Shift-Q closes a tab; quitting takes Alt as well.
            ("ctrl-alt-shift-q", "quit"),
        ]
    }
}

/// The value in `[keys]` that removes a default binding.
pub const UNBIND: &str = "none";

/// The keys `command` has out of the box.
pub fn default_keys(command: &str) -> impl Iterator<Item = &'static str> {
    default_bindings()
        .iter()
        .filter(move |(_, name)| *name == command)
        .map(|(keys, _)| *keys)
}

/// Binds the default keys, changed by the config file's `[keys]` table.
/// Returns what was wrong with that table, if anything.
pub fn bind_keys(cx: &mut App) -> Vec<String> {
    let mut errors = Vec::new();
    let user_keys = cx.global::<AppState>().config.keys.clone();

    let mut user_bindings = Vec::new();
    let mut shortcuts: HashMap<&'static str, Vec<String>> = HashMap::new();
    for (keys, name) in &user_keys {
        let command = if name == UNBIND {
            None
        } else if let Some(command) = find(name) {
            Some(command)
        } else {
            errors.push(format!(
                "[keys] {keys:?}: there is no command named {name:?}"
            ));
            continue;
        };
        // Parsed with a placeholder to compare its keys with the defaults'.
        match load(keys, command, cx) {
            Ok(binding) => {
                if let Some(command) = command {
                    shortcuts
                        .entry(command.name)
                        .or_default()
                        .push(keys.clone());
                }
                user_bindings.push((binding, command.is_some()));
            }
            Err(error) => errors.push(format!("[keys] {keys:?}: {error}")),
        }
    }

    let mut bindings: Vec<KeyBinding> = default_bindings()
        .iter()
        .filter_map(|(keys, name)| {
            let binding = load(keys, find(name), cx).ok()?;
            let overridden = user_bindings
                .iter()
                .any(|(user, _)| user.keystrokes() == binding.keystrokes());
            if !overridden {
                shortcuts.entry(name).or_default().push((*keys).to_owned());
            }
            (!overridden).then_some(binding)
        })
        .collect();
    bindings.extend(
        user_bindings
            .into_iter()
            .filter_map(|(binding, bound)| bound.then_some(binding)),
    );

    cx.clear_key_bindings();
    cx.bind_keys(bindings);
    cx.set_global(Shortcuts(shortcuts));
    errors
}

/// The keys bound to each command, the user's first.
struct Shortcuts(HashMap<&'static str, Vec<String>>);

impl Global for Shortcuts {}

/// The main keys of each command, by command name, ready to show.
pub fn shortcuts(cx: &App) -> HashMap<&'static str, String> {
    bound_keys(cx)
        .into_iter()
        .filter_map(|(name, keys)| Some((name, pretty(keys.first()?))))
        .collect()
}

/// Every key bound to each command, by command name, as the config file
/// writes them.
pub fn bound_keys(cx: &App) -> HashMap<&'static str, Vec<String>> {
    cx.try_global::<Shortcuts>()
        .map(|shortcuts| shortcuts.0.clone())
        .unwrap_or_default()
}

/// A keystroke as the config file writes it, such as `cmd-shift-t`.
pub fn keystroke_text(keystroke: &gpui::Keystroke) -> String {
    let os = if cfg!(target_os = "macos") {
        gpui::OperatingSystem::Mac
    } else if cfg!(target_os = "windows") {
        gpui::OperatingSystem::Windows
    } else {
        gpui::OperatingSystem::Linux
    };
    keystroke.unparse(os)
}

/// `cmd-shift-t` → `⌘⇧T` on macOS, `Ctrl+Shift+T` elsewhere.
pub fn pretty(keys: &str) -> String {
    keys.split_whitespace()
        .map(|stroke| {
            // The key is last; a key of `-` leaves an empty last part.
            let (modifiers, key) = match stroke.strip_suffix("--") {
                Some(rest) => (rest, "-"),
                None => stroke.rsplit_once('-').unwrap_or(("", stroke)),
            };
            let mut out = String::new();
            for modifier in modifiers.split('-').filter(|m| !m.is_empty()) {
                let name = match (cfg!(target_os = "macos"), modifier) {
                    (true, "cmd" | "secondary") => "⌘",
                    (true, "shift") => "⇧",
                    (true, "alt") => "⌥",
                    (true, "ctrl") => "⌃",
                    (false, "ctrl" | "secondary") => "Ctrl+",
                    (false, "shift") => "Shift+",
                    (false, "alt") => "Alt+",
                    (true, "super" | "win") => "⌘",
                    (false, "cmd" | "super") => "Super+",
                    (false, "win") => "Win+",
                    (_, other) => other,
                };
                out.push_str(name);
            }
            let key = match key {
                "left" => "←".to_owned(),
                "right" => "→".to_owned(),
                "up" => "↑".to_owned(),
                "down" => "↓".to_owned(),
                "enter" => "Enter".to_owned(),
                "tab" => "Tab".to_owned(),
                "pageup" => "PgUp".to_owned(),
                "pagedown" => "PgDn".to_owned(),
                "insert" => "Insert".to_owned(),
                "space" => "Space".to_owned(),
                "backspace" => "⌫".to_owned(),
                "delete" => "Del".to_owned(),
                "escape" => "Esc".to_owned(),
                "home" => "Home".to_owned(),
                "end" => "End".to_owned(),
                key => key.to_uppercase(),
            };
            out + &key
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn find(name: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|command| command.name == name)
}

fn load(
    keys: &str,
    command: Option<&Command>,
    cx: &App,
) -> Result<KeyBinding, gpui::InvalidKeystrokeError> {
    let (action, context) = match command {
        Some(command) => ((command.action)(), command.scope.context()),
        None => (Box::new(gpui::NoAction) as Box<dyn Action>, None),
    };
    let context = context.map(|context| {
        Rc::new(KeyBindingContextPredicate::parse(context).expect("contexts are valid"))
    });
    KeyBinding::load(keys, action, context, false, None, cx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_read_well() {
        if cfg!(target_os = "macos") {
            assert_eq!(pretty("cmd-shift-t"), "⌘⇧T");
            assert_eq!(pretty("cmd--"), "⌘-");
        } else {
            assert_eq!(pretty("ctrl-shift-t"), "Ctrl+Shift+T");
            assert_eq!(pretty("ctrl--"), "Ctrl+-");
            assert_eq!(pretty("ctrl-alt-left"), "Ctrl+Alt+←");
        }
    }

    #[test]
    fn command_names_are_unique_and_bindings_name_real_commands() {
        for (i, command) in COMMANDS.iter().enumerate() {
            assert!(
                COMMANDS[i + 1..].iter().all(|c| c.name != command.name),
                "{} is listed twice",
                command.name
            );
        }
        for (keys, name) in default_bindings() {
            assert!(find(name).is_some(), "{keys} is bound to unknown {name}");
        }
    }
}

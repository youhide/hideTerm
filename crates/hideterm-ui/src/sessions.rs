//! Shells that outlive the app: the connection to the session server, the
//! layout each window keeps there, and the windows shown again at start.
//!
//! The server is this same executable, started with [`SERVER_ARG`]. Each
//! window saves its tabs and splits on the server under a key of its own
//! whenever they change, and removes them when the user closes it; quitting
//! the app leaves both the shells and the layouts for the next start.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result};
use gpui::{App, BorrowAppContext, Global};
use hideterm_mux::{Axis, LayoutTree, MuxClient, PaneId};
use serde::{Deserialize, Serialize};

use crate::app_state::AppState;

/// The argument that makes the executable the session server.
pub const SERVER_ARG: &str = "--session-server";

struct Sessions(MuxClient);

impl Global for Sessions {}

/// Runs the session server if the command line asks for it; true if it did.
pub fn serve_if_asked() -> bool {
    if !std::env::args().skip(1).any(|arg| arg == SERVER_ARG) {
        return false;
    }
    let result = hideterm_mux::session_socket()
        .context("no place for the session socket")
        .and_then(hideterm_mux::serve);
    if let Err(error) = result {
        log::error!("the session server failed: {error:#}");
    }
    true
}

/// Connects to the session server, starting it if needed, when the
/// configuration asks for persistent sessions. Without it, shells are the
/// app's own and end with it.
pub fn connect(cx: &mut App) {
    if !cx.global::<AppState>().config.sessions.persistent {
        return;
    }
    match try_connect() {
        Ok(client) => cx.set_global(Sessions(client)),
        Err(error) => {
            let message = format!("Shells will not outlive hideTerm: {error:#}");
            log::error!("{message}");
            cx.update_global::<AppState, _>(|state, _| {
                state.error = Some(match state.error.take() {
                    Some(error) => format!("{error}; {message}"),
                    None => message,
                });
            });
        }
    }
}

fn try_connect() -> Result<MuxClient> {
    let name = hideterm_mux::session_socket().context("no place for the session socket")?;
    let exe = std::env::current_exe().context("cannot find hideTerm's own executable")?;
    MuxClient::connect_or_start(name, &[exe.as_path(), SERVER_ARG.as_ref()])
}

/// The session server, if shells run there.
pub fn client(cx: &App) -> Option<MuxClient> {
    cx.try_global::<Sessions>()
        .map(|sessions| sessions.0.clone())
        .filter(MuxClient::is_connected)
}

/// Set once the app is quitting: windows closing then keep their layout.
static LEAVING: AtomicBool = AtomicBool::new(false);

/// Leaves every shell running: the app is about to quit.
pub fn leave(cx: &App) {
    LEAVING.store(true, Ordering::Release);
    if let Some(sessions) = cx.try_global::<Sessions>() {
        sessions.0.leave();
    }
}

/// Forgets window `key`'s layout, which the user closed; not while the app
/// quits.
pub fn forget_window(key: &str, cx: &App) {
    if LEAVING.load(Ordering::Acquire) {
        return;
    }
    if let Some(client) = client(cx) {
        client.remove_layout(key);
    }
}

/// A key no other window has, now or in an earlier run.
pub fn new_window_key() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_millis())
        .unwrap_or_default();
    format!(
        "{now:x}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

/// A window's tabs as the server keeps them: its shells by their server id.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SavedWindow {
    pub tabs: Vec<SavedTab>,
    pub active: usize,
    /// Where the window was on screen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<crate::placement::Placement>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedTab {
    pub tree: SavedTree,
    /// The server id of the pane in focus.
    pub focused: u64,
    /// The name the user gave the tab.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SavedTree {
    Pane {
        id: u64,
        profile: String,
    },
    Split {
        /// One above the other, rather than side by side.
        vertical: bool,
        children: Vec<(SavedTree, f32)>,
    },
}

impl SavedTree {
    /// `tree` with each pane's server id and profile, or `None` if a pane
    /// has no server id.
    pub fn from_layout(
        tree: &LayoutTree,
        pane: &impl Fn(PaneId) -> Option<(u64, String)>,
    ) -> Option<Self> {
        Some(match tree {
            LayoutTree::Pane(id) => {
                let (id, profile) = pane(*id)?;
                Self::Pane { id, profile }
            }
            LayoutTree::Split(axis, children) => Self::Split {
                vertical: *axis == Axis::Vertical,
                children: children
                    .iter()
                    .map(|(child, share)| Some((Self::from_layout(child, pane)?, *share)))
                    .collect::<Option<_>>()?,
            },
        })
    }

    /// The layout again, with `pane` giving each server pane its id here;
    /// panes it does not give are left out. `None` if none is left.
    pub fn to_layout(
        &self,
        pane: &mut impl FnMut(u64, &str) -> Option<PaneId>,
    ) -> Option<LayoutTree> {
        match self {
            Self::Pane { id, profile } => pane(*id, profile).map(LayoutTree::Pane),
            Self::Split { vertical, children } => {
                let children: Vec<_> = children
                    .iter()
                    .filter_map(|(child, share)| Some((child.to_layout(pane)?, *share)))
                    .collect();
                match children.len() {
                    0 => None,
                    1 => children.into_iter().next().map(|(child, _)| child),
                    _ => Some(LayoutTree::Split(
                        if *vertical {
                            Axis::Vertical
                        } else {
                            Axis::Horizontal
                        },
                        children,
                    )),
                }
            }
        }
    }

    pub fn ids(&self, out: &mut Vec<u64>) {
        match self {
            Self::Pane { id, .. } => out.push(*id),
            Self::Split { children, .. } => {
                for (child, _) in children {
                    child.ids(out);
                }
            }
        }
    }
}

/// The windows to show at start: those the last run left on the server, and
/// one more for shells no window claims. Empty without a session server.
pub fn saved_windows(cx: &App) -> Vec<(String, SavedWindow)> {
    let Some(client) = client(cx) else {
        return Vec::new();
    };
    let listing = match client.list() {
        Ok(listing) => listing,
        Err(error) => {
            log::error!("could not list the running shells: {error:#}");
            return Vec::new();
        }
    };
    let mut windows = Vec::new();
    let mut claimed = Vec::new();
    for kept in listing.layouts {
        let saved: SavedWindow = match serde_json::from_str(&kept.layout) {
            Ok(saved) => saved,
            Err(error) => {
                log::warn!("a window's saved layout is unreadable: {error}");
                client.remove_layout(&kept.window);
                continue;
            }
        };
        for tab in &saved.tabs {
            tab.tree.ids(&mut claimed);
        }
        // Another hideTerm shows that window already.
        if !kept.in_use {
            windows.push((kept.window, saved));
        }
    }
    let profile = cx.global::<AppState>().default_profile();
    let orphans: Vec<SavedTab> = listing
        .panes
        .iter()
        .filter(|pane| !claimed.contains(&pane.id))
        .map(|pane| SavedTab {
            tree: SavedTree::Pane {
                id: pane.id,
                profile: profile.clone(),
            },
            focused: pane.id,
            name: None,
        })
        .collect();
    if !orphans.is_empty() {
        windows.push((
            new_window_key(),
            SavedWindow {
                tabs: orphans,
                active: 0,
                placement: None,
            },
        ));
    }
    windows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layout_round_trips_through_the_saved_form() {
        let tree = LayoutTree::Split(
            Axis::Horizontal,
            vec![
                (LayoutTree::Pane(PaneId(0)), 0.3),
                (
                    LayoutTree::Split(
                        Axis::Vertical,
                        vec![
                            (LayoutTree::Pane(PaneId(1)), 0.5),
                            (LayoutTree::Pane(PaneId(2)), 0.5),
                        ],
                    ),
                    0.7,
                ),
            ],
        );
        let saved =
            SavedTree::from_layout(&tree, &|id| Some((id.0 + 10, "Default".into()))).unwrap();
        let json = serde_json::to_string(&saved).unwrap();
        let back: SavedTree = serde_json::from_str(&json).unwrap();
        let rebuilt = back.to_layout(&mut |id, _| Some(PaneId(id - 10))).unwrap();
        assert_eq!(rebuilt, tree);
    }

    #[test]
    fn gone_panes_are_left_out_and_lone_children_lifted() {
        let saved = SavedTree::Split {
            vertical: false,
            children: vec![
                (
                    SavedTree::Pane {
                        id: 1,
                        profile: "Default".into(),
                    },
                    0.5,
                ),
                (
                    SavedTree::Pane {
                        id: 2,
                        profile: "Default".into(),
                    },
                    0.5,
                ),
            ],
        };
        let rebuilt = saved.to_layout(&mut |id, _| (id == 2).then_some(PaneId(7)));
        assert_eq!(rebuilt, Some(LayoutTree::Pane(PaneId(7))));
        assert_eq!(saved.to_layout(&mut |_, _| None), None);
    }

    #[test]
    fn a_pane_without_a_server_id_is_not_saved() {
        let tree = LayoutTree::Pane(PaneId(3));
        assert_eq!(SavedTree::from_layout(&tree, &|_| None), None);
    }
}

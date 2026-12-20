//! Where windows open: where the last one was, as iTerm2 does, but never
//! off screen, say after a display was unplugged.

use std::path::PathBuf;

use gpui::{App, Bounds, DisplayId, Pixels, Size, Window, WindowBounds, point, px, size};
use serde::{Deserialize, Serialize};

/// How much of a window must stay on its display, in pixels: enough of the
/// title bar to grab it.
const KEEP_VISIBLE: f32 = 80.;
/// How far a new window opens from the last one, so it does not cover it.
pub const CASCADE: f32 = 24.;

/// A window's place: its bounds on a display, which GPUI measures from that
/// display's top left corner.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Placement {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    #[serde(default)]
    pub maximized: bool,
    /// The display's UUID, where the system has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<String>,
}

impl Placement {
    /// Where `window` is now. A full-screen window keeps the place it
    /// returns to.
    pub fn of(window: &Window, cx: &App) -> Self {
        let (bounds, maximized) = match window.window_bounds() {
            WindowBounds::Windowed(bounds) | WindowBounds::Fullscreen(bounds) => (bounds, false),
            WindowBounds::Maximized(bounds) => (bounds, true),
        };
        Self {
            x: bounds.origin.x.as_f32(),
            y: bounds.origin.y.as_f32(),
            width: bounds.size.width.as_f32(),
            height: bounds.size.height.as_f32(),
            maximized,
            display: window
                .display(cx)
                .and_then(|display| display.uuid().ok())
                .map(|uuid| uuid.to_string()),
        }
    }

    pub fn moved_by(self, offset: f32) -> Self {
        Self {
            x: self.x + offset,
            y: self.y + offset,
            ..self
        }
    }

    /// The bounds and display to open a window at, or `None` when this
    /// place is not on any display any more.
    pub fn to_window(&self, cx: &App) -> Option<(WindowBounds, Option<DisplayId>)> {
        let displays = cx.displays();
        let display = self
            .display
            .as_ref()
            .and_then(|uuid| {
                displays.iter().find(|display| {
                    display
                        .uuid()
                        .is_ok_and(|candidate| candidate.to_string() == *uuid)
                })
            })
            .cloned()
            .or_else(|| cx.primary_display())?;
        let bounds = Bounds::new(
            point(px(self.x), px(self.y)),
            size(px(self.width), px(self.height)),
        );
        let bounds = fit(bounds, display.bounds().size)?;
        let bounds = if self.maximized {
            WindowBounds::Maximized(bounds)
        } else {
            WindowBounds::Windowed(bounds)
        };
        Some((bounds, Some(display.id())))
    }
}

/// `bounds` made to fit a display of `display` size: no larger than it,
/// and `None` if too little of the title bar would be on it to grab.
fn fit(bounds: Bounds<Pixels>, display: Size<Pixels>) -> Option<Bounds<Pixels>> {
    let (display_width, display_height) = (display.width.as_f32(), display.height.as_f32());
    let width = bounds.size.width.as_f32().min(display_width);
    let height = bounds.size.height.as_f32().min(display_height);
    let (x, y) = (bounds.origin.x.as_f32(), bounds.origin.y.as_f32());
    let on_screen = width > 0.
        && height > 0.
        && x + width >= KEEP_VISIBLE
        && x <= display_width - KEEP_VISIBLE
        && y >= 0.
        && y <= display_height - KEEP_VISIBLE;
    on_screen.then(|| Bounds::new(point(px(x), px(y)), size(px(width), px(height))))
}

fn file() -> Option<PathBuf> {
    let dir = dirs::state_dir().or_else(dirs::data_local_dir)?;
    Some(dir.join("hideterm").join("window.json"))
}

/// Where the last window moved to or was resized, if any was.
pub fn last() -> Option<Placement> {
    let text = std::fs::read_to_string(file()?).ok()?;
    serde_json::from_str(&text).ok()
}

/// Remembers `placement` for the next window.
pub fn remember(placement: Placement) {
    let Some(path) = file() else {
        return;
    };
    let result = path
        .parent()
        .map(std::fs::create_dir_all)
        .unwrap_or(Ok(()))
        .and_then(|()| {
            let text = serde_json::to_string(&placement).map_err(std::io::Error::other)?;
            std::fs::write(&path, text)
        });
    if let Err(error) = result {
        log::warn!(
            "could not remember the window's place in {}: {error}",
            path.display()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    }

    const DISPLAY: Size<Pixels> = Size {
        width: px(1440.),
        height: px(900.),
    };

    #[test]
    fn a_window_on_screen_stays_where_it_was() {
        let place = bounds(300., 120., 900., 600.);
        assert_eq!(fit(place, DISPLAY), Some(place));
    }

    #[test]
    fn a_window_partly_off_screen_is_kept_while_its_title_bar_shows() {
        let place = bounds(-700., 500., 900., 600.);
        assert_eq!(fit(place, DISPLAY), Some(place));
    }

    #[test]
    fn a_window_off_screen_is_not_used() {
        assert_eq!(fit(bounds(2000., 100., 900., 600.), DISPLAY), None);
        assert_eq!(fit(bounds(100., 880., 900., 600.), DISPLAY), None);
        assert_eq!(fit(bounds(100., -40., 900., 600.), DISPLAY), None);
        assert_eq!(fit(bounds(-890., 100., 900., 600.), DISPLAY), None);
    }

    #[test]
    fn a_window_larger_than_the_display_shrinks_to_it() {
        assert_eq!(
            fit(bounds(0., 0., 3000., 2000.), DISPLAY),
            Some(bounds(0., 0., 1440., 900.))
        );
    }

    #[test]
    fn the_saved_form_round_trips() {
        let placement = Placement {
            x: 10.,
            y: 20.,
            width: 800.,
            height: 500.,
            maximized: false,
            display: Some("4C4C4544-0000-0000-0000-000000000000".into()),
        };
        let text = serde_json::to_string(&placement).unwrap();
        assert_eq!(serde_json::from_str::<Placement>(&text).unwrap(), placement);
    }
}

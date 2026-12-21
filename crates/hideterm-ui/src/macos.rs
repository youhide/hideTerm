//! What GPUI does not offer on macOS.

#![allow(unsafe_code)]

use std::ffi::c_void;

use gpui::{Bounds, Pixels, Window, point, px, size};
use objc2::encode::{Encode, Encoding};
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

// Private, but stable for years: iTerm2, kitty, WezTerm and winit use it
// for the same "blur radius" setting.
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGSMainConnectionID() -> *mut c_void;
    fn CGSSetWindowBackgroundBlurRadius(connection: *mut c_void, window: isize, radius: i64)
    -> i32;
}

/// The window's NSWindow, if it still has one.
fn ns_window(window: &Window) -> Option<*mut AnyObject> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return None;
    };
    let view = handle.ns_view.as_ptr().cast::<AnyObject>();
    // SAFETY: `view` is the window's live NSView, on the main thread.
    let ns_window: *mut AnyObject = unsafe { msg_send![view, window] };
    (!ns_window.is_null()).then_some(ns_window)
}

/// Takes `window` off the screen and its views out of the keyboard focus,
/// before GPUI closes it.
///
/// On a Mac with a Touch Bar, AppKit watches the responder chain of the
/// focused window and lets go of its views only at the next screen update.
/// GPUI frees the views on closing, sooner, and AppKit then throws an
/// exception that ends the application.
pub fn put_away(window: &Window) {
    let Some(ns_window) = ns_window(window) else {
        return;
    };
    // SAFETY: a live NSWindow, on the main thread; nil makes the window
    // itself the first responder.
    unsafe {
        let _: bool = msg_send![ns_window, makeFirstResponder: std::ptr::null_mut::<AnyObject>()];
        let _: () = msg_send![ns_window, orderOut: std::ptr::null_mut::<AnyObject>()];
        // A window kept out of Hide (`keep_out_of_hide`) leaves hideTerm
        // hidden yet active; losing it, AppKit would bring back every window
        // Hide put away. Hiding again settles that.
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let hidden: bool = msg_send![app, isHidden];
        if hidden {
            let _: () = msg_send![app, hide: std::ptr::null_mut::<AnyObject>()];
        }
    }
}

/// Leaves `window` on screen when hideTerm is hidden (Cmd-H), and lets it
/// show while hideTerm is hidden without bringing the other windows back.
pub fn keep_out_of_hide(window: &Window) {
    let Some(ns_window) = ns_window(window) else {
        return;
    };
    // SAFETY: a live NSWindow, on the main thread.
    unsafe {
        let _: () = msg_send![ns_window, setCanHide: false];
    }
}

/// A rectangle as AppKit passes it, with the origin at the bottom left.
#[repr(C)]
#[derive(Clone, Copy)]
struct Rect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

// SAFETY: laid out as CGRect, which is a CGPoint and a CGSize of two
// doubles each.
unsafe impl Encode for Rect {
    const ENCODING: Encoding = Encoding::Struct(
        "CGRect",
        &[
            Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]),
            Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]),
        ],
    );
}

impl Rect {
    fn bounds(self) -> Bounds<Pixels> {
        Bounds::new(
            point(px(self.x as f32), px(self.y as f32)),
            size(px(self.width as f32), px(self.height as f32)),
        )
    }

    fn of(bounds: Bounds<Pixels>) -> Self {
        Self {
            x: f64::from(bounds.origin.x.as_f32()),
            y: f64::from(bounds.origin.y.as_f32()),
            width: f64::from(bounds.size.width.as_f32()),
            height: f64::from(bounds.size.height.as_f32()),
        }
    }
}

/// Moves `window`, and shrinks it where it is larger, onto the usable part
/// of the screen it is on, or of the main screen when it is on none: after
/// a display went away or its resolution went down. Leaves full-screen,
/// hidden and floating windows alone.
pub fn keep_on_screen(window: &Window) {
    let Some(ns_window) = ns_window(window) else {
        return;
    };
    // SAFETY: a live NSWindow and NSScreen, on the main thread.
    unsafe {
        let level: isize = msg_send![ns_window, level];
        let visible: bool = msg_send![ns_window, isVisible];
        let style: usize = msg_send![ns_window, styleMask];
        const FULL_SCREEN: usize = 1 << 14;
        if level != 0 || !visible || style & FULL_SCREEN != 0 {
            return;
        }
        let mut screen: *mut AnyObject = msg_send![ns_window, screen];
        if screen.is_null() {
            screen = msg_send![class!(NSScreen), mainScreen];
        }
        if screen.is_null() {
            return;
        }
        let area: Rect = msg_send![screen, visibleFrame];
        let frame: Rect = msg_send![ns_window, frame];
        let moved = crate::placement::inside(frame.bounds(), area.bounds());
        if moved != frame.bounds() {
            let _: () = msg_send![ns_window, setFrame: Rect::of(moved), display: true];
        }
    }
}

/// Blurs what shows through `window`'s translucent background by `radius`
/// points; 0 turns the blur off.
pub fn set_blur_radius(window: &Window, radius: u8) {
    let Some(ns_window) = ns_window(window) else {
        return;
    };
    // SAFETY: a live NSWindow, and plain AppKit and CoreGraphics calls on
    // the main thread.
    unsafe {
        let number: isize = msg_send![ns_window, windowNumber];
        CGSSetWindowBackgroundBlurRadius(CGSMainConnectionID(), number, i64::from(radius));
    }
}

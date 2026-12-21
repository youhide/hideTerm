//! What GPUI does not offer on macOS.

#![allow(unsafe_code)]

use std::ffi::c_void;

use gpui::Window;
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

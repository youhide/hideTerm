//! What GPUI does not offer on macOS.

#![allow(unsafe_code)]

use std::ffi::c_void;

use gpui::Window;
use objc2::rc::Retained;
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

/// Takes the keyboard focus from `window`'s views, before closing it.
///
/// On a Mac with a Touch Bar, AppKit watches the responder chain of the
/// focused window. GPUI frees the window's view on closing, before AppKit
/// stops watching it, and AppKit then throws an exception that ends the
/// application.
pub fn release_focus(window: &Window) {
    let Some(ns_window) = ns_window(window) else {
        return;
    };
    // SAFETY: a live NSWindow, on the main thread; nil makes the window
    // itself the first responder.
    unsafe {
        let _: bool = msg_send![ns_window, makeFirstResponder: std::ptr::null_mut::<AnyObject>()];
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

/// Another application, kept to give it the focus back later.
pub struct OtherApp(Retained<AnyObject>);

/// The application in front, unless it is hideTerm.
pub fn front_app() -> Option<OtherApp> {
    // SAFETY: plain AppKit calls on the main thread; the application is
    // retained before the autorelease pool can release it.
    unsafe {
        let workspace: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
        let app: *mut AnyObject = msg_send![workspace, frontmostApplication];
        let app = Retained::retain(app)?;
        let pid: i32 = msg_send![&*app, processIdentifier];
        (u32::try_from(pid).ok() != Some(std::process::id())).then_some(OtherApp(app))
    }
}

/// Brings `app` to the front, with the focus, and leaves hideTerm's windows
/// where they are.
pub fn activate(app: &OtherApp) {
    // SAFETY: `app` is a retained NSRunningApplication; no options means
    // only its own front window comes forward.
    unsafe {
        let _: bool = msg_send![&*app.0, activateWithOptions: 0usize];
    }
}

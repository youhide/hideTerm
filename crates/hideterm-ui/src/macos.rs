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

/// Blurs what shows through `window`'s translucent background by `radius`
/// points; 0 turns the blur off.
pub fn set_blur_radius(window: &Window, radius: u8) {
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return;
    };
    let view = handle.ns_view.as_ptr().cast::<AnyObject>();
    // SAFETY: `view` is the window's live NSView, and these are plain
    // AppKit and CoreGraphics calls on the main thread.
    unsafe {
        let ns_window: *mut AnyObject = msg_send![view, window];
        if ns_window.is_null() {
            return;
        }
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

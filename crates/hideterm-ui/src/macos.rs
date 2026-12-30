//! What GPUI does not offer on macOS.

#![allow(unsafe_code)]

use std::ffi::c_void;

use block2::{DynBlock, RcBlock};
use futures::channel::mpsc::UnboundedSender;
use gpui::{Bounds, Pixels, Window, point, px, size};
use objc2::encode::{Encode, Encoding};
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, DefinedClass, class, define_class, msg_send};
use objc2_foundation::{NSBundle, NSError, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotification,
    UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationResponse,
    UNNotificationSound, UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};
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

struct ClickIvars {
    clicked: UnboundedSender<String>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and the class does
    // not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "HideTermNotificationDelegate"]
    #[ivars = ClickIvars]
    struct NotificationDelegate;

    unsafe impl NSObjectProtocol for NotificationDelegate {}

    unsafe impl UNUserNotificationCenterDelegate for NotificationDelegate {
        // The user clicked a notification.
        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(
            &self,
            _center: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            done: &DynBlock<dyn Fn()>,
        ) {
            let tag = response.notification().request().identifier().to_string();
            let _ = self.ivars().clicked.unbounded_send(tag);
            done.call(());
        }

        // With no answer, macOS keeps a notification out of sight while
        // hideTerm is in front: it may be about another pane, or a test.
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _center: &UNUserNotificationCenter,
            _notification: &UNNotification,
            present: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            present.call((UNNotificationPresentationOptions::Banner
                | UNNotificationPresentationOptions::List
                | UNNotificationPresentationOptions::Sound,));
        }
    }
);

/// The system's notification center, which ends a program that asks for it
/// from outside an application bundle, as `cargo run` does.
fn notification_center() -> Option<Retained<UNUserNotificationCenter>> {
    if NSBundle::mainBundle().bundleIdentifier().is_none() {
        log::info!("no notifications: hideTerm runs from outside its bundle");
        return None;
    }
    Some(UNUserNotificationCenter::currentNotificationCenter())
}

/// Sends the tag of each notification the user clicks to `clicked`. Call it
/// as the application starts: a click can be what started it.
pub fn listen_for_notification_clicks(clicked: UnboundedSender<String>) {
    let Some(center) = notification_center() else {
        return;
    };
    let delegate = NotificationDelegate::alloc().set_ivars(ClickIvars { clicked });
    // SAFETY: NSObject's designated initializer.
    let delegate: Retained<NotificationDelegate> = unsafe { msg_send![super(delegate), init] };
    center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    // The center does not keep it alive, and it is needed until the end.
    std::mem::forget(delegate);
}

/// Shows a notification, asking the user first if they were never asked.
pub fn notify(tag: String, title: String, body: String, sound: bool) {
    fn failed(what: &str, error: *mut NSError) -> bool {
        // SAFETY: null, or an error that lives through the callback.
        let error = unsafe { error.as_ref() };
        if let Some(error) = error {
            log::warn!("{what}: {}", error.localizedDescription());
        }
        error.is_some()
    }

    autoreleasepool(|_| {
        let Some(center) = notification_center() else {
            return;
        };
        // Answered at once when the user has already decided.
        let allowed = RcBlock::new(move |granted: Bool, error: *mut NSError| {
            if failed("notifications are not allowed", error) || !granted.as_bool() {
                return;
            }
            let content = UNMutableNotificationContent::new();
            content.setTitle(&NSString::from_str(&title));
            content.setBody(&NSString::from_str(&body));
            if sound {
                content.setSound(Some(&UNNotificationSound::defaultSound()));
            }
            let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
                &NSString::from_str(&tag),
                &content,
                None,
            );
            let sent = RcBlock::new(|error: *mut NSError| {
                failed("could not show a notification", error);
            });
            UNUserNotificationCenter::currentNotificationCenter()
                .addNotificationRequest_withCompletionHandler(&request, Some(&sent));
        });
        center.requestAuthorizationWithOptions_completionHandler(
            UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
            &allowed,
        );
    });
}

/// Keeps AppKit from opening the command line's arguments as files: in
/// `hideterm -e vim notes.txt` it would hand hideTerm `notes.txt` to run.
/// Call before the application starts.
pub fn leave_arguments_alone() {
    // SAFETY: plain Foundation calls with live strings; the defaults keep
    // what they are given.
    unsafe {
        let string = |text: &std::ffi::CStr| -> *mut AnyObject {
            msg_send![class!(NSString), stringWithUTF8String: text.as_ptr()]
        };
        let values: *mut AnyObject = msg_send![
            class!(NSDictionary),
            dictionaryWithObject: string(c"NO"),
            forKey: string(c"NSTreatUnknownArgumentsAsOpen")
        ];
        let defaults: *mut AnyObject = msg_send![class!(NSUserDefaults), standardUserDefaults];
        let _: () = msg_send![defaults, registerDefaults: values];
    }
}

/// Whether the file at `path` was downloaded and nobody allowed it to run
/// yet: macOS marks it, and clears it with a flag once the user agrees.
pub fn is_quarantined(path: &str) -> bool {
    /// The user agreed to open it (`QTN_FLAG_USER_APPROVED`).
    const APPROVED: u32 = 0x40;
    let Ok(path) = std::ffi::CString::new(path) else {
        return true;
    };
    let mut mark = [0u8; 256];
    // SAFETY: both strings end in NUL and the buffer has the size given.
    let length = unsafe {
        libc::getxattr(
            path.as_ptr(),
            c"com.apple.quarantine".as_ptr(),
            mark.as_mut_ptr().cast(),
            mark.len(),
            0,
            0,
        )
    };
    let Ok(length) = usize::try_from(length) else {
        // Not marked: made here.
        return false;
    };
    // `flags;time;program;id`, the flags in hexadecimal.
    let flags = std::str::from_utf8(&mark[..length])
        .ok()
        .and_then(|mark| mark.split(';').next())
        .and_then(|flags| u32::from_str_radix(flags, 16).ok());
    flags.is_none_or(|flags| flags & APPROVED == 0)
}

/// The processes `pid` started, from the system's process information:
/// two calls per process, rather than a look at every process.
pub fn child_processes(pid: u32) -> Vec<hideterm_mux::Child> {
    let Ok(parent) = libc::pid_t::try_from(pid) else {
        return Vec::new();
    };
    let mut pids = vec![0 as libc::pid_t; 512];
    let bytes = libc::c_int::try_from(pids.len() * std::mem::size_of::<libc::pid_t>())
        .unwrap_or(libc::c_int::MAX);
    // SAFETY: the buffer holds `bytes` bytes, as the call is told.
    let count = unsafe { libc::proc_listchildpids(parent, pids.as_mut_ptr().cast(), bytes) };
    let Ok(count) = usize::try_from(count) else {
        return Vec::new();
    };
    pids.truncate(count.min(pids.len()));
    pids.into_iter()
        .filter(|&child| child > 0)
        .filter_map(|child| {
            // SAFETY: proc_bsdinfo is plain data, for which zeros are valid.
            let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
            let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
            // SAFETY: `info` is `size` bytes, as the call is told.
            let read = unsafe {
                libc::proc_pidinfo(
                    child,
                    libc::PROC_PIDTBSDINFO,
                    0,
                    (&raw mut info).cast(),
                    size,
                )
            };
            // A process that ended meanwhile, or another's parent's child.
            if read != size || info.pbi_ppid != pid {
                return None;
            }
            let text = |chars: &[libc::c_char]| {
                let bytes: Vec<u8> = chars
                    .iter()
                    .take_while(|&&c| c != 0)
                    .map(|&c| c as u8)
                    .collect();
                String::from_utf8_lossy(&bytes).into_owned()
            };
            let name = Some(text(&info.pbi_name))
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| text(&info.pbi_comm));
            Some(hideterm_mux::Child {
                pid: child as u32,
                start: info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec,
                name,
            })
        })
        .collect()
}

/// What `window` looks like on the screen, as macOS draws it: the title bar,
/// the buttons and the round corners, without the shadow or anything over
/// it. An app may see its own windows without the permission to record the
/// screen.
#[cfg(feature = "pictures")]
pub fn picture_of(window: &Window) -> Option<image::RgbaImage> {
    #[repr(C)]
    struct Image(c_void);
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        static CGRectNull: Rect;
        fn CGWindowListCreateImage(bounds: Rect, list: u32, window: u32, image: u32) -> *mut Image;
        fn CGImageGetWidth(image: *mut Image) -> usize;
        fn CGImageGetHeight(image: *mut Image) -> usize;
        fn CGImageGetBytesPerRow(image: *mut Image) -> usize;
        fn CGImageGetBitsPerPixel(image: *mut Image) -> usize;
        fn CGImageGetDataProvider(image: *mut Image) -> *mut c_void;
        fn CGDataProviderCopyData(provider: *mut c_void) -> *mut c_void;
        fn CGImageRelease(image: *mut Image);
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFDataGetBytePtr(data: *mut c_void) -> *const u8;
        fn CFDataGetLength(data: *mut c_void) -> isize;
        fn CFRelease(object: *mut c_void);
    }
    /// `kCGWindowListOptionIncludingWindow`: that window alone.
    const THE_WINDOW: u32 = 1 << 3;
    /// `kCGWindowImageBoundsIgnoreFraming | kCGWindowImageBestResolution`.
    const NO_SHADOW_SHARPEST: u32 = 1 | 1 << 3;

    let ns_window = ns_window(window)?;
    // SAFETY: a live NSWindow, on the main thread. What Create and Copy
    // return is ours to release, once its bytes are copied.
    let (width, height, row, bytes) = unsafe {
        let number: isize = msg_send![ns_window, windowNumber];
        let number = u32::try_from(number).ok()?;
        let image = CGWindowListCreateImage(CGRectNull, THE_WINDOW, number, NO_SHADOW_SHARPEST);
        if image.is_null() {
            return None;
        }
        let (width, height) = (CGImageGetWidth(image), CGImageGetHeight(image));
        let (row, bits) = (CGImageGetBytesPerRow(image), CGImageGetBitsPerPixel(image));
        let data = CGDataProviderCopyData(CGImageGetDataProvider(image));
        CGImageRelease(image);
        if data.is_null() {
            return None;
        }
        let length = usize::try_from(CFDataGetLength(data)).unwrap_or_default();
        let bytes = std::slice::from_raw_parts(CFDataGetBytePtr(data), length).to_vec();
        CFRelease(data);
        if bits != 32 {
            return None;
        }
        (width, height, row, bytes)
    };
    let mut picture = image::RgbaImage::new(width.try_into().ok()?, height.try_into().ok()?);
    for (from, to) in bytes.chunks(row).zip(picture.rows_mut()) {
        for (from, to) in from.as_chunks::<4>().0.iter().zip(to) {
            // Blue first, and each color already multiplied by the opacity.
            let [blue, green, red, alpha] = *from;
            let plain = |color: u8| match alpha {
                0 => 0,
                _ => (u32::from(color) * 255 / u32::from(alpha)).min(255) as u8,
            };
            to.0 = [plain(red), plain(green), plain(blue), alpha];
        }
    }
    Some(picture)
}

#[cfg(test)]
mod tests {
    #[test]
    fn lists_the_children_of_this_process() {
        let mut sleep = std::process::Command::new("sleep")
            .arg("5")
            .spawn()
            .unwrap();
        let children = super::child_processes(std::process::id());
        sleep.kill().unwrap();
        let _ = sleep.wait();
        assert!(
            children
                .iter()
                .any(|child| child.pid == sleep.id() && child.name == "sleep"),
            "{children:?}"
        );
    }
}

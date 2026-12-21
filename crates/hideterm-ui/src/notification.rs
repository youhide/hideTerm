//! Desktop notifications.

use std::time::Duration;

use gpui::{App, AsyncApp};

/// hideTerm's identity: the bundle identifier on macOS, the application
/// user model ID on Windows. Notifications carry it, for the system to show
/// hideTerm's name and icon.
#[cfg_attr(all(unix, not(target_os = "macos")), allow(dead_code))]
const APP_ID: &str = "io.github.youhide.hideterm";

/// Shows a desktop notification. Sending it can block, so it happens in
/// the background; a failure is only logged.
pub fn show(title: String, body: String, cx: &App) {
    let sound = cx
        .global::<crate::app_state::AppState>()
        .config
        .settings()
        .notifications
        .sound;
    cx.background_executor()
        .spawn(async move {
            identify();
            let mut notification = notify_rust::Notification::new();
            notification.summary(&title).body(&body).appname("hideTerm");
            // The system's own notification sound: left out, macOS plays
            // none and Windows marks the notification silent.
            if sound {
                #[cfg(target_os = "macos")]
                notification.sound_name("NSUserNotificationDefaultSoundName");
                #[cfg(windows)]
                notification.sound_name("Default");
                #[cfg(all(unix, not(target_os = "macos")))]
                notification.sound_name("message-new-instant");
            } else {
                #[cfg(all(unix, not(target_os = "macos")))]
                notification.hint(notify_rust::Hint::SuppressSound(true));
            }
            #[cfg(all(unix, not(target_os = "macos")))]
            {
                notification.hint(notify_rust::Hint::DesktopEntry("hideterm".into()));
                if let Some(icon) = crate::icon::icon_file() {
                    notification.icon(&icon.to_string_lossy());
                }
            }
            #[cfg(windows)]
            notification.app_id(APP_ID);
            if let Err(error) = notification.show() {
                log::warn!("could not show a notification: {error}");
            }
        })
        .detach();
}

/// Sends a sample notification in a few seconds, time enough to switch to
/// another app: macOS shows no banner over the app that sent it.
pub fn send_test(cx: &mut App) {
    cx.spawn(async move |cx: &mut AsyncApp| {
        cx.background_executor().timer(Duration::from_secs(3)).await;
        cx.update(|cx| {
            show(
                "hideTerm".into(),
                "This is how notifications look and sound.".into(),
                cx,
            );
        });
    })
    .detach();
}

/// Tells the system who sends the notifications, once. Left alone, they
/// would come from Finder on macOS and from PowerShell on Windows, with
/// their names and icons.
fn identify() {
    static DONE: std::sync::Once = std::sync::Once::new();
    DONE.call_once(|| {
        #[cfg(target_os = "macos")]
        if let Err(error) = notify_rust::set_application(APP_ID) {
            log::warn!("could not send notifications as hideTerm: {error}");
        }
        #[cfg(windows)]
        register_app_id();
    });
}

/// Registers hideTerm's application user model ID with its name and icon,
/// as Windows asks of an application that is not a package before it
/// sends notifications.
#[cfg(windows)]
fn register_app_id() {
    use std::os::windows::process::CommandExt as _;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let key = format!(r"HKCU\Software\Classes\AppUserModelId\{APP_ID}");
    let mut values = vec![("DisplayName", "hideTerm".to_owned())];
    if let Some(icon) = crate::icon::icon_file() {
        values.push(("IconUri", icon.to_string_lossy().into_owned()));
    }
    for (name, value) in values {
        let added = std::process::Command::new("reg")
            .args(["add", &key, "/v", name, "/t", "REG_SZ", "/d", &value, "/f"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        if !added.is_ok_and(|output| output.status.success()) {
            log::warn!("could not register hideTerm for notifications");
            return;
        }
    }
}

/// What the notification for a finished command says: its title and body.
pub fn command_finished(
    command: Option<&str>,
    status: i32,
    duration: Duration,
    pane_title: &str,
) -> (String, String) {
    let title = if status == 0 {
        "Command finished".to_owned()
    } else {
        format!("Command failed with status {status}")
    };
    let what = command.unwrap_or(pane_title);
    (
        title,
        format!("{what}\nRan for {}", human_duration(duration)),
    )
}

/// `42 s`, `3 min 5 s`, `1 h 2 min`.
pub fn human_duration(duration: Duration) -> String {
    let seconds = duration.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match (hours, minutes) {
        (0, 0) => format!("{seconds} s"),
        (0, _) if seconds == 0 => format!("{minutes} min"),
        (0, _) => format!("{minutes} min {seconds} s"),
        (_, 0) => format!("{hours} h"),
        _ => format!("{hours} h {minutes} min"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_read_naturally() {
        let text = |s| human_duration(Duration::from_secs(s));
        assert_eq!(text(42), "42 s");
        assert_eq!(text(120), "2 min");
        assert_eq!(text(185), "3 min 5 s");
        assert_eq!(text(3600), "1 h");
        assert_eq!(text(3725), "1 h 2 min");
    }

    #[test]
    fn says_which_command_ended_and_how() {
        let (title, body) =
            command_finished(Some("make test"), 2, Duration::from_secs(75), "~/code");
        assert_eq!(title, "Command failed with status 2");
        assert_eq!(body, "make test\nRan for 1 min 15 s");
        let (title, body) = command_finished(None, 0, Duration::from_secs(12), "~/code");
        assert_eq!(title, "Command finished");
        assert_eq!(body, "~/code\nRan for 12 s");
    }
}

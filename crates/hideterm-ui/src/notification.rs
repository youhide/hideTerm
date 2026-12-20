//! Desktop notifications.

use std::time::Duration;

use gpui::App;

/// Shows a desktop notification. Sending it can block, so it happens in
/// the background; a failure is only logged.
pub fn show(title: String, body: String, cx: &App) {
    cx.background_executor()
        .spawn(async move {
            let mut notification = notify_rust::Notification::new();
            notification.summary(&title).body(&body).appname("hideTerm");
            #[cfg(all(unix, not(target_os = "macos")))]
            if let Some(icon) = crate::icon::icon_file() {
                notification.icon(&icon.to_string_lossy());
            }
            if let Err(error) = notification.show() {
                log::warn!("could not show a notification: {error}");
            }
        })
        .detach();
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

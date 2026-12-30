//! Desktop notifications.
//!
//! Each system has its own way to send one with a sound and to learn that it
//! was clicked: UserNotifications on macOS, toasts on Windows, and the
//! desktop's notification service on Linux. A click comes back as the tag
//! the notification was sent with.

use std::time::Duration;

use futures::StreamExt as _;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui::{App, Global};

use crate::terminal_view::SessionId;

/// hideTerm's identity for Windows, the application user model ID.
/// Notifications carry it, for the system to show hideTerm's name and icon.
#[cfg(windows)]
const APP_ID: &str = "io.github.youhide.hideterm";

/// The longest title and body shown, in characters.
const MAX_TITLE: usize = 120;
const MAX_BODY: usize = 500;

/// How many notifications a pane shows one by one in [`BURST`]; the rest
/// wait and become one.
const FEW: usize = 3;
const BURST: Duration = Duration::from_secs(10);
/// The longest wait between the summaries of a pane that goes on and on.
const LONGEST_BURST: Duration = Duration::from_secs(60);

struct Notifications {
    /// Tells this run's notifications from an earlier one's, which can still
    /// be on the screen.
    run: String,
    clicked: UnboundedSender<String>,
}

impl Global for Notifications {}

/// Gets ready to send notifications and to answer their clicks.
pub fn init(cx: &mut App) {
    let (clicked, mut clicks) = unbounded::<String>();
    #[cfg(target_os = "macos")]
    crate::macos::listen_for_notification_clicks(clicked.clone());
    let started = std::time::SystemTime::UNIX_EPOCH
        .elapsed()
        .unwrap_or_default();
    cx.set_global(Notifications {
        run: format!("{:x}", started.as_nanos()),
        clicked,
    });
    cx.spawn(async move |cx| {
        while let Some(tag) = clicks.next().await {
            cx.update(|cx| {
                let about = session_of(&tag, &cx.global::<Notifications>().run);
                crate::workspace::show_session(about, cx);
            });
        }
    })
    .detach();
}

/// What a click on a notification brings back.
fn tag(run: &str, about: Option<SessionId>) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SENT: AtomicU64 = AtomicU64::new(0);
    // Two with the same tag would replace one another.
    let number = SENT.fetch_add(1, Ordering::Relaxed);
    let about = about.map_or_else(|| "none".to_owned(), |id| id.0.to_string());
    format!("{run}/{about}/{number}")
}

/// The session the notification with this tag is about, if it is one of
/// this `run`'s.
fn session_of(tag: &str, run: &str) -> Option<SessionId> {
    let mut parts = tag.split('/');
    (parts.next() == Some(run)).then_some(())?;
    parts.next()?.parse().ok().map(SessionId)
}

/// Shows a desktop notification; a click on it goes to the session it is
/// `about`. Sending it can block, so it happens in the background; a
/// failure is only logged.
pub fn show(title: &str, body: &str, about: Option<SessionId>, cx: &App) {
    let sound = cx
        .global::<crate::app_state::AppState>()
        .config
        .settings()
        .notifications
        .sound;
    let state = cx.global::<Notifications>();
    let tag = tag(&state.run, about);
    let clicked = state.clicked.clone();
    let title = clean(title, MAX_TITLE).replace('\n', " ");
    let body = clean(body, MAX_BODY);
    cx.background_executor()
        .spawn(async move { send(tag, title, body, sound, clicked) })
        .detach();
}

/// `text` as it can be shown: programs write some of it. Without control
/// characters and the marks that turn the direction of what follows, and no
/// longer than `most` characters.
fn clean(text: &str, most: usize) -> String {
    let mut shown: String = text
        .trim()
        .chars()
        .map(|c| if c == '\t' { ' ' } else { c })
        .filter(|c| *c == '\n' || !c.is_control())
        .filter(|c| !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .take(most + 1)
        .collect();
    if let Some((end, _)) = shown.char_indices().nth(most) {
        shown.truncate(end);
        shown.push('…');
    }
    shown
}

#[cfg(target_os = "macos")]
fn send(tag: String, title: String, body: String, sound: bool, _: UnboundedSender<String>) {
    crate::macos::notify(tag, title, body, sound);
}

#[cfg(windows)]
fn send(tag: String, title: String, body: String, sound: bool, clicked: UnboundedSender<String>) {
    use tauri_winrt_notification::{Sound, Toast};

    static REGISTERED: std::sync::Once = std::sync::Once::new();
    REGISTERED.call_once(register_app_id);
    let shown = Toast::new(APP_ID)
        .title(&title)
        .text1(&body)
        .sound(sound.then_some(Sound::Default))
        .on_activated(move |_| {
            let _ = clicked.unbounded_send(tag.clone());
            Ok(())
        })
        .show();
    if let Err(error) = shown {
        log::warn!("could not show a notification: {error}");
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn send(tag: String, title: String, body: String, sound: bool, clicked: UnboundedSender<String>) {
    use notify_rust::{Hint, Notification, NotificationResponse};
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Notifications whose click is waited for. A desktop can keep them for
    /// days, and each has a thread.
    const MOST_WAITING: usize = 32;
    static WAITING: AtomicUsize = AtomicUsize::new(0);

    // Some desktops take `<b>` or a link in the body for markup.
    let markup =
        notify_rust::get_capabilities().is_ok_and(|can| can.iter().any(|one| one == "body-markup"));
    let body = if markup { without_markup(&body) } else { body };
    let mut notification = Notification::new();
    notification
        .summary(&title)
        .body(&body)
        .appname("hideTerm")
        .hint(Hint::DesktopEntry("hideterm".into()))
        // The name the standard gives to a click on the notification itself.
        .action("default", "Show");
    if sound {
        notification.sound_name("message-new-instant");
    } else {
        notification.hint(Hint::SuppressSound(true));
    }
    if let Some(icon) = crate::icon::icon_file() {
        notification.icon(&icon.to_string_lossy());
    }
    let shown = match notification.show() {
        Ok(shown) => shown,
        Err(error) => {
            log::warn!("could not show a notification: {error}");
            return;
        }
    };
    if WAITING.fetch_add(1, Ordering::Relaxed) >= MOST_WAITING {
        WAITING.fetch_sub(1, Ordering::Relaxed);
        return;
    }
    let waiting = std::thread::Builder::new()
        .name("notification".into())
        .spawn(move || {
            let waited = shown.wait_for_response(|response: &NotificationResponse| {
                if response.is_default_action() {
                    let _ = clicked.unbounded_send(tag);
                }
            });
            if let Err(error) = waited {
                log::debug!("no answer to a notification: {error}");
            }
            WAITING.fetch_sub(1, Ordering::Relaxed);
        });
    if let Err(error) = waiting {
        WAITING.fetch_sub(1, Ordering::Relaxed);
        log::debug!("cannot wait for a notification's click: {error}");
    }
}

/// `body` for a desktop that reads markup, to show it as it was written.
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
fn without_markup(body: &str) -> String {
    body.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Sends a sample notification, at once.
pub fn send_test(cx: &App) {
    show(
        "Test notification",
        "This is how hideTerm's notifications look and sound.",
        None,
        cx,
    );
}

/// Keeps a pane from flooding the desktop: past a few, its notifications
/// are held back and become one.
#[derive(Debug, Default)]
pub struct Burst {
    sent: usize,
    held: usize,
    last: Option<(String, String)>,
    /// How long the current wait is; zero outside a burst.
    wait: Duration,
}

impl Burst {
    /// Takes a notification: gives it back if it is to be shown now, and how
    /// long to wait before calling [`Burst::ended`] if a wait starts.
    pub fn add(
        &mut self,
        title: String,
        body: String,
    ) -> (Option<(String, String)>, Option<Duration>) {
        let starts = self.wait.is_zero().then(|| {
            self.wait = BURST;
            BURST
        });
        if self.sent < FEW {
            self.sent += 1;
            return (Some((title, body)), starts);
        }
        self.held += 1;
        self.last = Some((title, body));
        (None, starts)
    }

    /// The wait is over: what to show for those held back in the pane named
    /// `pane`, and the next wait, if the burst goes on.
    pub fn ended(&mut self, pane: &str) -> (Option<(String, String)>, Option<Duration>) {
        let Some((title, body)) = self.last.take() else {
            *self = Self::default();
            return (None, None);
        };
        let held = std::mem::take(&mut self.held);
        self.wait = (self.wait * 2).min(LONGEST_BURST);
        let shown = if held == 1 {
            (title, body)
        } else {
            (
                format!("{held} more notifications"),
                format!("{pane}\nThe last one: {title}"),
            )
        };
        (Some(shown), Some(self.wait))
    }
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

    #[test]
    fn a_click_goes_to_its_session_and_only_in_the_run_that_sent_it() {
        let sent = tag("run1", Some(SessionId(7)));
        assert_ne!(sent, tag("run1", Some(SessionId(7))));
        assert_eq!(session_of(&sent, "run1"), Some(SessionId(7)));
        assert_eq!(session_of(&sent, "run2"), None);
        assert_eq!(session_of(&tag("run1", None), "run1"), None);
        assert_eq!(session_of("run1", "run1"), None);
    }

    #[test]
    fn what_programs_write_is_shown_as_text() {
        assert_eq!(clean(" a\u{1b}[1m\tb\nc\u{202e}d ", 100), "a[1m b\ncd");
        assert_eq!(clean("áéíóú", 3), "áéí…");
        assert_eq!(clean("áéí", 3), "áéí");
        assert_eq!(
            without_markup(r#"<a href="x">Approve</a> R&D"#),
            r#"&lt;a href="x"&gt;Approve&lt;/a&gt; R&amp;D"#
        );
    }

    #[test]
    fn a_burst_becomes_one_notification() {
        let mut burst = Burst::default();
        let mut add = |n: usize| burst.add(format!("t{n}"), "b".into());
        assert_eq!(add(1), (Some(("t1".into(), "b".into())), Some(BURST)));
        for n in 2..=FEW {
            assert_eq!(add(n), (Some((format!("t{n}"), "b".into())), None));
        }
        for n in 0..50 {
            assert_eq!(add(n), (None, None));
        }
        let (shown, wait) = burst.ended("~/code");
        let (title, body) = shown.unwrap();
        assert_eq!(title, "50 more notifications");
        assert_eq!(body, "~/code\nThe last one: t49");
        assert_eq!(wait, Some(BURST * 2));

        // It goes on: still one at a time, less and less often.
        assert_eq!(burst.add("x".into(), "y".into()), (None, None));
        let (shown, wait) = burst.ended("~/code");
        assert_eq!(shown, Some(("x".into(), "y".into())));
        assert_eq!(wait, Some(BURST * 4));
        burst.add("x".into(), "y".into());
        assert_eq!(burst.ended("~/code").1, Some(LONGEST_BURST));

        // Quiet again: the next one shows at once.
        assert_eq!(burst.ended("~/code"), (None, None));
        assert!(burst.add("x".into(), "y".into()).0.is_some());
    }
}

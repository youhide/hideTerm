//! Running what another program hands hideTerm: `hideterm -e <program>`,
//! and on macOS a script opened with hideTerm (`open -a hideTerm <file>`).
//!
//! Each request runs once, in a new tab of the window in front. Nothing here
//! is saved: a window shown again at the next start shows the shells still
//! running, and never starts a command over.

use std::ffi::OsString;

use futures::StreamExt;
use futures::channel::mpsc::{UnboundedReceiver, unbounded};
use gpui::App;
use hideterm_mux::OpenRequest;

use crate::OpeningWindow;
use crate::sessions::SERVER_ARG;
use crate::workspace::Workspace;

/// The argument the program to run follows, as in xterm and most others.
const RUN_ARG: &str = "-e";
const VERSION_ARG: &str = "--version";

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
pub enum Launch {
    /// The app, as opened from its icon.
    App,
    /// The session server.
    Server,
    /// Its version, on the standard output, and nothing else.
    Version,
    /// The app, running this program with these arguments in a new tab.
    Run(Vec<String>),
}

/// Reads the command line, without the executable's own name. Everything
/// after `-e` belongs to the program and is not looked at.
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Launch, String> {
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if arg == SERVER_ARG {
            return Ok(Launch::Server);
        }
        if arg == VERSION_ARG {
            return Ok(Launch::Version);
        }
        if arg == RUN_ARG {
            let command = args
                .map(|arg| {
                    arg.into_string()
                        .map_err(|arg| format!("{} is not valid Unicode", arg.display()))
                })
                .collect::<Result<Vec<_>, _>>()?;
            return match command.first() {
                Some(program) if !program.is_empty() => Ok(Launch::Run(command)),
                _ => Err(format!("{RUN_ARG} needs a program to run")),
            };
        }
    }
    Ok(Launch::App)
}

/// A request to run, or why it must not.
pub type Opened = Result<OpenRequest, String>;

/// Requests on their way to the app.
pub struct Requests {
    /// For the files macOS asks to open.
    #[cfg(target_os = "macos")]
    sender: futures::channel::mpsc::UnboundedSender<Opened>,
    receiver: UnboundedReceiver<Opened>,
}

impl Requests {
    /// The requests of a hideTerm about to open, `command` first. `None` if
    /// a hideTerm already open took the command instead.
    pub fn start(command: Option<Vec<String>>) -> Option<Self> {
        let request = command.map(|command| OpenRequest {
            command,
            directory: std::env::current_dir().ok(),
        });
        if let Some(request) = &request
            && let Ok(name) = hideterm_mux::app_socket()
            && hideterm_mux::hand_over(name, request)
        {
            return None;
        }
        let (sender, receiver) = unbounded();
        if let Some(request) = request {
            let _ = sender.unbounded_send(Ok(request));
        }
        let taking = sender.clone();
        let listening = hideterm_mux::app_socket()
            .map_err(anyhow::Error::from)
            .and_then(|name| {
                hideterm_mux::listen(name, move |request| {
                    taking.unbounded_send(Ok(request)).is_ok()
                })
            });
        if let Err(error) = listening {
            log::warn!("{RUN_ARG} will open another hideTerm: {error:#}");
        }
        Some(Self {
            #[cfg(target_os = "macos")]
            sender,
            receiver,
        })
    }

    /// Takes the files macOS asks hideTerm to open.
    #[cfg(target_os = "macos")]
    pub fn take_files(&self, app: &gpui::Application) {
        let sender = self.sender.clone();
        app.on_open_urls(move |urls| {
            for url in urls {
                let _ = sender.unbounded_send(opened_file(&url));
            }
        });
    }

    /// What was asked for before the app was ready.
    pub fn waiting(&mut self) -> Vec<Opened> {
        std::iter::from_fn(|| self.receiver.try_recv().ok()).collect()
    }

    /// Runs `asked`, then the rest as it comes, once the windows of `opening`
    /// are there to take the tabs.
    pub fn serve(self, asked: Vec<Opened>, opening: Vec<OpeningWindow>, cx: &mut App) {
        let mut requests = futures::stream::iter(asked).chain(self.receiver);
        cx.spawn(async move |cx| {
            for window in opening {
                if let Err(error) = window.await {
                    log::error!("could not open a window: {error:#}");
                }
            }
            while let Some(opened) = requests.next().await {
                // The next one goes to the window this one opens.
                if let Some(window) = cx.update(|cx| open(opened, cx))
                    && let Err(error) = window.await
                {
                    log::error!("could not open a window: {error:#}");
                }
            }
        })
        .detach();
    }
}

/// Runs `opened` in a new tab of the terminal window in front, or in a new
/// window, which it returns, and brings it to the front.
fn open(opened: Opened, cx: &mut App) -> Option<OpeningWindow> {
    match &opened {
        // The arguments may hold secrets, and stay out of the log.
        Ok(request) => log::info!(
            "opening {:?}, which another program asked for",
            request.command.first()
        ),
        Err(refusal) => log::warn!("{refusal}"),
    }
    // Front to back where the system says; on X11 it does not.
    let mut windows = cx.window_stack().unwrap_or_default();
    for window in cx.windows() {
        if !windows.contains(&window) {
            windows.push(window);
        }
    }
    let front = windows
        .into_iter()
        .filter(|window| !crate::hotkey::is(*window, cx))
        .filter_map(|window| window.downcast::<Workspace>())
        .find(|window| {
            window
                .read(cx)
                .is_ok_and(|workspace| !workspace.is_closing())
        });
    let opened = match front {
        Some(window) => {
            // Kept here until the window has it: a window closing meanwhile
            // must not take the request with it.
            let mut waiting = Some(opened);
            let _ = window.update(cx, |workspace, window, cx| {
                if let Some(opened) = waiting.take() {
                    workspace.open_request(opened, window, cx);
                    window.activate_window();
                }
            });
            waiting
        }
        None => Some(opened),
    };
    cx.activate(true);
    opened.map(|opened| crate::open_window_for(opened, cx))
}

/// The request to run the file at `url`, if macOS lets it run.
#[cfg(target_os = "macos")]
fn opened_file(url: &str) -> Opened {
    let path = hideterm_core::path_of_file_url(url)
        .ok_or_else(|| format!("hideTerm cannot open {url}: only files on this Mac"))?;
    if !std::path::Path::new(&path).is_file() {
        return Err(format!("hideTerm cannot run {path}: it is not a file"));
    }
    if crate::macos::is_quarantined(&path) {
        return Err(format!(
            "{path} came from the internet and was not run. If you trust it, allow it in System \
             Settings, Privacy & Security, or run it from a shell."
        ));
    }
    Ok(OpenRequest {
        command: vec![path],
        directory: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launch(args: &[&str]) -> Result<Launch, String> {
        parse(args.iter().map(OsString::from))
    }

    fn run(args: &[&str]) -> Result<Launch, String> {
        Ok(Launch::Run(
            args.iter().map(|arg| arg.to_string()).collect(),
        ))
    }

    #[test]
    fn everything_after_the_flag_is_the_programs() {
        assert_eq!(launch(&["-e", "vim", "a b"]), run(&["vim", "a b"]));
        assert_eq!(
            launch(&["-e", "git", VERSION_ARG]),
            run(&["git", VERSION_ARG])
        );
        assert_eq!(
            launch(&["-e", "docker", "exec", "-e", "A=1", "", SERVER_ARG]),
            run(&["docker", "exec", "-e", "A=1", "", SERVER_ARG])
        );
    }

    #[test]
    fn without_the_flag_nothing_runs() {
        assert_eq!(launch(&[]), Ok(Launch::App));
        assert_eq!(launch(&["vim", "file"]), Ok(Launch::App));
        assert_eq!(launch(&[SERVER_ARG]), Ok(Launch::Server));
        assert_eq!(launch(&[VERSION_ARG]), Ok(Launch::Version));
    }

    #[test]
    fn the_flag_needs_a_program() {
        assert!(launch(&["-e"]).is_err());
        assert!(launch(&["-e", ""]).is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn only_files_macos_trusts_run() {
        let dir = std::env::temp_dir().join(format!("hideterm-opened-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a script.command");
        std::fs::write(&file, "#!/bin/sh\n").unwrap();
        let path = file.display().to_string();
        let url = format!("file://{}", path.replace(' ', "%20"));
        assert_eq!(opened_file(&url).unwrap().command, [path.as_str()]);

        let quarantine = |value: &str| {
            let done = std::process::Command::new("xattr")
                .args(["-w", "com.apple.quarantine", value, &path])
                .status()
                .unwrap();
            assert!(done.success());
        };
        quarantine("0083;00000000;Safari;");
        assert!(opened_file(&url).is_err());
        // The user allowed it.
        quarantine("00c3;00000000;Safari;");
        assert!(opened_file(&url).is_ok());

        assert!(opened_file(&format!("file://{}", dir.display())).is_err());
        assert!(opened_file("https://example.com/a.command").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

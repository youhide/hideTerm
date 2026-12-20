//! Runs real processes in a pane and checks what reaches the screen. This
//! exercises the native PTY of each platform, ConPTY included.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use hideterm_mux::{Pane, PaneEvent, PtySize, SpawnOptions};

const SIZE: PtySize = PtySize { cols: 80, rows: 24 };

#[cfg(unix)]
fn echo(text: &str) -> Vec<&str> {
    vec!["echo", text]
}
#[cfg(windows)]
fn echo(text: &str) -> Vec<&str> {
    vec!["cmd.exe", "/C", "echo", text]
}

/// A command that sets the title to `hideterm-title` with OSC 2.
#[cfg(unix)]
const SET_TITLE: &[&str] = &["printf", "\\033]2;hideterm-title\\007"];
#[cfg(windows)]
const SET_TITLE: &[&str] = &[
    "powershell.exe",
    "-NoProfile",
    "-Command",
    // Windows PowerShell 5 has no `e escape, so build the bytes by hand.
    "Write-Host -NoNewline ([char]27 + ']2;hideterm-title' + [char]7)",
];

/// Waits until `pane`'s screen contains `text`, or fails with what it shows.
fn wait_for_text(pane: &Pane, events: &mpsc::Receiver<PaneEvent>, text: &str) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        let _ = events.recv_timeout(Duration::from_millis(100));
        if pane
            .terminal()
            .screen_lines()
            .iter()
            .any(|l| l.contains(text))
        {
            return;
        }
    }
    panic!(
        "{text:?} never reached the screen: {:#?}",
        pane.terminal().screen_lines()
    );
}

#[test]
fn processes_get_the_environment_and_directory_asked_for() {
    #[cfg(unix)]
    let argv = ["sh", "-c", "echo \"$HIDETERM_TEST:$(pwd)\""];
    #[cfg(windows)]
    let argv = ["cmd.exe", "/C", "echo %HIDETERM_TEST%:%CD%"];
    let dir = std::env::temp_dir().join(format!("hideterm-cwd-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create a directory to start in");
    let options = SpawnOptions {
        working_directory: Some(dir.clone()),
        env: vec![("HIDETERM_TEST".into(), "env-ok".into())],
        ..SpawnOptions::command(&argv)
    };
    let (tx, rx) = mpsc::channel();
    // Wide enough that the directory's full path, long on macOS, stays on
    // one line.
    let wide = PtySize {
        cols: 400,
        rows: 24,
    };
    let pane = Pane::spawn(&options, wide, move |event| {
        let _ = tx.send(event);
    })
    .expect("spawn a shell in a pane");
    // The directory's name is enough, and avoids the symlinks (macOS) and
    // short names (Windows) a full path can come back with.
    wait_for_text(&pane, &rx, "env-ok:");
    wait_for_text(&pane, &rx, &format!("hideterm-cwd-{}", std::process::id()));
    drop(pane);
    let _ = std::fs::remove_dir(&dir);
}

#[cfg(unix)]
#[test]
fn the_working_directory_is_known() {
    let dir = std::env::temp_dir().join(format!("hideterm-osc7-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create a directory to start in");
    // Reports a directory with OSC 7, then waits to be asked about it.
    let script = format!(
        "printf '\\033]7;file://host%s\\007ready' '{}'; sleep 5",
        dir.display()
    );
    let options = SpawnOptions::command(&["sh", "-c", script.as_str()]);
    let (tx, rx) = mpsc::channel();
    let pane = Pane::spawn(&options, SIZE, move |event| {
        let _ = tx.send(event);
    })
    .expect("spawn a shell in a pane");
    wait_for_text(&pane, &rx, "ready");
    assert_eq!(pane.working_directory(), Some(dir.clone()));
    drop(pane);
    let _ = std::fs::remove_dir(&dir);
}

#[test]
fn process_output_reaches_the_screen() {
    let (tx, rx) = mpsc::channel();
    let argv = echo("hideterm-pane-ok");
    let pane = Pane::spawn(&SpawnOptions::command(&argv), SIZE, move |event| {
        let _ = tx.send(event);
    })
    .expect("spawn echo in a pane");

    wait_for_text(&pane, &rx, "hideterm-pane-ok");
}

#[test]
fn reports_exit() {
    let (tx, rx) = mpsc::channel();
    let argv = echo("bye");
    let _pane = Pane::spawn(&SpawnOptions::command(&argv), SIZE, move |event| {
        let _ = tx.send(event);
    })
    .expect("spawn echo in a pane");

    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        if rx.recv_timeout(Duration::from_millis(100)) == Ok(PaneEvent::Exited) {
            return;
        }
    }
    panic!("the pane never reported that the process exited");
}

#[test]
fn reports_title_changes() {
    let (tx, rx) = mpsc::channel();
    let _pane = Pane::spawn(&SpawnOptions::command(SET_TITLE), SIZE, move |event| {
        let _ = tx.send(event);
    })
    .expect("spawn printf in a pane");

    // ConPTY sets a title of its own (the program's path) first.
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut seen = Vec::new();
    while Instant::now() < deadline {
        if let Ok(PaneEvent::TitleChanged(title)) = rx.recv_timeout(Duration::from_millis(100)) {
            if title == "hideterm-title" {
                return;
            }
            seen.push(title);
        }
    }
    panic!("the pane never reported the title; saw {seen:?}");
}

#[cfg(unix)]
#[test]
fn input_reaches_the_process() {
    let (tx, rx) = mpsc::channel();
    let pane = Pane::spawn(&SpawnOptions::command(&["cat"]), SIZE, move |event| {
        let _ = tx.send(event);
    })
    .expect("spawn cat in a pane");

    pane.write(b"typed-text\r").expect("write to cat");
    wait_for_text(&pane, &rx, "typed-text");
}

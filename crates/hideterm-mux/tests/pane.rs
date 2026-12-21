//! Runs real processes in a pane and checks what reaches the screen. This
//! exercises the native PTY of each platform, ConPTY included.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use hideterm_mux::{Pane, PaneEvent, PtySize, SpawnOptions};

const SIZE: PtySize = PtySize {
    cols: 80,
    rows: 24,
    cell_width: 0,
    cell_height: 0,
};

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
        ..PtySize::default()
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

/// Whether `program` is installed.
#[cfg(unix)]
fn installed(program: &str) -> bool {
    std::process::Command::new("sh")
        .args(["-c", &format!("command -v {program}")])
        .output()
        .is_ok_and(|output| output.status.success())
}

/// Waits until the screen shows `count` prompts, or fails.
#[cfg(unix)]
fn wait_for_prompts(pane: &Pane, events: &mpsc::Receiver<PaneEvent>, count: usize, shell: &str) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        let _ = events.recv_timeout(Duration::from_millis(100));
        if pane.terminal().prompts().len() >= count {
            return;
        }
    }
    // One lock: the guards of two `terminal()` calls in one statement would
    // deadlock.
    let terminal = pane.terminal();
    panic!(
        "{shell}: {count} prompts never came; saw {:?} on {:#?}",
        terminal.prompts(),
        terminal.screen_lines()
    );
}

/// Runs a few commands in each installed shell with the integration loaded,
/// and checks that it reports their prompts, exit statuses and directory.
#[cfg(unix)]
#[test]
fn shell_integration_reports_prompts_and_directories() {
    use std::sync::{Arc, Mutex};

    use hideterm_core::CommandState::{Failed, Succeeded, Waiting};

    let root = std::env::temp_dir().join(format!("hideterm-shells-{}", std::process::id()));
    let home = root.join("home");
    let target = root.join("target dir");
    std::fs::create_dir_all(&home).expect("create a home");
    std::fs::create_dir_all(&target).expect("create a directory to go to");
    // The user's own startup files still run: each sets the prompt.
    std::fs::write(home.join(".bashrc"), "PS1='rc-ok$ '\n").expect("write a .bashrc");
    std::fs::write(home.join(".zshrc"), "PROMPT='rc-ok%# '\n").expect("write a .zshrc");
    // Ubuntu's global zshrc runs compinit, which can stop to ask about
    // directories CI machines leave writable.
    std::fs::write(home.join(".zshenv"), "skip_global_compinit=1\n").expect("write a .zshenv");
    let fish_config = home.join(".config/fish");
    std::fs::create_dir_all(&fish_config).expect("create fish's config directory");
    std::fs::write(
        fish_config.join("config.fish"),
        "function fish_prompt; echo -n 'rc-ok> '; end\n",
    )
    .expect("write a config.fish");
    let dir = hideterm_mux::install_shell_integration(&root.join("integration"))
        .expect("install the scripts");

    for shell in ["bash", "zsh", "fish"] {
        if !installed(shell) {
            eprintln!("{shell} is not installed; skipped");
            continue;
        }
        // bash 3 (macOS's) does not get the integration.
        if shell == "bash" && hideterm_mux::bash_major_version(shell).is_none_or(|v| v < 4) {
            eprintln!("bash is older than 4; skipped");
            continue;
        }
        let options = SpawnOptions {
            shell_integration: Some(dir.clone()),
            env: vec![
                ("HOME".into(), home.display().to_string()),
                // CI machines may point this elsewhere; fish reads it.
                (
                    "XDG_CONFIG_HOME".into(),
                    home.join(".config").display().to_string(),
                ),
            ],
            ..SpawnOptions::command(&[shell])
        };
        let (tx, rx) = mpsc::channel();
        let finished = Arc::new(Mutex::new(Vec::new()));
        let pane = Pane::spawn(&options, SIZE, {
            let finished = finished.clone();
            move |event| {
                if let PaneEvent::CommandFinished {
                    command, status, ..
                } = &event
                {
                    finished.lock().unwrap().push((command.clone(), *status));
                }
                let _ = tx.send(event);
            }
        })
        .expect("spawn a shell");
        wait_for_prompts(&pane, &rx, 1, shell);
        wait_for_text(&pane, &rx, "rc-ok");
        let quoted = format!("'{}'", target.display());
        for (i, command) in ["true", "false", &format!("cd {quoted}")]
            .iter()
            .enumerate()
        {
            pane.write(format!("{command}\r").as_bytes())
                .expect("type a command");
            wait_for_prompts(&pane, &rx, i + 2, shell);
        }
        let (states, screen): (Vec<_>, _) = {
            let terminal = pane.terminal();
            let states = terminal
                .prompts()
                .into_iter()
                .map(|(_, state)| state)
                .collect();
            (states, terminal.screen_lines())
        };
        // bash 4.0 to 4.3 cannot say when a command starts, so its prompts
        // stay waiting.
        let reports_commands = states[0] != Waiting || shell != "bash";
        // The screen shows the last prompt as soon as it is parsed; the
        // event for the command before it, and the directory, can come a
        // moment later. Wait for them, not for luck.
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            let commands_in = !reports_commands || finished.lock().unwrap().len() >= 3;
            let moved = pane
                .working_directory()
                .is_some_and(|dir| dir.ends_with("target dir"));
            if commands_in && moved {
                break;
            }
            let _ = rx.recv_timeout(Duration::from_millis(100));
        }
        if reports_commands {
            assert_eq!(
                states,
                [Succeeded, Failed(1), Succeeded, Waiting],
                "{shell}: {screen:#?}"
            );
            let cd = format!("cd {quoted}");
            assert_eq!(
                *finished.lock().unwrap(),
                [
                    (Some("true".to_owned()), 0),
                    (Some("false".to_owned()), 1),
                    (Some(cd), 0),
                ],
                "{shell} reported other commands"
            );
        }
        let reported = pane.working_directory().expect("a working directory");
        assert!(
            reported.ends_with("target dir"),
            "{shell} reported {}",
            reported.display()
        );
        drop(pane);
    }
    let _ = std::fs::remove_dir_all(&root);
}

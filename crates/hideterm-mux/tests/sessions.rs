//! Runs the session server on a thread and checks that shells outlive the
//! window that started them, and come back with their screen.

use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use hideterm_mux::{MuxClient, Pane, PaneEvent, PtySize, SpawnOptions};
use interprocess::local_socket::Name;
use interprocess::local_socket::prelude::*;

const SIZE: PtySize = PtySize {
    cols: 80,
    rows: 24,
    cell_width: 0,
    cell_height: 0,
};

#[cfg(unix)]
const SHELL: &[&str] = &["sh"];
#[cfg(windows)]
const SHELL: &[&str] = &["cmd.exe"];

/// Prints `hide2term` without the input echo containing it.
#[cfg(unix)]
const COMMAND: &[u8] = b"echo hide$((1+1))term\r";
#[cfg(windows)]
const COMMAND: &[u8] = b"set /a 40+2 > nul & echo hide%OS:~0,0%2term\r";

/// Removes a test's sockets when the test, and so its thread, ends: the
/// threads that listen on them never do.
#[cfg(unix)]
struct Sockets(Vec<std::path::PathBuf>);

#[cfg(unix)]
impl Drop for Sockets {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(unix)]
thread_local! {
    static SOCKETS: std::cell::RefCell<Sockets> = const { std::cell::RefCell::new(Sockets(Vec::new())) };
}

fn socket(tag: &str) -> Name<'static> {
    let unique = format!("hideterm-test-{tag}-{}", std::process::id());
    #[cfg(unix)]
    {
        use interprocess::local_socket::GenericFilePath;
        let path = std::env::temp_dir().join(format!("{unique}.sock"));
        SOCKETS.with_borrow_mut(|sockets| sockets.0.push(path.clone()));
        path.into_os_string()
            .to_fs_name::<GenericFilePath>()
            .unwrap()
            .into_owned()
    }
    #[cfg(windows)]
    {
        use interprocess::local_socket::GenericNamespaced;
        unique
            .to_ns_name::<GenericNamespaced>()
            .unwrap()
            .into_owned()
    }
}

/// Starts a server on `name` and connects to it.
fn server(name: &Name<'static>) -> MuxClient {
    let serving = name.clone();
    thread::spawn(move || hideterm_mux::serve_forever(serving));
    connect(name)
}

fn connect(name: &Name<'static>) -> MuxClient {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match MuxClient::connect(name.clone()) {
            Ok(client) => return client,
            Err(error) if Instant::now() >= deadline => panic!("no server: {error:#}"),
            Err(_) => thread::sleep(Duration::from_millis(20)),
        }
    }
}

fn screen_text(pane: &Pane) -> String {
    let terminal = pane.terminal();
    let grid = terminal.grid();
    (0..grid.rows())
        .map(|row| grid.row_text(row))
        .collect::<Vec<_>>()
        .join("\n")
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        if done() {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
    panic!("timed out waiting for {what}");
}

fn options() -> SpawnOptions {
    SpawnOptions::command(SHELL)
}

#[test]
fn a_shell_outlives_its_window_and_comes_back_with_its_screen() {
    let name = socket("outlive");
    let first = server(&name);
    let pane = Pane::spawn_remote(&first, &options(), SIZE, |_| {}).unwrap();
    let id = pane.remote_id().expect("a remote pane has an id");
    pane.write(COMMAND).unwrap();
    wait_until("the shell's output", || {
        screen_text(&pane).contains("hide2term")
    });

    // The window quits: its panes stay on the server.
    first.leave();
    drop(pane);

    let second = connect(&name);
    let listing = second.list().unwrap();
    assert!(
        listing.panes.iter().any(|pane| pane.id == id),
        "{listing:?}"
    );
    let (tx, events) = mpsc::channel();
    let back = Pane::attach(&second, id, move |event| {
        let _ = tx.send(event);
    })
    .unwrap();
    wait_until("the screen to come back", || {
        screen_text(&back).contains("hide2term")
    });

    // It is the same shell, still running.
    back.write(COMMAND).unwrap();
    wait_until("the second output", || {
        screen_text(&back).matches("hide2term").count() >= 2
    });

    // Closing it in a window that did not leave ends it.
    drop(back);
    wait_until("the shell to end", || {
        second
            .list()
            .unwrap()
            .panes
            .iter()
            .all(|pane| pane.id != id)
    });
    drop(events);
}

#[test]
fn layouts_are_kept_by_window() {
    let name = socket("layouts");
    let client = server(&name);
    client.set_layout("main", "{\"tabs\":1}".into());
    client.set_layout("other", "{}".into());
    client.remove_layout("other");
    let listing = client.list().unwrap();
    assert_eq!(
        listing.layouts,
        vec![hideterm_mux::RemoteLayout {
            window: "main".into(),
            layout: "{\"tabs\":1}".into(),
            in_use: true,
        }]
    );
}

#[test]
fn a_pane_that_exits_reports_it() {
    let name = socket("exit");
    let client = server(&name);
    let (tx, events) = mpsc::channel();
    #[cfg(unix)]
    let options = SpawnOptions::command(&["sh", "-c", "exit 3"]);
    #[cfg(windows)]
    let options = SpawnOptions::command(&["cmd.exe", "/C", "exit 3"]);
    let pane = Pane::spawn_remote(&client, &options, SIZE, move |event| {
        let _ = tx.send(event);
    })
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match events.recv_timeout(left) {
            Ok(PaneEvent::Exited) => break,
            Ok(_) => {}
            Err(_) => panic!("no exit"),
        }
    }
    assert!(pane.has_exited());
}

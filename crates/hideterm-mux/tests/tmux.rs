//! Runs a real tmux in control mode and shows its panes, as the UI does.

#![cfg(unix)]

use std::process::Command;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use hideterm_mux::{Axis, Pane, PaneEvent, PtySize, SpawnOptions, Tmux, TmuxEvent};

const SIZE: PtySize = PtySize {
    cols: 80,
    rows: 24,
    cell_width: 0,
    cell_height: 0,
};

fn has_tmux() -> bool {
    Command::new("tmux")
        .arg("-V")
        .output()
        .is_ok_and(|out| out.status.success())
}

/// Waits for an event `pick` takes, skipping others.
fn wait_for<T>(
    events: &mpsc::Receiver<PaneEvent>,
    what: &str,
    mut pick: impl FnMut(PaneEvent) -> Option<T>,
) -> T {
    let deadline = Instant::now() + Duration::from_secs(20);
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        if let Ok(event) = events.recv_timeout(left)
            && let Some(found) = pick(event)
        {
            return found;
        }
    }
    panic!("{what} never came");
}

fn wait_for_text(pane: &Pane, text: &str) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        if pane
            .terminal()
            .screen_lines()
            .iter()
            .any(|l| l.contains(text))
        {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!(
        "{text:?} never reached the tmux pane: {:#?}",
        pane.terminal().screen_lines()
    );
}

#[test]
fn tmux_windows_and_panes_are_shown_and_typed_into() {
    if !has_tmux() {
        eprintln!("tmux is not installed; skipping");
        return;
    }
    let socket = format!("hideterm-test-{}", std::process::id());
    let argv = [
        "tmux",
        "-L",
        &socket,
        "-f",
        "/dev/null",
        "-CC",
        "new-session",
        "sh",
    ];
    let (tx, rx) = mpsc::channel();
    let gateway = Pane::spawn(&SpawnOptions::command(&argv), SIZE, move |event| {
        let _ = tx.send(event);
    })
    .expect("tmux starts");

    let tmux: Tmux = wait_for(&rx, "control mode", |event| match event {
        PaneEvent::TmuxStarted(tmux) => Some(tmux),
        _ => None,
    });
    assert_eq!(gateway.tmux_session(), Some(tmux.clone()));
    let (window, layout) = wait_for(&rx, "the first window", |event| match event {
        PaneEvent::Tmux(TmuxEvent::WindowAdded { window, layout, .. }) => Some((window, layout)),
        _ => None,
    });
    let first = layout.panes()[0];

    let (tx1, _rx1) = mpsc::channel();
    let pane = Pane::tmux(&tmux, first, layout.width, layout.height, move |event| {
        let _ = tx1.send(event);
    });
    pane.write(b"echo from-tmux-$((6*7))\r").unwrap();
    wait_for_text(&pane, "from-tmux-42");

    // A split comes back as a new layout with two panes side by side.
    tmux.split(first, Axis::Horizontal);
    let layout = wait_for(&rx, "the split", |event| match event {
        PaneEvent::Tmux(TmuxEvent::LayoutChanged { window: w, layout }) if w == window => {
            (layout.panes().len() == 2).then_some(layout)
        }
        _ => None,
    });
    let ours = layout.to_layout(&|pane| hideterm_mux::PaneId(u64::from(pane)), None);
    assert_eq!(ours.panes().len(), 2);
    // tmux resized the first pane to make room, and so did we.
    let (_, cols, _) = layout.pane_sizes()[0];
    assert!(cols < 80);
    let deadline = Instant::now() + Duration::from_secs(5);
    while pane.terminal().cols() != usize::from(cols) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(pane.terminal().cols(), usize::from(cols));

    // Detaching ends control mode; the tmux client exits.
    tmux.detach_client();
    wait_for(&rx, "the end of control mode", |event| match event {
        PaneEvent::Tmux(TmuxEvent::Ended) => Some(()),
        _ => None,
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while !pane.has_exited() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(pane.has_exited());
    let _ = Command::new("tmux")
        .args(["-L", &socket, "kill-server"])
        .output();
}

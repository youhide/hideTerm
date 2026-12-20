//! Runs a real process in a PTY and checks its output reaches the terminal
//! grid. This exercises the native PTY of each platform, ConPTY included.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use hideterm_core::Terminal;
use hideterm_mux::{Pty, PtySize};

const MARKER: &str = "hideterm-pty-ok";

#[cfg(unix)]
const ECHO: &[&str] = &["echo", MARKER];
#[cfg(windows)]
const ECHO: &[&str] = &["cmd.exe", "/C", "echo", MARKER];

#[test]
fn process_output_reaches_the_grid() {
    let size = PtySize { cols: 80, rows: 24 };
    let (tx, rx) = mpsc::channel();
    let _pty = Pty::spawn(Some(ECHO), size, move |bytes| {
        let _ = tx.send(bytes.to_vec());
    })
    .expect("spawn echo in a PTY");

    let mut term = Terminal::new(size.cols.into(), size.rows.into());
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if let Ok(bytes) = rx.recv_timeout(Duration::from_millis(100)) {
            term.advance(&bytes);
        }
        if term.screen_lines().iter().any(|line| line.contains(MARKER)) {
            return;
        }
    }
    panic!("marker never reached the grid: {:#?}", term.screen_lines());
}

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
    let mut pty = Pty::spawn(Some(ECHO), size, move |bytes| {
        let _ = tx.send(bytes.to_vec());
    })
    .expect("spawn echo in a PTY");

    let mut term = Terminal::new(size.cols.into(), size.rows.into());
    let mut raw = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        if let Ok(bytes) = rx.recv_timeout(Duration::from_millis(100)) {
            raw.extend_from_slice(&bytes);
            term.advance(&bytes);
            // Answer queries, as a real terminal must: ConPTY waits for the
            // cursor position report before it sends any output.
            let responses = term.take_responses();
            if !responses.is_empty() {
                pty.write(&responses).expect("answer the program's queries");
            }
        }
        if term.screen_lines().iter().any(|line| line.contains(MARKER)) {
            return;
        }
    }
    panic!(
        "marker never reached the grid.\nraw output: {}\ngrid: {:#?}",
        raw.escape_ascii(),
        term.screen_lines()
    );
}

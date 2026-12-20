//! Input latency without the window: from a key sent to the PTY to the
//! program's answer on the terminal's screen. The program is `cat` in raw
//! mode, so the time is the PTY's round trip, the reader thread and the
//! parser: what hideTerm adds before a frame is drawn.
//!
//! It runs `sh`, so it measures nothing on Windows.

#![cfg_attr(not(unix), allow(unused))]

use std::sync::mpsc;
use std::time::{Duration, Instant};

use criterion::{Criterion, criterion_group, criterion_main};
use hideterm_mux::{Pane, PaneEvent, PtySize, SpawnOptions};

fn first_char(pane: &Pane) -> char {
    pane.terminal().grid().row(0)[0].c
}

/// Sends `key` and a carriage return, and waits until `key` shows in the
/// first cell.
fn round_trip(pane: &Pane, events: &mpsc::Receiver<PaneEvent>, key: u8) -> Duration {
    let start = Instant::now();
    pane.write(&[key, b'\r']).expect("the pane takes input");
    let deadline = start + Duration::from_secs(5);
    while first_char(pane) != char::from(key) {
        assert!(Instant::now() < deadline, "the echo never came");
        let _ = events.recv_timeout(Duration::from_millis(50));
    }
    start.elapsed()
}

#[cfg(unix)]
fn latency(c: &mut Criterion) {
    let (tx, rx) = mpsc::channel();
    let size = PtySize {
        cols: 80,
        rows: 24,
        cell_width: 0,
        cell_height: 0,
    };
    let argv = ["sh", "-c", "stty raw -echo; exec cat"];
    let pane = Pane::spawn(&SpawnOptions::command(&argv), size, move |event| {
        let _ = tx.send(event);
    })
    .expect("cat starts");
    // Wait for raw mode: until then the terminal driver echoes too.
    std::thread::sleep(Duration::from_millis(300));
    while rx.try_recv().is_ok() {}

    let mut key = b'a';
    c.bench_function("latency/key_to_screen", |b| {
        b.iter_custom(|iterations| {
            let mut total = Duration::ZERO;
            for _ in 0..iterations {
                key = if key == b'a' { b'b' } else { b'a' };
                total += round_trip(&pane, &rx, key);
            }
            total
        });
    });
}

#[cfg(not(unix))]
fn latency(_: &mut Criterion) {}

criterion_group!(benches, latency);
criterion_main!(benches);

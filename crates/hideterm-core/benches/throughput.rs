//! How fast the terminal turns program output into a screen. Each input is
//! about 1 MiB of a kind of output real programs produce; the result is in
//! bytes per second.
//!
//! Run with `cargo bench -p hideterm-core`.

use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use hideterm_core::Terminal;

const SIZE: usize = 1 << 20;

/// Repeats `line` until the input reaches about [`SIZE`] bytes.
fn repeat(line: &str) -> Vec<u8> {
    line.as_bytes().iter().copied().cycle().take(SIZE).collect()
}

fn inputs() -> Vec<(&'static str, Vec<u8>)> {
    // Lines of plain text, as `cat` of a log file.
    let ascii = repeat(
        "2026-12-20T12:00:00Z INFO request served path=/api/items status=200 elapsed=3ms\r\n",
    );
    // Short lines, as `seq` or `find`: mostly scrolling.
    let mut scrolling = Vec::with_capacity(SIZE);
    let mut n = 0u64;
    while scrolling.len() < SIZE {
        scrolling.extend_from_slice(format!("{n}\r\n").as_bytes());
        n += 1;
    }
    // Colored output, as `ls --color` or a compiler: SGR every few bytes.
    let colored = repeat(
        "\x1b[1;32mok\x1b[0m \x1b[38;5;208mwarning\x1b[0m \x1b[38;2;137;180;250mtruecolor\x1b[0m text\r\n",
    );
    // Text with wide characters and accents.
    let unicode = repeat("日本語のテキスト café naïve 👍 emoji and ascii mixed together\r\n");
    // A full-screen program redrawing every line, as `htop` or `vim` do:
    // move to the line, draw it with a few colors, erase the rest.
    let mut frame = String::new();
    for row in 1..=40 {
        frame.push_str(&format!(
            "\x1b[{row};1H\x1b[1;34m{row:>4}\x1b[0m \x1b[32mprocess\x1b[0m  {:>6.1}%  \x1b[7m{}\x1b[0m\x1b[K",
            row as f32 * 1.7,
            "|".repeat(row % 30)
        ));
    }
    let redraw = repeat(&frame);
    vec![
        ("ascii", ascii),
        ("scrolling", scrolling),
        ("colored", colored),
        ("unicode", unicode),
        ("redraw", redraw),
    ]
}

fn throughput(c: &mut Criterion) {
    let mut group = c.benchmark_group("advance");
    for (name, input) in inputs() {
        group.throughput(Throughput::Bytes(input.len() as u64));
        group.bench_function(name, |b| {
            let mut term = Terminal::new(120, 40);
            b.iter(|| term.advance(&input));
        });
    }
    group.finish();
}

criterion_group!(benches, throughput);
criterion_main!(benches);

//! Feeds a file to a terminal, for profiling: `feed <file> [times]`.

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("usage: feed <file> [times]");
    let times: usize = args.next().map_or(1, |n| n.parse().expect("a number"));
    let bytes = std::fs::read(path).expect("read the file");
    let mut term = hideterm_core::Terminal::new(120, 40);
    for _ in 0..times {
        term.advance(&bytes);
    }
    println!("{}", term.visible_lines().join("\n").len());
}

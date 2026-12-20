//! Instant replay: a recording of what a pane's program wrote, to show the
//! screen as it was at any moment in it.
//!
//! The recording is a list of segments. Each starts with a copy of the
//! screen (without the scrollback) and holds the output that followed, with
//! when each piece arrived. The screen at a moment is the copy with the
//! segment's output replayed on it up to there. The oldest segments go when
//! the recording passes its memory limit.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use hideterm_core::Terminal;

/// Output a segment holds before the next starts with a new copy of the
/// screen: the most replayed to show one moment.
const SEGMENT_BYTES: usize = 128 * 1024;

/// Roughly what a copied screen cell costs, to count copies against the
/// memory limit.
const CELL_BYTES: usize = 32;

/// A copy of the screen and the output that followed it.
#[derive(Clone)]
struct Segment {
    screen: Arc<Terminal>,
    started: Instant,
    output: Vec<u8>,
    /// Each piece of output: when it came, and where it ends in `output`.
    pieces: Vec<(Instant, usize)>,
    /// The screen copy's estimated size.
    screen_bytes: usize,
}

impl Segment {
    fn new(screen: Terminal, now: Instant) -> Self {
        let screen_bytes = screen.cols() * screen.rows() * CELL_BYTES * 2;
        Self {
            screen: Arc::new(screen),
            started: now,
            output: Vec::new(),
            pieces: Vec::new(),
            screen_bytes,
        }
    }

    fn bytes(&self) -> usize {
        self.output.capacity() + self.pieces.capacity() * 24 + self.screen_bytes
    }
}

/// A pane's recording, kept within a memory limit.
pub(crate) struct Recorder {
    segments: VecDeque<Segment>,
    /// The memory the closed segments use.
    closed_bytes: usize,
    limit: usize,
    /// Whether the output so far ends between sequences and characters,
    /// where a screen copy can be taken.
    boundary: Boundary,
    /// A new segment should start as soon as the output allows.
    wants_segment: bool,
}

impl Recorder {
    /// A recorder keeping about `limit` bytes; 0 records nothing.
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            segments: VecDeque::new(),
            closed_bytes: 0,
            limit,
            boundary: Boundary::default(),
            wants_segment: true,
        }
    }

    pub(crate) fn set_limit(&mut self, limit: usize) {
        self.limit = limit;
        if limit == 0 {
            self.segments.clear();
            self.closed_bytes = 0;
            self.wants_segment = true;
        }
        self.trim();
    }

    /// Call before `terminal` takes in `bytes`; records them.
    pub(crate) fn record(&mut self, terminal: &Terminal, bytes: &[u8]) {
        if self.limit == 0 || bytes.is_empty() {
            return;
        }
        let now = Instant::now();
        if self.wants_segment && self.boundary.at_rest() {
            self.start_segment(terminal, now);
        }
        let Some(segment) = self.segments.back_mut() else {
            // Waiting for a place to start.
            self.boundary.feed(bytes);
            return;
        };
        segment.output.extend_from_slice(bytes);
        segment.pieces.push((now, segment.output.len()));
        if segment.output.len() >= SEGMENT_BYTES {
            self.wants_segment = true;
        }
        self.boundary.feed(bytes);
        self.trim();
    }

    /// The screen changed size: later output is replayed on a new copy.
    pub(crate) fn resized(&mut self, terminal: &Terminal) {
        if self.limit == 0 {
            return;
        }
        if self.boundary.at_rest() {
            self.start_segment(terminal, Instant::now());
        } else {
            // Replaying the old copy at the old size until the next segment.
            self.wants_segment = true;
        }
    }

    fn start_segment(&mut self, terminal: &Terminal, now: Instant) {
        if let Some(last) = self.segments.back() {
            self.closed_bytes += last.bytes();
        }
        // Keep a moment to show for the time before the output.
        self.segments
            .push_back(Segment::new(terminal.snapshot(), now));
        self.wants_segment = false;
    }

    /// Drops the oldest segments while over the limit, keeping the newest.
    fn trim(&mut self) {
        while self.segments.len() > 1 {
            let open = self.segments.back().map_or(0, Segment::bytes);
            if self.closed_bytes + open <= self.limit {
                break;
            }
            if let Some(oldest) = self.segments.pop_front() {
                self.closed_bytes -= oldest.bytes();
            }
        }
    }

    /// The recording as it is now, to look through while output goes on.
    pub(crate) fn freeze(&self) -> Option<Replay> {
        let segments: Vec<Segment> = self.segments.iter().cloned().collect();
        let mut frames = Vec::new();
        for (index, segment) in segments.iter().enumerate() {
            frames.push(Frame {
                segment: index,
                end: 0,
                time: segment.started,
            });
            for &(time, end) in &segment.pieces {
                frames.push(Frame {
                    segment: index,
                    end,
                    time,
                });
            }
        }
        (!frames.is_empty()).then(|| Replay {
            segments,
            frames,
            frozen: Instant::now(),
        })
    }
}

/// One moment of the recording: a segment with its output up to `end`.
#[derive(Clone, Copy, Debug)]
struct Frame {
    segment: usize,
    end: usize,
    time: Instant,
}

/// A frozen recording: every moment a piece of output arrived, oldest
/// first, and the screen at each.
pub struct Replay {
    segments: Vec<Segment>,
    frames: Vec<Frame>,
    frozen: Instant,
}

impl Replay {
    /// How many moments there are. Never 0.
    pub fn len(&self) -> usize {
        self.frames.len()
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// How long before the recording was frozen moment `frame` came.
    pub fn age(&self, frame: usize) -> Duration {
        self.frozen
            .saturating_duration_since(self.frames[frame.min(self.len() - 1)].time)
    }

    /// The moment that came `age` before the recording was frozen, or the
    /// oldest one.
    pub fn frame_at_age(&self, age: Duration) -> usize {
        let Some(time) = self.frozen.checked_sub(age) else {
            return 0;
        };
        self.frames
            .partition_point(|frame| frame.time <= time)
            .saturating_sub(1)
    }

    /// The screen at moment `frame`.
    pub fn screen(&self, frame: usize) -> Terminal {
        let frame = self.frames[frame.min(self.len() - 1)];
        let segment = &self.segments[frame.segment];
        let mut screen = segment.screen.snapshot();
        screen.advance(&segment.output[..frame.end]);
        // What the replayed output asked for went to the live screen.
        screen.take_responses();
        screen.take_events();
        screen
    }
}

/// Follows the output just enough to know whether it stopped between
/// escape sequences and between a character's bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Boundary {
    #[default]
    Ground,
    /// UTF-8 continuation bytes still to come.
    Utf8(u8),
    Escape,
    /// A control sequence, until its final byte.
    Csi,
    /// OSC, DCS, APC, PM or SOS, until BEL or ST.
    String,
    /// ESC inside a string: ST if `\` follows.
    StringEscape,
}

impl Boundary {
    fn at_rest(self) -> bool {
        self == Self::Ground
    }

    fn feed(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            *self = match (*self, byte) {
                (Self::Ground | Self::Utf8(_), 0x1b) => Self::Escape,
                (Self::Ground, 0xc0..=0xdf) => Self::Utf8(1),
                (Self::Ground, 0xe0..=0xef) => Self::Utf8(2),
                (Self::Ground, 0xf0..=0xf7) => Self::Utf8(3),
                (Self::Ground, _) => Self::Ground,
                (Self::Utf8(n), 0x80..=0xbf) if n > 1 => Self::Utf8(n - 1),
                (Self::Utf8(_), _) => Self::Ground,
                (Self::Escape, b'[') => Self::Csi,
                (Self::Escape, b']' | b'P' | b'_' | b'^' | b'X') => Self::String,
                (Self::Escape, 0x20..=0x2f) => Self::Escape,
                (Self::Escape, _) => Self::Ground,
                (Self::Csi, 0x40..=0x7e) => Self::Ground,
                (Self::Csi, 0x1b) => Self::Escape,
                (Self::Csi, _) => Self::Csi,
                (Self::String, 0x07) => Self::Ground,
                (Self::String, 0x1b) => Self::StringEscape,
                (Self::String, _) => Self::String,
                (Self::StringEscape, b'\\') => Self::Ground,
                (Self::StringEscape, _) => Self::String,
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(terminal: &Terminal, y: usize) -> String {
        let row = terminal.visible_row(y);
        row.cells()
            .iter()
            .map(|cell| cell.c)
            .collect::<String>()
            .trim_end()
            .to_owned()
    }

    /// Feeds `pieces` to a terminal and a recorder, as a pane does.
    fn record(pieces: &[&[u8]], limit: usize) -> (Terminal, Recorder) {
        let mut terminal = Terminal::new(20, 3);
        let mut recorder = Recorder::new(limit);
        for piece in pieces {
            recorder.record(&terminal, piece);
            terminal.advance(piece);
        }
        (terminal, recorder)
    }

    #[test]
    fn shows_the_screen_at_each_moment() {
        let (_, recorder) = record(&[b"one\r\n", b"two\r\n", b"\x1b[2J\x1b[Hthree"], 1 << 20);
        let replay = recorder.freeze().unwrap();
        assert_eq!(replay.len(), 4, "the start, then each piece");
        assert_eq!(text(&replay.screen(0), 0), "");
        assert_eq!(text(&replay.screen(1), 0), "one");
        assert_eq!(text(&replay.screen(2), 1), "two");
        assert_eq!(text(&replay.screen(3), 0), "three");
    }

    #[test]
    fn segments_start_only_between_sequences() {
        let mut boundary = Boundary::default();
        for (bytes, at_rest) in [
            (&b"plain"[..], true),
            (b"\x1b[3", false),
            (b"1m", true),
            (b"\x1b]0;title", false),
            (b"\x1b\\", true),
            ("é".as_bytes().split_at(1).0, false),
            (&[0xa9], true),
        ] {
            boundary.feed(bytes);
            assert_eq!(boundary.at_rest(), at_rest, "after {bytes:?}");
        }
    }

    #[test]
    fn keeps_within_its_memory_limit() {
        let line = [b'x'; 1000];
        let mut terminal = Terminal::new(20, 3);
        let mut recorder = Recorder::new(600 * 1024);
        for _ in 0..2000 {
            recorder.record(&terminal, &line);
            terminal.advance(&line);
        }
        let used: usize = recorder.segments.iter().map(Segment::bytes).sum();
        assert!(used <= 600 * 1024 + SEGMENT_BYTES * 2, "{used} bytes kept");
        assert!(recorder.segments.len() >= 2);
        // What is left still replays.
        let replay = recorder.freeze().unwrap();
        assert_eq!(
            text(&replay.screen(replay.len() - 1), 2),
            text(&terminal, 2)
        );
    }

    #[test]
    fn off_records_nothing() {
        let (_, recorder) = record(&[b"one\r\n"], 0);
        assert!(recorder.freeze().is_none());
    }
}

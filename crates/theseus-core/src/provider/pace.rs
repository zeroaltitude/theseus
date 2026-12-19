//! A call's writing window, as its stream shows it (issue 133, build 260): when the model began writing, how its
//! output arrived, and whether the stream said its own end. Each provider arm feeds one [`Pace`] as it reads, and the
//! [`Window`] it makes rides on the call's timing (`CallTiming::window`, so the `provider.call` row shows it) to
//! `theseus_protocol::Decode::add_call`, which decides whether the call can carry a rate.
//!
//! Why not the first delta to the end, as builds 257 to 259 timed it: a stream does not always deliver output as it is
//! written. Measured on 2026-12-18 (bundle 260's probes): Claude's summarized thinking arrives in one burst when the
//! thinking ends, with the first part of the text behind it, and a tool call's arguments arrive whole at the end; on
//! one call the server held the headers until the whole reply was written (680 tokens in 5 ms). Timed from the first
//! delta, those calls read at 450 to 136,000 tok/s. Timed from the first content block's start, which Anthropic sends
//! as the model begins (with the headers, after the prompt is read), the same calls read 110 to 230 tok/s, and the
//! paced part of a stream agrees with the whole. A Chat Completions host that sends its headers before the prompt is
//! read (gpt-oss-120b's) opens the window at its first piece of output instead, and takes that piece's share of the
//! tokens off, since they were written before it arrived.

use std::time::{Duration, Instant};

use theseus_protocol::Window;

/// Reads closer together than this are one arrival: a burst the network delivered at once, not the model's pace.
/// Measured: a buffered reply's reads come 0.00 to 0.11 ms apart; Anthropic's paced deltas about 38 ms, and
/// gpt-oss-120b's host's 2 to 10 ms (a few under a millisecond, which only merges a pair).
pub const ARRIVAL_GAP: Duration = Duration::from_millis(1);

/// One call's stream, as its reads and events arrive.
#[derive(Debug, Default)]
pub struct Pace {
    /// When the last read arrived.
    last_read: Option<Instant>,
    /// The current arrival's number.
    arrival: u32,
    /// When the window opened, and in which arrival.
    began: Option<(Instant, u32)>,
    /// Pieces of output from the window's opening on, and those in its opening arrival.
    pieces: u32,
    first: u32,
    /// The arrivals after the opening one that carried pieces, and the last that did.
    arrivals: u32,
    last_piece_arrival: Option<u32>,
    /// When the stream said its own end.
    end: Option<Instant>,
    /// Reasoning the call was billed for that its stream neither carried nor showed the start of.
    hidden: bool,
}

impl Pace {
    /// A network read arrived: it starts a new arrival unless it came within [`ARRIVAL_GAP`] of the last.
    pub fn read(&mut self, at: Instant) {
        if self
            .last_read
            .is_some_and(|l| at.saturating_duration_since(l) >= ARRIVAL_GAP)
        {
            self.arrival += 1;
        }
        self.last_read = Some(at);
    }

    /// The stream showed the model began writing (the first call opens the window; later ones change nothing).
    pub fn began(&mut self) {
        if self.began.is_none() {
            self.began = self.last_read.map(|at| (at, self.arrival));
        }
    }

    /// One piece of output arrived (a delta of text, reasoning or a call's arguments). The first opens the window when
    /// nothing has yet.
    pub fn piece(&mut self) {
        self.began();
        let Some((_, opened)) = self.began else {
            return;
        };
        self.pieces += 1;
        if self.arrival == opened {
            self.first += 1;
        } else if self.last_piece_arrival != Some(self.arrival) {
            self.arrivals += 1;
        }
        self.last_piece_arrival = Some(self.arrival);
    }

    /// The stream said its own end, in the read that arrived last.
    pub fn ended(&mut self) {
        if self.end.is_none() {
            self.end = self.last_read;
        }
    }

    /// The call was billed for reasoning that its stream did not carry, and the window opened at its visible output.
    pub fn hid(&mut self) {
        self.hidden = true;
    }

    /// The window, once the stream ended or stopped: None when the model never began. A stream with no end of its own
    /// is closed at its last read, and marked as such ([`Window::ended`]).
    pub fn window(&self) -> Option<Window> {
        let (opened, _) = self.began?;
        let close = self.end.or(self.last_read)?;
        Some(Window {
            span_us: close.saturating_duration_since(opened).as_micros() as u64,
            pieces: self.pieces,
            first: self.first,
            arrivals: self.arrivals,
            ended: self.end.is_some(),
            hidden: self.hidden,
        })
    }
}

/// An Anthropic event, read for the window: the first content block's start opens it (the model began writing, its
/// thinking included when thinking is summarized or omitted), and every delta that carries output is a piece. A
/// signature is not output.
pub fn anthropic(p: &mut Pace, ev: &super::StreamEvent) {
    use super::{ContentDelta, StreamEvent};
    match ev {
        StreamEvent::ContentBlockStart { .. } => p.began(),
        StreamEvent::ContentBlockDelta {
            delta: ContentDelta::SignatureDelta { .. },
            ..
        } => {}
        StreamEvent::ContentBlockDelta { .. } => p.piece(),
        _ => {}
    }
}

/// The test provider's window: a millisecond, two pieces, one of them in the opening arrival, so a fake turn carries
/// a rate as a real one does.
pub const FAKE: Window = Window {
    span_us: 1_000,
    pieces: 2,
    first: 1,
    arrivals: 1,
    ended: true,
    hidden: false,
};

#[cfg(test)]
mod tests {
    use super::*;

    /// Feeds a [`Pace`] reads at the given milliseconds; each read carries its listed events (`b` began, `p` a piece,
    /// `e` the end).
    fn feed(reads: &[(f64, &str)]) -> Pace {
        let t0 = Instant::now();
        let mut p = Pace::default();
        for (ms, events) in reads {
            p.read(t0 + Duration::from_micros((ms * 1000.0) as u64));
            for e in events.chars() {
                match e {
                    'b' => p.began(),
                    'p' => p.piece(),
                    'e' => p.ended(),
                    _ => {}
                }
            }
        }
        p
    }

    /// Claude with summarized thinking, as probed on 2026-12-18: the thinking block starts with the headers, its
    /// summary and the first text come in one burst when the thinking ends, then the text is paced, then the end. The
    /// window runs from the block's start, so every token counts.
    #[test]
    fn a_claude_stream_opens_at_its_first_block_and_counts_its_hidden_thinking() {
        let p = feed(&[
            (3_471.2, "b"),
            (6_099.9, "pppp"),
            (6_100.1, "pppp"),
            (6_120.6, "p"),
            (6_160.6, "p"),
            (6_849.7, "e"),
        ]);
        let w = p.window().unwrap();
        assert_eq!((w.pieces, w.first, w.ended, w.hidden), (10, 0, true, false));
        assert_eq!(w.arrivals, 3, "the burst, then two paced pieces");
        assert_eq!(w.ms(), 3_379);
        assert!(w.supports());
        assert_eq!(w.written(544), 544);
    }

    /// A reply the server held whole: the headers, the block's start, every piece and the end in one burst (the
    /// owner's ledger, 2026-12-18 20:55: 680 tokens in 5 ms). It cannot carry a rate.
    #[test]
    fn a_burst_is_one_arrival_and_supports_no_rate() {
        let p = feed(&[
            (5_913.0, "bpp"),
            (5_913.3, "pppp"),
            (5_914.1, "pppp"),
            (5_914.9, "ppe"),
        ]);
        let w = p.window().unwrap();
        assert_eq!((w.pieces, w.first), (12, 12));
        assert!(!w.supports());
    }

    /// gpt-oss-120b's host, as probed: about fifteen tokens a piece, one piece a read, 2 to 10 ms apart. The window
    /// opens at the first piece, whose share of the tokens is taken off.
    #[test]
    fn a_chat_stream_opens_at_its_first_piece_and_takes_its_share_off() {
        let p = feed(&[
            (5_117.5, "p"),
            (5_123.1, "p"),
            (5_124.0, "p"),
            (5_128.1, "p"),
            (5_180.8, "pe"),
        ]);
        let w = p.window().unwrap();
        assert_eq!((w.pieces, w.first, w.ms()), (5, 1, 63));
        assert_eq!(
            w.arrivals, 3,
            "two reads under a millisecond apart are one arrival"
        );
        assert_eq!(w.written(115), 92);
        assert!(w.supports());
    }

    /// Reads under a millisecond apart are one arrival; a read a millisecond or more after the last starts another.
    #[test]
    fn reads_under_a_millisecond_apart_are_one_arrival() {
        let p = feed(&[(10.0, "p"), (10.9, "p"), (11.9, "p"), (12.4, "pe")]);
        let w = p.window().unwrap();
        assert_eq!((w.pieces, w.first, w.arrivals), (4, 2, 1));
    }

    /// A held reply that a pause in the reader split into two arrivals (the review of build 260): the second carries
    /// far more than sixteen pieces, so the window supports no rate.
    #[test]
    fn a_held_reply_split_by_a_pause_supports_no_rate() {
        let reads: Vec<(f64, String)> = vec![
            (0.0, format!("b{}", "p".repeat(150))),
            (2.0, format!("{}e", "p".repeat(150))),
        ];
        let reads: Vec<(f64, &str)> = reads.iter().map(|(t, e)| (*t, e.as_str())).collect();
        let w = feed(&reads).window().unwrap();
        assert_eq!((w.pieces, w.first, w.arrivals), (300, 150, 1));
        assert!(!w.supports());
    }

    /// A stream that stopped without its own end is closed at its last read and marked; one whose model never began
    /// has no window; hidden reasoning is marked.
    #[test]
    fn an_unended_or_unbegun_or_hidden_stream_says_so() {
        let unended = feed(&[(1.0, "b"), (50.0, "pp"), (90.0, "pp")])
            .window()
            .unwrap();
        assert!(!unended.ended && !unended.supports());
        assert_eq!(unended.ms(), 89);
        assert_eq!(feed(&[(1.0, ""), (2.0, "e")]).window(), None);
        let mut hidden = feed(&[(1.0, "p"), (9.0, "p"), (20.0, "pe")]);
        hidden.hid();
        let w = hidden.window().unwrap();
        assert!(w.hidden && !w.supports());
    }
}

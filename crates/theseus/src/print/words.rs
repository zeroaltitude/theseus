//! Which of a turn's words `theseus ask` puts on stdout (issue 153): the
//! reply alone. What a loop wrote before it called its tools is the turn's
//! planning, unless the turn writes nothing after it, so a loop's words go to
//! stdout once they are known to be the reply's.
//!
//! - **On a pipe, or without styles**, a loop's words wait for the loop's
//!   answer (`model.answered`), which says whether they are planning (`plans`):
//!   an answer's print then, and planning's are held to the turn's end.
//! - **On a terminal** the words are drawn as they come, as they always were,
//!   and planning is taken back off the screen when its tools are called, with
//!   one line on stderr in its place. Words the screen can no longer take back
//!   (another line came between, or they are taller than it) stay.
//!
//! At the turn's end its result says which loops were planning, and any words
//! held that were not are printed: a turn's last words, a question's own, and
//! all of a turn that failed or was stopped, which has no reply to stand in
//! their place. `--planning` puts the planning on stderr, whole, when its tools
//! are called.

use std::io::Write;

use theseus_client::render::cite::Marker;
use theseus_client::render::style;
use theseus_protocol::planning::Planned;
use theseus_protocol::ModelDelta;

use super::Printer;

/// What a printer keeps of the running turn's words.
#[derive(Default)]
pub(super) struct Words {
    /// The reply alone goes on stdout (`ask`), rather than each word as it
    /// comes (`watch`).
    pub(super) reply_only: bool,
    /// `--planning`.
    pub(super) shown: bool,
    /// The loop being written: its words so far.
    open: Option<(u32, String)>,
    /// How the screen stood before it, where it is drawn as it comes.
    before: Option<Before>,
    /// The loop that answered last: told again (a message the re-ask check
    /// withdrew), it prints nothing more.
    answered: Option<u32>,
    /// The words of the loops that called tools, held or taken back.
    held: Vec<(u32, String)>,
}

impl Words {
    pub(super) fn of(reply_only: bool) -> Self {
        Self {
            reply_only,
            ..Self::default()
        }
    }
}

/// The screen before a loop's words were drawn.
struct Before {
    /// The rows of the reply drawn so far, and the other lines.
    rows: usize,
    others: u64,
    marker: Option<Marker>,
}

/// The first line of `words`, for the one line that stands for planning taken
/// back, cut to a terminal of `width` columns.
fn first_line(words: &str, width: usize) -> String {
    const HEAD: &str = "  (planning) ";
    let line = words.trim().lines().next().unwrap_or("").trim();
    let room = width.saturating_sub(HEAD.len() + 1).max(1);
    let more = words.trim().lines().count() > 1 || line.chars().count() > room;
    let mut out: String = line.chars().take(room.saturating_sub(1)).collect();
    match more {
        true => out.push('…'),
        false => out = line.to_string(),
    }
    format!("{HEAD}{out}")
}

impl<O: Write, E: Write> Printer<O, E> {
    /// A piece of a loop's words.
    pub(super) fn wrote(&mut self, d: &ModelDelta) {
        self.words.answered = None;
        if self
            .words
            .open
            .as_ref()
            .is_none_or(|(i, _)| *i != d.loop_index)
        {
            self.flush_open();
            // What came before it ends on its own rows, so these are the loop's.
            self.settle();
            self.words.open = Some((d.loop_index, String::new()));
            self.words.before = self.draws().then(|| Before {
                rows: self.rows,
                others: self.printed,
                marker: self.marker.clone(),
            });
        }
        if let Some((_, words)) = self.words.open.as_mut() {
            words.push_str(&d.text);
        }
        if self.draws() {
            self.say(&d.text);
        }
    }

    /// Whether the reply is drawn as it comes: on a terminal with styles.
    fn draws(&self) -> bool {
        self.md.is_some()
    }

    /// A loop's answer is whole: its words are the reply's, or, when it calls
    /// tools, the turn's planning until its end says otherwise.
    pub(super) fn answered(&mut self, d: &ModelDelta) {
        if self.words.open.is_none() && self.words.answered == Some(d.loop_index) {
            return;
        }
        self.words.answered = Some(d.loop_index);
        let before = self.words.before.take();
        let drawn = self.words.open.take().is_some() && before.is_some();
        // The answer's own words: a delta that was lost shows here.
        let words = d.text.clone();
        if words.trim().is_empty() {
            return;
        }
        if !d.plans {
            if !drawn {
                self.say(&words);
                self.end_reply();
            }
            return;
        }
        // Off stdout: taken back where it was drawn, or never put there.
        let off = before.is_none_or(|b| self.take_back(b));
        if self.words.shown {
            self.plan_line(&words);
        } else if drawn && off {
            let line = first_line(&words, style::terminal_width());
            let _ = writeln!(self.err, "{line}");
        }
        if off {
            self.words.held.push((d.loop_index, words));
        }
    }

    /// The turn is over: what it held and its result does not call planning
    /// is printed, and so is what a turn that never answered had written.
    pub(super) fn turn_over(&mut self, planned: Option<&Planned>) {
        self.words.answered = None;
        for (i, words) in std::mem::take(&mut self.words.held) {
            if planned.is_none_or(|p| !p.loops.contains(&i)) {
                self.say(&words);
                self.end_reply();
            }
        }
        self.flush_open();
    }

    /// A tool is called: a loop still being written was its planning, though
    /// its answer was never heard.
    pub(super) fn called(&mut self) {
        if let Some((loop_index, text)) = self.words.open.clone() {
            self.answered(&ModelDelta {
                loop_index,
                text,
                plans: true,
                ..Default::default()
            });
        }
    }

    /// The words of a loop that ended with no answer, as they came.
    fn flush_open(&mut self) {
        let drawn = self.words.before.take().is_some();
        if let Some((_, words)) = self.words.open.take() {
            if !drawn && !words.is_empty() {
                self.say(&words);
            }
        }
    }

    /// Take the words drawn since `b` off the screen: false when they cannot
    /// be, and stay.
    fn take_back(&mut self, b: Before) -> bool {
        self.settle();
        let rows = self.rows - b.rows;
        if self.printed != b.others || rows >= self.height {
            return false;
        }
        if rows > 0 {
            let _ = write!(self.out, "\x1b[{rows}A\r\x1b[J");
            let _ = self.out.flush();
        }
        self.rows = b.rows;
        self.marker = b.marker;
        true
    }

    /// `--planning`, for a printer that is not the terminal's.
    #[cfg(test)]
    pub(super) fn planning_for_tests(mut self, on: bool) -> Self {
        self.words.shown = on;
        self
    }

    /// Planning on stderr, whole, under its label.
    pub(super) fn plan_line(&mut self, words: &str) {
        self.settle();
        let text = words.trim_end().replace('\n', "\n             ");
        let _ = writeln!(self.err, "  (planning) {text}");
    }

    /// A piece of the reply on stdout, its handles as numbered marks.
    pub(super) fn say(&mut self, text: &str) {
        if self.thinking_open {
            let _ = writeln!(self.err);
            self.thinking_open = false;
        }
        let shown = match self.marker.as_mut() {
            Some(m) => m.push(text),
            None => text.to_string(),
        };
        self.reply_text(&shown);
    }

    /// A whole answer was printed: its last line ends, so the next begins on
    /// one of its own.
    fn end_reply(&mut self) {
        self.settle();
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use theseus_protocol::{notify, Event, TurnFailed, TurnSubmitResult};

    use super::super::{Mode, Printer};
    use super::*;

    type P = Printer<Vec<u8>, Vec<u8>>;

    fn printer(mode: Mode) -> P {
        Printer::to(mode, false, Vec::new(), Vec::new())
    }

    /// A loop of the turn, as the daemon tells it: its words in two pieces,
    /// its answer, and the tool it calls, if any.
    fn turn_loop(p: &mut P, i: u32, words: &str, tool: Option<&str>) {
        let (a, b) = words.split_at(words.len() / 2);
        for text in [a, b] {
            p.on(
                notify::MODEL_DELTA,
                &json!({"turn_id": "turn_a", "loop_index": i, "text": text}),
            );
        }
        p.on(
            notify::MODEL_ANSWERED,
            &json!({"turn_id": "turn_a", "loop_index": i, "text": words, "plans": tool.is_some()}),
        );
        if let Some(tool) = tool {
            p.on(
                notify::TOOL_STARTED,
                &json!({"session_id": "ses_a", "turn_id": "turn_a", "tool": tool,
                    "tool_use_id": format!("tu_{i}"), "correlation_id": "act_1", "backend": "inproc"}),
            );
        }
    }

    fn ended(p: &mut P, loops: &[u32]) {
        let planned = (!loops.is_empty()).then(|| Planned {
            loops: loops.to_vec(),
            reply: String::new(),
        });
        p.on_event(&Event::TurnEnded(TurnSubmitResult {
            session_id: "ses_a".into(),
            turn_id: "turn_a".into(),
            stop_reason: "no_tool_calls".into(),
            planned,
            ..Default::default()
        }));
        p.settle();
    }

    fn parts(p: P) -> (String, String) {
        let (out, err) = p.into_parts();
        (
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    }

    /// `theseus ask` puts the reply alone on stdout, and nothing of the
    /// planning anywhere; `--planning` puts it on stderr, in its place among
    /// the calls, and stdout is the same.
    #[test]
    fn stdout_has_the_reply_alone_and_the_flag_puts_the_planning_on_stderr() {
        let run = |shown| {
            let mut p = printer(Mode::Text).planning_for_tests(shown);
            turn_loop(
                &mut p,
                0,
                "Let me look at the tide table first.",
                Some("fs.read"),
            );
            turn_loop(
                &mut p,
                1,
                "Now the chart.\nThen the pilot book.",
                Some("fs.grep"),
            );
            turn_loop(&mut p, 2, "High tide is at 7.", None);
            ended(&mut p, &[0, 1]);
            parts(p)
        };
        let calls = "  → fs.read\n  → fs.grep\n";
        assert_eq!(
            run(false),
            ("High tide is at 7.\n".to_string(), calls.to_string())
        );
        assert_eq!(
            run(true),
            (
                "High tide is at 7.\n".to_string(),
                "  (planning) Let me look at the tide table first.\n  → fs.read\n  \
                 (planning) Now the chart.\n             Then the pilot book.\n  → fs.grep\n"
                    .to_string()
            )
        );
    }

    /// On a terminal the words are drawn as they come, and planning is taken
    /// off it again when its tools are called: one line in its place, or, with
    /// `--planning`, all of it, on stderr either way. What the terminal cannot
    /// take back stays, and is not printed again.
    #[test]
    fn a_terminal_takes_planning_back_and_stderr_has_it() {
        let run = |shown, height| {
            let mut p = printer(Mode::Text).planning_for_tests(shown);
            p.markdown(60);
            p.height = height;
            turn_loop(
                &mut p,
                0,
                "Let me look.\n\nThe table is long.",
                Some("fs.read"),
            );
            turn_loop(&mut p, 1, "High tide is at 7.", None);
            ended(&mut p, &[0]);
            parts(p)
        };
        let back = "Let me look.\n\nThe table is long.\n\x1b[3A\r\x1b[J";
        let reply = "High tide is at 7.\n";
        let (out, err) = run(false, 40);
        assert_eq!(out, format!("{back}{reply}"));
        assert_eq!(err, "  (planning) Let me look.…\n  → fs.read\n");
        let (out, err) = run(true, 40);
        assert_eq!(out, format!("{back}{reply}"));
        assert_eq!(
            err,
            "  (planning) Let me look.\n             \n             The table is long.\n  → fs.read\n"
        );
        let (out, err) = run(false, 3);
        assert_eq!(out, format!("Let me look.\n\nThe table is long.\n{reply}"));
        assert_eq!(err, "  → fs.read\n");
    }

    /// Words the daemon does not call planning (a question's own, an answer to
    /// a message that joined the turn) print when they are whole, before the
    /// tools they came with, and once.
    #[test]
    fn kept_words_print_before_their_tools_and_in_order() {
        let mut p = printer(Mode::Text);
        let words = "Two charts disagree.\nThe newer one is unsigned.";
        p.on(
            notify::MODEL_ANSWERED,
            &json!({"turn_id": "turn_a", "loop_index": 0, "text": words}),
        );
        p.settle();
        assert_eq!(String::from_utf8_lossy(&p.out), format!("{words}\n"));
        turn_loop(&mut p, 1, "Using the newer one.", None);
        ended(&mut p, &[]);
        assert_eq!(parts(p).0, format!("{words}\nUsing the newer one.\n"));
    }

    /// Never hidden: a turn's last words though it called a tool after them,
    /// words its result does not call planning, and every word of a turn that
    /// failed.
    #[test]
    fn what_is_not_planning_is_printed_at_the_turns_end() {
        let mut p = printer(Mode::Text);
        turn_loop(&mut p, 0, "Looking.", Some("fs.read"));
        turn_loop(&mut p, 1, "High tide is at 7. Saving it.", Some("fs.write"));
        turn_loop(&mut p, 2, "", None);
        ended(&mut p, &[0]);
        assert_eq!(parts(p).0, "High tide is at 7. Saving it.\n");

        let mut p = printer(Mode::Text);
        turn_loop(&mut p, 0, "Looking.", Some("fs.read"));
        p.on(
            notify::MODEL_DELTA,
            &json!({"turn_id": "turn_a", "loop_index": 1, "text": "High ti"}),
        );
        p.on_event(&Event::TurnFailed(TurnFailed {
            session_id: "ses_a".into(),
            turn_id: Some("turn_a".into()),
            error: "the lighthouse is busy".into(),
            ..Default::default()
        }));
        p.settle();
        let (out, err) = parts(p);
        assert_eq!(out, "Looking.\nHigh ti\n");
        assert!(err.contains("the lighthouse is busy"), "{err}");
    }

    /// An answer that calls nothing prints when it is whole, though the turn
    /// goes on; and a message the re-ask check withdrew prints nothing more.
    #[test]
    fn an_answer_prints_when_it_is_whole_and_once() {
        let mut p = printer(Mode::Text);
        turn_loop(&mut p, 0, "High tide is at 7.", None);
        p.on(
            notify::MODEL_ANSWERED,
            &json!({"turn_id": "turn_a", "loop_index": 0, "text": "*(Withdrawn)*"}),
        );
        turn_loop(&mut p, 1, "Low tide is at 1.", None);
        ended(&mut p, &[]);
        assert_eq!(parts(p).0, "High tide is at 7.\nLow tide is at 1.\n");
    }

    /// `watch` shows every word as it comes, planning too.
    #[test]
    fn watch_shows_every_word() {
        let mut p = printer(Mode::Watch);
        turn_loop(&mut p, 0, "Looking.", Some("fs.read"));
        turn_loop(&mut p, 1, "Done.", None);
        ended(&mut p, &[0]);
        assert_eq!(parts(p).0, "Looking.\nDone.\n");
    }

    /// Planning taken back leaves one line, its first, cut to the terminal.
    #[test]
    fn the_line_for_planning_taken_back_is_its_first_cut_to_the_width() {
        assert_eq!(first_line("Looking.", 80), "  (planning) Looking.");
        assert_eq!(
            first_line("Looking.\nThen the chart.", 80),
            "  (planning) Looking.…"
        );
        let long = first_line(&"reef ".repeat(40), 40);
        assert!(long.chars().count() <= 40 && long.ends_with('…'), "{long}");
    }
}

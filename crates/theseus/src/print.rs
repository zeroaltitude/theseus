//! The CLI's printer (theseus-7yx, step 10a): it writes the library's lines.
//! A command's lines go out one to a line, whatever their tag. A session's
//! events (`Printer`) put the reply on stdout as it comes and every other line
//! on stderr, with a run of thinking under its label.

mod words;

use std::io::{self, IsTerminal, Stderr, Stdout, Write};

use serde::Deserialize;
use serde_json::Value;
use theseus_client::program_status::{Reporter, Sink};
use theseus_client::render::md::Markdown;
use theseus_client::render::style::{self, Mode as Look, StyledLine};
use theseus_client::render::{self, Line, Show, Tag};
use theseus_protocol::work::WorkView;
use theseus_protocol::{ConfirmRequest, Event, TurnSubmitResult};

/// What a `Printer` shows of a session's events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// The reply on stdout as it comes, its turn's planning left out
    /// (`words.rs`), and each event on stderr: `ask`, and the turn `confirm`
    /// follows.
    Text,
    /// Each event on stderr, and none of the reply, which the command prints
    /// once at the end: `ask --no-stream`.
    Quiet,
    /// `Text`, plus each turn's start and end and every context decision:
    /// `watch`.
    Watch,
    /// Nothing: the command prints its result as JSON (`--json`).
    Json,
}

/// Each line's text, one to a line. Outside a session's events, the CLI
/// prints every tag alike.
pub fn lines(w: &mut impl Write, lines: &[Line]) -> io::Result<()> {
    for l in lines {
        writeln!(w, "{}", render::diffview::plain(&l.text))?;
    }
    Ok(())
}

/// A whole reply on `w`: drawn as markdown when stdout shows styles, else the
/// text and a newline, as it always was (`ask --no-stream`).
pub fn reply(w: &mut impl Write, text: &str) -> io::Result<()> {
    if !style::styled_stdout() {
        return writeln!(w, "{text}");
    }
    let width = style::prose_width(style::terminal_width());
    for l in Markdown::render(text, width, Look::Ansi) {
        writeln!(w, "{}", l.ansi())?;
    }
    Ok(())
}

/// A line under a reply (the turn's status line) on stderr: on a terminal,
/// broken at its spaces to the terminal's width, so no word is cut where the
/// terminal's own wrap would; anywhere else, as it is (theseus-rn7s).
pub fn footer(text: &str) {
    use std::io::IsTerminal;
    if !style::is_plain() && io::stderr().is_terminal() && style::color_allowed() {
        let width = style::prose_width(style::terminal_width());
        for l in render::md::wrap_text(text, width) {
            eprintln!("{l}");
        }
    } else {
        eprintln!("{text}");
    }
}

/// Prints a session's live events for a terminal: the model's text on `out`
/// (stdout), everything else (tools, confirmations, context decisions) on
/// `err` (stderr).
pub struct Printer<O: Write = Stdout, E: Write = Stderr> {
    /// What the events show; nothing under `--json`.
    show: Option<Show>,
    out: O,
    err: E,
    stdout_mid_line: bool,
    thinking_open: bool,
    /// The calls in flight, so a `←` line can name its call (theseus-d1hi).
    flight: render::Flight,
    /// The reply's handles as numbered marks, once `mark_cites` turns it on
    /// (theseus-ejdk).
    marker: Option<render::cite::Marker>,
    /// The reply drawn as markdown, on a terminal (theseus-rn7s): it goes out
    /// by complete lines, styled. None: the text as it came.
    md: Option<Markdown>,
    /// How many lines `print` was given, for a caller that asks whether an
    /// event showed anything.
    printed: u64,
    /// A diff's rows are painted (theseus-z6au): only on a terminal that
    /// takes colour.
    colour: bool,
    /// The conversation's state, told to the terminal (issue 78): the bytes of
    /// its reports go out on `out` in order with the reply, and none go
    /// anywhere the terminal cannot show them. Off unless `reporting` turned it
    /// on.
    report: Reporter,
    /// The running turn's words, and which of them are its reply (issue 153).
    words: words::Words,
    /// The rows of the reply drawn on a terminal so far, and the terminal's own.
    rows: usize,
    height: usize,
}

/// Colour on `err`: a terminal, `NO_COLOR` unset or empty, `TERM` not `dumb`,
/// and no `--plain` (term-render's flag: the text as it always was).
fn colour_on(err: &impl IsTerminal) -> bool {
    let env = |k: &str| std::env::var(k).ok();
    !style::is_plain() && colour_for(err.is_terminal(), env("NO_COLOR"), env("TERM"))
}

fn colour_for(tty: bool, no_color: Option<String>, term: Option<String>) -> bool {
    tty && no_color.is_none_or(|v| v.is_empty()) && term.is_none_or(|t| t != "dumb")
}

impl Printer {
    /// A printer to the terminal: a reply is drawn as markdown (`ask`, a turn
    /// `confirm` follows, `watch`) when stdout shows styles, and is the text as
    /// it came otherwise (a pipe, `NO_COLOR`, `--plain`).
    pub fn new(mode: Mode, thinking: bool) -> Self {
        let mut p = Self::to(mode, thinking, io::stdout(), io::stderr());
        if matches!(mode, Mode::Text | Mode::Watch) && style::styled_stdout() {
            p.md = Some(Markdown::new(
                style::prose_width(style::terminal_width()),
                Look::Ansi,
            ));
        }
        p.height = style::terminal_height();
        p.colour = colour_on(&io::stderr());
        p
    }

    /// Tell the terminal the conversation's state as this printer hears it
    /// (issue 78): `working` while a turn runs, `blocked` on a card, `done` or
    /// `error` at its end. Only where stdout shows styles, and never under
    /// `--json`, whose stdout is for machines.
    pub fn reporting(mut self, on: bool) -> Self {
        if on && self.show.is_some() {
            self.report = Reporter::new(Sink::stdout(), None);
        }
        self
    }

    /// `--planning`: what the turn writes before it calls its tools, on
    /// stderr (issue 153).
    pub fn planning(mut self, on: bool) -> Self {
        self.words.shown = on;
        self
    }
}

impl<O: Write, E: Write> Printer<O, E> {
    /// `thinking`: the model's thinking summaries too, on `err`, as they
    /// stream.
    pub fn to(mode: Mode, thinking: bool, out: O, err: E) -> Self {
        let show = |reply, turns| {
            Some(Show {
                reply,
                thinking,
                turns,
            })
        };
        Self {
            show: match mode {
                Mode::Text => show(true, false),
                Mode::Quiet => show(false, false),
                Mode::Watch => show(true, true),
                Mode::Json => None,
            },
            out,
            err,
            stdout_mid_line: false,
            thinking_open: false,
            flight: render::Flight::default(),
            marker: None,
            md: None,
            printed: 0,
            colour: false,
            report: Reporter::off(),
            words: words::Words::of(mode == Mode::Text),
            rows: 0,
            height: 0,
        }
    }

    /// The lines shown so far (a count only a caller compares with itself).
    pub fn lines_printed(&self) -> u64 {
        self.printed
    }

    /// Draw the reply as markdown at `width`, in ANSI (a test's choice; `new`
    /// decides for a terminal).
    #[cfg(test)]
    pub fn markdown(&mut self, width: usize) {
        self.md = Some(Markdown::new(width, Look::Ansi));
    }

    /// Tell the terminal the conversation's state on `out`, through `sink` (a
    /// test's choice; `reporting` decides for a terminal).
    #[cfg(test)]
    pub fn reports_to(&mut self, sink: Sink) {
        self.report = Reporter::new(sink, None);
    }

    /// Write rendered lines, each complete.
    fn write_styled(&mut self, lines: &[StyledLine]) {
        for l in lines {
            let _ = writeln!(self.out, "{}", l.ansi());
        }
        self.rows += lines.len();
        let _ = self.out.flush();
    }

    /// Show the reply's handles (`[m:a1b2c3]`) as numbered marks as the text
    /// streams, for `footnotes` to explain once the turn ends (theseus-ejdk).
    pub fn mark_cites(&mut self) {
        self.marker = Some(render::cite::Marker::default());
    }

    /// The footnote block under a reply: each mark's source, with the
    /// command that opens it. Nothing when no handle streamed past.
    pub fn footnotes(&mut self, cites: &[theseus_protocol::cite::Citation]) {
        self.settle();
        let Some(m) = self.marker.as_ref().filter(|m| !m.is_empty()) else {
            return;
        };
        for l in m.notes(cites) {
            let _ = writeln!(self.out, "{}", l.text);
        }
        let _ = self.out.flush();
    }

    /// What it wrote to `out` and to `err`.
    #[cfg(test)]
    pub fn into_parts(self) -> (O, E) {
        (self.out, self.err)
    }

    /// Finish a partial stdout line or thinking run before an event line.
    pub fn settle(&mut self) {
        if let Some(rest) = self.marker.as_mut().map(render::cite::Marker::finish) {
            if !rest.is_empty() {
                self.reply_text(&rest);
            }
        }
        if let Some(md) = self.md.as_mut() {
            let lines = md.finish();
            self.write_styled(&lines);
        }
        if self.thinking_open {
            let _ = writeln!(self.err);
            self.thinking_open = false;
        }
        if self.stdout_mid_line {
            let _ = writeln!(self.out);
            let _ = self.out.flush();
            self.stdout_mid_line = false;
        }
    }

    /// The turn's call came back: settle what is open, and say how the turn
    /// ended. The result is the one thing a lost notification cannot take away.
    pub fn call_returned(&mut self, call: &anyhow::Result<Value>) {
        let ended = call.as_ref().ok();
        let ended = ended.and_then(|v| TurnSubmitResult::deserialize(v).ok());
        self.turn_over(ended.and_then(|r| r.planned).as_ref());
        self.settle();
        if !self.report.is_on() {
            return;
        }
        let bytes = match call {
            Ok(v) => serde_json::from_value::<TurnSubmitResult>(v.clone())
                .map(|r| self.report.ended(&r))
                .unwrap_or_default(),
            // A second signal ended the run: the owner interrupted.
            Err(e)
                if e.downcast_ref::<theseus_client::outcome::Signalled>()
                    .is_some() =>
            {
                self.report.interrupted()
            }
            // The daemon's own words for a refusal, without its class and code; its
            // class says a stop (`stopped`), which is no failure.
            Err(e) => {
                let (class, why) = match e.downcast_ref::<theseus_client::CallError>() {
                    Some(c) => (
                        c.data
                            .get("class")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        c.message.clone(),
                    ),
                    None => (None, e.to_string()),
                };
                self.report.failed(class.as_deref(), &why)
            }
        };
        self.reported(&bytes);
    }

    /// A read of the conversation (a watch's start, or after lost events): whether
    /// a turn runs and which cards wait.
    pub fn observed(&mut self, working: bool, confirms: &[ConfirmRequest]) {
        let bytes = self.report.observed(working, confirms);
        self.reported(&bytes);
    }

    /// The work running under the conversation, as records of its own: a task or a
    /// job each, and a clear for each that ended.
    pub fn children<'a>(&mut self, views: impl IntoIterator<Item = &'a WorkView>) {
        let bytes = self.report.children(views);
        self.reported(&bytes);
    }

    /// The screen is leaving: its records are cleared.
    pub fn finish_reports(&mut self) {
        let bytes = self.report.finish();
        self.reported(&bytes);
    }

    /// Write the bytes of a report, in order with the reply.
    fn reported(&mut self, bytes: &[u8]) {
        if !bytes.is_empty() {
            let _ = self.out.write_all(bytes);
            let _ = self.out.flush();
        }
    }

    /// One notification, as the connection hands it over.
    pub fn on(&mut self, m: &str, p: &Value) {
        if let Ok(Some(e)) = Event::from_notification(m, p) {
            self.on_event(&e);
        }
    }

    pub fn on_event(&mut self, e: &Event) {
        let bytes = self.report.event(e);
        self.reported(&bytes);
        let Some(show) = self.show else {
            return;
        };
        match e {
            Event::ModelDelta(d) if self.words.reply_only => {
                self.wrote(d);
                return;
            }
            Event::ModelAnswered(d) if self.words.reply_only => self.answered(d),
            // `--no-stream` prints the reply from the turn's result.
            Event::ModelAnswered(d) if !show.reply && self.words.shown && d.plans => {
                if !d.text.trim().is_empty() {
                    self.plan_line(&d.text);
                }
            }
            Event::ToolProposed(_) | Event::ToolStarted(_) => self.called(),
            Event::TurnEnded(r) => self.turn_over(r.planned.as_ref()),
            Event::TurnFailed(_) => self.turn_over(None),
            _ => {}
        }
        for line in self.flight.event(e, show) {
            self.print(&line);
        }
    }

    /// A piece of the reply on stdout: drawn when it makes complete lines of
    /// markdown, else as it came.
    fn reply_text(&mut self, shown: &str) {
        if let Some(md) = self.md.as_mut() {
            let lines = md.push(shown);
            self.write_styled(&lines);
            return;
        }
        let _ = self.out.write_all(shown.as_bytes());
        let _ = self.out.flush();
        if !shown.is_empty() {
            self.stdout_mid_line = !shown.ends_with('\n');
        }
    }

    /// One line of a session's events. The reply's text goes on stdout as it
    /// comes, and the thinking's on stderr under its label, each a piece of
    /// its stream; every other line goes on stderr, whole.
    fn print(&mut self, line: &Line) {
        self.printed += 1;
        match line.tag {
            Tag::Reply => self.say(&line.text),
            Tag::Thinking => {
                if !self.thinking_open {
                    self.settle();
                    let _ = write!(self.err, "  (thinking) ");
                    self.thinking_open = true;
                }
                let _ = write!(self.err, "{}", line.text.replace('\n', "\n             "));
            }
            _ => {
                self.settle();
                let _ = writeln!(self.err, "{}", render::diffview::paint(line, self.colour));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use theseus_protocol::notify;

    /// A printer's mode (theseus-0g4): `Text` streams the reply and ends its
    /// partial line before an event line; `Quiet` prints the events and none
    /// of the reply; `Watch` adds each turn's start; `Json` prints nothing.
    #[test]
    fn each_mode_prints_what_it_says() {
        let delta =
            |text: &str| serde_json::json!({"turn_id": "turn_a", "loop_index": 0, "text": text});
        let events = [
            (
                notify::TURN_STARTED,
                serde_json::json!({"session_id": "ses_a", "turn_id": "turn_a", "continuation": true}),
            ),
            (notify::MODEL_THINKING, delta("hm")),
            (notify::MODEL_DELTA, delta("Half a line")),
            (
                notify::TOOL_STARTED,
                serde_json::json!({"session_id": "ses_a", "turn_id": "turn_a", "tool": "fs.read",
                    "tool_use_id": "tu_1", "correlation_id": "act_1", "backend": "inproc"}),
            ),
            (notify::MODEL_DELTA, delta(" and the rest\n")),
        ];
        let run = |mode, thinking| {
            let mut p = Printer::to(mode, thinking, Vec::new(), Vec::new());
            for (m, v) in &events {
                p.on(m, v);
            }
            p.turn_over(None);
            p.settle();
            let (out, err) = p.into_parts();
            (
                String::from_utf8(out).unwrap(),
                String::from_utf8(err).unwrap(),
            )
        };
        let reply = "Half a line\n and the rest\n".to_string();
        assert_eq!(
            run(Mode::Text, true),
            (reply.clone(), "  (thinking) hm\n  → fs.read\n".to_string())
        );
        assert_eq!(
            run(Mode::Quiet, true),
            (String::new(), "  (thinking) hm\n  → fs.read\n".to_string())
        );
        assert_eq!(
            run(Mode::Watch, false),
            (
                reply,
                "── turn turn_a (continuation)\n  → fs.read\n".to_string()
            )
        );
        assert_eq!(run(Mode::Json, true), (String::new(), String::new()));
    }

    /// A reply drawn as markdown (theseus-rn7s): lines go out whole as they
    /// complete, a paragraph when its blank line comes, and what is still open
    /// is drawn before an event line, so the reply never lands below a tool
    /// line that came after it.
    #[test]
    fn a_reply_is_drawn_by_whole_lines_and_ends_before_an_event_line() {
        let delta =
            |text: &str| serde_json::json!({"turn_id": "turn_a", "loop_index": 0, "text": text});
        let mut p = Printer::to(Mode::Text, false, Vec::new(), Vec::new());
        p.markdown(20);
        p.on(notify::MODEL_DELTA, &delta("# Tit"));
        p.on(
            notify::MODEL_DELTA,
            &delta("le\n\nSome **bold** words that wrap"),
        );
        p.on(notify::MODEL_DELTA, &delta(" here"));
        p.on(
            notify::TOOL_STARTED,
            &serde_json::json!({"session_id": "ses_a", "turn_id": "turn_a", "tool": "fs.read",
                "tool_use_id": "tu_1", "correlation_id": "act_1", "backend": "inproc"}),
        );
        p.on(notify::MODEL_DELTA, &delta("After the tool.\n"));
        p.settle();
        let (out, err) = p.into_parts();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "\x1b[1;4mTitle\x1b[0m\n\nSome \x1b[1mbold\x1b[0m words that\nwrap here\nAfter the tool.\n"
        );
        assert_eq!(String::from_utf8(err).unwrap(), "  → fs.read\n");
    }

    fn subagent_ended() -> Event {
        Event::ToolEnded(theseus_protocol::ToolEnded {
            tool_use_id: "t1".into(),
            tool: "profile.ask".into(),
            status: "ok".into(),
            subagent: Some(theseus_protocol::SubagentAnswer {
                profile: "haiku".into(),
                provider: "anthropic".into(),
                model: "claude-haiku-5-5".into(),
                asked_by: "sonnet".into(),
                text: "Hello from the other model.".into(),
                cost_usd: Some(0.0031),
                elapsed_ms: 1_300,
                output_tokens: 12,
                cut: false,
                call: "act_1".into(),
                outcome: String::new(),
            }),
            ..theseus_protocol::ToolEnded::default()
        })
    }

    /// A subagent's answer (issue 28) is a message of the conversation in `theseus ask`'s output: its
    /// words on stdout, in order BEFORE the reply that follows, and its footer, which names the
    /// profile and model that answered and says who asked, on stderr; a `--json` run prints none of it.
    #[test]
    fn a_subagents_answer_is_printed_before_the_reply_with_its_own_footer() {
        let delta =
            |text: &str| serde_json::json!({"turn_id": "turn_a", "loop_index": 0, "text": text});
        for mode in [Mode::Text, Mode::Quiet, Mode::Watch] {
            let mut p = Printer::to(mode, false, Vec::new(), Vec::new());
            p.on_event(&subagent_ended());
            p.on(notify::MODEL_DELTA, &delta("It said hello.\n"));
            p.turn_over(None);
            p.settle();
            let (out, err) = p.into_parts();
            let (out, err) = (
                String::from_utf8(out).unwrap(),
                String::from_utf8(err).unwrap(),
            );
            let shown = out
                .find("Hello from the other model.")
                .expect("the words are shown");
            if mode != Mode::Quiet {
                assert!(
                    shown < out.find("It said hello.").unwrap(),
                    "before the reply: {out}"
                );
            }
            assert!(
                out.contains("🛰️ Hello from the other model."),
                "the icon before the first word: {out}"
            );
            assert!(
                err.contains(
                    "[haiku → anthropic/claude-haiku-5-5 · subagent answer, asked by sonnet · $0.0031 · 1.3 s]"
                ),
                "{err}"
            );
        }
        let mut p = Printer::to(Mode::Json, false, Vec::new(), Vec::new());
        p.on_event(&subagent_ended());
        let (out, err) = p.into_parts();
        assert_eq!((out, err), (Vec::new(), Vec::new()));
    }

    /// An answer whose turn was stopped or failed says so under it, in the words every surface says,
    /// on stderr; a turn that ended well adds nothing.
    #[test]
    fn a_stopped_or_failed_turns_answer_says_so_under_it() {
        let ended = |stop: &str| {
            Event::TurnEnded(theseus_protocol::TurnSubmitResult {
                session_id: "ses_a".into(),
                turn_id: "turn_a".into(),
                stop_reason: stop.into(),
                ..Default::default()
            })
        };
        let failed = Event::TurnFailed(theseus_protocol::TurnFailed {
            session_id: "ses_a".into(),
            turn_id: Some("turn_a".into()),
            error: "the lighthouse is busy".into(),
            ..Default::default()
        });
        let run = |last: Event| {
            let mut p = Printer::to(Mode::Text, false, Vec::new(), Vec::new());
            let Event::ToolEnded(mut t) = subagent_ended() else {
                unreachable!()
            };
            t.turn_id = "turn_a".into();
            p.on_event(&Event::ToolEnded(t));
            p.on_event(&last);
            String::from_utf8(p.into_parts().1).unwrap()
        };
        let mark = |w: &str| format!("haiku · claude-haiku-5-5 · {w}");
        assert!(run(ended("stopped")).contains(&mark("the turn that asked was stopped")));
        assert!(run(failed).contains(&mark("the turn that asked then failed")));
        assert!(!run(ended("end_turn")).contains("the turn that asked"));
    }

    /// A turn a stop aborted is told as a failure of class `stopped`: its answer says the turn was
    /// stopped, as the record and Discord say.
    #[test]
    fn an_answer_of_a_turn_a_stop_aborted_says_it_was_stopped() {
        let mut p = Printer::to(Mode::Text, false, Vec::new(), Vec::new());
        let Event::ToolEnded(mut t) = subagent_ended() else {
            unreachable!()
        };
        t.turn_id = "turn_a".into();
        p.on_event(&Event::ToolEnded(t));
        p.on_event(&Event::TurnFailed(theseus_protocol::TurnFailed {
            session_id: "ses_a".into(),
            turn_id: Some("turn_a".into()),
            class: Some("stopped".into()),
            error: "stopped".into(),
            ..Default::default()
        }));
        let err = String::from_utf8(p.into_parts().1).unwrap();
        assert!(
            err.contains("haiku · claude-haiku-5-5 · the turn that asked was stopped"),
            "{err}"
        );
        assert!(!err.contains("then failed"), "{err}");
    }

    fn edit_events() -> Vec<Event> {
        use serde_json::json;
        use theseus_protocol::{ToolDiff, ToolEnded, ToolProposed, ToolStarted};
        let unified = "--- tides.py\n+++ tides.py\n@@ -48,3 +48,3 @@\n     highest = max(h)\n-    return lowest - highest\n+    return highest - lowest\n \n";
        vec![
            Event::ToolProposed(ToolProposed {
                tool_use_id: "t1".into(),
                tool: "fs.edit".into(),
                input: json!({"path": "tides.py", "old_string": "lowest - highest", "new_string": "highest - lowest"}),
                ..ToolProposed::default()
            }),
            Event::ToolStarted(ToolStarted {
                tool_use_id: "t1".into(),
                tool: "fs.edit".into(),
                ..ToolStarted::default()
            }),
            Event::ToolEnded(ToolEnded {
                tool_use_id: "t1".into(),
                tool: "fs.edit".into(),
                status: "ok".into(),
                diff: Some(ToolDiff {
                    path: "tides.py".into(),
                    added: 1,
                    removed: 1,
                    unified: unified.into(),
                    truncated: false,
                }),
                ..ToolEnded::default()
            }),
        ]
    }

    /// theseus-z6au: a tool line says what the call does, not only its tool;
    /// the finished edit shows its diff; and on a pipe none of it carries an
    /// escape or a mark.
    #[test]
    fn a_tool_line_is_words_and_a_finished_edit_shows_its_diff() {
        let mut p = Printer::to(Mode::Watch, false, Vec::new(), Vec::new());
        for e in edit_events() {
            p.on_event(&e);
        }
        let (_, err) = p.into_parts();
        let err = String::from_utf8(err).unwrap();
        assert!(err.starts_with("  → Edit tides.py\n"), "{err}");
        assert!(
            !err.contains("→ fs.edit"),
            "the start names it again: {err}"
        );
        assert!(err.contains("  ⎿ tides.py  +1 −1\n"), "{err}");
        assert!(
            err.contains("    49 -     return lowest - highest\n"),
            "{err}"
        );
        assert!(
            err.contains("    49 +     return highest - lowest\n"),
            "{err}"
        );
        assert!(
            !err.contains('\x1b') && !err.contains(MARKS),
            "no escape on a pipe: {err:?}"
        );
    }

    const MARKS: [char; 2] = ['\u{1}', '\u{2}'];

    #[test]
    fn a_terminal_paints_the_diff_and_marks_the_changed_words() {
        let mut p = Printer::to(Mode::Watch, false, Vec::new(), Vec::new());
        p.colour = true;
        for e in edit_events() {
            p.on_event(&e);
        }
        let (_, err) = p.into_parts();
        let err = String::from_utf8(err).unwrap();
        let del = err.lines().find(|l| l.contains("49 -")).unwrap();
        let add = err.lines().find(|l| l.contains("49 +")).unwrap();
        assert!(
            del.starts_with("\x1b[31m") && del.contains("\x1b[1;97;41mlowest\x1b[0m"),
            "{del:?}"
        );
        assert!(
            add.starts_with("\x1b[32m") && add.contains("\x1b[1;97;42mhighest\x1b[0m"),
            "{add:?}"
        );
    }

    /// Colour only on a terminal, and never under `NO_COLOR` or `TERM=dumb`.
    #[test]
    fn colour_is_for_a_terminal_that_takes_it() {
        let s = |v: &str| Some(v.to_string());
        assert!(colour_for(true, None, s("xterm-256color")));
        assert!(colour_for(true, s(""), None), "an empty NO_COLOR is unset");
        assert!(!colour_for(false, None, s("xterm")), "a pipe");
        assert!(!colour_for(true, s("1"), s("xterm")), "NO_COLOR");
        assert!(!colour_for(true, None, s("dumb")), "TERM=dumb");
    }

    // ------------------------------------------------------------ the status

    fn reports_of(out: &[u8]) -> Vec<String> {
        let text = String::from_utf8(out.to_vec()).unwrap();
        let mut found = Vec::new();
        let mut rest = text.as_str();
        while let Some(at) = rest.find("\x1b]7501;") {
            let tail = &rest[at..];
            let end = tail.find('\x07').unwrap() + 1;
            found.push(tail[..end].to_string());
            rest = &tail[end..];
        }
        found
    }

    fn turn_result(output: &str) -> serde_json::Value {
        serde_json::json!({"session_id": "ses_a", "turn_id": "turn_a", "loops": 1,
            "output": output, "stop_reason": "end_turn", "provider_stop_reason": "end_turn",
            "model": "m", "usage": {"input_tokens": 1, "output_tokens": 1}, "elapsed_ms": 1})
    }

    /// A printer that reports writes each state on `out`, in order with the
    /// reply: `working` as the turn starts, the reply's own text, then `done`
    /// with its first line when the call returns; and its stderr is unchanged.
    #[test]
    fn a_reporting_printer_writes_each_state_in_order_with_the_reply() {
        let mut p = Printer::to(Mode::Text, false, Vec::new(), Vec::new());
        p.reports_to(Sink::new(true, false));
        p.on(
            notify::TURN_STARTED,
            &serde_json::json!({"session_id": "ses_a", "turn_id": "turn_a"}),
        );
        p.on(
            notify::MODEL_DELTA,
            &serde_json::json!({"turn_id": "turn_a", "loop_index": 0, "text": "Hello\n"}),
        );
        p.call_returned(&Ok(turn_result("Hello\nMore\n")));
        let (out, err) = p.into_parts();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "\x1b]7501;state=working:app=theseus:msg=dGhpbmtpbmc=\x07\
             Hello\n\
             \x1b]7501;state=done:app=theseus:msg=SGVsbG8=\x07"
        );
        assert_eq!(err, b"");
    }

    /// The call's result is the one thing a lost notification cannot take away: with
    /// no event at all, a returned turn is `done`, and said once if the end also
    /// came as a notification.
    #[test]
    fn a_returned_turn_is_reported_whether_or_not_its_events_came() {
        let mut p = Printer::to(Mode::Quiet, false, Vec::new(), Vec::new());
        p.reports_to(Sink::new(true, false));
        p.call_returned(&Ok(turn_result("Hello")));
        let (out, _) = p.into_parts();
        assert_eq!(
            reports_of(&out),
            ["\x1b]7501;state=done:app=theseus:msg=SGVsbG8=\x07"]
        );
        let mut p = Printer::to(Mode::Quiet, false, Vec::new(), Vec::new());
        p.reports_to(Sink::new(true, false));
        p.on(notify::TURN_ENDED, &turn_result("Hello"));
        p.call_returned(&Ok(turn_result("Hello")));
        let (out, _) = p.into_parts();
        assert_eq!(reports_of(&out).len(), 1, "said once");
    }

    /// A call that came back with an error is `error` in the daemon's own words,
    /// with no class and no code; a run a second signal ended is `idle`.
    #[test]
    fn a_failed_call_is_error_and_a_signalled_run_is_idle() {
        let mut p = Printer::to(Mode::Text, false, Vec::new(), Vec::new());
        p.reports_to(Sink::new(true, false));
        let refused = theseus_client::CallError {
            code: -32000,
            message: "provider overloaded, try again".into(),
            data: serde_json::json!({"class": "overloaded", "transient": true}),
        };
        p.call_returned(&Err(refused.into()));
        let (out, _) = p.into_parts();
        assert_eq!(
            reports_of(&out),
            ["\x1b]7501;state=error:app=theseus:msg=cHJvdmlkZXIgb3ZlcmxvYWRlZCwgdHJ5IGFnYWlu\x07"]
        );
        let mut p = Printer::to(Mode::Text, false, Vec::new(), Vec::new());
        p.reports_to(Sink::new(true, false));
        p.call_returned(&Err(theseus_client::outcome::Signalled { signal: 2 }.into()));
        let (out, _) = p.into_parts();
        assert_eq!(reports_of(&out), ["\x1b]7501;state=idle:app=theseus\x07"]);
    }

    /// A call that came back as the daemon's `stopped` (an owner's or an operator's
    /// stop, which `ask` exits 9 on) is the interrupt: `idle`, never `error`.
    #[test]
    fn a_stopped_call_is_idle_not_error() {
        let mut p = Printer::to(Mode::Text, false, Vec::new(), Vec::new());
        p.reports_to(Sink::new(true, false));
        let stopped = theseus_client::CallError {
            code: -32000,
            message: "stopped by discord:dm".into(),
            data: serde_json::json!({"class": "stopped"}),
        };
        p.call_returned(&Err(stopped.into()));
        let (out, _) = p.into_parts();
        assert_eq!(reports_of(&out), ["\x1b]7501;state=idle:app=theseus\x07"]);
    }

    /// A read of the conversation says what it is doing now, and leaving clears the
    /// record.
    #[test]
    fn a_read_and_the_leaving_are_reported() {
        let mut p = Printer::to(Mode::Watch, false, Vec::new(), Vec::new());
        p.reports_to(Sink::new(true, false));
        p.observed(true, &[]);
        p.observed(true, &[]);
        p.finish_reports();
        p.finish_reports();
        let (out, _) = p.into_parts();
        assert_eq!(
            reports_of(&out),
            [
                "\x1b]7501;state=working:app=theseus:msg=dGhpbmtpbmc=\x07",
                "\x1b]7501;state=clear:app=theseus\x07",
            ]
        );
    }

    /// A printer that was not asked to report writes none, and `--json`'s stdout is
    /// for machines: nothing there either, whatever was asked.
    #[test]
    fn a_printer_that_was_not_asked_writes_no_report() {
        for mode in [Mode::Text, Mode::Quiet, Mode::Watch] {
            let mut p = Printer::to(mode, false, Vec::new(), Vec::new());
            p.on(
                notify::TURN_STARTED,
                &serde_json::json!({"session_id": "ses_a", "turn_id": "turn_a"}),
            );
            p.call_returned(&Ok(turn_result("Hello")));
            p.finish_reports();
            let (out, _) = p.into_parts();
            assert!(
                !String::from_utf8(out).unwrap().contains("\x1b]7501"),
                "{mode:?}"
            );
        }
        // `reporting` never switches a Json printer on (its mode shows nothing).
        let json = Printer::new(Mode::Json, false).reporting(true);
        assert!(!json.report.is_on());
    }
}

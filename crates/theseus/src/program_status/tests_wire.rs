//! The wire form and its rules (issue 78, line 3), byte for byte: every report a
//! test names is the exact sequence a terminal reads, written out here as a
//! literal, so a change of key, order, base64 or terminator fails a test.

use super::*;

/// The base64 of each message below, computed by `base64 -w0`.
const THINKING: &str = "dGhpbmtpbmc=";
const RUN_CARGO: &str = "UnVuIGBjYXJnbyB0ZXN0IC1xYA==";
const WANTS_TO_RUN: &str = "VGhlc2V1cyB3YW50cyB0byBydW4gY2FyZ28gdGVzdA==";
const WHICH_BRANCH: &str = "V2hpY2ggYnJhbmNoIHNob3VsZCBJIHVzZT8=";
const FIRST_LINE: &str = "dGhlIHJlcGx5J3MgZmlyc3QgbGluZQ==";
const OVERLOADED: &str = "cHJvdmlkZXIgb3ZlcmxvYWRlZCwgdHJ5IGFnYWlu";
const PAINT_LOG: &str = "UGFpbnQgbG9n";

/// A daemon id as it comes: the prefix, then a UUID's 32 hex digits.
const TASK: &str = "exe_0192a8b3c4d57e6f8091a2b3c4d5e6f7";
const JOB: &str = "act_0192a8b3c4d57e6f8091a2b3c4d5e6f8";

fn seq(keys: &str) -> String {
    format!("\x1b]7501;{keys}\x07")
}

fn decoded(report: &Report, key: &str) -> String {
    let r = report.encode();
    let b64 = r
        .trim_end_matches('\x07')
        .split(':')
        .find_map(|p| p.strip_prefix(&format!("{key}=")))
        .unwrap_or_else(|| panic!("no {key} in {r:?}"))
        .to_string();
    let bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, b64).unwrap();
    String::from_utf8(bytes).unwrap()
}

/// The root record's six states, each as the exact bytes (line 1's wire form).
#[test]
fn each_state_of_the_root_record_is_these_bytes() {
    let root = Report::root;
    assert_eq!(
        root(State::Working).msg("thinking").encode(),
        seq(&format!("state=working:app=theseus:msg={THINKING}"))
    );
    assert_eq!(
        root(State::Working).msg("Run `cargo test -q`").encode(),
        seq(&format!("state=working:app=theseus:msg={RUN_CARGO}"))
    );
    assert_eq!(
        root(State::Blocked)
            .kind(Kind::Permission)
            .msg("Theseus wants to run cargo test")
            .encode(),
        seq(&format!(
            "state=blocked:kind=permission:app=theseus:msg={WANTS_TO_RUN}"
        ))
    );
    assert_eq!(
        root(State::Blocked)
            .kind(Kind::Question)
            .msg("Which branch should I use?")
            .encode(),
        seq(&format!(
            "state=blocked:kind=question:app=theseus:msg={WHICH_BRANCH}"
        ))
    );
    assert_eq!(
        root(State::Done).msg("the reply's first line").encode(),
        seq(&format!("state=done:app=theseus:msg={FIRST_LINE}"))
    );
    assert_eq!(
        root(State::Error)
            .msg("provider overloaded, try again")
            .encode(),
        seq(&format!("state=error:app=theseus:msg={OVERLOADED}"))
    );
    assert_eq!(root(State::Idle).encode(), seq("state=idle:app=theseus"));
    assert_eq!(root(State::Clear).encode(), seq("state=clear:app=theseus"));
}

/// A child record's path is `jobs/<id>` or `tasks/<id>`, the daemon's prefix
/// dropped; it carries a title, and a progress when it has one; a `clear` names
/// the path and nothing else.
#[test]
fn a_child_record_is_these_bytes() {
    let task = Id::task(TASK).unwrap();
    assert_eq!(task.as_str(), "tasks/0192a8b3c4d57e6f8091a2b3c4d5e6f7");
    assert_eq!(
        Report::child(task.clone(), State::Working)
            .title("Paint log")
            .progress(40)
            .encode(),
        seq(&format!(
            "state=working:id=tasks/0192a8b3c4d57e6f8091a2b3c4d5e6f7:progress=40:app=theseus:title={PAINT_LOG}"
        ))
    );
    // Without a progress, the key is not there at all.
    assert_eq!(
        Report::child(Id::job(JOB).unwrap(), State::Working)
            .title("Paint log")
            .encode(),
        seq(&format!(
            "state=working:id=jobs/0192a8b3c4d57e6f8091a2b3c4d5e6f8:app=theseus:title={PAINT_LOG}"
        ))
    );
    assert_eq!(
        Report::child(task, State::Clear)
            .title("gone")
            .progress(9)
            .encode(),
        seq("state=clear:id=tasks/0192a8b3c4d57e6f8091a2b3c4d5e6f7:app=theseus")
    );
}

/// A `kind` rides on `blocked` alone, and a `progress` on `working` and
/// `blocked` alone: the encoder leaves out a key its state does not take, so a
/// caller cannot send one by mistake.
#[test]
fn a_key_a_state_does_not_take_is_left_out() {
    for state in [State::Idle, State::Working, State::Done, State::Error] {
        let r = Report::root(state).kind(Kind::Question).encode();
        assert!(!r.contains("kind="), "{state:?} takes no kind: {r:?}");
    }
    for state in [State::Idle, State::Done, State::Error, State::Clear] {
        let r = Report::root(state).progress(50).encode();
        assert!(
            !r.contains("progress="),
            "{state:?} takes no progress: {r:?}"
        );
    }
    for state in [State::Working, State::Blocked] {
        let r = Report::root(state).progress(50).encode();
        assert!(
            r.contains(":progress=50:"),
            "{state:?} takes progress: {r:?}"
        );
    }
    let clear = Report::root(State::Clear).title("t").msg("m").encode();
    assert_eq!(clear, seq("state=clear:app=theseus"));
}

/// A progress is 0 to 100.
#[test]
fn a_progress_is_clamped_to_a_percentage() {
    let p = |n| Report::root(State::Working).progress(n).encode();
    assert_eq!(p(0), seq("state=working:progress=0:app=theseus"));
    assert_eq!(p(100), seq("state=working:progress=100:app=theseus"));
    assert_eq!(p(101), seq("state=working:progress=100:app=theseus"));
    assert_eq!(p(u32::MAX), seq("state=working:progress=100:app=theseus"));
}

/// A title or a message is one line with no control character: a newline, a tab
/// and an escape each become one space, runs of them one, and the edges are
/// trimmed. The text between is as it was, multi-byte letters included.
#[test]
fn a_message_is_one_line_with_no_control_character() {
    let msg = |text: &str| decoded(&Report::root(State::Done).msg(text), "msg");
    assert_eq!(
        msg("first\nsecond\t\x1b[31mthird\r\n"),
        "first second [31mthird"
    );
    assert_eq!(msg("  \u{85}padded\u{7}  "), "padded");
    assert_eq!(msg("héllo\u{2028}wörld"), "héllo wörld");
    // Nothing a terminal could take for the end of the sequence survives.
    let wild = msg("a\x07b\x1b\\c\u{9c}d");
    assert!(
        !wild.chars().any(char::is_control),
        "no control character is left: {wild:?}"
    );
    // A bidirectional override would reorder the label drawn around it.
    assert_eq!(msg("ab\u{202e}cd\u{2066}ef\u{200f}"), "abcdef");
}

/// A text with nothing left sets no key: an empty `msg=` is never written.
#[test]
fn a_message_with_nothing_in_it_is_no_message() {
    for blank in ["", "   ", "\n\t\r", "\u{202e}", "\x07\x1b"] {
        assert_eq!(
            Report::root(State::Done).msg(blank).title(blank).encode(),
            seq("state=done:app=theseus"),
            "{blank:?}"
        );
    }
}

/// A message is at most 2,048 bytes decoded and a title 192, the cut marked with
/// `…` and counted in the limit, on a character boundary.
#[test]
fn a_message_and_a_title_are_cut_at_their_limits_with_a_mark() {
    let long = "x".repeat(5000);
    let r = Report::root(State::Done).msg(&long).title(&long);
    let (msg, title) = (decoded(&r, "msg"), decoded(&r, "title"));
    assert_eq!(msg.len(), MAX_MSG);
    assert_eq!(title.len(), MAX_TITLE);
    assert!(msg.ends_with("xx…") && title.ends_with("xx…"));
    assert_eq!(msg.chars().filter(|c| *c == 'x').count(), MAX_MSG - 3);

    // Two-byte letters: the cut never splits one.
    let wide = "é".repeat(1500);
    let msg = decoded(&Report::root(State::Done).msg(&wide), "msg");
    assert!(msg.len() <= MAX_MSG && msg.ends_with('…'), "{}", msg.len());
    assert!(msg.trim_end_matches('…').chars().all(|c| c == 'é'));

    // At the limit exactly, nothing is cut.
    let exact = "y".repeat(MAX_MSG);
    assert_eq!(
        decoded(&Report::root(State::Done).msg(&exact), "msg"),
        exact
    );
    let over = "y".repeat(MAX_MSG + 1);
    assert_ne!(decoded(&Report::root(State::Done).msg(&over), "msg"), over);
}

/// The longest report any caller can build: a 32-character id, a kind, a
/// progress, a title and a message at their limits, the multi-byte worst case
/// (3-byte characters, all of which survive). The whole sequence is under 4,096
/// bytes, and so is its tmux wrapping's payload.
#[test]
fn the_longest_report_is_under_the_sequence_limit() {
    let id = Id::task(&"z".repeat(80)).unwrap();
    assert_eq!(id.as_str().len(), "tasks/".len() + 32);
    let text = "€".repeat(1000);
    let longest = Report::child(id, State::Blocked)
        .kind(Kind::Permission)
        .progress(100)
        .title(&text)
        .msg(&text);
    let n = longest.encode().len();
    assert!(n <= MAX_SEQUENCE, "{n} bytes");
    assert!(n > 3000, "the worst case is about 3,100 bytes, not {n}");
}

/// The protocol's id: segments of `[A-Za-z0-9_.+-]`, at most 32 each.
#[test]
fn an_id_is_a_valid_path_segment() {
    let seg = |raw: &str| Id::job(raw).map(|i| i.as_str().to_string());
    assert_eq!(seg("act_abc123").unwrap(), "jobs/abc123");
    // A character outside the set is `_`, one for each character.
    assert_eq!(seg("act_a b/c:d é").unwrap(), "jobs/a_b_c_d__");
    // The set's own punctuation stays.
    assert_eq!(seg("act_a.b+c-d_e").unwrap(), "jobs/a.b+c-d_e");
    // More than 32 keeps the last 32.
    let long = format!("act_{}{}", "a".repeat(10), "b".repeat(32));
    assert_eq!(seg(&long).unwrap(), format!("jobs/{}", "b".repeat(32)));
    // No prefix, or a prefix that is not three lower-case letters, is part of it.
    assert_eq!(seg("plain").unwrap(), "jobs/plain");
    assert_eq!(seg("ACT_x").unwrap(), "jobs/ACT_x");
    // Nothing left is no id: no record is sent for it.
    assert_eq!(seg(""), None);
    assert_eq!(seg("act_"), None);
}

/// Inside tmux a report is wrapped in the passthrough, each escape doubled, as
/// `status --tab` writes its own sequence.
#[test]
fn inside_tmux_a_report_is_wrapped_in_the_passthrough() {
    let r = Report::root(State::Idle);
    assert_eq!(r.bytes(false), b"\x1b]7501;state=idle:app=theseus\x07");
    assert_eq!(
        r.bytes(true),
        b"\x1bPtmux;\x1b\x1b]7501;state=idle:app=theseus\x07\x1b\\"
    );
}

/// The sink sends nothing unless the terminal can show a report, and the
/// reports it does send are the bytes above, in order.
#[test]
fn the_sink_sends_nothing_where_the_terminal_cannot_show_it() {
    let reports = [
        Report::root(State::Working).msg("thinking"),
        Report::root(State::Done).msg("the reply's first line"),
    ];
    assert_eq!(Sink::off().bytes(&reports), Vec::<u8>::new());
    assert_eq!(Sink::new(false, true).bytes(&reports), Vec::<u8>::new());
    assert!(!Sink::new(false, false).is_on());
    let want = format!(
        "\x1b]7501;state=working:app=theseus:msg={THINKING}\x07\x1b]7501;state=done:app=theseus:msg={FIRST_LINE}\x07"
    );
    assert_eq!(Sink::new(true, false).bytes(&reports), want.as_bytes());
    assert_eq!(Sink::new(true, false).bytes(&[]), Vec::<u8>::new());
    assert!(Sink::new(true, true)
        .bytes(&reports)
        .starts_with(b"\x1bPtmux;"));
}

// ------------------------------------------------------------------ records

fn task(n: usize) -> Id {
    Id::task(&format!("exe_{n:032x}")).unwrap()
}

fn working(n: usize) -> Report {
    Report::child(task(n), State::Working).title(&format!("task {n}"))
}

/// A report is sent when its record is new or differs from the last one sent,
/// and never twice in a row: every report replaces its record whole, so one that
/// changes nothing says nothing.
#[test]
fn a_report_that_changes_nothing_sends_nothing() {
    let mut rec = Records::default();
    let a = Report::root(State::Working).msg("thinking");
    assert_eq!(rec.set(a.clone()), Some(a.clone()));
    assert_eq!(rec.set(a.clone()), None, "the same report again");
    let b = Report::root(State::Working).msg("Read README.md");
    assert_eq!(
        rec.set(b.clone()),
        Some(b),
        "a new message replaces the record"
    );
    assert_eq!(rec.set(a.clone()), Some(a), "and the old one is news again");
    // A child's record is its own.
    let t = working(1);
    assert_eq!(rec.set(t.clone()), Some(t.clone()));
    assert_eq!(rec.set(t), None);
    assert_eq!(rec.len(), 2);
}

/// `clear` removes a record, says so once, and takes what is under it.
#[test]
fn clear_removes_a_record_and_says_so_once() {
    let mut rec = Records::default();
    rec.set(Report::root(State::Working));
    rec.set(working(1));
    rec.set(working(2));
    let cleared = rec.set(Report::child(task(1), State::Clear)).unwrap();
    assert_eq!(
        cleared.encode(),
        seq("state=clear:id=tasks/00000000000000000000000000000001:app=theseus")
    );
    assert_eq!(rec.clear(Some(&task(1))), None, "already gone");
    assert_eq!(rec.len(), 2);
    // The root's clear takes every child with it, and is sent once.
    let root = rec.clear(None).unwrap();
    assert_eq!(root.encode(), seq("state=clear:app=theseus"));
    assert!(rec.is_empty());
    assert_eq!(rec.clear(None), None);
    // With the root gone and a child set again, the child is live on its own.
    rec.set(Report::child(Id::task("exe_a").unwrap(), State::Working));
    assert_eq!(rec.children().count(), 1);
}

/// A terminal holds 256 records for a program. The root takes one place, so the
/// 256th record, a 256th child with the root live, is never sent; a child that
/// is already live can still change; and a place that frees is taken by the next.
#[test]
fn no_more_than_256_records_are_ever_sent() {
    let mut rec = Records::default();
    assert!(rec.set(Report::root(State::Working)).is_some());
    let sent = (0..300).filter(|n| rec.set(working(*n)).is_some()).count();
    assert_eq!(sent, MAX_RECORDS - 1, "255 children and the root");
    assert_eq!(rec.len(), MAX_RECORDS);
    assert_eq!(rec.set(working(255)), None, "the 256th child waits");
    assert_eq!(rec.set(working(299)), None);
    // One of the live ones changes: allowed, it is its own place.
    let changed = Report::child(task(0), State::Working).title("renamed");
    assert_eq!(rec.set(changed.clone()), Some(changed));
    assert_eq!(rec.len(), MAX_RECORDS);
    // A clear frees a place, and the next report takes it.
    assert!(rec.clear(Some(&task(1))).is_some());
    assert!(rec.set(working(255)).is_some());
    assert_eq!(rec.len(), MAX_RECORDS);
}

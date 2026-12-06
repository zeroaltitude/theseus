//! The root record follows the conversation (issue 78, line 1): a scripted
//! conversation's events in, the exact bytes of each report out. A report that
//! changes nothing is not in the output, so each step shows only what a terminal
//! would be told.

use serde_json::json;
use theseus_protocol::work::ask::OWNER_ASK;
use theseus_protocol::{
    ConfirmRequest, ConfirmResolved, Event, ToolEnded, ToolProposed, TurnFailed, TurnStarted,
    TurnSubmitResult,
};

use super::*;

const SES: &str = "ses_a";

/// What `status` made of a step, as the terminal's bytes (BEL-ended, no tmux).
fn said(reports: Vec<Report>) -> String {
    String::from_utf8(Sink::new(true, false).bytes(&reports)).unwrap()
}

fn started() -> Event {
    Event::TurnStarted(TurnStarted {
        session_id: SES.into(),
        turn_id: "turn_a".into(),
        ..Default::default()
    })
}

fn proposed(id: &str, tool: &str, input: serde_json::Value) -> Event {
    Event::ToolProposed(ToolProposed {
        session_id: SES.into(),
        tool_use_id: id.into(),
        tool: tool.into(),
        input,
        ..Default::default()
    })
}

fn tool_ended(id: &str, status: &str) -> Event {
    Event::ToolEnded(ToolEnded {
        session_id: SES.into(),
        tool_use_id: id.into(),
        status: status.into(),
        ..Default::default()
    })
}

fn result(output: &str, stop_reason: &str) -> TurnSubmitResult {
    TurnSubmitResult {
        session_id: SES.into(),
        turn_id: "turn_a".into(),
        output: output.into(),
        stop_reason: stop_reason.into(),
        ..Default::default()
    }
}

fn approval(corr: &str) -> ConfirmRequest {
    ConfirmRequest {
        correlation_id: corr.into(),
        session_id: SES.into(),
        tool: "proc.run".into(),
        input: json!({"argv": ["cargo", "test"]}),
        reason: "run cargo test".into(),
        plain: Some(theseus_protocol::plain::PlainWords {
            who: "Theseus".into(),
            what: "run cargo test".into(),
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn resolved(corr: &str, approved: bool) -> Event {
    Event::ConfirmResolved(ConfirmResolved {
        session_id: SES.into(),
        correlation_id: corr.into(),
        approved,
        ..Default::default()
    })
}

fn bytes(keys: &str) -> String {
    format!("\x1b]7501;{keys}\x07")
}

/// The start of a screen the owner sits at: `idle`, once.
#[test]
fn a_screen_starts_idle_and_says_so_once() {
    let mut s = Status::new(Some(SES));
    assert_eq!(said(s.idle()), bytes("state=idle:app=theseus"));
    assert_eq!(said(s.idle()), "");
}

/// A turn: `working` while it runs, with the call in flight as the message (and
/// `thinking` when none is), then `done` with the reply's first line.
#[test]
fn a_turn_works_with_what_it_does_and_ends_done_with_the_first_line() {
    let mut s = Status::new(Some(SES));
    s.idle();
    assert_eq!(
        said(s.event(&started())),
        bytes("state=working:app=theseus:msg=dGhpbmtpbmc=")
    );
    // A call in flight is the message, in words: `Read README.md`.
    assert_eq!(
        said(s.event(&proposed("tu_1", "fs.read", json!({"path": "README.md"})))),
        bytes("state=working:app=theseus:msg=UmVhZCBSRUFETUUubWQ=")
    );
    // The call ends: back to `thinking`.
    assert_eq!(
        said(s.event(&tool_ended("tu_1", "ok"))),
        bytes("state=working:app=theseus:msg=dGhpbmtpbmc=")
    );
    // The turn's end: its reply's first line, the blank ones before it skipped.
    let end = Event::TurnEnded(result(
        "\n  \nPaint log is done.\nSecond line.\n",
        "end_turn",
    ));
    assert_eq!(
        said(s.event(&end)),
        bytes("state=done:app=theseus:msg=UGFpbnQgbG9nIGlzIGRvbmUu")
    );
    // The same end told again (the call's answer after the notification) is not
    // said twice.
    assert_eq!(said(s.ended(&result("Paint log is done.", "end_turn"))), "");
}

/// Two calls in flight: the newest is the message, and when it ends the older
/// one is again.
#[test]
fn the_message_is_the_newest_call_in_flight() {
    let mut s = Status::new(None);
    s.event(&started());
    s.event(&proposed("tu_1", "fs.read", json!({"path": "a.txt"})));
    let two = said(s.event(&proposed("tu_2", "fs.read", json!({"path": "b.txt"}))));
    assert_eq!(two, bytes("state=working:app=theseus:msg=UmVhZCBiLnR4dA=="));
    let one = said(s.event(&tool_ended("tu_2", "ok")));
    assert_eq!(one, bytes("state=working:app=theseus:msg=UmVhZCBhLnR4dA=="));
}

/// An approval blocks the root with kind `permission` and the card's one line;
/// the answer lets the turn go on, and the continuation's start changes nothing
/// more.
#[test]
fn an_approval_blocks_with_permission_and_its_one_line() {
    let mut s = Status::new(Some(SES));
    s.event(&started());
    assert_eq!(
        said(s.event(&Event::ConfirmRequested(approval("act_1")))),
        bytes(
            "state=blocked:kind=permission:app=theseus:msg=VGhlc2V1cyB3YW50cyB0byBydW4gY2FyZ28gdGVzdA=="
        )
    );
    // The card told again (a reconnect) says nothing.
    assert_eq!(
        said(s.event(&Event::ConfirmRequested(approval("act_1")))),
        ""
    );
    assert_eq!(
        said(s.event(&resolved("act_1", true))),
        bytes("state=working:app=theseus:msg=dGhpbmtpbmc=")
    );
    assert_eq!(said(s.event(&started())), "", "the continuation");
}

/// A card with no plain words says why the gate holds the call.
#[test]
fn a_card_without_plain_words_says_why_it_is_held() {
    let mut s = Status::new(Some(SES));
    let mut c = approval("act_1");
    c.plain = None;
    c.reason = "write under /home/x/projects".into();
    let said = said(s.event(&Event::ConfirmRequested(c)));
    assert!(said.starts_with("\x1b]7501;state=blocked:kind=permission:app=theseus:msg="));
    assert_eq!(
        said,
        bytes("state=blocked:kind=permission:app=theseus:msg=d3JpdGUgdW5kZXIgL2hvbWUveC9wcm9qZWN0cw==")
    );
}

/// The model's own question blocks with kind `question`, and says the question.
#[test]
fn an_owner_question_blocks_with_question_and_the_question() {
    let mut s = Status::new(Some(SES));
    s.event(&started());
    let mut c = approval("act_2");
    c.tool = OWNER_ASK.into();
    c.input = json!({"question": "Which branch should I use?",
        "options": [{"label": "main"}, {"label": "dev"}]});
    assert_eq!(
        said(s.event(&Event::ConfirmRequested(c))),
        bytes("state=blocked:kind=question:app=theseus:msg=V2hpY2ggYnJhbmNoIHNob3VsZCBJIHVzZT8=")
    );
}

/// With two cards waiting the oldest is the message, and when it closes the next
/// shows; the turn goes on only once none waits.
#[test]
fn the_oldest_card_shows_and_the_next_follows_it() {
    let mut s = Status::new(Some(SES));
    s.event(&started());
    s.event(&Event::ConfirmRequested(approval("act_1")));
    let mut q = approval("act_2");
    q.tool = OWNER_ASK.into();
    q.input = json!({"question": "Which branch should I use?"});
    assert_eq!(
        said(s.event(&Event::ConfirmRequested(q))),
        "",
        "act_1 is older"
    );
    assert_eq!(
        said(s.event(&resolved("act_1", true))),
        bytes("state=blocked:kind=question:app=theseus:msg=V2hpY2ggYnJhbmNoIHNob3VsZCBJIHVzZT8=")
    );
    assert_eq!(
        said(s.event(&resolved("act_2", true))),
        bytes("state=working:app=theseus:msg=dGhpbmtpbmc=")
    );
}

/// A failed turn is `error` with the daemon's words; a retry that follows is
/// `working` again.
#[test]
fn a_failed_turn_is_error_and_a_retry_works_again() {
    let mut s = Status::new(Some(SES));
    s.event(&started());
    let failed = Event::TurnFailed(TurnFailed {
        session_id: SES.into(),
        error: "provider overloaded, try again".into(),
        ..Default::default()
    });
    assert_eq!(
        said(s.event(&failed)),
        bytes("state=error:app=theseus:msg=cHJvdmlkZXIgb3ZlcmxvYWRlZCwgdHJ5IGFnYWlu")
    );
    assert_eq!(
        said(s.event(&started())),
        bytes("state=working:app=theseus:msg=dGhpbmtpbmc=")
    );
}

/// The owner's interrupt is `idle`: at once when the client knows (`interrupted`),
/// and when the turn's end says `stopped`.
#[test]
fn an_interrupt_is_idle() {
    let mut s = Status::new(Some(SES));
    s.event(&started());
    s.event(&proposed(
        "tu_1",
        "proc.run",
        json!({"argv": ["sleep", "60"]}),
    ));
    assert_eq!(said(s.interrupted()), bytes("state=idle:app=theseus"));
    assert_eq!(
        said(s.event(&Event::TurnEnded(result("", "stopped")))),
        "",
        "the stopped end changes nothing more"
    );
    // The same through the turn's end alone.
    let mut t = Status::new(Some(SES));
    t.event(&started());
    assert_eq!(
        said(t.event(&Event::TurnEnded(result("", "stopped")))),
        bytes("state=idle:app=theseus")
    );
}

/// The daemon tells a turn that a stop aborted as a failure of class `stopped`
/// (an owner's or an operator's stop) or `stopping` (its own): the interrupt is
/// `idle`, not `error`, and a real failure's class is still an error.
#[test]
fn a_stop_that_arrives_as_a_failure_is_idle_not_error() {
    let failed = |class: Option<&str>| {
        Event::TurnFailed(TurnFailed {
            session_id: SES.into(),
            class: class.map(str::to_string),
            error: "stopped by theseus chat".into(),
            ..Default::default()
        })
    };
    for class in ["stopped", "stopping"] {
        let mut s = Status::new(Some(SES));
        s.event(&started());
        assert_eq!(
            said(s.event(&failed(Some(class)))),
            bytes("state=idle:app=theseus"),
            "{class}"
        );
    }
    // The owner's Esc said idle already; the failure that follows says nothing more.
    let mut s = Status::new(Some(SES));
    s.event(&started());
    assert_eq!(said(s.interrupted()), bytes("state=idle:app=theseus"));
    assert_eq!(said(s.event(&failed(Some("stopped")))), "");
    // A failure of another class, or of none, is an error.
    for class in [Some("overloaded"), None] {
        let mut s = Status::new(Some(SES));
        s.event(&started());
        assert!(
            said(s.event(&failed(class))).starts_with("\x1b]7501;state=error:"),
            "{class:?}"
        );
    }
}

/// A turn that returned without the model ending it: a limit or a refusal is an
/// `error` in the words `ask` exits with; a turn parked on a card, or on a spend
/// limit, is `blocked` on it.
#[test]
fn a_turn_that_did_not_end_well_says_how() {
    let end = |r: TurnSubmitResult| {
        let mut s = Status::new(Some(SES));
        s.event(&started());
        said(s.ended(&r))
    };
    assert_eq!(
        end(result("", "refusal")),
        bytes("state=error:app=theseus:msg=dGhlIG1vZGVsIHJlZnVzZWQ=")
    );
    assert_eq!(
        end(result("", "max_loops")),
        bytes("state=error:app=theseus:msg=YSBsaW1pdCBlbmRlZCB0aGUgdHVybiBiZWZvcmUgdGhlIG1vZGVsIGRpZCAobWF4X2xvb3BzKQ==")
    );
    let mut parked = result("", "awaiting_confirm");
    parked.awaiting_confirm = Some("act_9".into());
    assert_eq!(
        end(parked),
        bytes("state=blocked:kind=permission:app=theseus:msg=YSBjYWxsIHdhaXRzIGZvciB5b3VyIGFwcHJvdmFs")
    );
    assert_eq!(
        end(result("", "budget")),
        bytes("state=blocked:kind=permission:app=theseus:msg=dGhlIHNlc3Npb24gcmVhY2hlZCBpdHMgc3BlbmQgbGltaXQ=")
    );
}

/// A spend limit declined leaves nothing to run, so the root is `idle`; a card
/// whose execution was cancelled is the same; a plain declined call goes on.
#[test]
fn a_card_that_leaves_nothing_to_run_is_idle() {
    let budget = |reply: &dyn Fn(&mut Status) -> Vec<Report>| {
        let mut s = Status::new(Some(SES));
        s.event(&started());
        let mut c = approval("act_b");
        c.tool = "budget.reset".into();
        c.budget = Some(Default::default());
        c.reason = "The session reached its spend limit".into();
        s.event(&Event::ConfirmRequested(c));
        said(reply(&mut s))
    };
    assert_eq!(
        budget(&|s| s.event(&resolved("act_b", false))),
        bytes("state=idle:app=theseus")
    );
    assert_eq!(
        budget(&|s| s.event(&resolved("act_b", true))),
        bytes("state=working:app=theseus:msg=dGhpbmtpbmc=")
    );
    let cancelled = Event::ConfirmResolved(ConfirmResolved {
        session_id: SES.into(),
        correlation_id: "act_1".into(),
        cancelled: true,
        ..Default::default()
    });
    let mut s = Status::new(Some(SES));
    s.event(&started());
    s.event(&Event::ConfirmRequested(approval("act_1")));
    assert_eq!(said(s.event(&cancelled)), bytes("state=idle:app=theseus"));
    // A plain call declined: the execution goes on, the model told.
    let mut s = Status::new(Some(SES));
    s.event(&started());
    s.event(&Event::ConfirmRequested(approval("act_1")));
    assert_eq!(
        said(s.event(&resolved("act_1", false))),
        bytes("state=working:app=theseus:msg=dGhpbmtpbmc=")
    );
}

/// A session is the conversation's alone when the client names it: another
/// session's events (a task's, a thread of the same connection) report nothing.
#[test]
fn another_sessions_events_report_nothing() {
    let mut s = Status::new(Some(SES));
    let other = Event::TurnStarted(TurnStarted {
        session_id: "ses_other".into(),
        ..Default::default()
    });
    assert_eq!(said(s.event(&other)), "");
    // With no session named, a connection that hears one session reports it.
    assert_ne!(said(Status::new(None).event(&other)), "");
}

/// Leaving: the root is cleared once, and a client that never reported clears
/// nothing.
#[test]
fn leaving_clears_the_root_once() {
    let mut s = Status::new(Some(SES));
    assert_eq!(said(s.finish()), "", "nothing was ever sent");
    s.event(&started());
    assert_eq!(said(s.finish()), bytes("state=clear:app=theseus"));
    assert_eq!(said(s.finish()), "");
    // And a new turn after it is a new record.
    assert_ne!(said(s.event(&started())), "");
}

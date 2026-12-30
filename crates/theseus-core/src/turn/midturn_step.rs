//! The note for a message that arrived while the turn worked (issue 84). On
//! 2026-12-07 the owner's message came while a turn waited on a long test
//! job; the wait returned early, the turn read the message, looked at the
//! job, waited again, and wrote no text for minutes. The steer
//! (`steer_step.rs`) already puts the message in front of the model at the
//! next loop boundary; this is the line beside it that says what to do with
//! it: answer now, in a line or two, and go on.
//!
//! The rule, at the boundary where `steer_in` writes the messages it took:
//! when one of them is the owner's, and arrived after the turn last wrote
//! text to him, the same frame also carries one harness node, [`NOTE_TEXT`].
//!
//! - **Once per arrival.** The queue gives each message up once, so a message
//!   is noted at the boundary that takes it and never again; a boundary that
//!   takes several owner messages writes one note for them.
//! - **Whatever the turn wrote meanwhile.** Words of a model call that was running when the message came were
//!   written by a model that had not read it: they do not answer it (build 314).
//! - **Not for anyone else.** A collaborator's message joins the turn as it
//!   did and is no one the turn owes a line to in the owner's name.
//! - **Not when it was answered beside the turn** (`beside_step.rs`, build 314): then the line says that instead, and
//!   what is still owed.
//! - **For his words.** It quotes them: words about a report that came in beside them do not answer him. A turn he opens
//!   together with reports gets the same line ([`beside_text`]).
//! - **Each message is a debt of its own until the turn stops** ([`Heard::unpaid`]). With nothing written to him since, he
//!   is owed words, and the turn is asked for them once more. With words since, nobody but the turn can tell whether they
//!   answer him: a message that no call beside the turn answered is put to it once more ([`CHECK_TEXT`]), and a turn that
//!   has nothing to add says so, which is not posted.
//! - **It ends nothing.** The note is the one node and nothing more: it does not
//!   stop the turn, cancel a job (a build in the background runs on), or move
//!   the route. The reply to it is an ordinary loop's words, posted to the
//!   place as any are; the note is deliberately NOT one of the harness
//!   nudges (`content::HARNESS_NUDGE_AUTHORS`), whose answers are held back
//!   from the person, since this one's whole purpose is that the owner reads
//!   the answer.
//!
//! Waits that start with a message already queued do not wait: `job.wait` and
//! `time.wait` return at once (`toolrun/waits/steer.rs`, `Watch::raised`), and
//! a `proc.run` step goes to the background (`steps.rs`). Any other call goes on
//! behind the turn once it has had three seconds, and what the response had left
//! is not started (`toolrun/behind.rs`).

use std::time::Instant;

use super::*;

/// The note's author on its node: a harness author, but not a nudge.
pub const NOTE_AUTHOR: &str = "harness:message_note";

/// The one line the model reads, in the harness's voice.
pub const NOTE_TEXT: &str = "[The harness: A message arrived while you worked. Answer it now in \
     one or two lines (what you are doing and how long it may take), then continue.]";

/// What follows an answer given beside the turn (`beside_step.rs`): how it begins.
pub const ANSWERED_TEXT: &str =
    "[The harness: The person wrote what stands above while you worked, and has read the answer \
     beneath it, which you gave in a reply of its own. Do not give it again.";
/// What follows a message that came in with a report or a result: how it begins.
pub const BESIDE_TEXT: &str =
    "[The harness: The person's message came in together with what stands before it. Answer the \
     message itself";

/// What a turn is asked at its stop about a message it may have answered: how it begins.
pub const CHECK_TEXT: &str =
    "[The harness: Before you end, see whether the person has had an answer to what they wrote";

/// The most of a message a note quotes, in characters.
const QUOTE_CHARS: usize = 200;

/// `messages`, quoted for a note.
fn quoted(t: &Turn<'_>, messages: &[&str]) -> String {
    let cuts = t.tc.scrubber.cuts();
    let quote = |m: &&str| {
        let one = m.split_whitespace().collect::<Vec<_>>().join(" ");
        format!(
            "\"{}\"",
            crate::scrub::safe::head_marked_with(&cuts, &one, QUOTE_CHARS)
        )
    };
    messages.iter().map(quote).collect::<Vec<_>>().join(", ")
}

/// What the messages the turn takes in at one boundary have come to.
#[derive(Default)]
pub(super) struct Owing<'m> {
    /// Answered beside the turn.
    pub answered: usize,
    /// Where only parts of what he wrote were, the parts.
    pub parts: Vec<&'m str>,
    /// Of those, the ones the work still owes something.
    pub more: Vec<&'m str>,
    /// The owner's that have had no answer.
    pub open: Vec<&'m str>,
}

impl<'m> Owing<'m> {
    /// A message brought again has had the answer `p`; `part`: it is not all he wrote there.
    pub(super) fn brought(&mut self, p: &'m crate::at_once::Part, part: bool) {
        self.answered += 1;
        self.parts.extend(part.then_some(p.words.as_str()));
        self.more.extend(p.more.then_some(p.words.as_str()));
    }

    /// The note's text; none when nothing need be said. `own`: the message has a turn of its own, which may end silent.
    pub(super) fn text(&self, t: &Turn<'_>, own: bool) -> Option<String> {
        let mut out = String::new();
        if self.answered > 0 {
            out.push_str(ANSWERED_TEXT);
            if !self.parts.is_empty() {
                out.push_str(&format!(
                    " It is to these words of the message, in their order: {}. Words besides them have had none.",
                    quoted(t, &self.parts)
                ));
            }
            if !self.more.is_empty() {
                out.push_str(&format!(
                    " Still owed for {}: do it or tell it in this turn.",
                    quoted(t, &self.more)
                ));
            }
            out.push_str(match (own, self.more.is_empty()) {
                (true, _) => " When nothing is left to do or to tell for it, write only: Nothing to add.]",
                (false, true) => " Nothing more is owed for it, unless it changes what you do. Go on with your work.]",
                (false, false) => " Then go on with your work.]",
            });
        }
        if !self.open.is_empty() {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(NOTE_TEXT);
            out.push_str(&format!(
                "\n[What the person wrote: {}. Words about anything else, a report or a result that came in beside it, \
                 do not answer it.]",
                quoted(t, &self.open)
            ));
        }
        (!out.is_empty()).then_some(out)
    }
}

/// The note after a message that opened a turn together with reports, wakes or late results.
pub(super) fn beside_text(t: &Turn<'_>, message: &str) -> String {
    format!(
        "{BESIDE_TEXT}, {}. Words about the rest do not answer it: add them after, if they matter to the person.]",
        quoted(t, &[message])
    )
}

/// At the stop: whether `messages` have had their answers.
pub(super) fn check_text(t: &Turn<'_>, messages: &[String]) -> String {
    let messages: Vec<&str> = messages.iter().map(String::as_str).collect();
    format!(
        "{CHECK_TEXT}: {}. Words about anything else, a report or a result, do not answer it. If one of them has had \
         none, answer it now, in one or two lines. If each has, write only: {}]",
        quoted(t, &messages),
        super::beside_step::NOTHING_TO_ADD
    )
}

/// A message of the owner's that the turn took in and owes something.
struct Debt {
    message: String,
    since: Instant,
    /// It has had no answer; else it has, and the work still owes it something.
    open: bool,
}

/// When the turn wrote text to the person, loop by loop.
#[derive(Default)]
pub(super) struct Heard {
    said_at: Vec<(u32, Instant)>,
    /// The note went in at this boundary: the next model call answers the
    /// owner, and is posted whatever harness nudge rides in it.
    owed: bool,
    debts: Vec<Debt>,
    /// His message that opened the turn, alone. The turn's reply is to it; where another of his comes in that the turn owes
    /// something, words may be for that one only, and it is a debt like it.
    opener: Option<Debt>,
    /// He has read an answer: the turn may write only [`super::beside_step::NOTHING_TO_ADD`], which is not posted.
    pub(super) may_be_silent: bool,
    /// Reports, wakes or late results came into the turn before the message that opened it.
    pub(super) came_with_others: bool,
}

impl Heard {
    /// Loop `i` wrote text the person reads.
    pub(super) fn said(&mut self, i: u32) {
        self.said_at.push((i, Instant::now()));
    }

    /// Loop `i` wrote text the person reads, unless it answered a harness
    /// nudge (`quiet`: those loops' numbers), whose words are held back from him.
    pub(super) fn said_unless(&mut self, i: u32, quiet: &std::collections::BTreeSet<u32>) {
        if !quiet.contains(&i) {
            self.said(i);
        }
    }

    /// When the turn last wrote text that still stands (`said`: the turn's
    /// own list of kept loops).
    fn last_said(&self, said: &[(u32, String)]) -> Option<Instant> {
        self.said_at
            .iter()
            .filter(|(i, _)| said.iter().any(|(l, _)| l == i))
            .map(|(_, at)| *at)
            .max()
    }

    /// The next model call: whether its words are held back from the person
    /// as the answer to a harness nudge (`nudged`). The owner's message wins:
    /// a call that answers it is posted even when a nudge rides in the same
    /// request, whichever of the two was written first.
    pub(super) fn quiet(&mut self, nudged: bool) -> bool {
        // Take `owed` on every call: this call is the one that answers the
        // owner, nudge or not, and a later call's nudge must not inherit it.
        let owed = std::mem::take(&mut self.owed);
        nudged && !owed
    }

    /// What the messages taken in at a boundary are owed; one with no answer, by the next model call.
    pub(super) fn owes(&mut self, owing: &Owing<'_>) {
        self.owed |= !owing.open.is_empty();
        owing.open.iter().for_each(|m| self.owe(m, true));
        owing.more.iter().for_each(|m| self.owe(m, false));
    }

    /// The turn owes the owner words for `message`; `open`: it has had no answer at all.
    /// The message that opened the turn is one from here on too.
    pub(super) fn owe(&mut self, message: &str, open: bool) {
        self.debts.extend(self.opener.take());
        self.debts.push(Debt {
            message: message.to_string(),
            since: Instant::now(),
            open,
        });
    }

    /// The turn was opened by `message` of the owner's.
    pub(super) fn opened(&mut self, message: &str) {
        self.opener = Some(Debt {
            message: message.to_string(),
            since: Instant::now(),
            open: true,
        });
    }

    /// The turn says that it has nothing to add: what it still owed a message with an answer, it has done.
    pub(super) fn adds_nothing(&mut self) {
        self.debts.retain(|d| d.open);
    }

    /// What the turn still owes at its stop, once: the messages nothing it wrote stands after, and the ones without an
    /// answer that something does.
    pub(super) fn unpaid(&mut self, said: &[(u32, String)]) -> (Vec<String>, Vec<String>) {
        let last = self.last_said(said);
        let (mut unsaid, mut unsure) = (Vec::new(), Vec::new());
        for d in std::mem::take(&mut self.debts) {
            match (last.is_some_and(|at| at >= d.since), d.open) {
                (false, _) => unsaid.push(d.message),
                (true, true) => unsure.push(d.message),
                (true, false) => {}
            }
        }
        (unsaid, unsure)
    }
}

/// `text` as the harness's note in `t`'s turn; the caller appends it in the frame of what it follows.
pub(super) fn note(t: &Turn<'_>, text: &str) -> Node {
    Node::relayed(
        t.tc.session_id,
        Some(t.tc.turn_id),
        crate::node::Origin::Harness,
        NOTE_AUTHOR,
        text,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stand-in model reads the last user text that is not the harness's, so the note is listed as the
    /// harness's (`task_graph::view::is_head`): otherwise a scripted rule matched on the owner's message
    /// reads the note instead and the turn goes off script (the acceptance journey's join, train 5).
    #[test]
    fn the_note_is_the_harness_words_to_a_stand_in() {
        for text in [NOTE_TEXT, ANSWERED_TEXT, BESIDE_TEXT, CHECK_TEXT] {
            assert!(crate::task_graph::view::is_head(text));
        }
        assert!(!crate::task_graph::view::is_head("Skip berth nine."));
    }

    #[test]
    fn a_nudge_holds_back_its_answer_unless_the_owner_is_owed_one() {
        let mut h = Heard::default();
        assert!(h.quiet(true), "a nudge's answer is held back");
        assert!(!h.quiet(false), "no nudge, no quiet");
        h.owed = true;
        assert!(
            !h.quiet(true),
            "the owner's answer is posted, a nudge or not"
        );
        assert!(h.quiet(true), "and the next call's is a nudge's again");
        // The call that answers the owner carries no nudge: it still settles
        // the debt, so a later nudge's answer is held back as ever.
        h.owed = true;
        assert!(!h.quiet(false));
        assert!(h.quiet(true), "an ordinary answer settled the debt");
    }

    /// Each message is a debt of its own, and words written since settle only what has had an answer.
    #[test]
    fn words_after_two_questions_settle_neither_unasked() {
        let owed = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let mut h = Heard::default();
        h.owe("which pier", true);
        h.owe("what hour", true);
        h.owe("book it", false);
        assert_eq!(
            h.unpaid(&[]),
            (owed(&["which pier", "what hour", "book it"]), vec![])
        );
        assert_eq!(h.unpaid(&[]), (vec![], vec![]), "asked once");
        h.owe("which pier", true);
        h.owe("what hour", true);
        h.owe("book it", false);
        h.said(3);
        let said = [(3, "a".to_string())];
        assert_eq!(
            h.unpaid(&said),
            (vec![], owed(&["which pier", "what hour"]))
        );
    }

    /// The message that opened the turn is asked about with another that the turn owes something, and not by itself.
    #[test]
    fn the_message_that_opened_the_turn_is_a_debt_beside_another() {
        for open in [true, false] {
            let mut h = Heard::default();
            h.opened("which pier");
            h.said(0);
            let mut said = vec![(0, "a".to_string())];
            assert_eq!(h.unpaid(&said), (vec![], vec![]), "by itself");
            h.owe("what hour", open);
            h.adds_nothing();
            h.said(1);
            said.push((1, "b".to_string()));
            let mut asked = vec!["which pier".to_string()];
            asked.extend(open.then(|| "what hour".to_string()));
            assert_eq!(h.unpaid(&said), (vec![], asked));
            assert_eq!(h.unpaid(&said), (vec![], vec![]), "once");
        }
    }

    #[test]
    fn a_reply_the_turn_cut_is_no_answer() {
        let mut h = Heard::default();
        assert!(h.last_said(&[]).is_none());
        h.said(0);
        let first = h.said_at[0].1;
        std::thread::sleep(std::time::Duration::from_millis(5));
        h.said(2);
        let both = vec![(0, "a".to_string()), (2, "b".to_string())];
        assert!(h.last_said(&both).unwrap() > first);
        // Loop 2's words were cut (a retry, a re-ask): only loop 0 stands.
        let kept = vec![(0, "a".to_string())];
        assert_eq!(h.last_said(&kept), Some(first));
        assert!(
            h.last_said(&[]).is_none(),
            "nothing stands, nothing was said"
        );
    }
}

//! An answer at once (build 314; `docs/design/an-answer-at-once.md`): what a message sent into a running turn is answered
//! with while that turn works on. This is the message's own slot, which the call that answers it (`turn/beside_step.rs`)
//! and the turn that takes the message in share.
//!
//! **One of the two decides.** The call posts its words and fills the slot in one step, under the slot's lock; the turn
//! empties and closes the slot when it writes the message. So either the turn knows what the person has read, or it was
//! never posted: he is not answered twice, and nothing he read is missing from the conversation.

use std::sync::{Mutex, MutexGuard, PoisonError};

use tokio::sync::Notify;
use tokio::time::Instant;

use crate::answered::Hold;
use crate::node::Node;

/// What the call made of the message.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Its words, posted: the node they are, and whether the work still owes the message something.
    Said { node: Box<Node>, more: bool },
    /// The message wanted no words back.
    Nothing,
    /// The message was brought again after a restart, and `parts` of it have had their answers; `rest`: not all of it has.
    Brought { parts: Vec<Part>, rest: bool },
    /// No call, or one that failed: the turn answers it.
    Unanswered,
}

/// What he wrote in one message, and the answer he has read.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub words: String,
    pub node: Node,
    pub more: bool,
}

#[derive(Debug, Default)]
enum State {
    /// No call is made for it.
    #[default]
    Idle,
    Pending,
    Done(Outcome),
    /// A turn took the message, with this: nothing is posted for it any more.
    Closed(Outcome),
}

#[derive(Debug, Default)]
pub struct AtOnce {
    state: Mutex<State>,
    changed: Notify,
    /// The records of its answers (`crate::answered`), the message's own while anything holds the slot.
    records: Mutex<Vec<Hold>>,
    /// The box he wrote in said that others in the place read these words (`turn/his_words_step.rs`).
    pub others_told: std::sync::atomic::AtomicBool,
    /// Their post there, once it is written. Set under the slot's lock by the call that answers the message, and asked by
    /// the turn that takes it in only after it took the slot: so one of the two posts them.
    pub his_words: std::sync::OnceLock<String>,
}

impl AtOnce {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A call is on its way. False where none is to be made: the message has its answer, or a turn has taken it.
    pub fn begin(&self) -> bool {
        let mut s = self.state();
        let begins = matches!(*s, State::Idle | State::Done(Outcome::Unanswered));
        if begins {
            *s = State::Pending;
        }
        begins
    }

    /// Fill the slot with what `post` posted, unless the turn has written the message already: then `post` does not run.
    /// Whether it ran and held.
    pub fn say<E>(&self, post: impl FnOnce() -> Result<Outcome, E>) -> Result<bool, E> {
        let mut s = self.state();
        if !matches!(*s, State::Pending) {
            return Ok(false);
        }
        let done = post();
        *s = State::Done(match &done {
            Ok(o) => o.clone(),
            Err(_) => Outcome::Unanswered,
        });
        drop(s);
        self.changed.notify_waiters();
        done.map(|_| true)
    }

    /// The message's answer is on record, and the record is its own.
    pub fn keep(&self, hold: Hold) {
        let mut r = self.records.lock().unwrap_or_else(PoisonError::into_inner);
        r.push(hold);
    }

    /// The message, brought again, was answered before, on the records `holds`.
    pub fn found(&self, outcome: Outcome, holds: Vec<Hold>) {
        holds.into_iter().for_each(|h| self.keep(h));
        *self.state() = State::Done(outcome);
    }

    /// Nobody waits any longer for a call that did not come to words.
    pub fn end(&self, outcome: Outcome) {
        let mut s = self.state();
        if matches!(*s, State::Pending) {
            *s = State::Done(outcome);
        }
        drop(s);
        self.changed.notify_waiters();
    }

    /// Until the call has come to something, or `until`.
    pub async fn settled(&self, until: Instant) {
        loop {
            let changed = self.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            if !matches!(*self.state(), State::Pending) {
                return;
            }
            if tokio::time::timeout_at(until, changed).await.is_err() {
                return;
            }
        }
    }

    /// A turn takes the message in: what it was answered with, and the slot is closed. A turn that could not write it
    /// leaves the same to the next one.
    pub fn take(&self) -> Outcome {
        let mut s = self.state();
        let o = match &*s {
            State::Done(o) | State::Closed(o) => o.clone(),
            State::Idle | State::Pending => Outcome::Unanswered,
        };
        *s = State::Closed(o.clone());
        o
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn said(more: bool) -> Outcome {
        Outcome::Said {
            node: Box::new(Node::user("ses_a", None, "test", "words")),
            more,
        }
    }

    /// The turn knows what was posted, and what it does not know is never posted.
    #[test]
    fn either_the_turn_knows_the_answer_or_it_was_never_posted() {
        let s = AtOnce::default();
        assert!(s.begin());
        assert_eq!(s.say(|| Ok::<_, ()>(said(true))), Ok(true));
        assert!(!s.begin(), "it has its answer");
        assert!(matches!(s.take(), Outcome::Said { more: true, .. }));
        let again = s.take();
        assert!(
            matches!(again, Outcome::Said { .. }),
            "for the next turn, were this one's frame lost"
        );
        let s = AtOnce::default();
        assert!(s.begin());
        assert_eq!(s.take(), Outcome::Unanswered, "the turn was first");
        let late = s.say(|| -> Result<_, ()> { panic!("posted though the turn wrote it") });
        assert_eq!(late, Ok(false));
        let s = AtOnce::default();
        assert!(s.begin());
        assert_eq!(s.say(|| Err::<Outcome, _>("disk")), Err("disk"));
        assert_eq!(s.take(), Outcome::Unanswered);
    }

    #[tokio::test(start_paused = true)]
    async fn the_turn_waits_for_a_call_that_is_made_and_for_no_other() {
        let far = || Instant::now() + Duration::from_secs(10);
        let s = std::sync::Arc::new(AtOnce::default());
        let t0 = Instant::now();
        s.settled(far()).await;
        assert_eq!(t0.elapsed(), Duration::ZERO, "no call");
        assert!(s.begin());
        let on = s.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(3)).await;
            on.end(Outcome::Nothing);
        });
        s.settled(far()).await;
        assert_eq!(t0.elapsed(), Duration::from_secs(3));
        assert_eq!(s.take(), Outcome::Nothing);
        let s = AtOnce::default();
        assert!(s.begin());
        s.settled(far()).await;
        assert_eq!(t0.elapsed(), Duration::from_secs(13), "and not for ever");
    }
}

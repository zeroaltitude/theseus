//! What Theseus said first, and how it did (theseus-slvl.9): a reply that
//! promised a follow-up and did or did not schedule one in the same turn, a
//! message the daemon sent unprompted, and the owner's verdict on it. Rows
//! only; each rides the frame its site already writes. The promise rule
//! (issue 73) adds the guard's row, and the sentence, its reader and what the
//! harness did to the kept and unkept ones.

use serde_json::{json, Value};
use theseus_protocol::NarrativePart::Context;
use theseus_protocol::{notify, Event, LedgerKind};

use super::{Fact, Say};

/// `promise.kept`: a reply promised a follow-up and its turn scheduled one (a
/// wake, a task, a watch).
pub struct PromiseKept<'a> {
    /// Wakes, tasks and watches the turn set.
    pub scheduled: u32,
    /// The end of the words that promised, and the judgment that found it.
    pub said: &'a str,
    pub judgment: &'a str,
    /// The turn was held once before it kept it (`promise.guarded`).
    pub guarded: bool,
}

impl Fact for PromiseKept<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::PromiseKept);

    fn row(&self) -> Value {
        let mut v =
            json!({"scheduled": self.scheduled, "said": self.said, "judgment": self.judgment});
        if self.guarded {
            v["guarded"] = json!(true);
        }
        v
    }
}

/// `promise.unkept`: a reply promised a follow-up and its turn scheduled
/// nothing, so nothing it set will wake to keep it. With the promise rule on,
/// `wake` is the wake the harness set instead (issue 73), or `why` none was.
pub struct PromiseUnkept<'a> {
    pub said: &'a str,
    pub judgment: &'a str,
    /// The turn was held once and told to back it.
    pub guarded: bool,
    /// `unbacked`, `wake`, or `stopped` (told once, the reply said it stopped).
    pub outcome: &'a str,
    /// The harness's wake: its id and due time.
    pub wake: Option<(&'a str, u64)>,
    /// Why no wake was set, when the rule acted and set none.
    pub why: Option<&'a str>,
}

impl Fact for PromiseUnkept<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::PromiseUnkept);

    fn row(&self) -> Value {
        let mut v = json!({"said": self.said, "judgment": self.judgment, "outcome": self.outcome});
        if self.guarded {
            v["guarded"] = json!(true);
        }
        if let Some((id, due)) = self.wake {
            v["wake"] = json!({"wake_id": id, "due_at_ms": due});
        }
        if let Some(why) = self.why {
            v["why"] = json!(why);
        }
        v
    }

    fn narrate(&self, say: &mut Say<'_>) {
        let then = match (self.wake, self.outcome) {
            (Some(_), _) => " The harness set a wake to keep it.",
            (None, "stopped") => " Told once, the reply said it stopped.",
            _ => "",
        };
        say.line(
            Context,
            format!(
                "Context: the reply promised a follow-up (\"{}\") and the turn scheduled none.{then}",
                self.said
            ),
        );
    }
}

/// `reask.held` (issue 73, Phase 3): a reply of a conversation whose work a
/// pursuit carries on the owner's yes (or of the pursuit's own turn) ended on
/// a question or an offer to him, and was held once: withdrawn unless the
/// model says it is new. The row and the harness's node ride one frame.
pub struct ReaskHeld<'a> {
    /// The end of the held message, and the judgment that read it.
    pub said: &'a str,
    pub judgment: &'a str,
    /// The loop whose answer asked.
    pub loop_index: u32,
    /// The pursuit whose yes covers the work: its task's short id, and when
    /// the owner said yes.
    pub pursuit: &'a str,
    pub yes_at_ms: u64,
}

impl Fact for ReaskHeld<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::ReaskHeld);

    fn row(&self) -> Value {
        json!({"said": self.said, "judgment": self.judgment, "loop": self.loop_index,
               "pursuit": self.pursuit, "yes_at_ms": self.yes_at_ms})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(
            Context,
            "Context: the reply asked the owner again while a pursuit carries his yes; the turn was held once."
                .to_string(),
        );
    }
}

/// `reask.passed` (issue 73, Phase 3): a held reply's question was about
/// something the owner's yes did not cover, as the model answered (`new`), so
/// it went to him as it was.
pub struct ReaskPassed<'a> {
    pub said: &'a str,
    pub loop_index: u32,
}

impl Fact for ReaskPassed<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::ReaskPassed);

    fn row(&self) -> Value {
        json!({"said": self.said, "loop": self.loop_index})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(
            Context,
            "Context: the held question was new, as the model answered; it went to the owner as it was."
                .to_string(),
        );
    }
}

/// A held loop's words, told again to the places that showed them as they
/// streamed (issue 73, Phase 3; review B2): `model.answered` once more for the
/// loop, which a Discord place or a task's channel edits its message to. The
/// re-ask check tells it `WITHDRAWN` at the hold, and the words again when the
/// model passes the message on. No row: `reask.held` and `reask.passed` are.
pub struct LoopRetold<'a> {
    pub turn_id: &'a str,
    pub loop_index: u32,
    pub text: &'a str,
}

impl Fact for LoopRetold<'_> {
    const METHOD: Option<&'static str> = Some(notify::MODEL_ANSWERED);

    fn event(&self) -> Option<Event> {
        Some(Event::ModelAnswered(theseus_protocol::ModelDelta {
            turn_id: self.turn_id.into(),
            loop_index: self.loop_index,
            text: self.text.into(),
            plans: false,
        }))
    }
}

/// `promise.guarded` (issue 73): a turn in a private place ended on a promise
/// of undone work with nothing set to do it, and was held once, told to back
/// it or say it stopped. The row and the harness's node ride one frame.
pub struct PromiseGuarded<'a> {
    /// The end of the words that promised, the judgment that found it, and its probability.
    pub said: &'a str,
    pub judgment: &'a str,
    pub p: f64,
    /// The loop whose answer promised.
    pub loop_index: u32,
}

impl Fact for PromiseGuarded<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::PromiseGuarded);

    fn row(&self) -> Value {
        json!({"said": self.said, "judgment": self.judgment, "p": self.p, "loop": self.loop_index})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(
            Context,
            format!(
                "Context: the reply promised more (\"{}\") with nothing set to do it; the turn was held once.",
                self.said
            ),
        );
    }
}

/// `initiative.spoke`: a message Theseus sent first. Its `id` is what a
/// verdict names; `kind` says where it came from (`wake`, `report`,
/// `morning`, `consolidation`).
pub struct InitiativeSpoke<'a> {
    pub id: &'a str,
    pub kind: &'a str,
    pub persona: &'a str,
    /// A voiced message's cost and model; none for a turn's own reply.
    pub cost_usd: Option<f64>,
    pub model: Option<&'a str>,
    /// What the voiced message said (a turn's reply is its node).
    pub text: Option<&'a str>,
    /// How the model's newest call stopped, and what it wrote, thinking
    /// included (theseus-050g2): a `max_tokens` stop is never posted. When
    /// the retry was refused (the day's line) or failed, the newest call
    /// that answered is the first, cut one; a stop of none is read as
    /// finished (a stand-in model's).
    pub stop_reason: Option<&'a str>,
    pub output_tokens: Option<u64>,
}

impl Fact for InitiativeSpoke<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::InitiativeSpoke);

    fn row(&self) -> Value {
        let mut v = json!({"id": self.id, "kind": self.kind, "persona": self.persona});
        if let Some(c) = self.cost_usd {
            v["cost_usd"] = json!(c);
        }
        if let Some(m) = self.model {
            v["model"] = json!(m);
        }
        if let Some(t) = self.text {
            v["text"] = json!(t);
        }
        if let Some(s) = self.stop_reason {
            v["stop_reason"] = json!(s);
        }
        if let Some(n) = self.output_tokens {
            v["output_tokens"] = json!(n);
        }
        v
    }
}

/// `initiative.rated`: the owner's 👍 or 👎 on a message Theseus sent first.
pub struct InitiativeRated<'a> {
    pub id: &'a str,
    pub rating: &'a str,
    pub via: &'a str,
    pub by: &'a str,
}

impl Fact for InitiativeRated<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::InitiativeRated);

    fn row(&self) -> Value {
        json!({"id": self.id, "rating": self.rating, "via": self.via, "by": self.by})
    }
}

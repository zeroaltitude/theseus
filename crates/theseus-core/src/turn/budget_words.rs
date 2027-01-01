//! What a budget question says (theseus-0sg), and what a reset leaves held
//! (theseus-6g6): the wording the turn, `confirm.list`, and the Discord card
//! share. Moved out of turn.rs whole (theseus-usei).

use serde_json::Value;
use theseus_kernel::{Kernel, Micros};

use crate::named_sum::Raise;
use crate::narrative;

/// Who a budget question is about: a task by its short id, as the locked card has it, and in a question that a raise answers
/// (build 306) by its title.
pub(crate) fn asker(session: &crate::session::SessionRecord, raise: bool) -> String {
    let title = session.title.as_ref().or(session.label.as_ref());
    match (&session.task, raise, title) {
        (Some(_), true, Some(t)) => format!("\"{t}\""),
        (Some(_), ..) => format!("Task {}", crate::task::short(&session.session_id)),
        (None, true, _) => "This conversation".to_string(),
        (None, ..) => "This session".to_string(),
    }
}

/// A question a raise answers: what the call could cost, said as the most and not as a price, what stands in its way, and
/// each answer once with what it does. The buttons say the same two things (`theseus_protocol::work::answer_options`).
fn raise_question(who: &str, needed: Micros, r: &Raise, call: &Value) -> String {
    let d = |m: Micros| crate::owner_note::money(theseus_kernel::micros_to_usd(m));
    let on = call["model"]
        .as_str()
        .map_or_else(String::new, |m| format!(", to {m},"));
    let mut spent = match r.spent_micros {
        0 => ", with nothing spent".to_string(),
        s => format!(", with {} spent", d(s)),
    };
    if r.held_micros > 0 {
        spent.push_str(&format!(
            " and up to {} in calls under way",
            d(r.held_micros)
        ));
    }
    if r.unknown_micros > 0 {
        spent.push_str(&format!(
            " and up to {} in a call that was cut short, whose cost nobody knows",
            d(r.unknown_micros)
        ));
    }
    if r.twice {
        let (what, all) = match &r.above {
            Some(t) => (
                format!("\"{t}\", which started {who},"),
                " and all it started",
            ),
            None => (who.to_string(), ""),
        };
        return format!(
            "{what} has spent {}, twice its budget, and is paused{all}. Go on lets it spend up to {} in all, or the sum you say \
             with your yes. Stop ends it{all}.",
            d(r.spent_micros),
            d(r.to_micros),
        );
    }
    let (may, whose) = match (&r.above, r.his) {
        (Some(t), _) => (
            format!(
                "\"{t}\", which it is part of, may spend the {} you allowed it",
                d(r.at_micros)
            ),
            format!("\"{t}\""),
        ),
        (None, true) => (format!("you allowed it {}", d(r.at_micros)), "it".into()),
        (None, false) => (format!("it may spend {}", d(r.at_micros)), "it".into()),
    };
    let no = match r.task {
        true if r.above.is_some() => format!("Stop ends {who} alone."),
        true => "Stop ends it.".to_string(),
        false => "Decline leaves it waiting.".to_string(),
    };
    format!(
        "{who} waits on you: its next call{on} could cost up to {}, and {may}{spent}. That is the most the call can cost; only \
         what it really costs counts. Go on lets {whose} spend up to {}. {no}",
        d(needed),
        d(r.to_micros),
    )
}

/// What a budget question says (theseus-0sg), here and wherever it is shown
/// again (`confirm.list`, the Discord card). `call` is the question's
/// `args.call`: the call's profile, model, and output cap, or `Null` for a
/// question asked before theseus-kks. Where a reset could not make the call
/// fit, `call.raise` says what his yes gives instead (build 306). A question
/// from before that says what it always said: with the figures and the two
/// remedies, and what an approval then does, one more try.
pub(crate) fn budget_question(
    who: &str,
    spent: Micros,
    limit: Micros,
    needed: Micros,
    kept: Kept,
    call: &Value,
) -> String {
    if !call["brake"].is_null() {
        return brake_question(who, call);
    }
    if let Some(r) = Raise::of_call(call) {
        return raise_question(who, needed, &r, call);
    }
    if needed <= limit.saturating_sub(kept.total()) {
        return format!(
            "{who} has spent {} of its {} limit. Reset its spend to $0 and continue?",
            narrative::dollars(spent),
            narrative::dollars(limit)
        );
    }
    let model = call["model"].as_str().map_or_else(
        || "its next model call".to_string(),
        |m| format!("the call to {m}"),
    );
    let lower = match (call["profile"].as_str(), call["max_output_tokens"].as_u64()) {
        (Some(p), Some(n)) => lower_cap(p, n),
        _ => "lower the profile's `max_output_tokens`".to_string(),
    };
    if needed <= limit {
        return format!(
            "{who} is waiting on {model}, which reserves {}. Of its {} limit, {}, and a reset \
             leaves it held, so resetting its spend to $0 cannot make the call fit. Raise \
             `[kernel] session_limit_usd` above {}, or {lower}. Approving resets the spend and \
             tries the call once more; if it still does not fit, the turn ends and does not \
             ask again.",
            narrative::dollars(needed),
            narrative::dollars(limit),
            kept.clause(),
            narrative::dollars(needed + kept.total()),
        );
    }
    format!(
        "{who} is waiting on {model}, which alone reserves {}: more than its whole {} limit, \
         so resetting its spend to $0 cannot make it fit. Raise `[kernel] session_limit_usd` above \
         {}, or {lower}. Approving resets the spend and tries the call once more; if it still \
         does not fit, the turn ends and does not ask again.",
        narrative::dollars(needed),
        narrative::dollars(limit),
        narrative::dollars(needed),
    )
}

/// What an approved reset leaves held against an execution's limit
/// (theseus-6g6): the amounts reserved for calls in flight and held for calls
/// whose cost is unknown. A budget question and an over-limit failure name
/// them, since they are why a reset does not make a call fit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Kept {
    pub reserved: Micros,
    pub unknown: Micros,
}

impl Kept {
    /// The execution's now, or nothing held when it cannot be read.
    pub(crate) fn of(kernel: &Kernel, execution_id: &str) -> Self {
        kernel
            .execution(execution_id)
            .ok()
            .flatten()
            .map(|e| Self {
                reserved: e.budget.reserved_micros,
                unknown: e.budget.held_unknown_micros,
            })
            .unwrap_or_default()
    }

    pub(crate) fn total(self) -> Micros {
        self.reserved + self.unknown
    }

    /// What is held, as a clause that follows "of its limit,": `$1.00 is
    /// held for calls whose cost is unknown`.
    pub(crate) fn clause(self) -> String {
        let unknown = format!(
            "{} is held for calls whose cost is unknown",
            narrative::dollars(self.unknown)
        );
        let reserved = format!(
            "{} is reserved for calls in flight",
            narrative::dollars(self.reserved)
        );
        match (self.unknown > 0, self.reserved > 0) {
            (true, true) => format!("{unknown} and {reserved}"),
            (false, true) => reserved,
            _ => unknown,
        }
    }
}

/// The second remedy for a call over the whole limit (theseus-kks).
pub(crate) fn lower_cap(profile: &str, max_output_tokens: u64) -> String {
    format!(
        "lower `max_output_tokens` under `[profiles.{profile}]` (now {})",
        narrative::thousands(max_output_tokens)
    )
}

/// What a burn-rate pause asks (theseus-9e02): `call["brake"]` names the
/// session's settled spend in the window, the line, and the window. Approving
/// resumes the session, its spend untouched and its window empty.
fn brake_question(who: &str, call: &Value) -> String {
    let usd = |k: &str| {
        narrative::dollars(theseus_kernel::usd_to_micros(
            call["brake"][k].as_f64().unwrap_or(0.0),
        ))
    };
    format!(
        "{who} spent {} in the last {} minutes, its {} burn-rate line (`[kernel] \
         runaway_usd_per_10min`), so it is paused. Resume it? Its spend and limit stay as they \
         are and its ten-minute window starts empty; `runaway_usd_per_10min = 0` turns the \
         brake off from the daemon's next start.",
        usd("spent_usd"),
        call["brake"]["window_minutes"].as_u64().unwrap_or(10),
        usd("line_usd"),
    )
}

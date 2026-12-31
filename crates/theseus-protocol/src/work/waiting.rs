//! **What waits for the owner** (build 318). Nothing is called his to answer that asks nothing, or that he has no answer to
//! press for: a ticket that says "Needs you" with no question leaves him to guess what is wanted. A question, a failure that he
//! has not put away, and a task of his that asks: each has its answers, worded once ([`answers_on`]), and what has none is not
//! under "Needs you" on any surface (`attention_of` asks here).
//!
//! The one list of what waits is the daemon's (`task.list`'s `needs`); this says what may be in it.

use super::{answer_options, AnswerOption, Style, WorkKind, WorkState, WorkView};
use crate::stage::StageOffer;

fn press(id: &str, label: &str, effect: &str) -> AnswerOption {
    AnswerOption {
        id: id.into(),
        label: label.into(),
        style: Style::Plain,
        takes_note: false,
        effect: effect.into(),
    }
}

/// What he can press where `v` stands, if it asks him; empty where it asks nothing: then it does not wait for him.
pub fn answers_on(v: &WorkView) -> Vec<AnswerOption> {
    if let Some(q) = &v.question {
        return match q.options.is_empty() {
            true => answer_options(q),
            false => q.options.clone(),
        };
    }
    if v.dismissed || !matches!(v.state, WorkState::Failed | WorkState::NeedsYou) {
        return Vec::new();
    }
    match v.kind {
        // A pursuit held on a question of its own.
        WorkKind::Task if v.paused => vec![
            press("resume", "Go on", "it goes on"),
            press("cancel", "Stop it", "it ends"),
        ],
        WorkKind::Task | WorkKind::Conversation => crate::retry::failure_options(v),
        // A failure that a turn has read is that turn's to deal with.
        WorkKind::Job if !v.read => vec![press("dismiss", "Dismiss", "it asks for no one")],
        WorkKind::Routine => (super::horizon::routine_failed_answers().iter())
            .map(|a| press(&a.id, &a.label, ""))
            .collect(),
        // A task of his that asks (`stage::Why::asks`): every such one has these two.
        WorkKind::Step if v.state == WorkState::NeedsYou => {
            of_offers(&[StageOffer::Start, StageOffer::Drop])
        }
        _ => Vec::new(),
    }
}

/// The answers of a task that asks, as its stage offers them.
pub fn of_offers(offers: &[StageOffer]) -> Vec<AnswerOption> {
    let id = |o: &StageOffer| {
        serde_json::to_value(o)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
    };
    (offers.iter())
        .map(|o| press(&id(o).unwrap_or_default(), o.word(), ""))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::work::{attention_of, tests::view, WorkReport};
    use crate::Level;

    const KINDS: [WorkKind; 9] = [
        WorkKind::Conversation,
        WorkKind::Task,
        WorkKind::Step,
        WorkKind::Job,
        WorkKind::Question,
        WorkKind::Wake,
        WorkKind::Routine,
        WorkKind::Watch,
        WorkKind::System,
    ];
    const STATES: [WorkState; 11] = [
        WorkState::Queued,
        WorkState::Running,
        WorkState::Waiting,
        WorkState::NeedsYou,
        WorkState::Ready,
        WorkState::Done,
        WorkState::Failed,
        WorkState::Cancelled,
        WorkState::Expired,
        WorkState::Unknown,
        WorkState::NeedsYou,
    ];

    /// KEY (the owner's rule): whatever a piece of work is and however it stands, it is called his to answer only where there
    /// is something he can press.
    #[test]
    fn nothing_needs_him_that_he_cannot_answer() {
        let mut asked = 0;
        for kind in KINDS {
            for state in STATES {
                for n in 0..16u32 {
                    let on = |i: u32| n & (1 << i) != 0;
                    for outcome in [
                        None,
                        Some("blocked"),
                        Some("failed"),
                        Some("budget_exhausted"),
                    ] {
                        let mut v = view(kind, state, None);
                        (v.paused, v.dismissed, v.read) = (on(0), on(1), on(2));
                        v.why = on(3).then(|| "it has spent its budget. Go on?".into());
                        v.report = outcome.map(|o| WorkReport {
                            outcome: o.into(),
                            first_line: None,
                            reason: None,
                        });
                        let needs = attention_of(&v).level == Level::NeedsYou;
                        assert!(
                            !needs || !answers_on(&v).is_empty(),
                            "{kind:?} {state:?}: {v:?}"
                        );
                        asked += u32::from(needs);
                    }
                }
            }
        }
        assert!(asked > 100, "{asked}");
    }
}

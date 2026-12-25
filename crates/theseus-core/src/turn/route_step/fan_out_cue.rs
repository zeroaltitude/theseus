//! The fan-out cue (theseus-z9mze.4, promoted by theseus-h66v4.6): beside the route's decision, a turn whose
//! work Jev labelled `splits_by_area` is told it may fan out, and the helpers family (`task_fan_out`,
//! `task_wait`) is admitted for it. The owner's word (2026-10-30 16:01): "jev should also classify a fan out;
//! that would be the label that would trigger the llm to then use async calls and consider which were likely
//! to be embarrassingly parallel." Jev labels; the model decides how to split.
//!
//! The cue was a class match (`deep_coding`, `review`, `sophisticated`) plus a list of open-ended words
//! (`OPEN_WORDS`); both are deleted, and with them the cue's own test set of forty asks (it measured a word
//! list; `split.v1.cases.toml` carries the same forty as the label's cases). Four things must hold now:
//! `split.v1` was answered for this message and said `splits_by_area` at the question's confirm bar; the turn is
//! not a task's; the profile it runs on is offered `task_fan_out`; and there is room for two helpers, which is what `task_fan_out` itself would ask for (a task
//! turn's free admission slots, and a carve of half what the session may spend that affords two helpers at its
//! floor). Those last two are limits of the machinery, not readings of the ask.
//!
//! Every split answer is a `fan_out.cue` row, fired or not, so the misses can be read beside the hits. The split
//! is asked of every message a person sends, also where he chose the model and the route is not asked (issue 176). The line the model reads is one tail block (`attach_hint`, as the coding hint is), never
//! the cached prefix.

use crate::compiler::RequestSpec;
use crate::config::PackMode;
use crate::correction::Steer;
use crate::fact::fan_out::FanOutCue;
use crate::routing::Pick;
use crate::tools_defer::{family, fit::Fit, want};
use crate::turn::{Turn, TurnRunner};

/// The option of `split.v1` that is the cue.
pub const SPLITS: &str = "splits_by_area";

/// The line a firing cue adds to the request's tail: the owner's hint to the model, then how.
pub const LINE: &str = concat!("This request looks parallelizable: consider starting tasks for the independent parts. \
`task_fan_out` starts helpers that each read one area at once and `task_wait` collects their reports \
(`tools_find` loads them if they are not listed). Do it only when the areas are independent; a small job is \
quicker done yourself. ",
    crate::content::context_not_the_owners!(),
    " Do not mention it to them.");

/// The tool the cue is about.
const START: &str = crate::task::FAN_OUT;

/// What the cue reads, and nothing else.
#[derive(Clone, Copy)]
pub struct Look {
    /// Jev's `split` answer is `splits_by_area` and reached its confirm bar.
    pub splits: bool,
    pub task: bool,
    pub room: bool,
    /// The profile the turn runs on is offered the tool that starts them.
    pub offered: bool,
}

/// Whether the split's answer is the cue: `splits_by_area`, at the bar.
pub fn splits(p: &Pick) -> bool {
    p.sure && p.choice == SPLITS
}

/// Whether all four conditions hold.
pub fn decide(look: &Look) -> bool {
    look.splits && !look.task && look.room && look.offered
}

/// Room for two helpers: two task-class slots free beside this turn and none waiting, and a carve
/// that affords two at the floor (`total` is the carve `task_fan_out` would make).
pub fn room_for_two(slots_free: u32, waiting: usize, total_micros: u64, floor_micros: u64) -> bool {
    slots_free >= 2 && waiting == 0 && total_micros / 2 >= floor_micros.max(1)
}

impl TurnRunner {
    /// Whether this turn's session has room for two helpers: the slots the admission queue gives
    /// task turns, and the carve `task_fan_out`'s own split would make (half of what is left, or of
    /// the limit under a limit that notifies) against its floor.
    fn room_for_helpers(&self, t: &Turn<'_>) -> bool {
        let Ok(Some(parent)) = t.tc.kernel.execution(t.tc.execution_id) else {
            return false;
        };
        let left = t.tc.kernel.room(&parent);
        let share = match t.tc.kernel.overdraws(&parent) {
            true => left.max(parent.budget.limit_micros),
            false => left,
        };
        let model = t.target.model.as_str();
        let call = self.catalog.get(model).map_or(0, |p| {
            2 * p.reserve_micros(
                self.cfg.tools.helper_max_output_tokens,
                crate::task_fan_out::FLOOR_CONTEXT_TOKENS,
            )
        });
        let floor = theseus_kernel::usd_to_micros(self.cfg.tools.helper_floor_usd).max(call);
        let adm = &self.tools.admission;
        let (in_use, waiting) = adm.load();
        room_for_two(
            adm.task_limit().saturating_sub(in_use),
            waiting,
            share / 2,
            floor,
        )
    }

    /// Whether the turn is offered the tool that starts helpers: by its place, and by its own set where its
    /// profile is known already: the one his correction names, or its own where nothing routes it.
    pub(in crate::turn) fn offers_helpers(&self, t: &Turn<'_>, route: PackMode) -> bool {
        let defs = self.tools.definitions_for(t.tc.place());
        let named = |d: &serde_json::Value| self.canonical_of(d.get("name")?.as_str()?);
        let placed = defs.iter().any(|d| named(d).as_deref() == Some(START));
        let known = match t.route.steer.as_ref().map(|s| &s.steer) {
            Some(Steer::Profile(p)) => Some(p),
            _ => (route != PackMode::Live).then_some(&t.target.profile),
        };
        placed && known.is_none_or(|p| self.starts_helpers(t, p))
    }

    /// Whether the turn's own set, run on `profile`, holds the tool that starts helpers.
    fn starts_helpers(&self, t: &Turn<'_>, profile: &str) -> bool {
        (self.allowed_for(t, profile)).is_none_or(|a| a.has(START))
    }

    /// Look, write the row, and on a fire note it on the turn (the tail
    /// line, `fan_out_line`, for a turn that runs on `ran`) and admit the helpers family into the request's deferral. No answer
    /// (a failed or a late ask, the pack off) writes nothing.
    pub(in crate::turn) fn fan_out_cue(
        &self,
        t: &mut Turn<'_>,
        spec: &mut RequestSpec,
        split: Option<&Pick>,
        ran: &str,
    ) {
        let Some(pick) = split else {
            return;
        };
        let look = Look {
            splits: splits(pick),
            task: t.tc.task.is_some(),
            room: self.room_for_helpers(t),
            offered: self.starts_helpers(t, ran),
        };
        let fired = decide(&look);
        t.route.fan_out = fired;
        t.record(&FanOutCue {
            split: &pick.choice,
            confidence: pick.confidence,
            sure: pick.sure,
            fired,
        });
        if fired {
            self.defer_cued(t, spec);
        }
    }

    /// Admit the helpers family into the request's own deferral (`By::Cue`), held to the same
    /// ceiling as any admission; the next compile sees the changed tools, as for a found family.
    pub(in crate::turn) fn defer_cued(&self, t: &Turn<'_>, spec: &mut RequestSpec) {
        let kind = self.place_kind(t.tc.session_id, t.tc.task.is_some());
        let rates = self.catalog.get(&spec.model).map_or_else(
            || crate::catalog::TokenRates::of(&spec.model),
            |e| e.bytes_per_token,
        );
        let multiple = t
            .route
            .injection
            .as_ref()
            .map_or(self.cfg.tools.defer.admit_ceiling, |b| b.admit_ceiling);
        let Some(how) = spec
            .defer
            .as_ref()
            .filter(|d| !d.resolved)
            .map(|d| d.mechanism)
        else {
            return;
        };
        let fit = Fit::of(kind, spec, rates, how, multiple);
        let Some(d) = spec.defer.as_mut() else {
            return;
        };
        // A group listed in brief (issue 135) is offered already: nothing to admit.
        if d.terse.contains(family::HELPERS) {
            return;
        }
        if let Some(a) = want::cued(family::HELPERS, &spec.tools, &d.loaded, &fit) {
            d.loaded.insert(a.family.clone());
            d.added.insert(a.family);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_sure_splits_by_area_is_the_cue() {
        let said = |choice: &str, sure| Pick {
            choice: choice.into(),
            confidence: 0.9,
            sure,
            no_match: None,
        };
        assert!(splits(&said("splits_by_area", true)));
        // Under the confirm bar it is not a label to act on.
        assert!(!splits(&said("splits_by_area", false)));
        for other in ["one_area", "unclear"] {
            assert!(!splits(&said(other, true)), "{other}");
        }
    }

    #[test]
    fn the_four_conditions_each_hold_the_cue_back() {
        let base = Look {
            splits: true,
            task: false,
            room: true,
            offered: true,
        };
        assert!(decide(&base));
        assert!(!decide(&Look {
            splits: false,
            ..base
        }));
        // A task's own turn never fans out (theseus-z9mze.4: not already a task's).
        assert!(!decide(&Look { task: true, ..base }));
        // And with no room for two helpers the label alone does not fire it.
        assert!(!decide(&Look {
            room: false,
            ..base
        }));
        // Nor where the profile it runs on is not offered the tool the line names.
        assert!(!decide(&Look {
            offered: false,
            ..base
        }));
    }

    /// The line says whose it is, so a model does not answer it to the owner (theseus-ectzg).
    #[test]
    fn the_line_says_it_is_the_harnesss_and_not_to_be_acknowledged() {
        assert!(
            LINE.contains(crate::content::CONTEXT_NOT_THE_OWNERS),
            "{LINE}"
        );
        assert!(LINE.contains("Do not mention it"), "{LINE}");
    }

    /// The owner's hint is the first thing the model reads, and no word list decides the cue:
    /// the module holds neither a class name nor an open-word list any more.
    #[test]
    fn the_line_opens_with_the_owners_hint_and_no_word_list_remains() {
        assert!(LINE.starts_with(
            "This request looks parallelizable: consider starting tasks for the independent parts."
        ));
        let src = include_str!("fan_out_cue.rs");
        let code = &src[..src.find("#[cfg(test)]").unwrap()];
        for gone in [
            "OPEN_WORDS",
            "CLASSES",
            "WORDS_REV",
            "words_in",
            "deep_coding",
        ] {
            let n = code.matches(gone).count();
            // The doc names what was deleted, once each at most.
            assert!(n <= 1, "{gone} appears {n} times in the cue's code");
        }
    }

    #[test]
    fn room_is_two_free_slots_nothing_waiting_and_a_carve_that_affords_two() {
        // 7 slots for tasks, 1 in use: room. 6 in use leaves 1: none.
        assert!(room_for_two(2, 0, 4_000_000, 1_000_000));
        assert!(!room_for_two(1, 0, 4_000_000, 1_000_000));
        assert!(!room_for_two(0, 0, 4_000_000, 1_000_000));
        // A turn waiting for a slot means no room.
        assert!(!room_for_two(5, 1, 4_000_000, 1_000_000));
        // The carve must afford two floors: 2,000,000 / 2 is one floor, and one is short.
        assert!(room_for_two(5, 0, 2_000_000, 1_000_000));
        assert!(!room_for_two(5, 0, 1_999_998, 1_000_000));
    }
}

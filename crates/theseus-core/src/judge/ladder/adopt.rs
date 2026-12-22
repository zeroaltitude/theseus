//! Adoption (26a, theseus-0j2.15): the packs that went live before the
//! ladder, outside it, stand as the owner's promotions of 2026-10-04. After
//! the ladder's first read (the warm read's, written between turns, never on
//! the start path or a turn's), each one this build wires live gets its row
//! once: `live`, `who: owner`, `why:
//! "decision of 2026-10-04"`. A pack the build lacks, or wires in shadow
//! because its live action has not joined, is adopted at the first read of
//! a build that has it.
//!
//! Their rules come from this table, keyed by pack id so a later version
//! keeps them, read beside each file's own (`rules::rules_of`); a rule a
//! pack's file declares itself wins over the table's of the same kind, so
//! the table's number is the one for a version whose file names none
//! (route.v14 and route.v15 name their own 5 pins a day). Each is a day's brake: its
//! rollback lapses at the next local midnight.

use theseus_judge::learn::RollbackRule;
use theseus_protocol::packs::PackModeRow;

use super::{Ladder, Loaded, Rung};
use crate::config::PackMode;

/// The adoption row's reason.
pub const WHY: &str = "decision of 2026-10-04";

/// Through what an adoption row came.
pub const VIA: &str = "adoption";

/// One pack the ladder adopts.
pub struct Adopted {
    /// The version adopted live.
    pub pack: &'static str,
    /// The adoption row's reason.
    pub why: &'static str,
}

/// The packs live before the ladder, the owner's decisions of 2026-10-04, and
/// the route versions that went live at once in place of the one before: each
/// the owner's word, its rollback rules guarding it. The earlier route versions
/// (`route.v1` to `route.v8`) were adopted the same way; their rows are in the
/// store, and the build no longer embeds them (`route.v5` to `route.v8` were
/// retired in issue 44, `route.v10` and `route.v11` in issue 46, `route.v12` by route.v13,
/// `route.v13` by route.v14, `route.v14` by route.v15, `route.v15` by route.v16, `route.v16` by route.v17, `route.v17` by route.v19, `route.v19` by route.v20, `route.v20` by route.v21, `route.v21` by route.v22, `route.v22` by route.v23, `route.v23` by route.v24). A stored adoption of a retired version is checked by its own
/// file's rules (`rules::rules_of`).
pub const ADOPTED: &[Adopted] = &[
    Adopted {
        pack: "route.v24",
        why: WHY_ROUTE_V24,
    },
    Adopted {
        pack: "rerank.v1",
        why: WHY,
    },
    Adopted {
        pack: "security.v6",
        why: WHY_SECURITY_V6,
    },
    Adopted {
        pack: "directive.v3",
        why: WHY_DIRECTIVE_V3,
    },
];

/// `route.v14`'s adoption row's reason: the owner's decision of 2026-12-02
/// 15:43, and the standing rule that a new compiled version of a judgment
/// pack goes live on landing (`docs/development.md`, "Self-improvement").
/// (`route.v13`'s stored row keeps its own reason.) Its own stored row keeps this one.
pub const WHY_ROUTE_V14: &str = "decision of 2026-12-02 15:43: an unsure answer leans up to Sonnet, and the hardest work goes to Fable before Opus at its utmost effort; a new compiled version goes live on landing (docs/development.md)";

/// `route.v15`'s adoption row's reason (issue 101, part 2): the owner's word of
/// 2026-12-11 10:29 to 10:34 that the judges see the current conversation
/// weighted higher, the inbound state following the context system (HERE and
/// EVERYWHERE), folded into issue 101's branch; and the standing rule that a
/// new compiled version goes live on landing. route.v14's stored row keeps its
/// own reason.
pub const WHY_ROUTE_V15: &str = "decision of 2026-12-11 10:29 (issue 101): the judges read this conversation first (HERE) and other places as background (EVERYWHERE), as the context system does; a new compiled version goes live on landing (docs/development.md)";
/// `route.v16`'s adoption row's reason (issue 115): the owner's word of 2026-12-12 21:57 that the route judgment
/// knows what is in focus given the last thing said and judges that work, and that it goes live on landing only if
/// it passes the selection rule written before measuring, which it did (`docs/design/judge-focus.md`, section 8).
/// route.v15's stored row keeps its own reason, and route.v16's stored row keeps this one.
pub const WHY_ROUTE_V16: &str = "decision of 2026-12-12 21:57 (issue 115): the route judges the work in focus, read from the focus judgment's marks; live on landing because it passed the selection rule written before measuring (docs/design/judge-focus.md)";
/// `route.v17`'s adoption row's reason (issue 119): the owner's word of 2026-12-13 (12:53, and his yes at 13:27 to
/// removing both rules) that no behaviour differs by a model's country of origin; and the standing rule that a new
/// compiled version goes live on landing. route.v16's stored row keeps its own reason.
pub const WHY_ROUTE_V17: &str = "decision of 2026-12-13 13:27 (issue 119): a model's country of origin plays no part in routing, so checkpoints and stalled tasks route by the same rules for every model; a new compiled version goes live on landing (docs/development.md)";
/// `route.v19`'s adoption row's reason (issue 120): the owner's call of 2026-12-13 18:47 to put it live AGAINST the
/// selection rule written and hashed before it was measured. It missed line 1 of that rule by one case (run b: 73 of
/// the 79 labelled cases against route.v17's 74 in the same run; route.v17's own two runs were 72 and 74), and lines
/// 2 to 4 held, both of the owner's labelled sets included. Unlike route.v16 and route.v17 it did not pass its rule:
/// the reason says so. route.v17's stored row keeps its own reason.
pub const WHY_ROUTE_V19: &str = "decision of 2026-12-13 18:47 (issue 120): live on the owner's call against the rule written before measuring, which it missed on line 1 by one case (73 of 79 against route.v17's 74 in the same run; lines 2 to 4 held); a stall steps to the daemon's next_model_up, and a design follow-up that asks for a judgement goes to Opus";
/// `route.v20`'s adoption row's reason (issue 131): the owner's call of 2026-12-16 13:50 to include Cerebras and let
/// Jev pick it for quick responses, benchmarked later under issue 11. route.v19 with one option added; it was not
/// measured before landing, and the reason says so. route.v19's stored row keeps its own reason.
pub const WHY_ROUTE_V20: &str = "decision of 2026-12-16 13:50 (issue 131): Cerebras's gpt-oss-120b is offered for quick replies only, never for tool work, code changes, pictures or judgement, and route.v19's words are otherwise kept; unmeasured before landing (its comparison is issue 11's); a new compiled version goes live on landing (docs/development.md)";
/// `route.v21`'s adoption row's reason (issue 131, part 2): the owner's design of 2026-12-16 16:20, Jev classifying
/// whether a quick reply needs tools and how much history it leans on. route.v20 with two questions added; it was
/// not measured before landing, and the reason says so. route.v20's stored row keeps its own reason.
pub const WHY_ROUTE_V21: &str = "decision of 2026-12-16 16:20 (issue 131): Jev answers whether the reply needs a tool and how much history it leans on, beside the model, and a quick reply that needs neither is compiled small and without tools; route.v20's words are otherwise kept; unmeasured before landing (its comparison is issue 11's); a new compiled version goes live on landing (docs/development.md)";
/// `route.v22`'s adoption row's reason (issue 131, part 3): the owner's word of 2026-12-16 22:27, trivial messages
/// such as "hi" were going to Haiku and Cerebras should take them. route.v21 with the trivial and quick turns given to
/// `gpt_oss` alone; it was not measured before landing, and the reason says so. route.v21's stored row keeps its own
/// reason.
pub const WHY_ROUTE_V22: &str = "decision of 2026-12-16 22:27 (issue 131): the trivial and quick turns (a greeting, a thank-you, a remark that asks for nothing, a one-line answer, needing no tool and little or no history) are gpt_oss's, not Haiku's, sent as a one-turn detour; route.v21's words are otherwise kept; unmeasured before landing (its comparison is issue 11's); a new compiled version goes live on landing (docs/development.md)";
/// `route.v23`'s adoption row's reason (issue 132, line 3): the owner's word of 2026-12-17 15:26, a minimal tool list
/// for the fast model. route.v22 with a third answer to `tools`, `reads`; it was not measured before landing, and the
/// reason says so. route.v22's stored row keeps its own reason.
pub const WHY_ROUTE_V23: &str = "decision of 2026-12-17 15:26 (issue 132): Jev's tools answer may say the reply only reads, and such a reply is offered fs.read, fs.list and fs.grep alone; route.v22's words are otherwise kept; unmeasured before landing (its comparison is issue 11's); a new compiled version goes live on landing (docs/development.md)";
/// `route.v24`'s adoption row's reason (issue 149): the owner's word of 2026-12-21 20:30, the frontier models in the
/// selection rules, and of 20:44, that Astra is usually not chosen. route.v23 with `sonnet` and `opus` on the 5.6
/// models and an `astra` option. It was measured before landing on the cases files (the numbers are in the pack's
/// header). route.v23's stored row keeps its own reason.
pub const WHY_ROUTE_V24: &str = "decision of 2026-12-21 20:30 (issue 149): the selection rules name the frontier models, sonnet and opus on Sonnet 5.6 and Opus 5.6, and an astra option on GPT-6.3 Astra, usually not chosen (20:44); route.v23's words are otherwise kept; measured before landing on the route and mark cases, five runs of each pack: 57 to 59 of 79 right against 59 to 60, the musts the same, astra never picked; a new compiled version goes live on landing (docs/development.md)";
/// `security.v6`'s adoption row's reason (issue 105): the owner's word of
/// 2026-12-12 08:46, after labelling every `concealed` notice of the 30 days
/// before wrong, that the prompt needs tuning and the confidence and risk need
/// their threshold raised, so the security pack's move up cites his word as
/// design §2.7 asks of a security pack; and the standing rule that a new
/// compiled version goes live on landing (`docs/development.md`,
/// "Self-improvement"). v5's stored adoption keeps its own reason, the decision
/// of 2026-12-06 00:29 (issue 77), as v4's keeps 2026-12-05 (issue 72) and
/// v3's 2026-10-04.
pub const WHY_SECURITY_V6: &str = "decision of 2026-12-12 08:46 (issue 105): concealed reworded and told only at a higher bar, and only with risky at its confirm line, after every concealed notice of the 30 days before was labelled wrong; a new compiled version goes live on landing (docs/development.md)";

/// `directive.v3`'s adoption row's reason (issue 101): the owner's decision of
/// 2026-12-11 that a question is never a standing record and that a record is
/// kept only at 0.75 and up, asked below; and the standing rule that a new
/// compiled version goes live on landing. The row also starts its rollback
/// count: the events a rule counts are those after a version's latest row,
/// and a pack's events are kept per pack id and day, so without a row of its
/// own v3 would count v2's "wrong capture" labels of its landing day and be
/// born rolled back (v2's own rule fired on 2026-12-11).
pub const WHY_DIRECTIVE_V3: &str = "decision of 2026-12-11 (issue 101): a question is never a standing record, and a record is kept only at 0.75 and up, asked below; a new compiled version goes live on landing (docs/development.md)";

/// The rules this table gives a pack id (every version of it). Most are the
/// adoption's, from the owner's decisions of 2026-10-04; `recall_cross` has
/// no adoption row (it went live with the ladder, not before it), and the
/// table is read for every pack, adopted or not (`rules::rules_of`), so its
/// rule stands beside them here:
/// - `route`: the owner pins another profile on 3 routed turns in a local
///   day (a pack that declares its own count, route.v10's 5, keeps it);
/// - `rerank`: its own breaker opens twice in a local day;
/// - `recall_cross`: the same (theseus-tbqpy). The cross judge is the other
///   canary at the `recall` point, on its own breaker under the same
///   `BreakerConfig::default()` as rerank's, so an open means the same
///   thing of either: the pack is failing or timing out often enough to
///   have tripped. Two in a local day is a pack that is not merely unlucky,
///   and the brake is a day's, so the count carries the same cost. Nothing
///   about the cross judge argues for a looser or a tighter number than its
///   neighbour's, so it takes its neighbour's.
/// - `security`: the notices' own rule (design §2.7): more than 30 notices,
///   or 3 judgments labeled `noise`, in a day.
pub fn rules(id: &str) -> Vec<RollbackRule> {
    match id {
        "route" => vec![RollbackRule::PinsPerDay { count: 3 }],
        "rerank" | "recall_cross" => vec![RollbackRule::OpensPerDay { count: 2 }],
        "security" => vec![
            RollbackRule::NoticesPerDay { max: 30 },
            RollbackRule::LabelsPerDay {
                label: "noise".into(),
                count: 3,
            },
        ],
        _ => vec![],
    }
}

/// The adoptions this build can make and the store lacks.
fn wanted<'a>(ladder: &'a Ladder, l: &'a Loaded) -> impl Iterator<Item = &'static Adopted> + 'a {
    ADOPTED.iter().filter(move |a| {
        theseus_judge::pack::by_name(a.pack).is_some()
            && ladder.wired(a.pack) == PackMode::Live
            && !l
                .rows
                .get(a.pack)
                .is_some_and(|rows| rows.iter().any(|r| r.via == VIA))
    })
}

/// Whether an adoption is missing (the warm read's question, before it
/// waits for a moment between turns to write them).
pub(crate) fn missing(ladder: &Ladder, l: &Loaded) -> bool {
    wanted(ladder, l).next().is_some()
}

/// Write each adoption this build can make and the store lacks, in one
/// frame: a turn that begins as they are written waits for one append.
pub(crate) fn adopt_missing(ladder: &Ladder, l: &mut Loaded) {
    let wanted: Vec<&Adopted> = wanted(ladder, l).collect();
    let rows: Vec<PackModeRow> = wanted
        .iter()
        .map(|a| PackModeRow {
            pack: a.pack.into(),
            mode: Rung::Live.as_str().into(),
            from: ladder.standing_in(l, a.pack).rung.as_str().into(),
            who: "owner".into(),
            by: "owner".into(),
            via: VIA.into(),
            why: a.why.into(),
            ..PackModeRow::default()
        })
        .collect();
    if rows.is_empty() {
        return;
    }
    if let Err(e) = ladder.write_all_in(l, rows) {
        tracing::warn!(error = %format!("{e:#}"), "judge: the adoptions were not written");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every adopted rule can hold as the loader checks a pack file's, and
    /// every adopted pack is guarded by rollback rules: this table's, or its
    /// own file's (`directive.v3`'s "wrong capture" count, issue 101).
    #[test]
    fn the_adopted_rules_pass_the_loaders_checks() {
        for a in ADOPTED {
            let id = super::super::id_of(a.pack);
            let rules = rules(id);
            let own = theseus_judge::pack::by_name(a.pack).map_or(0, |p| p.rollback.len());
            assert!(!rules.is_empty() || own > 0, "{id}");
            for r in rules {
                r.check().unwrap();
            }
        }
        assert!(rules("loop").is_empty());
        assert!(rules("directive").is_empty(), "its file's rule only");
    }

    /// The cross-recall pack's breaker has a day's brake of its own
    /// (theseus-tbqpy): the same rule and the same count as `rerank`'s, and
    /// `rules_of` carries it to a version whose file declares none, so an
    /// open of `recall_cross` is counted on the ladder.
    #[test]
    fn the_cross_recall_packs_breaker_opening_counts_on_the_ladder() {
        let table = rules("recall_cross");
        assert_eq!(table, vec![RollbackRule::OpensPerDay { count: 2 }]);
        for r in &table {
            r.check().unwrap();
        }
        assert_eq!(
            table,
            rules("rerank"),
            "the same shape and count as the neighbouring rerank family"
        );
        let merged = super::super::rules::rules_of("recall_cross.v1");
        assert_eq!(
            merged
                .iter()
                .filter(|r| **r == RollbackRule::OpensPerDay { count: 2 })
                .count(),
            1,
            "{merged:?}"
        );
    }
}

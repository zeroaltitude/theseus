//! Why a turn ran on its model, in one short phrase (issue 131, build 259; the owner, 2026-12-17: after a one-turn
//! pin, two quick replies that Jev sent to gpt_oss looked as though the pin had stuck, because nothing on the turn
//! said why it ran where it did). The phrase is made once, here, from what routing decided (the `route.decided`
//! row's reason, the switch, the detour, the hold, Jev's pick, a checkpoint's trigger), and it rides beside the model
//! wherever a surface prints the model: the row's `why` (which the cockpit's turn header and `theseus why` read) and
//! the turn's result (`TurnRoute::why`: Discord's footer and `theseus ask`'s status line).
//!
//! It names profiles and Jev's options, which are the config's words, and nothing of the message: a surface in a
//! shared place may show it.

/// What the phrase is made from: one turn's placement.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Placed<'a> {
    /// The row's `reason`, as the row says it (`cold` where the cold cache changed the decision).
    pub reason: &'a str,
    /// The turn moved to another profile.
    pub switch: bool,
    /// The move is a one-turn detour: the session stays where it was.
    pub detour: bool,
    /// The reply was compiled quick (no tools, little or no history).
    pub quick: bool,
    /// A cache hold set a hold: the switch waits one agreeing turn.
    pub held: bool,
    /// Jev's `model` answer, when one was read.
    pub pick: Option<&'a str>,
    /// The profile the turn runs on.
    pub profile: &'a str,
    /// The row's `source`: `correction`, `task brief`, or a checkpoint's.
    pub source: Option<&'a str>,
    /// A checkpoint's trigger: `failing`, `quiet`, `phase` or `report`.
    pub trigger: Option<&'a str>,
}

/// The session's own model, as the phrase names it.
const OWN: &str = "your session's model";

/// The phrase: "pinned by you", "Jev: quick reply", "held one turn to keep the cache", "your session's model",
/// "moved to opus at a routine look", and so on. Never empty.
pub(crate) fn words(p: &Placed<'_>) -> String {
    let to = p.profile;
    if let Some(trigger) = p.trigger {
        return checkpoint(p, trigger);
    }
    match p.source {
        Some("correction") => return "placed by your correction".into(),
        Some("task brief") if p.reason == "verdict" => return format!("Jev: {to} for this task"),
        _ => {}
    }
    match p.reason {
        "pinned" => "pinned by you".into(),
        "verdict" if p.detour && p.quick => "Jev: quick reply".into(),
        "verdict" if p.detour => format!("Jev: one turn on {to}"),
        "verdict" if p.switch => format!("Jev: moved to {to}"),
        "verdict" => match p.pick {
            Some(pick) if pick != crate::routing::model::PARENT => format!("Jev: stays on {to}"),
            _ => OWN.into(),
        },
        "cache_hold" if p.held => "held one turn to keep the cache".into(),
        "cache_hold" => "kept on the warm cache".into(),
        "cold" if p.switch => format!("cache cold: routed fresh to {to}"),
        "cold" => "cache cold: routed fresh".into(),
        "unsure" if p.switch => format!("Jev unsure: {}", on(p)),
        "unsure" => format!("Jev unsure: {OWN}"),
        "fallback" => match p.pick {
            Some(pick) => format!("{pick} could not run it: {OWN}"),
            None => format!("fell back to {OWN}"),
        },
        "late" => format!("Jev was late: {}", on(p)),
        "unreachable" => format!("Jev unreachable: {}", on(p)),
        "no_verdict" => format!("no word from Jev: {}", on(p)),
        other => other.replace('_', " "),
    }
}

/// Where a turn runs that Jev named no model for: the session's own, or the floor (`routing::model::floor`).
fn on(p: &Placed<'_>) -> String {
    match (p.switch, p.detour) {
        (true, true) => format!("this turn on {}", p.profile),
        (true, false) => format!("on {}", p.profile),
        _ => OWN.into(),
    }
}

/// A running turn's or task's checkpoint (`routing::checkpoint`): what moved it, or that it stayed.
fn checkpoint(p: &Placed<'_>, trigger: &str) -> String {
    let to = p.profile;
    if p.reason == "budget" {
        return "checkpoint skipped: its budget".into();
    }
    if !p.switch {
        return format!("stays on {to} at a checkpoint");
    }
    match trigger {
        "failing" => format!("moved to {to} after failed tool calls"),
        "quiet" => format!("moved to {to} at a routine look"),
        "phase" => format!("moved to {to} at a new step"),
        "report" => format!("moved to {to} for the report"),
        _ => format!("moved to {to} at a checkpoint"),
    }
}

/// The phrase of a one-turn detour that went back to the session's model (`quick_back`): `gone` is the profile it
/// left, `decision` the loop's cut (`quick_rate_limited` or `quick_refused`). It replaces the turn's phrase, so no
/// surface says the turn ran on a model that did not answer it.
pub(crate) fn back(gone: &str, decision: &str) -> String {
    match decision {
        super::quick::QUICK_RATE_LIMITED => format!("{gone} was busy (rate limit): {OWN}"),
        super::quick::QUICK_REFUSED => format!("too big for {gone}: {OWN}"),
        _ => format!("{gone} could not run it: {OWN}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A detour sent back names the model it left and why, and ends on the session's model.
    #[test]
    fn a_detour_sent_back_says_where_it_ended() {
        use super::super::quick::{QUICK_RATE_LIMITED, QUICK_REFUSED};
        assert_eq!(
            back("gpt_oss", QUICK_RATE_LIMITED),
            "gpt_oss was busy (rate limit): your session's model"
        );
        assert_eq!(
            back("gpt_oss", QUICK_REFUSED),
            "too big for gpt_oss: your session's model"
        );
        assert_eq!(
            back("gpt_oss", "other"),
            "gpt_oss could not run it: your session's model"
        );
    }

    fn on(reason: &str) -> Placed<'_> {
        Placed {
            reason,
            profile: "sonnet",
            ..Placed::default()
        }
    }

    #[test]
    fn each_placement_has_its_own_short_phrase() {
        let gpt = |p: Placed<'static>| Placed {
            profile: "gpt_oss",
            pick: Some("gpt_oss"),
            ..p
        };
        let cases: Vec<(Placed<'_>, &str)> = vec![
            (on("pinned"), "pinned by you"),
            (
                gpt(Placed {
                    switch: true,
                    detour: true,
                    quick: true,
                    ..on("verdict")
                }),
                "Jev: quick reply",
            ),
            (
                gpt(Placed {
                    switch: true,
                    detour: true,
                    ..on("verdict")
                }),
                "Jev: one turn on gpt_oss",
            ),
            (
                Placed {
                    switch: true,
                    profile: "opus",
                    pick: Some("opus"),
                    ..on("verdict")
                },
                "Jev: moved to opus",
            ),
            (
                Placed {
                    pick: Some("sonnet"),
                    ..on("verdict")
                },
                "Jev: stays on sonnet",
            ),
            (
                Placed {
                    pick: Some("parent"),
                    ..on("verdict")
                },
                "your session's model",
            ),
            (
                Placed {
                    held: true,
                    pick: Some("haiku"),
                    ..on("cache_hold")
                },
                "held one turn to keep the cache",
            ),
            (on("cache_hold"), "kept on the warm cache"),
            (
                Placed {
                    switch: true,
                    ..on("cold")
                },
                "cache cold: routed fresh to sonnet",
            ),
            (
                Placed {
                    switch: true,
                    ..on("unsure")
                },
                "Jev unsure: on sonnet",
            ),
            (on("unsure"), "Jev unsure: your session's model"),
        ];
        for (p, want) in cases {
            assert_eq!(words(&p), want, "{p:?}");
        }
    }

    /// A fallback, a late or absent Jev, a correction, a task's brief and a checkpoint each have their own phrase.
    #[test]
    fn each_fallback_source_and_checkpoint_has_its_own_phrase() {
        let cases: Vec<(Placed<'_>, &str)> = vec![
            (
                Placed {
                    pick: Some("gpt_oss"),
                    ..on("fallback")
                },
                "gpt_oss could not run it: your session's model",
            ),
            (on("late"), "Jev was late: your session's model"),
            (on("unreachable"), "Jev unreachable: your session's model"),
            (on("no_verdict"), "no word from Jev: your session's model"),
            (
                Placed {
                    source: Some("correction"),
                    ..on("correction")
                },
                "placed by your correction",
            ),
            (
                Placed {
                    source: Some("task brief"),
                    ..on("verdict")
                },
                "Jev: sonnet for this task",
            ),
            (
                Placed {
                    switch: true,
                    profile: "opus",
                    trigger: Some("quiet"),
                    ..on("verdict")
                },
                "moved to opus at a routine look",
            ),
            (
                Placed {
                    switch: true,
                    profile: "opus",
                    trigger: Some("failing"),
                    ..on("verdict")
                },
                "moved to opus after failed tool calls",
            ),
            (
                Placed {
                    trigger: Some("phase"),
                    ..on("verdict")
                },
                "stays on sonnet at a checkpoint",
            ),
            (
                Placed {
                    trigger: Some("report"),
                    ..on("budget")
                },
                "checkpoint skipped: its budget",
            ),
            (on("data_gate"), "data gate"),
        ];
        for (p, want) in cases {
            assert_eq!(words(&p), want, "{p:?}");
        }
    }
}

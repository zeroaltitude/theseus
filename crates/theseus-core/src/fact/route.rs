//! Routing's fact (M5 25e; `crate::routing`): where a person's message's
//! turn ran, and why. Its row rides in the turn's next frame; its mark sits
//! in the turn's trace, under the first loop.

use serde_json::{json, Value};
use theseus_protocol::LedgerKind;
use theseus_protocol::NarrativePart::Model;

use super::{Fact, Say};
use crate::trace::Trace;

/// `route.decided`: the mode `route.v1` answered (if a verdict was read),
/// the profile the turn runs on and the one it came from, the wait after
/// the first compile, and the reason; whether the verdict missed the wait
/// (`late`: the turn ran on the session's last verdict or its base), and
/// when `route.v1`'s request came back, in ms after the turn's start, if it
/// had by then (theseus-ddbi). Since route.v3 (theseus-qe3v), the effort it
/// answered and its confidence, why the turn ran at its effort
/// (`effort_reason`), whether Jev's answer set it (`effort_applied`), and the
/// effort the request carries (`effort_ran`: Jev's, or the profile's own;
/// none for the model's default or a model that takes none).
pub struct RouteDecided<'a> {
    pub mode: Option<&'a str>,
    pub confidence: Option<f64>,
    pub judgment: Option<&'a str>,
    pub from: &'a str,
    pub profile: &'a str,
    pub reason: &'a str,
    pub switch: bool,
    /// The switch is a one-turn detour (issue 131): the turn runs on `profile` and the session stays on `from`.
    /// Written only when true, so every other row is byte for byte what it was.
    pub detour: bool,
    /// Why the turn ran on its model, in one short phrase (build 259, `turn::route_step::why`): the cockpit's turn
    /// header and `theseus why` print it beside the model. Absent from rows written before it.
    pub why: Option<String>,
    pub est_tokens: u64,
    pub wait_ms: u64,
    pub late: bool,
    pub answered_ms: Option<u64>,
    /// `correction`: the owner's correction, or the layer's entry close to
    /// this message, placed the turn ahead of the verdict (theseus-q31l).
    pub source: Option<&'a str>,
    /// The owner's label (or correction) it followed.
    pub follows: Option<&'a str>,
    pub effort: Option<&'a str>,
    pub effort_confidence: Option<f64>,
    pub effort_reason: Option<&'a str>,
    pub effort_applied: bool,
    pub effort_ran: Option<&'a str>,
    /// The effort the request carried when `sticky` held it at the previous
    /// request's (`effort_reason`): `effort_ran` then is Jev's level.
    pub effort_sent: Option<&'a str>,
    /// A running task's checkpoint (theseus-ypnxt.9): the row's `source` is
    /// `task checkpoint`, and this says why it was asked, where, and what a
    /// switch cost.
    pub checkpoint: Option<Checkpointed<'a>>,
    /// What the turn injects (theseus-d9je7): its tier and the sizes it gave;
    /// absent on a checkpoint's row.
    pub injection: Option<Value>,
    /// Where the profile runs, and its origin (theseus-a1wvq.11).
    pub ran: Ran<'a>,
    /// What route.v10 adds (theseus-h66v4): absent while another pack acts, so
    /// the row is byte for byte what it was.
    pub open: Option<RouteOpen>,
    /// Every option's probability in the route pack's `model` answer, in the question's order (issue 101,
    /// part 2): numbers and option ids only, on every row whose judgment answered `model`, in every place,
    /// shared rooms too, so "why this model?" is answered from the ledger. Absent when no `model` was
    /// answered (a pin, a steer, no verdict), so such a row is byte for byte what it was.
    pub model_probabilities: Option<Vec<(String, f64)>>,
}

/// route.v10's part of a `route.decided` row: the acting pack, what Jev picked
/// and how sure, the block it picked (the pack's own words), and the words
/// that qualify the reason (`-P fable`, `deepseek: no key`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RouteOpen {
    pub pack: String,
    pub pick: Option<String>,
    pub pick_confidence: Option<f64>,
    pub block: Option<String>,
    pub detail: Option<String>,
}

/// The provider, model and origin of the profile the row's turn runs on: a
/// profile that does not resolve has no provider or model and origin `unknown`.
pub struct Ran<'a> {
    pub provider: Option<&'a str>,
    pub model: Option<&'a str>,
    pub origin: &'a str,
}

/// What a task checkpoint's `route.decided` row adds to the turn's own.
pub struct Checkpointed<'a> {
    /// `failing`, `quiet`, `phase` or `report`.
    pub trigger: &'a str,
    /// The loop the verdict was applied at the boundary of.
    pub loop_index: u32,
    /// On a switch: the compile's estimate less the warm prefix on the new
    /// model, and what writing those tokens cold costs at its catalog prices.
    pub cold: Option<(u64, f64)>,
    /// What the checkpoint's judgment settled at, in dollars: charged to the task.
    pub cost_usd: f64,
}

impl Fact for RouteDecided<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::RouteDecided);

    fn row(&self) -> Value {
        let mut row = json!({
            "mode": self.mode, "confidence": self.confidence, "judgment": self.judgment,
            "from": self.from, "profile": self.profile, "reason": self.reason,
            "switch": self.switch, "est_tokens": self.est_tokens,
            "wait_ms": self.wait_ms, "late": self.late, "answered_ms": self.answered_ms,
            "effort": self.effort, "effort_confidence": self.effort_confidence,
            "effort_reason": self.effort_reason, "effort_applied": self.effort_applied,
            "effort_ran": self.effort_ran,
        });
        row["provider"] = json!(self.ran.provider);
        row["model"] = json!(self.ran.model);
        row["origin"] = json!(self.ran.origin);
        if let Some(s) = self.effort_sent {
            row["effort_sent"] = json!(s);
        }
        if self.detour {
            row["detour"] = json!(true);
        }
        if let Some(w) = &self.why {
            row["why"] = json!(w);
        }
        if let Some(o) = &self.open {
            row["pack"] = json!(o.pack);
            for (k, v) in [
                ("pick", o.pick.as_ref().map(|s| json!(s))),
                ("pick_confidence", o.pick_confidence.map(|c| json!(c))),
                ("block", o.block.as_ref().map(|s| json!(s))),
                ("detail", o.detail.as_ref().map(|s| json!(s))),
            ] {
                if let Some(v) = v {
                    row[k] = v;
                }
            }
        }
        if let Some(p) = &self.model_probabilities {
            row["model_probabilities"] = json!(p
                .iter()
                .map(|(option, p)| json!([option, p]))
                .collect::<Vec<_>>());
        }
        if let Some(i) = &self.injection {
            row["injection"] = i.clone();
        }
        if let Some(s) = self.source {
            row["source"] = json!(s);
            if self.follows.is_some() {
                row["follows"] = json!(self.follows);
            }
        }
        if let Some(c) = &self.checkpoint {
            row["trigger"] = json!(c.trigger);
            row["loop"] = json!(c.loop_index);
            row["cost_usd"] = json!(c.cost_usd);
            if let Some((tokens, usd)) = c.cold {
                row["cold_tokens"] = json!(tokens);
                row["cache_usd"] = json!(usd);
            }
        }
        row
    }

    fn span(&self, trace: &mut Trace) {
        trace.mark("route", "mark", self.row());
    }

    fn narrate(&self, say: &mut Say<'_>) {
        let mode = match self.source {
            Some(s) => match self.follows {
                Some(f) => format!(" ({s}, following {f})"),
                None => format!(" ({s})"),
            },
            None => self.mode.map_or(String::new(), |m| format!(" ({m})")),
        };
        let effort = match (self.effort_applied, self.effort_ran, self.effort_sent) {
            (true, Some(e), Some(s)) => format!(" Jev asked for effort {e}; it stays at {s}."),
            (true, Some(e), None) => format!(" Jev set its effort to {e}."),
            _ => String::new(),
        };
        let line = match self.switch {
            true if self.checkpoint.is_some() => {
                let c = self.checkpoint.as_ref().expect("checked");
                let (source, what) = match self.source {
                    Some(s) if s.starts_with("turn checkpoint") => {
                        ("turn checkpoint", "conversation")
                    }
                    _ => ("task checkpoint", "task"),
                };
                format!(
                    "Routing ({source}: {}): the {what} moves from {} to {}.",
                    c.trigger, self.from, self.profile
                )
            }
            // A one-turn detour moves this turn alone (issue 131): the session stays where it was.
            true if self.detour => format!(
                "Routing{mode}: this turn runs on {}; the session stays on {}.",
                self.profile, self.from
            ),
            true => format!(
                "Routing{mode}: the session moves from {} to {}.",
                self.from, self.profile
            ),
            false => format!(
                "Routing{mode}: the turn stays on {} ({}).",
                self.profile, self.reason
            ),
        };
        say.line(Model, format!("{line}{effort}"));
    }
}

/// `route.corrected` (theseus-q31l): the owner's correction of a turn's
/// routing, keyed `rcx_<id>` and scoped `route.corrections`, in one frame
/// with the owner's label on the turn's route judgment, when it wrote one.
/// Its provenance is the reaction or press, by id. (Rows from before the
/// owner's words stopped counting also carry `words` and `rerun`, which are no
/// longer written.)
pub struct RouteCorrected<'a> {
    pub id: &'a str,
    /// The corrected turn, and its route judgment, when it had one.
    pub turn: &'a str,
    pub judgment: Option<&'a str>,
    /// The route pack version that judged it.
    pub pack: &'a str,
    pub session: &'a str,
    /// The verdict's mode, and where the turn ran.
    pub mode: Option<&'a str>,
    pub ran: &'a str,
    /// What the owner said (`fable`, `mode deep_coding`, `stronger`).
    pub to: &'a str,
    /// Where the session runs from its next turn, if it moves.
    pub profile: Option<&'a str>,
    /// Where the session's next turn runs: the steer, when there is one.
    pub steer: Value,
    /// The owner's label, when the mode was wrong.
    pub label: Option<&'a str>,
    pub who: &'a str,
    /// `reaction`, `button`, `cockpit`, `cli`.
    pub via: &'a str,
    /// The reaction or the press, by id.
    pub provenance: &'a str,
    pub at_ms: u64,
}

impl Fact for RouteCorrected<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::RouteCorrected);

    fn row(&self) -> Value {
        json!({
            "id": self.id, "turn": self.turn, "judgment": self.judgment, "pack": self.pack,
            "session": self.session, "mode": self.mode, "ran": self.ran, "to": self.to,
            "profile": self.profile, "steer": self.steer, "label": self.label,
            "who": self.who, "via": self.via,
            "provenance": self.provenance, "at_ms": self.at_ms,
        })
    }

    fn narrate(&self, say: &mut Say<'_>) {
        let moved = match self.profile {
            Some(p) => format!("; the session runs on {p} from its next turn"),
            None => "; there is nowhere to move it".into(),
        };
        let label = match (self.label, self.mode) {
            (Some(l), Some(m)) => format!(
                ", labeling {} {} not {m} ({l})",
                self.pack,
                self.judgment.unwrap_or("?")
            ),
            _ => String::new(),
        };
        say.line(
            Model,
            format!(
                "{} corrected turn {}'s routing (it ran on {}): {}{label}{moved} (by {} {}).",
                self.who, self.turn, self.ran, self.to, self.via, self.provenance
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::narrative::Narrator;

    /// The line a checkpoint's switch narrates, from a source of `source`.
    fn moved(source: &str) -> String {
        said(&RouteDecided {
            source: Some(source),
            checkpoint: Some(Checkpointed {
                trigger: "failing",
                loop_index: 3,
                cold: None,
                cost_usd: 0.0,
            }),
            ..decided("switch")
        })
    }

    /// A row moving the turn from sonnet to fable, for `reason`.
    fn decided(reason: &str) -> RouteDecided<'_> {
        RouteDecided {
            mode: None,
            confidence: None,
            judgment: None,
            from: "sonnet",
            profile: "fable",
            reason,
            switch: true,
            detour: false,
            why: None,
            est_tokens: 0,
            wait_ms: 0,
            late: false,
            answered_ms: None,
            source: None,
            follows: None,
            effort: None,
            effort_confidence: None,
            effort_reason: None,
            effort_applied: false,
            effort_ran: None,
            effort_sent: None,
            checkpoint: None,
            injection: None,
            ran: Ran {
                provider: None,
                model: None,
                origin: "unknown",
            },
            open: None,
            model_probabilities: None,
        }
    }

    /// The one line `d` narrates.
    fn said(d: &RouteDecided<'_>) -> String {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::store::Store::open(&dir.path().join("store")).unwrap();
        let narrator = Narrator::new(true);
        let rec = super::super::Rec {
            narrator: &narrator,
            session: Some("ses_a"),
            turn: None,
            to: super::super::To::Nobody,
            store: &store,
        };
        rec.announce(d);
        let lines = narrator.tail();
        assert_eq!(lines.len(), 1);
        lines[0].text.clone()
    }

    fn row_with(probabilities: Option<Vec<(String, f64)>>) -> Value {
        RouteDecided {
            mode: Some("opus"),
            confidence: Some(0.57),
            judgment: Some("jdg_a"),
            from: "sonnet",
            profile: "opus",
            reason: "verdict",
            switch: true,
            detour: false,
            why: None,
            est_tokens: 0,
            wait_ms: 0,
            late: false,
            answered_ms: None,
            source: None,
            follows: None,
            effort: None,
            effort_confidence: None,
            effort_reason: None,
            effort_applied: false,
            effort_ran: None,
            effort_sent: None,
            checkpoint: None,
            injection: None,
            ran: Ran {
                provider: None,
                model: None,
                origin: "unknown",
            },
            open: None,
            model_probabilities: probabilities,
        }
        .row()
    }

    /// Issue 101, part 2: the row keeps every option's probability of the `model` answer, in the
    /// question's order, numbers and option ids only; a row with none is byte for byte what it was.
    #[test]
    fn the_row_keeps_the_whole_probability_vector_in_the_questions_order() {
        let odds = vec![
            ("haiku".to_string(), 0.01),
            ("sonnet".to_string(), 0.31),
            ("opus".to_string(), 0.66),
            ("fable".to_string(), 0.01),
            ("parent".to_string(), 0.01),
        ];
        let row = row_with(Some(odds));
        assert_eq!(
            row["model_probabilities"],
            serde_json::json!([
                ["haiku", 0.01],
                ["sonnet", 0.31],
                ["opus", 0.66],
                ["fable", 0.01],
                ["parent", 0.01]
            ])
        );
        let bare = row_with(None);
        assert!(bare.get("model_probabilities").is_none());
        let mut with = row;
        with.as_object_mut().unwrap().remove("model_probabilities");
        assert_eq!(
            serde_json::to_string(&with).unwrap(),
            serde_json::to_string(&bare).unwrap()
        );
    }

    /// A one-turn detour moves the turn alone, and its row and narration say so; the row carries the turn's phrase
    /// (build 259). A row with neither is byte for byte what it was.
    #[test]
    fn a_detour_says_the_session_stays_and_the_row_carries_its_phrase() {
        let d = RouteDecided {
            profile: "gpt_oss",
            detour: true,
            why: Some("Jev: quick reply".into()),
            ..decided("verdict")
        };
        assert_eq!(
            said(&d),
            "Routing: this turn runs on gpt_oss; the session stays on sonnet."
        );
        let row = d.row();
        assert_eq!(row["detour"], serde_json::json!(true));
        assert_eq!(row["why"], serde_json::json!("Jev: quick reply"));
        let bare = decided("verdict").row();
        assert!(bare.get("detour").is_none() && bare.get("why").is_none());
        assert_eq!(
            said(&decided("verdict")),
            "Routing: the session moves from sonnet to fable."
        );
    }

    /// A turn checkpoint moves the conversation, a task checkpoint the task (theseus-1qexl:
    /// before it, both said "the turn moves").
    #[test]
    fn a_checkpoints_move_names_what_moves() {
        assert_eq!(
            moved("turn checkpoint"),
            "Routing (turn checkpoint: failing): the conversation moves from sonnet to fable."
        );
        assert_eq!(
            moved("task checkpoint"),
            "Routing (task checkpoint: failing): the task moves from sonnet to fable."
        );
    }
}

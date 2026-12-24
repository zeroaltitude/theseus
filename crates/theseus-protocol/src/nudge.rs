//! The stop nudge (theseus-fh0u; the owner's decision D8): a turn that ended
//! with no tool calls whose last message announced work still to come
//! (`loop.v1`'s `announced_unfinished`, in its act band, live) goes on once
//! more after one line in the harness's own voice. The result says so in
//! `nudged`, and every surface shows its `line` as a quiet line above the
//! status line, never as the person's words. `session.nudge` turns it off,
//! or back on, for one session.
//!
//! The promise rule (issue 73) speaks the same way: a reply in a private place
//! that ends on a promise of undone work, with nothing set to keep it, is held
//! once (`TurnPromise.guarded`), and a promise still unbacked gets a wake the
//! harness sets (`PromiseOutcome::Wake`). Its line follows the nudge's.

use serde::{Deserialize, Serialize};

use crate::TurnSubmitResult;

/// A turn the harness nudged once.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct TurnNudge {
    /// The `loop.v1` judgment whose verdict nudged it (`judge.get`).
    pub judgment: String,
    /// The deciding question that acted (`announced_unfinished`).
    pub by: String,
    /// Jev's probability for it.
    pub p: f64,
    /// The loop whose answer stopped.
    #[serde(rename = "loop")]
    pub loop_index: u32,
    /// The model's answer after the nudge made a tool call: false when it
    /// answered in words alone, as a model that was done does.
    #[serde(default)]
    pub acted: bool,
}

impl TurnNudge {
    /// The one wording every surface shows (`cockpit/src/lib/nudge.ts`
    /// mirrors it).
    pub fn line(&self) -> String {
        let then = match self.acted {
            true => "the model went on",
            false => "the model answered without acting",
        };
        format!("Nudged once: the reply said more work would follow; {then}.")
    }
}

/// What the harness did about a promise the turn's reply ended on (issue 73):
/// the closing words promised work the turn had not done, and nothing was set
/// to do it. Absent from a turn's result when the harness did nothing about it
/// (the turn kept its word by itself, or the place is shared).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct TurnPromise {
    /// The end of the words that promised, as the reply wrote them (at most 200 characters).
    pub said: String,
    /// What found it: the judgment of the turn's stop (`judge.get`); `closing_words` before build 290.
    pub by: String,
    /// The loop whose answer promised.
    #[serde(rename = "loop")]
    pub loop_index: u32,
    /// The turn was held once and told to back the promise or say it stopped.
    #[serde(default)]
    pub guarded: bool,
    pub outcome: PromiseOutcome,
    /// For `kept`: what keeps it, as `wake 4f2a1b set` or `task 4f2a1b started`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub kept: Option<String>,
    /// For `wake`: the wake the harness set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub wake: Option<PromiseWake>,
    /// For `unbacked`: why no wake was set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub why: Option<String>,
}

/// What became of a promise the harness acted on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum PromiseOutcome {
    /// The turn set something that keeps it: a wake, a task, a watch.
    #[default]
    Kept,
    /// The harness set a wake to keep it.
    Wake,
    /// Told once, the reply said it had stopped instead.
    Stopped,
    /// Nothing keeps it, and no wake could be set (`why`).
    Unbacked,
    /// Told once, the reply said its message promised nothing (a false hit of
    /// the judge's). Recorded, never shown: no line.
    Declined,
}

/// The wake the harness set for a promise nothing kept.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PromiseWake {
    pub wake_id: String,
    pub due_at_ms: u64,
    /// Its time of day where the daemon runs, as the line says it: `16:41`.
    pub at: String,
}

impl TurnPromise {
    /// The one wording every surface shows (`cockpit/src/lib/nudge.ts`
    /// mirrors it): `Promised "I'll continue with item 2 next": a wake is set
    /// for 16:41.`
    pub fn line(&self) -> String {
        let said = &self.said;
        match self.outcome {
            PromiseOutcome::Kept => format!(
                "Promised \"{said}\": kept: {}.",
                self.kept.as_deref().unwrap_or("something is set to do it")
            ),
            PromiseOutcome::Wake => format!(
                "Promised \"{said}\": a wake is set for {}.",
                self.wake.as_ref().map_or("later", |w| w.at.as_str())
            ),
            PromiseOutcome::Stopped => {
                format!("Promised \"{said}\": asked to back it, the reply said it stopped.")
            }
            PromiseOutcome::Unbacked => format!(
                "Promised \"{said}\": nothing is set to do it ({}).",
                self.why.as_deref().unwrap_or("no wake could be set")
            ),
            PromiseOutcome::Declined => {
                format!(
                    "Promised \"{said}\": asked to back it, the reply said it promised nothing."
                )
            }
        }
    }

    /// Whether a surface shows the line: not for a decline, the reader's own
    /// false hit, which the person never needs to read.
    pub fn shown(&self) -> bool {
        self.outcome != PromiseOutcome::Declined
    }
}

impl TurnSubmitResult {
    /// The harness's own quiet lines about the turn, above its status line:
    /// a refusal's fallback (theseus-7gir.18), then a nudge, then a promise
    /// the harness acted on (issue 73), then the turn's files.
    pub fn harness_lines(&self) -> Vec<String> {
        let fell = self.fallback.as_ref().map(|f| f.line(&self.stop_reason));
        let nudged = self.nudged.as_ref().map(TurnNudge::line);
        let promised = (self.promised.as_ref())
            .filter(|p| p.shown())
            .map(TurnPromise::line);
        fell.into_iter()
            .chain(nudged)
            .chain(promised)
            .chain(self.files_line())
            .chain(self.raised.as_ref().map(crate::route::ToolsRaised::line))
            .collect()
    }
}

/// `session.nudge`: the stop nudge off (`on: false`) or back on for one
/// session. `[judge] stop_nudge` is the daemon's switch; this one only lowers
/// it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SessionNudgeParams {
    pub session_id: String,
    pub on: bool,
}

/// What `session.nudge` left: the session's own switch, and whether a turn
/// of it would be nudged by the daemon's (`[judge] stop_nudge` and the
/// judge on).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SessionNudgeResult {
    pub session_id: String,
    pub on: bool,
    pub daemon_on: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::route::TurnFallback;

    #[test]
    fn a_nudged_turn_says_so_after_its_fallback() {
        let mut r = TurnSubmitResult::default();
        assert!(r.harness_lines().is_empty());
        r.nudged = Some(TurnNudge {
            judgment: "jdg_1".into(),
            by: "announced_unfinished".into(),
            p: 0.97,
            loop_index: 0,
            acted: true,
        });
        assert_eq!(
            r.harness_lines(),
            ["Nudged once: the reply said more work would follow; the model went on."]
        );
        r.fallback = Some(TurnFallback {
            from: "claude-sonnet-5-5".into(),
            to: "claude-sonnet-5".into(),
            category: None,
            answered: true,
            ..Default::default()
        });
        r.nudged.as_mut().unwrap().acted = false;
        let lines = r.harness_lines();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].contains("declined"), "{lines:?}");
        assert!(lines[1].ends_with("the model answered without acting."));
        // theseus-xlri5: the families that raised the request close the lines.
        r.raised = Some(crate::route::ToolsRaised {
            budget: 8_000,
            ceiling: 16_000,
            tokens: 9_612,
            families: vec![
                crate::route::RaisedFamily {
                    family: "aws".into(),
                    tokens: 1_012,
                    by: "named".into(),
                },
                crate::route::RaisedFamily {
                    family: "terminals".into(),
                    tokens: 1_264,
                    by: "jev".into(),
                },
            ],
        });
        assert_eq!(
            r.harness_lines().last().unwrap(),
            "Tools raised the request to 9,612 tokens (budget 8,000, ceiling 16,000): \
             aws +1,012 (named), terminals +1,264 (Jev)."
        );
        let v = serde_json::to_value(r.nudged.unwrap()).unwrap();
        assert_eq!(v["loop"], 0);
    }

    /// A promise's line, each outcome, after the nudge's and before the turn's
    /// files (issue 73); the cockpit's `promiseLine` says the same.
    #[test]
    fn a_promise_the_harness_acted_on_says_what_became_of_it() {
        let said = "I'll continue with item 2 next";
        let mut p = TurnPromise {
            said: said.into(),
            by: "closing_words".into(),
            loop_index: 3,
            guarded: true,
            outcome: PromiseOutcome::Wake,
            wake: Some(PromiseWake {
                wake_id: "wak_1".into(),
                due_at_ms: 1,
                at: "16:41".into(),
            }),
            ..Default::default()
        };
        assert_eq!(
            p.line(),
            "Promised \"I'll continue with item 2 next\": a wake is set for 16:41."
        );
        p.outcome = PromiseOutcome::Kept;
        p.kept = Some("task 4f2a1b started".into());
        assert_eq!(
            p.line(),
            "Promised \"I'll continue with item 2 next\": kept: task 4f2a1b started."
        );
        p.outcome = PromiseOutcome::Stopped;
        assert_eq!(
            p.line(),
            "Promised \"I'll continue with item 2 next\": asked to back it, the reply said it stopped."
        );
        p.outcome = PromiseOutcome::Unbacked;
        p.why = Some("20 wakes are pending, the most it may hold".into());
        assert_eq!(
            p.line(),
            "Promised \"I'll continue with item 2 next\": nothing is set to do it (20 wakes are \
             pending, the most it may hold)."
        );
        let mut r = TurnSubmitResult {
            nudged: Some(TurnNudge::default()),
            promised: Some(p.clone()),
            ..Default::default()
        };
        let lines = r.harness_lines();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].starts_with("Nudged once"), "{lines:?}");
        assert_eq!(lines[1], p.line());
        r.nudged = None;
        assert_eq!(r.harness_lines(), [p.line()]);
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(
            (v["loop"].as_u64(), v["outcome"].as_str()),
            (Some(3), Some("unbacked"))
        );
        assert!(v.get("wake").is_some() && v.get("kept").is_some());
        let back: TurnPromise = serde_json::from_value(v).unwrap();
        assert_eq!(back, p);
    }
}

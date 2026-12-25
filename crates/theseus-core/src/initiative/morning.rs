//! The morning note (theseus-slvl.9): at most one a local day, from
//! `[initiative] morning_hour` on, only on a day something happened, and
//! only when the persona's initiative lets it (`normal` and `chatty`). The
//! driver's tick asks `post_morning_if_due` every half second, and the answer
//! is one lock and a comparison until the day's first ask after the hour; the
//! work (four ledger pages and a short model call) is a task of the runtime,
//! never the tick's. The day is claimed before the work starts; its mark in META
//! is in the post's own frame (or alone, on a day with no note), so a restart
//! writes no second note and a failed one waits for tomorrow.
//!
//! **It says the day** (issues 157 and 167; `morning_day.rs`): what is on, what
//! Theseus does about each and what it needs from him, from the records word for
//! word. No model is told of it. Where the day is all there is to say, none is
//! asked.

use std::sync::{Arc, Mutex};

use serde_json::json;
use theseus_protocol::today::TodayResult;
use theseus_protocol::{LedgerKind, Proactive};
use theseus_store::{kinds, NewRecord};

use super::lines::Line;
use super::morning_day::{fitted, Before, MorningDay};
use super::morning_google::Day;
use super::speak::{headed, Facts, Spoken};
use crate::project::told::{Word, LOOKED};
use crate::rpc::Core;
use crate::wake::local;

/// The META key of the last day a note was considered.
pub const MARK: &str = "initiative.morning";
const DAY_MS: u64 = 86_400_000;
/// How long after `morning_hour` a note may still go: a machine that slept wakes to one, an evening does not.
const HOURS: u32 = 6;

/// What the tick remembers.
#[derive(Default)]
pub struct State {
    day: Mutex<Option<String>>,
    /// The digest post's (theseus-ss36w).
    pub digest: super::digest::State,
}

impl Core {
    /// Whether it is morning still, by the hour he set.
    pub fn is_morning(&self) -> bool {
        let first = self.cfg.initiative.morning_hour;
        // The day's last hour is left for what no note could say (`tell_plan_if_due`).
        let end = (first + HOURS).min(23).max(first + 1);
        (first..end).contains(&local(theseus_protocol::now_unix_ms()).hour)
    }

    /// Whether what is late or stuck is the morning note's to say: one may still go today.
    pub(crate) fn morning_tells(&self) -> bool {
        let here = local(theseus_protocol::now_unix_ms());
        let day = format!("{:04}-{:02}-{:02}", here.year, here.month, here.day);
        let persona = self.personas().persona_for(None, None);
        let went = self.store.get_meta::<String>(MARK).ok().flatten();
        self.is_morning() && persona.initiative.lets(Proactive::Morning) && went != Some(day)
    }

    /// The tick: claim today's note when it is due. Whether the work began.
    pub fn post_morning_if_due(self: &Arc<Self>) -> bool {
        self.post_morning_at(theseus_protocol::now_unix_ms())
    }

    /// [`Core::post_morning_if_due`], asked at `now`.
    pub(crate) fn post_morning_at(self: &Arc<Self>, now: u64) -> bool {
        let here = local(now);
        let day = format!("{:04}-{:02}-{:02}", here.year, here.month, here.day);
        // The tick's answer on all but a day's first ask is this comparison.
        if self
            .initiative
            .day
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_deref()
            == Some(day.as_str())
            || here.hour < self.cfg.initiative.morning_hour
        {
            return false;
        }
        // The config is fixed for the daemon's life: a level that says no says
        // it for the day, and the tick asks nothing more.
        if !self
            .personas()
            .persona_for(None, None)
            .initiative
            .lets(Proactive::Morning)
        {
            *self
                .initiative
                .day
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = Some(day);
            return false;
        }
        {
            let mut last = self
                .initiative
                .day
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            // A restart reads its mark once.
            if last.is_none() {
                match self.store.get_meta::<String>(MARK) {
                    Ok(Some(d)) if d == day => {
                        *last = Some(day);
                        return false;
                    }
                    Ok(_) => {}
                    // Whether one went today is not known: none goes.
                    Err(_) => return false,
                }
            }
            if !self.runner.place_rule.owner_dm_bound() {
                return false;
            }
            // The one pacing rule (`pacer.rs`): an unprompted post waits for
            // the window, and the day is claimed only when it is open.
            let pace = 1000 * self.cfg.notify.unprompted_pace_secs;
            if !self.outbox.pacer.open(now, pace) {
                return false;
            }
            *last = Some(day.clone());
        }
        let core = Arc::downgrade(self);
        tokio::spawn(async move {
            if let Some(core) = core.upgrade() {
                core.morning_note(&day, now).await;
            }
        });
        true
    }

    /// What happened in the last day, as the note's facts: none, nothing to say.
    /// With `[google]`, the mail joins them (`google`), and the drafts that wait
    /// say so. `ontology` is how many writes the
    /// night's sweep and dream made, and `folded` how many self-improvement
    /// starts the caller read (once) and will list and take off.
    pub(crate) fn morning_facts(
        &self,
        now: u64,
        google: Option<&Day>,
        ontology: u64,
        folded: u64,
    ) -> Option<(String, u64)> {
        let since = now.saturating_sub(DAY_MS);
        let count = |k| {
            self.synthesis_rows(k, Some(since))
                .map(|r| r.len() as u64)
                .unwrap_or(0)
        };
        let items = [
            (count(LedgerKind::TaskEnded), "tasks ended"),
            (count(LedgerKind::WakeFired), "wakes fired"),
            (
                count(LedgerKind::PromiseUnkept),
                "follow-ups promised with nothing scheduled",
            ),
            (
                count(LedgerKind::SynthesisProposed),
                "memory notes proposed",
            ),
            (ontology, "ontology changes by the night's sweep and dream"),
            (
                folded,
                "self-improvement builds started since the last note",
            ),
        ];
        let total: u64 =
            items.iter().map(|(n, _)| n).sum::<u64>() + google.map_or(0, Day::happened);
        if total == 0 {
            return None;
        }
        let brief = items
            .iter()
            .filter(|(n, _)| *n > 0)
            .map(|(n, what)| format!("- {n} {what}"))
            .collect::<Vec<_>>()
            .join("\n");
        let mut text = match brief.is_empty() {
            true => String::new(),
            false => format!("In the last day:\n{brief}\n"),
        };
        if let Some(g) = google.filter(|g| !g.lines.is_empty()) {
            text.push_str(&format!("Waiting:\n{}\n", g.lines.join("\n")));
        }
        text.push_str(&match google.map_or(0, |g| g.drafts) {
            0 => String::new(),
            1 => "1 draft waits for the owner to send.".to_string(),
            n => format!("{n} drafts wait for the owner to send."),
        });
        Some((text, total))
    }

    async fn morning_note(self: &Arc<Self>, day: &str, now: u64) {
        let asked = std::time::Instant::now();
        let google = self.morning_google().await;
        // The ontology's writes go in verbatim after the voiced words: the
        // model never rewords an undo id (theseus-0umqz).
        let ontology = self.onto_night_lines(now);
        // The builds the self pipeline started since the last note go in the
        // same way: told here or in the night's note, whichever goes first.
        let folded = self.folded_read();
        let facts = self.morning_facts(
            now,
            google.as_ref(),
            ontology.len() as u64,
            folded.count() as u64,
        );
        let mut spoken = match &facts {
            Some((brief, n)) => {
                let waiting = google.as_ref().is_some_and(|g| g.drafts > 0);
                self.initiative_speak(&Facts {
                    kind: "morning",
                    brief,
                    line: if waiting {
                        Line::MorningWaiting
                    } else {
                        Line::Morning
                    },
                    n: *n,
                })
                .await
            }
            // The day says itself: no model is asked for it.
            None => Spoken::none(),
        };
        // The day as it stands now that the model has spoken.
        let now = now + asked.elapsed().as_millis() as u64;
        let read = self.today_read(now, 1).await.unwrap_or_else(|e| {
            tracing::warn!(error = %format!("{e:#}"), "the morning note's day was not read");
            TodayResult::default()
        });
        // Under the plan's lock from what is owed until it is written as said.
        let _plan = self.store.lock_task(crate::project::acts::LOCK);
        let owed = self.plan_owed_words();
        if let Err(e) = &owed {
            tracing::warn!(error = %format!("{e:#}"), "what is late or stuck was not read");
        }
        // Looked at here, it is not looked at again today; what does not fit is said tomorrow.
        let looked = owed.is_ok();
        let owed: Vec<Word> = (owed.unwrap_or_default().into_iter())
            .map(|w| Word {
                title: self.tools.scrubber.scrub(&w.title).0,
                what: self.tools.scrubber.scrub(&w.what).0,
                ..w
            })
            .collect();
        // What he only keeps is his list's, and nothing is said of it.
        let kept = |id: &str| {
            let more = crate::project::more::get(&self.store, id).unwrap_or_default();
            let t = crate::task_graph::get(&self.store, id).ok().flatten();
            let help =
                t.and_then(|t| crate::project::today::his_help(&t, more.help.as_ref()).cloned());
            help.is_some_and(|h| h.keeps())
        };
        let today = MorningDay::of(&read, now, &kept, &owed);
        // The day's marks, with the first `said` words of what was owed told by `post`.
        let marks = |said: usize, post: &str| -> anyhow::Result<Vec<NewRecord>> {
            let mut m = vec![NewRecord::json(kinds::META, Some(MARK), &json!(day))?];
            if looked {
                m.push(NewRecord::json(kinds::META, Some(LOOKED), &json!(day))?);
                m.push(self.plan_words_said(&owed[..said], post)?);
            }
            Ok(m)
        };
        let written = (|| {
            if facts.is_none() && !today.brings {
                return self.store.append(&marks(0, "")?).map(drop);
            }
            let head = headed("morning", "").encode_utf16().count() + 1;
            let before = Before {
                said: &spoken.text,
                night: &ontology.join("\n"),
                builds: &folded.lines(),
            };
            let note = fitted(&before, &today, head);
            spoken.text = note.text;
            // His events and his tasks reach his direct messages, and no other place and no ledger row.
            let private = !today.is_empty();
            self.initiative_post_with("morning", &spoken, private, |post| marks(note.owed, post))?;
            // What had no room is in the next note.
            let told = folded.first(note.builds);
            if !told.is_empty() {
                self.folded_told(&told);
            }
            anyhow::Ok(())
        })();
        if let Err(e) = written {
            tracing::warn!(error = %format!("{e:#}"), "the morning note was not written");
        }
    }
}

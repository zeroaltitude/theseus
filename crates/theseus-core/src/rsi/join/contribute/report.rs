//! Only report (issue 160, `[contribute] only_report`): what a machine too small to build Theseus can still give. The
//! nightly backlog files faults as ever; nothing is built, and one card at a time offers to tell the root of one.
//!
//! The report is made by code from what the backlog counts: the fault's own class, how often, when last, the build.
//! Never the item's words, its evidence or a log: those are the person's. Only a fault the ledger itself names is
//! reported; a finding in somebody's words and a pattern of somebody's work are not.

use std::sync::Arc;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::json;
use theseus_protocol::LedgerKind;

use super::book::{Book, Step};
use super::card::{Ask, Card, Stands};
use crate::rpc::Core;
use crate::rsi::backlog::state::{Meta, State};

/// One fault offered to the root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reported {
    pub item: String,
    pub cause: String,
    pub step: Step,
    pub url: Option<String>,
}

/// Whether the ledger itself names this fault: its source is one of its kinds.
fn of_the_ledger(m: &Meta) -> bool {
    m.pattern.is_none() && LedgerKind::parse(&m.source).is_some() && !m.source.starts_with("self.")
}

/// The issue's title and text.
fn words(m: &Meta) -> (String, String) {
    let yes = |b: bool| if b { "yes" } else { "no" };
    let commit = crate::build().commit.unwrap_or_default();
    let day = crate::arrangement::utc(m.last_ms);
    let text = format!(
        "Theseus saw this fault in its own work.\n\n\
         - Fault: `{cause}`, from its `{source}` records.\n\
         - Seen: {n} time(s), last on {day}.\n\
         - Somebody waited on it: {person}. A call or a task failed: {failed}.\n\
         - Build: Theseus {version}{at}, {os} {arch}.\n\n\
         No example is attached: what it happened in is a person's own. The person this Theseus runs for read this \
         and chose to send it.\n\n*— written by Theseus*",
        cause = m.cause,
        source = m.source,
        n = m.count,
        // plain cut: a date's day
        day = day.get(..10).unwrap_or(&day),
        person = yes(m.person),
        failed = yes(m.task_failed),
        version = crate::VERSION,
        // plain cut: a commit's first digits
        at = commit.get(..8).map(|c| format!(" ({c})")).unwrap_or_default(),
        os = std::env::consts::OS,
        arch = std::env::consts::ARCH,
    );
    (format!("Fault seen: {}", m.cause), text)
}

/// The report's own words, with nothing of a fault in them.
pub fn template() -> String {
    let nothing = json!({"cause": "", "source": "", "count": 0, "usd": 0.0, "person": false, "task_failed": false,
                         "work": 0, "last_ms": 0});
    serde_json::from_value::<Meta>(nothing).map_or_else(|_| String::new(), |m| words(&m).1)
}

impl Core {
    /// One look at the backlog: the waiting card's answer carried out, else the next fault's card asked.
    pub(in crate::rsi::join) async fn contribute_report(self: &Arc<Self>) -> Result<()> {
        let Some(root) = self.cfg.contribute.root() else {
            return Ok(());
        };
        let book = Book::read(&self.store)?;
        if let Some(open) = book.reports.iter().find(|r| !r.step.settled()) {
            let mut r = open.clone();
            match &r.step {
                Step::Asked(q) => match self.contribute_stands(q)? {
                    Stands::Waiting => return Ok(()),
                    Stands::Yes(ask) => self.report_sent(&mut r, *ask).await?,
                    Stands::No => r.step = Step::No,
                    // It ended with no answer: the fault is offered again later, as it stands then.
                    Stands::Ended => {
                        return Book::update(&self.store, |b| {
                            b.reports.retain(|o| o.cause != r.cause)
                        });
                    }
                },
                // It was being sent when Theseus stopped: a second one would be worse than none.
                _ => self.report_unknown(&mut r),
            }
            return self.report_kept(&r);
        }
        let state = State::read(&self.store)?;
        let mut items: Vec<(&String, &Meta)> = (state.items.iter())
            .filter(|(_, m)| of_the_ledger(m) && !book.reports.iter().any(|r| r.cause == m.cause))
            .collect();
        items.sort_by_key(|(_, m)| m.rank);
        for (item, m) in items {
            let (title, text) = words(m);
            let parts = [
                ("the title".into(), title.clone()),
                ("the text".into(), text.clone()),
            ];
            let clean = self.contribute_private(&parts, Some(item), &|_, _| false)?;
            let step = match clean {
                Err(why) => Step::Stopped(why.why().into()),
                Ok(()) => Step::Asked(self.contribute_ask(&Card {
                    ask: Ask::Report {
                        root: root.clone(),
                        title: title.clone(),
                        text: text.clone(),
                    },
                    branch: format!("report-{item}"),
                    head: String::new(),
                    item: item.clone(),
                    title: title.clone(),
                    question: format!(
                        "Tell {root} about this fault?\n\nYes: an issue is opened there under your name, where anyone \
                         can read it, with exactly this. No: nothing is sent, and you are not asked about it again.\n\n\
                         Title: {title}\n\n{text}"
                    ),
                    protected: String::new(),
                    yes: format!("opens an issue on {root}."),
                    no: "sends nothing; you are not asked about it again.".into(),
                })?),
            };
            let asked = !step.settled();
            self.report_kept(&Reported {
                item: item.clone(),
                cause: m.cause.clone(),
                step,
                url: None,
            })?;
            if asked {
                break;
            }
        }
        Ok(())
    }

    fn report_kept(&self, r: &Reported) -> Result<()> {
        Book::update(&self.store, |b| {
            match b.reports.iter_mut().find(|o| o.cause == r.cause) {
                Some(o) => *o = r.clone(),
                None => b.reports.push(r.clone()),
            }
        })
    }

    /// Whether the issue was opened is not known: the person looks, and nothing is sent again.
    fn report_unknown(&self, r: &mut Reported) {
        r.step = Step::Stopped("whether it was opened is not known".into());
        self.contribute_tell(
            crate::owner_note::Kind::Action,
            &format!("Was it told? {}", r.cause),
            "GitHub did not say, or Theseus stopped before it could",
            &format!(
                "Look at https://github.com/{}/issues. It is not sent again by itself.",
                self.cfg.contribute.root().unwrap_or_default()
            ),
        );
    }

    /// The issue of a yes, once.
    async fn report_sent(&self, r: &mut Reported, ask: Ask) -> Result<()> {
        let Ask::Report { root, title, text } = ask else {
            r.step = Step::Stopped("its card asked something else".into());
            return Ok(());
        };
        let tell = |t: &str| {
            self.contribute_tell(
                crate::owner_note::Kind::Fyi,
                &title,
                "you said yes to it",
                t,
            );
        };
        let asked = r.step.clone();
        let hub = match self.contribute_key().await {
            Ok((hub, ..)) => hub,
            Err(no) => {
                tracing::info!(why = %no.why, "self-contribute: a report waits");
                return Ok(());
            }
        };
        // Before it is sent: a stop in the middle is found as one.
        r.step = Step::Agreed;
        self.report_kept(r)?;
        match hub.open_issue(&root, &title, &text).await {
            Ok((_, url)) => {
                tell(&format!("It is told: {url}"));
                r.step = Step::Done;
                r.url = Some(url);
            }
            Err(e) if e.unknown => self.report_unknown(r),
            Err(e) if matches!(e.status, Some(403 | 404 | 410 | 422)) => {
                r.step = Step::Stopped(e.message);
                tell(&format!(
                    "Your key may not open an issue on {root}. The text is on the card, to send by hand."
                ));
            }
            // Nothing was opened: the yes still stands, and the next look tries again.
            Err(_) => r.step = asked,
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(source: &str) -> Meta {
        serde_json::from_value(json!({
            "cause": "turn.failed:kernel", "source": source, "count": 14, "usd": 1.5, "person": true,
            "task_failed": false, "work": 1, "last_ms": 1_790_000_000_000_u64,
        }))
        .unwrap()
    }

    #[test]
    fn only_a_fault_the_ledger_names_is_told_and_only_in_counts() {
        assert!(of_the_ledger(&meta("turn.failed")));
        for own in [
            "person",
            "pattern",
            "learning",
            "health",
            "self.joined",
            "github",
        ] {
            assert!(!of_the_ledger(&meta(own)), "{own}");
        }
        let (title, text) = words(&meta("turn.failed"));
        assert_eq!(title, "Fault seen: turn.failed:kernel");
        assert!(text.contains("14 time(s), last on 2026-09-21"), "{text}");
        assert!(
            !text.contains("1.5"),
            "what it cost is the person's own: {text}"
        );
    }
}

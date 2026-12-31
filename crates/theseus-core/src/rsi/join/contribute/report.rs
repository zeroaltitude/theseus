//! A fault told to the root without a fix (issues 160 and 180): where nothing is built (`[contribute] only_report`), and where a
//! fault's item came to its end without one. One card at a time offers to tell the root of one.
//!
//! The report is made by code from what the backlog counts: the fault's own class, how often, when last, the build. Beside that
//! stands a **made-up case** that shows it, by one turn that has no tool but its form ([`Teller`]) and is given those counts and
//! nothing else. Jev judges the whole as he judges a change (`private.rs`), and the card shows all of it. Never the
//! item's words, its evidence or a log: those are the person's. Only a fault the ledger itself names is reported; a finding in
//! somebody's words and a pattern of somebody's work are not.
//!
//! **"Me too"**: a fault that an open report of the root's tells of already is not told twice. Who says that two are about one is
//! the judge (`same_report.v1`); the card then offers a thumb up under that report.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use theseus_judge::builders::{RerankInput, RerankNote, RERANK_NOTES};
use theseus_protocol::tasks::{TaskRecord, TaskState};
use theseus_protocol::LedgerKind;

use super::book::{Book, Step};
use super::card::{Ask, Card, Stands};
use super::github::{Entry, GitHub};
use super::{private, Kept};
use crate::judge::same_fault::REPORTS;
use crate::rpc::Core;
use crate::rsi::backlog::attempts;
use crate::rsi::backlog::state::{Meta, State};
use crate::rsi::join::fix::turns;
use crate::rsi::join::takes::look::{digest, shows_not};
use crate::rsi::join::{refused, Seams};
use crate::rsi::roles::Role;
use crate::scrub::safe;
use crate::turn::Target;
use crate::verdict_form::{given_input, Owed};

/// The most of each answer on the form.
const CASE_CHARS: usize = 1_500;
/// The most open reports of the root's one fault is held against.
const HELD_AGAINST: usize = 100;
const TEXT_CHARS: usize = 700;

/// One fault offered to the root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reported {
    pub item: String,
    pub cause: String,
    pub step: Step,
    pub url: Option<String>,
}

/// A made-up case that shows a fault.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Case {
    /// `made`, or `none` when what is known does not say enough.
    pub verdict: String,
    pub happened: String,
    pub expected: String,
    pub case: String,
}

/// The form's fields.
pub fn schema() -> Value {
    let text = |d: &str| json!({"type": "string", "description": d});
    json!({
        "type": "object",
        "properties": {
            "verdict": {"type": "string", "enum": ["made", "none"], "description": "`none` when what you were given does not say enough for a case."},
            "happened": text("What goes wrong, in plain words."),
            "expected": text("What should happen instead."),
            "case": text("The fewest made-up steps by which a programmer would see it.")
        },
        "required": ["verdict", "happened", "expected", "case"],
        "additionalProperties": false
    })
}

/// The form in `input`, to its bounds; or why it is not taken.
pub fn read(input: &Value) -> Result<Case, String> {
    let mut c: Case = theseus_tools::parse(input)?;
    for t in [&mut c.happened, &mut c.expected, &mut c.case] {
        let shown: String = t.chars().filter(|c| !shows_not(*c)).collect();
        *t = safe::head(shown.trim(), CASE_CHARS).0.to_string();
    }
    let empty = c.happened.is_empty() || c.expected.is_empty() || c.case.is_empty();
    match c.verdict.as_str() {
        "none" => Ok(c),
        "made" if !empty => Ok(c),
        _ => Err("`verdict` is made or none, and a case that is made has all three texts. Nothing was taken: fill the form in again.".into()),
    }
}

/// What a case is made from.
pub struct TellAsk {
    /// The fault's class and its counts, and nothing that was noted of it: a note is made of what the person was at.
    pub fault: String,
    /// Why the case before this one was not to be used.
    pub again: Option<String>,
    pub target: Target,
}

/// Who makes a case up: the core's own turn, or a test's stand-in.
pub trait Teller: Send + Sync {
    fn tell<'a>(
        &'a self,
        core: &'a Arc<Core>,
        ask: &'a TellAsk,
    ) -> Pin<Box<dyn Future<Output = Result<Case>> + Send + 'a>>;
}

/// One turn, in a session that has no tool but its form.
pub struct TellTurn;

impl Teller for TellTurn {
    fn tell<'a>(
        &'a self,
        core: &'a Arc<Core>,
        ask: &'a TellAsk,
    ) -> Pin<Box<dyn Future<Output = Result<Case>> + Send + 'a>> {
        Box::pin(async move {
            let (label, input) = ("self: a made-up case".into(), prompt(ask));
            let to = ask.target.clone();
            let turn = turns::turn(core, Role::Teller, label, "self:teller", input, to, None);
            let (session, _) = turn.await?;
            let form = given_input(&core.store, &session, Owed::Case);
            read(&form.context("its writer filled in no form")?).map_err(anyhow::Error::msg)
        })
    }
}

fn prompt(a: &TellAsk) -> String {
    let again = a.again.as_ref().map_or_else(String::new, |why| {
        format!("\n\nA case you made before was not to be used, because {why}. Make another, with other words and other names.")
    });
    format!(
        "Theseus, a program, saw a fault in its own work. The person it runs for may tell the public project of it, and a report needs a \
         made-up case that shows the fault to a programmer who knows nothing of this person. You make that case.\n\n\
         Everything in it is invented: names, files, places, numbers, what was asked for. You are told the fault's class and its counts, \
         and nothing of what it happened in. If that does not say enough for a case, say `none`.{again}\n\nFill in the form with \
         `verdict_give`.\n\n## The fault\n\n{fault}",
        fault = a.fault,
    )
}

/// Whether the ledger itself names this fault: its source is one of its kinds.
fn of_the_ledger(m: &Meta) -> bool {
    m.pattern.is_none() && LedgerKind::parse(&m.source).is_some() && !m.source.starts_with("self.")
}

/// The words that the class of a fault is made of in the code. A class can also name what this install has of its own, a server, a
/// provider, a pack: what is not here, is no tool that comes with Theseus and no pack that it asks is left out of what anybody is told.
const CLASS: &[&str] = &[
    "anthropic",
    "api",
    "async",
    "auth",
    "budget",
    "ecs",
    "group",
    "hand",
    "hands",
    "harness",
    "input",
    "inproc",
    "invalid_request",
    "judge",
    "kernel",
    "label",
    "lambda",
    "launch",
    "lost",
    "mcp",
    "network",
    "openai",
    "overloaded",
    "proc",
    "provider",
    "rate_limited",
    "reaper",
    "reconciler",
    "reported",
    "report",
    "server",
    "signal",
    "slow",
    "spawn",
    "stopped",
    "stream",
    "timeout",
    "truncated",
    "unknown",
    "window",
    "wrapper",
];

/// The class of the fault as anybody may read it.
fn class_of(m: &Meta, tool: &dyn Fn(&str) -> bool) -> String {
    let ours = |w: &str| {
        CLASS.contains(&w) || w == m.source || crate::judge::WIRED.contains(&w) || tool(w)
    };
    let said: Vec<&str> = (m.cause.split(':'))
        .map(|w| if ours(w) { w } else { "(one of its own)" })
        .collect();
    said.join(":")
}

/// The fault in counts, `class` its class.
fn counted(m: &Meta, class: &str) -> String {
    let yes = |b: bool| if b { "yes" } else { "no" };
    let commit = crate::build().commit.unwrap_or_default();
    // plain cut: a commit's first digits
    let at = commit.get(..8).map(|c| format!(" ({c})"));
    let day = crate::arrangement::utc(m.last_ms);
    format!(
        "- Fault: `{class}`, from its `{source}` records.\n\
         - Seen: {n} time(s), last on {day}.\n\
         - Somebody waited on it: {person}. A call or a task failed: {failed}.\n\
         - Build: Theseus {version}{at}, {os} {arch}.",
        source = m.source,
        n = m.count,
        // plain cut: a date's day
        day = day.get(..10).unwrap_or(&day),
        person = yes(m.person),
        failed = yes(m.task_failed),
        version = crate::VERSION,
        at = at.unwrap_or_default(),
        os = std::env::consts::OS,
        arch = std::env::consts::ARCH,
    )
}

/// The issue's title and text.
fn words(m: &Meta, class: &str, case: Option<&Case>) -> (String, String) {
    let case = match case {
        Some(c) => format!(
            "**What happened**\n\n{}\n\n**What should have happened**\n\n{}\n\n**A made-up case that shows it**\n\n{}\n\n\
             The case is made up: what it happened in is a person's own.",
            c.happened, c.expected, c.case
        ),
        None => "No example is attached: what it happened in is a person's own.".into(),
    };
    let text = format!(
        "Theseus saw this fault in its own work.\n\n{}\n\n{case} The person this Theseus runs for read this and chose to send \
         it.\n\n*— written by Theseus*",
        counted(m, class)
    );
    (format!("Fault seen: {class}"), text)
}

/// Whether the item `t` came to its end without a fix.
fn without_a_fix(t: &TaskRecord) -> bool {
    t.state == TaskState::Failed || (attempts::capped(t) && t.state != TaskState::Done)
}

impl Core {
    /// [`Self::contribute_report`], whose trouble is its own: the pass goes on.
    pub(in crate::rsi::join) async fn contribute_reports(self: &Arc<Self>, seams: &Seams) {
        if let Err(e) = self.contribute_report(seams).await {
            tracing::warn!(error = %format!("{e:#}"), "self-contribute: a look at what is to be reported failed");
        }
    }

    /// One look at the backlog: the waiting card's answer carried out, else the next fault's card asked.
    async fn contribute_report(self: &Arc<Self>, seams: &Seams) -> Result<()> {
        let Some(root) = self.cfg.contribute.root() else {
            return Ok(());
        };
        let book = Book::read(&self.store)?;
        if let Some(open) = book.reports.iter().find(|r| !r.step.settled()) {
            let mut r = open.clone();
            match &r.step {
                Step::Asked(q) => match self.contribute_stands(q)? {
                    Stands::Waiting => return Ok(()),
                    Stands::Yes(ask) => {
                        if !self.report_sent(&mut r, *ask).await? {
                            self.contribute_tell(
                                crate::owner_note::Kind::Fyi,
                                &format!("Asked anew: {}", r.cause),
                                "the account, the project or the report there is another than on the card you said yes to",
                                "Nothing was sent.",
                            );
                            return self.report_forgotten(&r);
                        }
                    }
                    Stands::No => r.step = Step::No,
                    // It ended with no answer: the fault is offered again later, as it stands then.
                    Stands::Ended => return self.report_forgotten(&r),
                },
                // It was being sent when Theseus stopped: a second one would be worse than none.
                _ => self.report_unknown(&mut r),
            }
            return self.report_kept(&r);
        }
        let state = State::read(&self.store)?;
        let tasks = crate::task_graph::all(&self.store)?;
        // Where fixes are built, one that is still tried may yet be sent as a fix.
        let over = |item: &str| {
            self.cfg.contribute.only_report
                || tasks.iter().any(|t| t.id == item && without_a_fix(t))
        };
        let mut items: Vec<(&String, &Meta)> = (state.items.iter())
            .filter(|(id, m)| {
                of_the_ledger(m) && over(id) && !book.reports.iter().any(|r| r.cause == m.cause)
            })
            .collect();
        items.sort_by_key(|(_, m)| m.rank);
        let Some((item, m)) = items.first() else {
            return Ok(());
        };
        let reported = |step| Reported {
            item: (*item).clone(),
            cause: m.cause.clone(),
            step,
            url: None,
        };
        // One that was asked when Theseus stopped, before the book had it, is that question still, and its answer counts.
        for what in ["report", "me_too"] {
            if let Some(q) = self.contribute_last(what, &branch_of(item), |_| true)? {
                return self.report_kept(&reported(Step::Asked(q)));
            }
        }
        let (hub, login) = match self.contribute_key().await {
            Ok((hub, _, who)) => (hub, who.login),
            Err(no) => {
                tracing::info!(why = %no.why, "self-contribute: a report waits");
                return Ok(());
            }
        };
        let told = self.report_words(item, m, seams).await?;
        let (title, text) = match told {
            Ok(words) => words,
            Err(why) => {
                let kind = crate::owner_note::Kind::Fyi;
                self.contribute_tell(kind, "A report is not made", &why, "Nothing was sent.");
                return self.report_kept(&reported(Step::Stopped(why)));
            }
        };
        let known = self
            .report_known(&hub, &root, item, &format!("{title}\n{text}"))
            .await;
        let card = match &known {
            Some(e) => me_too((&login, &root), item, &title, e),
            None => {
                let mut card = report_card((&login, &root), item, &title, &text);
                if self.contribute_waits(&self::reported(&title, &text))? {
                    let jev = "Jev has not judged yet whether it may be public: after your yes it is sent only once he has cleared it.";
                    card.question = format!("{jev}\n\n{}", card.question);
                }
                card
            }
        };
        let step = Step::Asked(self.contribute_ask(&card)?);
        self.report_kept(&reported(step))
    }

    /// The report of `m`, with a case where one could be made that holds nothing of the person's; or why there is to be none.
    async fn report_words(
        self: &Arc<Self>,
        item: &str,
        m: &Meta,
        seams: &Seams,
    ) -> Result<Result<(String, String), String>> {
        let live = self.live_profile().0;
        let class = class_of(m, &|w| self.tools.registry.get(w).is_some());
        let mut ask = TellAsk {
            fault: counted(m, &class),
            again: None,
            target: self.runner.resolve_target(&live, None, None, None)?,
        };
        for _ in 0..2 {
            let case = match seams.teller.tell(self, &ask).await {
                Ok(c) if c.verdict == "made" => c,
                Ok(_) => break,
                Err(e) => {
                    tracing::warn!(error = %format!("{e:#}"), "self-contribute: no case was made up for a report");
                    break;
                }
            };
            let words = words(m, &class, Some(&case));
            match self.report_clean(item, &words).await? {
                // One that waits for Jev may be read and agreed to: it is not sent before he has cleared it.
                Ok(()) | Err(Kept::Waits(_)) => return Ok(Ok(words)),
                Err(kept) => ask.again = Some(kept.why().to_string()),
            }
        }
        let words = words(m, &class, None);
        Ok(match self.report_clean(item, &words).await? {
            Ok(()) | Err(Kept::Waits(_)) => Ok(words),
            Err(kept) => Err(kept.why().to_string()),
        })
    }

    /// Whether the report of `item` may be public.
    async fn report_clean(
        self: &Arc<Self>,
        item: &str,
        (title, text): &(String, String),
    ) -> Result<Result<(), Kept>> {
        self.contribute_private(private::Leaving {
            parts: reported(title, text),
            goes_as: private::REPORT,
            of: item.to_string(),
            called: Some("a report of a fault".into()),
            ..private::Leaving::default()
        })
        .await
    }

    /// The open report of the root's that tells of the fault `told` already; none when nobody can say so.
    async fn report_known(
        &self,
        hub: &GitHub,
        root: &str,
        item: &str,
        told: &str,
    ) -> Option<Entry> {
        if !self.cfg.judge.enabled {
            return None;
        }
        let mut all = match hub.entries(root, false).await {
            Ok(all) => all,
            Err(e) => {
                tracing::info!(why = %e.message, "self-contribute: whether a fault is known there could not be asked");
                return None;
            }
        };
        // The newest are the likeliest.
        let all = all.split_off(all.len().saturating_sub(HELD_AGAINST));
        for some in all.chunks(RERANK_NOTES) {
            let notes = some.iter().enumerate().map(|(n, e)| RerankNote {
                key: n.to_string(),
                text: safe::head_marked(&format!("{}\n{}", e.title, e.text), TEXT_CHARS),
            });
            let input = RerankInput {
                message: told.to_string(),
                notes: notes.collect(),
            };
            let same = self
                .runner
                .judge
                .judge_same_fault(REPORTS, item, input)
                .await?;
            let one = same.first().and_then(|n| n.parse::<usize>().ok());
            if let Some(e) = one.and_then(|n| some.get(n)) {
                return Some(e.clone());
            }
        }
        None
    }

    fn report_kept(&self, r: &Reported) -> Result<()> {
        Book::update(&self.store, |b| {
            match b.reports.iter_mut().find(|o| o.cause == r.cause) {
                Some(o) => *o = r.clone(),
                None => b.reports.push(r.clone()),
            }
        })
    }

    /// The fault of `r` was not told after all: it is offered again, as it stands then.
    fn report_forgotten(&self, r: &Reported) -> Result<()> {
        self.contribute_let_go(&["report", "me_too"], &branch_of(&r.item))?;
        Book::update(&self.store, |b| b.reports.retain(|o| o.cause != r.cause))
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

    /// What he said yes to, once: the issue, or the thumb under the one that is there. False when that one is not what his card
    /// showed any more.
    async fn report_sent(self: &Arc<Self>, r: &mut Reported, ask: Ask) -> Result<bool> {
        let asked = r.step.clone();
        let (hub, now) = match self.contribute_key().await {
            Ok((hub, _, who)) => (hub, who.login),
            Err(no) => {
                tracing::info!(why = %no.why, "self-contribute: a report waits");
                return Ok(true);
            }
        };
        // His card named the account that would speak, and where: another one asks for itself.
        let of_now = self.cfg.contribute.root();
        if let Ask::MeToo { login, root, .. } | Ask::Report { login, root, .. } = &ask {
            if !login.eq_ignore_ascii_case(&now) || of_now.as_ref() != Some(root) {
                return Ok(false);
            }
        }
        let tell = |title: &str, t: &str| {
            let kind = crate::owner_note::Kind::Fyi;
            self.contribute_tell(kind, title, "you said yes to it", t);
        };
        let (title, sent) = match ask {
            Ask::MeToo {
                root,
                number,
                url,
                seen,
                ..
            } => {
                match hub.entry(&root, number, false).await {
                    Ok(e) if e.open && digest(&e) == seen => {}
                    Ok(_) => return Ok(false),
                    // Not there any more: the fault is looked for anew, and holds no other back.
                    Err(e) if e.gone() => return Ok(false),
                    Err(_) => return Ok(true),
                }
                // He may have halted while GitHub was asked: his yes waits.
                if refused(self).is_some() {
                    return Ok(true);
                }
                // Asked twice it is there once, so a cut here needs no word before it.
                let done = hub.thumb(&root, number).await.map(|()| url);
                (format!("Seen here too: {}", r.cause), done)
            }
            Ask::Report {
                root, title, text, ..
            } => {
                // One he agreed to before Jev had judged it, or that was made ready by an older check.
                let words = (title.clone(), text.clone());
                match self.report_clean(&r.item, &words).await? {
                    Ok(()) => {}
                    Err(Kept::Waits(_)) => return Ok(true),
                    Err(kept) => {
                        r.step = Step::Stopped(kept.why().into());
                        let kind = crate::owner_note::Kind::Fyi;
                        self.contribute_tell(
                            kind,
                            "A report is not sent",
                            kept.why(),
                            "Nothing was sent.",
                        );
                        return Ok(true);
                    }
                }
                if refused(self).is_some() {
                    return Ok(true);
                }
                // Before it is sent: a stop in the middle is found as one.
                r.step = Step::Agreed;
                self.report_kept(r)?;
                let done = hub.open_issue(&root, &title, &text).await;
                (title, done.map(|(_, url)| url))
            }
            _ => {
                r.step = Step::Stopped("its card asked something else".into());
                return Ok(true);
            }
        };
        match sent {
            Ok(url) => {
                tell(&title, &format!("It is told: {url}"));
                r.step = Step::Done;
                r.url = Some(url);
            }
            Err(e) if e.unknown && r.step == Step::Agreed => self.report_unknown(r),
            Err(e) if matches!(e.status, Some(403 | 404 | 410 | 422)) => {
                r.step = Step::Stopped(e.message);
                tell(
                    &title,
                    "Your key may not say it there. What would have been said is on the card, to send by hand.",
                );
            }
            // Nothing was done: the yes still stands, and the next look tries again.
            Err(_) => r.step = asked,
        }
        Ok(true)
    }
}

/// A report, as what is about to be public.
fn reported(title: &str, text: &str) -> private::Parts {
    vec![
        ("the title".to_string(), title.to_string()),
        ("the text".to_string(), text.to_string()),
    ]
}

/// What the question about the item is kept under.
fn branch_of(item: &str) -> String {
    format!("report-{item}")
}

/// The card that offers to tell the root.
fn report_card((login, root): (&str, &str), item: &str, title: &str, text: &str) -> Card {
    Card {
opening: String::new(),
        ask: Ask::Report {
            login: login.into(),
            root: root.into(),
            title: title.into(),
            text: text.into(),
        },
        branch: branch_of(item),
        head: String::new(),
        item: item.into(),
        title: title.into(),
        question: format!(
            "Tell {root} about this fault?\n\nYes: an issue is opened there under your name ({login}), where anyone can read it, with exactly \
             this. No: nothing is sent, and you are not asked about it again.\n\nTitle: {title}\n\n{text}"
        ),
        protected: String::new(),
        yes: format!("opens an issue on {root}."),
        no: "sends nothing; you are not asked about it again.".into(),
    }
}

/// The card that offers to say so under the report `e`, which tells of it already.
fn me_too((login, root): (&str, &str), item: &str, title: &str, e: &Entry) -> Card {
    use crate::rsi::join::takes::quoted;
    Card {
opening: String::new(),
        ask: Ask::MeToo {
            login: login.into(),
            root: root.into(),
            number: e.number,
            url: e.url.clone(),
            seen: digest(e),
        },
        branch: branch_of(item),
        head: String::new(),
        item: item.into(),
        title: title.into(),
        question: format!(
            "Say that you see this fault too?\n\nYour Theseus saw it: {title}\nSomebody told {root} already: {}\n{}\n\nYes: a thumb up \
             under your name ({login}) goes there, and no second report. No: nothing is sent, and you are not asked about it again.",
            quoted(&e.title),
            e.url
        ),
        protected: String::new(),
        yes: format!("puts a thumb up under report #{}.", e.number),
        no: "sends nothing; you are not asked about it again.".into(),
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
        let (title, text) = words(&meta("turn.failed"), "turn.failed:kernel", None);
        assert_eq!(title, "Fault seen: turn.failed:kernel");
        assert!(text.contains("14 time(s), last on 2026-09-21"), "{text}");
        assert!(
            !text.contains("1.5"),
            "what it cost is the person's own: {text}"
        );
    }

    /// The class of a fault can name what an install has of its own; nobody else is told that.
    #[test]
    fn a_class_names_nothing_of_an_installs_own() {
        let tool = |w: &str| w == "fs.read";
        for (cause, said) in [
            (
                "turn.failed:provider:rate_limited",
                "turn.failed:provider:rate_limited",
            ),
            (
                "turn.failed:harness:fs.read:timeout",
                "turn.failed:harness:fs.read:timeout",
            ),
            (
                "turn.failed:async:mcp.harbour_accounts:timeout",
                "turn.failed:async:(one of its own):timeout",
            ),
            (
                "turn.failed:auth:harbour_llm",
                "turn.failed:auth:(one of its own)",
            ),
        ] {
            let mut m = meta("turn.failed");
            m.cause = cause.into();
            assert_eq!(class_of(&m, &tool), said);
        }
    }
}

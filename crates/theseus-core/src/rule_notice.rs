//! Every stop, refusal and skip tells the owner (theseus-3i6d1; the owner:
//! "for all stops: let's ALSO notify the user"). One table of the rules that
//! stop, refuse or skip, one text, and one post: a site calls
//! [`Outbox::notify_rule`] (or [`Outbox::stage_rule`], which stages the same
//! post for the caller's frame) with the rule, what happened, the limit and the
//! figure that tripped it. It adds to what each rule does; a refusal still
//! refuses, a skip still skips.
//!
//! The list is kept complete by `every_rule_is_routed`: it reads the crate's
//! source as Rust tokens (a site is a function that calls `notify_rule` or
//! `stage_rule` and spells `Rule::<Name>`, the name whole) and fails a rule that no site
//! names, unless the rule is in [`EXEMPT`] with its reason; a rule in
//! [`EXEMPT`] that has a site fails too.

use serde_json::json;

use theseus_kernel::Micros;

use crate::outbox::Outbox;
use crate::owner_note::Kind;

/// A rule of the spending table that stops, refuses or skips.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Rule {
    /// The hard multiple of a session's limit.
    #[default]
    A4,
    /// Jev's day budget.
    D1,
    /// Self-improvement, per branch.
    D2,
    /// Self-improvement, per day.
    D3,
    /// Minting a tool.
    D4,
    /// Sealing an item: the sealed sets are gone (issue 124), the row stays in
    /// the spending table (`EXEMPT`).
    D5,
    /// Initiative, per day.
    D6,
    /// Consolidation, per day.
    D7,
    /// The people sweep, per day.
    D8,
    /// The ontology sweep, per day.
    D9,
    /// The judge's learning writer, per day.
    D10,
    /// One judge replay or backfill (an estimate).
    D11,
    /// One judge audit.
    D12,
    /// An MCP-opened session's limit.
    D13,
    /// Routines' run and month.
    D14,
    /// The owner card job, per day (an estimate).
    D16,
    /// Thread import, per day: the importer is gone (2026-11-21), the row stays
    /// in the spending table (`EXEMPT`).
    D17,
    /// One replay of a whole past turn.
    D18,
    /// The AWS month.
    F1,
}

/// One rule: its id, what the owner reads when it stopped something (issue 163: what happened, in his words, then what
/// follows and what he can do), and the setting that is its limit.
pub struct Spec {
    pub rule: Rule,
    pub id: &'static str,
    /// The title. `{}` is the name of what was stopped, where the rule stops one thing.
    pub stopped: &'static str,
    /// What follows, and what he can do.
    pub then: &'static str,
    pub key: &'static str,
}

const fn s(
    rule: Rule,
    id: &'static str,
    stopped: &'static str,
    then: &'static str,
    key: &'static str,
) -> Spec {
    Spec {
        rule,
        id,
        stopped,
        then,
        key,
    }
}

/// What follows a day's stop. Most of this work starts by itself, and he may have asked for it: both are told what holds.
pub(crate) const TOMORROW: &str =
    "It goes on tomorrow by itself; more a day is yours to give. If you asked for it just now, ask again then.";

/// Every rule, once.
pub const RULES: &[Spec] = &[
    s(
        Rule::A4,
        "A4",
        "{} stopped at the most it may spend",
        "Its work so far is kept. Give it more to go on, or let it go.",
        "[kernel] spend_limit_hard_multiple",
    ),
    s(
        Rule::D1,
        "D1",
        "Theseus stopped its small judgments for today",
        TOMORROW,
        "[judge] limit_usd_per_day",
    ),
    s(
        Rule::D2,
        "D2",
        "A self-improvement build stopped at its budget: {}",
        "What it made so far is kept, and the other builds go on. Nothing waits for you.",
        "[self.budget] branch_usd",
    ),
    s(
        Rule::D3,
        "D3",
        "Self-improvement stopped for today: it is at the most a day may cost",
        TOMORROW,
        "[self.budget] day_usd",
    ),
    s(
        Rule::D4,
        "D4",
        "Theseus stopped making a tool: {}",
        "What one new tool may cost is used up. Nothing waits for you.",
        "[self.mint] usd",
    ),
    s(
        Rule::D5,
        "D5",
        "Theseus stopped sealing an item",
        "",
        "[self.sealed] item_usd",
    ),
    s(
        Rule::D6,
        "D6",
        "Theseus's own notes are short for the rest of today",
        "What is left today would not pay for writing them, so they use fixed words until tomorrow.",
        "[initiative] day_usd",
    ),
    s(
        Rule::D7,
        "D7",
        "Theseus stopped tidying what it remembers for today",
        TOMORROW,
        "[memory] synth_limit_usd_per_day",
    ),
    s(
        Rule::D8,
        "D8",
        "Theseus stopped reading conversations for people for today",
        TOMORROW,
        "[people] sweep_usd_per_day",
    ),
    s(
        Rule::D9,
        "D9",
        "Theseus stopped sorting conversations by topic for today",
        TOMORROW,
        "[ontology] sweep_usd_per_day",
    ),
    s(
        Rule::D10,
        "D10",
        "Theseus stopped improving its judgments for today",
        TOMORROW,
        "[judge.learn] writer_limit_usd_per_day",
    ),
    s(
        Rule::D11,
        "D11",
        "The {} did not start: it would pass its limit",
        "Nothing was sent and nothing was spent. Ask for a smaller one, or raise the limit.",
        "[judge] replay_limit_usd",
    ),
    s(
        Rule::D12,
        "D12",
        "The check of past judgments stopped part-way",
        "The next request could have passed its limit. What it found so far is kept.",
        "[judge] audit_limit_usd",
    ),
    s(
        Rule::D13,
        "D13",
        "A conversation opened by another program reached its limit",
        "",
        "[mcp_server] spend_limit_usd",
    ),
    s(
        Rule::D14,
        "D14",
        "{} did not run: too little of its month's money is left",
        "It runs again when the month turns. To have it run sooner, give it more a month.",
        "theseus routine update <id> --month <usd>",
    ),
    s(
        Rule::D16,
        "D16",
        "Theseus stopped updating what it knows of you for today",
        TOMORROW,
        "[card] day_usd",
    ),
    s(
        Rule::D17,
        "D17",
        "The import of old conversations stopped for today",
        "",
        "[threads] import_day_usd",
    ),
    s(
        Rule::D18,
        "D18",
        "A replay of a past turn stopped at what one replay may cost",
        "The others are not affected. A higher limit lets one go further.",
        "[route_bench] whole_usd",
    ),
    s(
        Rule::F1,
        "F1",
        "AWS account {} has reached its budget for this month",
        "New spending there is meant to stop until the month turns or you raise the budget.",
        "[aws.accounts.<id>] monthly_budget_usd",
    ),
];

/// Rules no site notifies from, with why. A rule listed here is argued in
/// the step's report; `every_rule_is_routed` holds each reason non-empty.
pub const EXEMPT: &[(Rule, &str)] = &[
    (
        Rule::D13,
        "its budget is pinned, so the session asks (a question card) instead of notifying; asking is louder",
    ),
    (
        Rule::D17,
        "the thread importer it bounded is gone (2026-11-21): nothing spends under it, so nothing stops",
    ),
    (
        Rule::D5,
        "the sealed holdout sets it bounded are gone (issue 124): nothing spends under it, so nothing stops",
    ),
];

impl Rule {
    /// Whether the rule bounds background work: a sweep, a nightly writer, the self loop, a routine,
    /// a review or a replay, which runs on its own clock and stops nothing the owner is doing. Its
    /// notice is an FYI and an announcement, to the announcement place when one is bound (issue
    /// 100, the owner: "async, timed, scheduled" vs conversational). A session's hard stop (A4), an
    /// operator's own replay (D11), an audit he may have started (D12), the card job, which also runs
    /// for his own `card.propose` (D16; review 2's B3: its notice cannot tell the two apart yet), and
    /// the AWS month (F1), which stops AWS work for everything, stay Alerts in his DM. D5, D13 and D17
    /// notify from nowhere.
    pub fn background(self) -> bool {
        matches!(
            self,
            Rule::D1
                | Rule::D2
                | Rule::D3
                | Rule::D4
                | Rule::D5
                | Rule::D6
                | Rule::D7
                | Rule::D8
                | Rule::D9
                | Rule::D10
                | Rule::D14
                | Rule::D18
        )
    }

    /// What its limit is for, after the amount.
    fn period(self) -> &'static str {
        match self {
            Rule::D1 | Rule::D3 | Rule::D6 | Rule::D7 | Rule::D8 | Rule::D9 => " a day",
            Rule::D10 | Rule::D16 | Rule::D17 => " a day",
            Rule::D14 | Rule::F1 => " a month",
            _ => "",
        }
    }

    pub fn spec(self) -> &'static Spec {
        RULES
            .iter()
            .find(|r| r.rule == self)
            .expect("every rule is in RULES")
    }
}

/// Where a money line stops work: `times` it (`[kernel] spend_limit_hard_multiple`). Before that the owner is only told
/// ([`Outbox::notify_over`]). 0 never stops; a line of 0 is the work off.
pub fn stops_at(line: Micros, times: u64) -> Micros {
    match (line, times) {
        (0, _) => 0,
        (_, 0) => u64::MAX,
        _ => line.saturating_mul(times),
    }
}

/// A line passed, and the work goes on.
pub struct Over<'a> {
    /// What passed it, in the owner's words: "today's self-improvement".
    pub what: &'a str,
    /// What it is told once for, with the multiple: a day, a branch.
    pub scope: &'a str,
    /// The setting that is the line.
    pub key: &'a str,
    pub line: Micros,
    /// What is spent or set aside under it.
    pub spent: Micros,
    /// Where it stops ([`stops_at`]); `u64::MAX` never.
    pub stop: Micros,
}

/// The words for a line at `multiple` of itself, when `was` is the highest multiple told before.
pub fn over_text(o: &Over<'_>, was: u64, multiple: u64) -> String {
    use crate::owner_note::{detailed, money, note};
    let usd = |m: Micros| money(theseus_kernel::micros_to_usd(m));
    let at = match multiple {
        1 => "has reached".to_string(),
        n => format!("is at {n} times"),
    };
    let (goes, then) = match o.stop {
        u64::MAX => (", and goes on", "Nothing stops it by itself.".to_string()),
        s if o.spent < s => (", and goes on", format!("It stops at {}.", usd(s))),
        _ => ("", "That is where it stops: nothing more fits.".to_string()),
    };
    let said = note(
        Kind::Fyi,
        &format!("{} {at} its {} line{goes}", o.what, usd(o.line)),
        &format!(
            "{} is spent or set aside.{}",
            usd(o.spent),
            span(was, multiple)
        ),
        &then,
    );
    detailed(&said, &[&format!("`{}`", o.key)])
}

/// Said beside a multiple when others were passed with it since the last word: one notice stands for them all.
pub(crate) fn span(was: u64, multiple: u64) -> String {
    match multiple > was + 1 {
        true => format!(
            " This is one word for {} to {multiple} times the line.",
            was + 1
        ),
        false => String::new(),
    }
}

/// What the owner was told of one setting's line, a META record written in the frame of the post: a restart repeats nothing, and
/// a post that was not written is not marked.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
struct LineTold {
    /// The day it is for. Another day's says nothing of this one.
    scope: String,
    line: Micros,
    multiple: u64,
    /// The stop he was told of; 0 none.
    stopped: Micros,
}

/// The META key of what was told of the line `key`.
fn told_key(key: &str) -> String {
    format!("line.told.{key}")
}

impl Outbox {
    /// Tell the owner a line was passed: once at the line and once at each further multiple of it. Nothing under it.
    pub fn notify_over(&self, o: Over<'_>) -> bool {
        let multiple = o.spent.checked_div(o.line).unwrap_or(0);
        self.tell_line(&o, |told| {
            let text =
                (multiple > told.multiple).then(|| over_text(&o, told.multiple, multiple))?;
            told.multiple = multiple;
            Some(text)
        })
    }

    /// Tell the owner that the work under a day's line has stopped: its next step, `need`, would pass the stop. Once a day.
    pub fn notify_line_stopped(&self, o: Over<'_>, need: Micros) -> bool {
        use crate::owner_note::{could_cost, detailed, money, note};
        let usd = theseus_kernel::micros_to_usd;
        self.tell_line(&o, |told| {
            if told.stopped == o.stop {
                return None;
            }
            told.stopped = o.stop;
            let said = note(
                Kind::Fyi,
                &format!("{} has stopped", o.what),
                &format!(
                    "{} is spent or set aside, and it stops at {}; the next step {}.",
                    money(usd(o.spent)),
                    money(usd(o.stop)),
                    could_cost(usd(need))
                ),
                "It goes on tomorrow by itself.",
            );
            Some(detailed(&said, &[&format!("`{}`", o.key)]))
        })
    }

    /// Post what `say` makes of what was told of the line today, with the mark `say` leaves, in one frame.
    fn tell_line(&self, o: &Over<'_>, say: impl FnOnce(&mut LineTold) -> Option<String>) -> bool {
        let written = theseus_store::blocking(|| -> anyhow::Result<bool> {
            let _one = self.lines_told();
            let key = told_key(o.key);
            let held: Option<LineTold> = self.told_record(&key)?;
            let mut told = held
                .filter(|t| t.scope == o.scope && t.line == o.line)
                .unwrap_or_else(|| LineTold {
                    scope: o.scope.to_string(),
                    line: o.line,
                    ..LineTold::default()
                });
            let Some(text) = say(&mut told) else {
                return Ok(false);
            };
            let (a, mut frame) = self.stage_line(text)?;
            frame.push(theseus_store::NewRecord::json(
                theseus_store::kinds::META,
                Some(&key),
                &told,
            )?);
            self.told_frame(&frame)?;
            self.posted(&a);
            Ok(true)
        });
        written.unwrap_or_else(|e| {
            tracing::warn!(key = o.key, error = %format!("{e:#}"), "a line's notice was not written");
            false
        })
    }

    /// A line's post, staged for the caller's frame, so a mark that says it was told rides the post's own append;
    /// `Outbox::posted` once the frame is written.
    pub fn stage_line(
        &self,
        text: String,
    ) -> anyhow::Result<(theseus_kernel::Action, Vec<theseus_store::NewRecord>)> {
        let body =
            json!({"kind": "spend_ceiling", "text": text, crate::outbox::ANNOUNCE_KEY: true});
        self.stage_to_operator(None, body)
    }
}

/// The local day, a scope for a rule that speaks once a day.
pub fn today() -> String {
    crate::owner_note::day(theseus_protocol::now_unix_ms())
}

/// The notice (issue 163): what was stopped, by its name; what was spent and, apart, what the next step could have cost; what
/// follows; and last the rule, its setting and any id.
pub fn text(n: &Notice<'_>) -> String {
    use crate::owner_note::{could_cost, detailed, money, note};
    let sp = n.rule.spec();
    let (period, limit) = (n.rule.period(), money(n.limit_usd));
    let is = match n.or_held {
        true => "is spent or set aside",
        false => "is spent",
    };
    let spent = match n.spent_usd {
        s if s > 0.0 => format!("{} of {limit}{period} {is}", money(s)),
        _ => format!("Nothing of its {limit}{period} is spent"),
    };
    let next = match n.next_usd {
        c if c > 0.0 => format!("; the next step {}", could_cost(c)),
        _ => String::new(),
    };
    let then = [n.more, sp.then].map(str::trim).join(" ");
    let kind = if n.rule.background() {
        Kind::Fyi
    } else {
        Kind::Alert
    };
    let said = match n.said {
        // The setting is on the last line.
        Some((title, what, then)) => note(kind, title, &without_settings(what), then),
        None => note(
            kind,
            &sp.stopped.replace("{}", n.name),
            &format!("{spent}{next}."),
            then.trim(),
        ),
    };
    detailed(
        &said,
        &[
            &format!("rule {}", sp.id),
            &format!("`{}`", n.key.unwrap_or(sp.key)),
            n.ids,
        ],
    )
}

/// Words that end by naming their setting in brackets, without it.
fn without_settings(s: &str) -> String {
    s.split(" (`[").next().unwrap_or(s).to_string()
}

/// A rule notice's post: an announcement when the rule bounds background work ([`Rule::background`]).
pub fn body_of(n: &Notice<'_>) -> serde_json::Value {
    let mut body = json!({
        "kind": "spend_ceiling",
        "text": text(n),
    });
    if n.rule.background() {
        body[crate::outbox::ANNOUNCE_KEY] = true.into();
    }
    body
}

/// One notice: the rule, its limit, what was spent under it and what the next step could have cost (0 when no step was
/// refused), the scope it speaks once for (a day, a branch, a session: the caller's word), and what was stopped.
#[derive(Default)]
pub struct Notice<'a> {
    pub rule: Rule,
    pub limit_usd: f64,
    pub spent_usd: f64,
    /// `spent_usd` counts what is set aside for work that still runs, and may cost less.
    pub or_held: bool,
    pub next_usd: f64,
    pub scope: &'a str,
    /// The name of what was stopped, as the owner knows it (`Spec::stopped`'s `{}`).
    pub name: &'a str,
    /// A sentence of this stop's own, before what follows from the rule.
    pub more: &'a str,
    /// The setting that bound, where it is not the rule's own.
    pub key: Option<&'a str>,
    /// An id, for the last line.
    pub ids: &'a str,
    /// The title, what happened and what to do, for a stop whose figures want words of their own.
    pub said: Option<(&'a str, &'a str, &'a str)>,
}

impl Outbox {
    /// Tell the owner a rule stopped, refused or skipped, once for the
    /// notice's scope, so a rule that trips on every call speaks once.
    /// Returns whether a post was written. A post that cannot be written is
    /// logged and never changes what the rule did.
    pub fn notify_rule(&self, session: Option<&str>, n: Notice<'_>) -> bool {
        if !self.rule_first(n.rule, n.scope) {
            return false;
        }
        let body = body_of(&n);
        match self.to_operator(session, body) {
            Ok(_) => true,
            Err(e) => {
                tracing::warn!(rule = n.rule.spec().id, error = %format!("{e:#}"), "rule notice was not written");
                false
            }
        }
    }
}

impl Outbox {
    /// [`Outbox::notify_rule`]'s post staged for the caller's frame, so a
    /// mark that says the rule was told can ride the post's own `append`
    /// (theseus-3i6d1). `None` when this run has told the scope already;
    /// `Outbox::posted` once the caller's frame is written.
    pub fn stage_rule(
        &self,
        session: Option<&str>,
        n: Notice<'_>,
    ) -> anyhow::Result<Option<(theseus_kernel::Action, Vec<theseus_store::NewRecord>)>> {
        if !self.rule_first(n.rule, n.scope) {
            return Ok(None);
        }
        let body = body_of(&n);
        self.stage_to_operator(session, body).map(Some)
    }

    /// A judge replay or backfill refused on its estimate (D11): told every
    /// time, since each is an operator's own act.
    pub fn notify_estimate_refused(&self, what: &str, limit_usd: f64, estimate_usd: f64) {
        let scope = format!("{what}:{}", theseus_protocol::now_unix_ms());
        self.notify_rule(
            None,
            Notice {
                rule: Rule::D11,
                limit_usd,
                next_usd: estimate_usd,
                scope: &scope,
                name: what,
                ..Notice::default()
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use proc_macro2::{Delimiter, TokenStream, TokenTree};

    use super::*;

    fn sources() -> Vec<(std::path::PathBuf, String)> {
        let mut out = Vec::new();
        let mut todo = vec![std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src")];
        while let Some(d) = todo.pop() {
            for e in std::fs::read_dir(&d).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    todo.push(p);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    out.push((p.clone(), std::fs::read_to_string(&p).unwrap()));
                }
            }
        }
        out
    }

    #[test]
    fn the_text_names_the_rule_and_the_figure() {
        let t = text(&Notice {
            rule: Rule::D1,
            limit_usd: 2.0,
            spent_usd: 1.9,
            next_usd: 0.41,
            ..Notice::default()
        });
        let last = t.lines().last().unwrap();
        assert!(last.contains("rule D1"), "{t}");
        assert!(last.contains("limit_usd_per_day"), "{t}");
        assert!(
            t.contains("$1.90 of $2.00 a day is spent; the next step could have cost up to $0.41."),
            "{t}"
        );
        assert!(crate::owner_note::is_headed(&t), "{t}");
    }

    /// What was never spent is not said as spent, and no rule leads with its number or its setting (issue 163).
    #[test]
    fn every_rule_says_first_what_happened() {
        for sp in RULES {
            let t = text(&Notice {
                rule: sp.rule,
                limit_usd: 0.1,
                next_usd: 2.7968,
                name: "Chart the reef",
                ids: "task e4265f",
                ..Notice::default()
            });
            assert_eq!(crate::owner_note::jargon(&t), None, "{}: {t}", sp.id);
            assert!(t.contains("Nothing of its $0.10"), "{t}");
            assert!(t.contains("could have cost up to $2.80"), "{t}");
            assert!(!t.contains("{}"), "{t}");
            assert!(t.ends_with(" · task e4265f"), "{t}");
        }
    }

    /// Issue 100: a rule that bounds background work speaks by an FYI that announces (to the
    /// announcement place when one is bound); a session's hard stop, an operator's own replay, an
    /// audit and the AWS month stay Alerts, with no announce key, in the owner's DM.
    #[test]
    fn a_background_rule_announces_an_fyi_and_the_rest_stay_alerts_in_the_dm() {
        use crate::owner_note::{kind_of, Kind};
        let dm = [
            Rule::A4,
            Rule::D11,
            Rule::D12,
            Rule::D13,
            Rule::D16,
            Rule::D17,
            Rule::F1,
        ];
        for sp in RULES {
            let n = Notice {
                rule: sp.rule,
                limit_usd: 1.0,
                spent_usd: 1.5,
                scope: "today",
                ..Notice::default()
            };
            let body = body_of(&n);
            let head = kind_of(body["text"].as_str().unwrap());
            if dm.contains(&sp.rule) {
                assert!(!sp.rule.background(), "{}", sp.id);
                assert_eq!(head, Some(Kind::Alert), "{}", sp.id);
                assert!(body.get(crate::outbox::ANNOUNCE_KEY).is_none(), "{}", sp.id);
                assert!(!crate::outbox::announces(&body), "{}", sp.id);
            } else {
                assert!(sp.rule.background(), "{}", sp.id);
                assert_eq!(head, Some(Kind::Fyi), "{}", sp.id);
                assert!(crate::outbox::announces(&body), "{}", sp.id);
            }
        }
        // A replay's stop goes to the notify channel.
        let d18 = text(&Notice {
            rule: Rule::D18,
            limit_usd: 3.0,
            spent_usd: 3.1,
            ..Notice::default()
        });
        assert!(
            d18.starts_with(
                "ℹ️ FYI · A replay of a past turn stopped at what one replay may cost\n"
            ),
            "{d18}"
        );
    }

    fn trees(stream: TokenStream) -> Vec<TokenTree> {
        stream.into_iter().collect()
    }

    /// `Rule::<Name>` as `src` spells it, each name read to the end of its
    /// identifier and compared whole.
    fn spelled(src: &[TokenTree], out: &mut BTreeSet<String>) {
        for (i, t) in src.iter().enumerate() {
            match t {
                TokenTree::Group(g) => spelled(&trees(g.stream()), out),
                TokenTree::Ident(id) if id == "Rule" => {
                    if let Some(
                        [TokenTree::Punct(a), TokenTree::Punct(b), TokenTree::Ident(name)],
                    ) = src.get(i + 1..i + 4)
                    {
                        if (a.as_char(), b.as_char()) == (':', ':') {
                            out.insert(name.to_string());
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// Whether `src` calls a function named `name`, whole.
    fn calls(src: &[TokenTree], name: &str) -> bool {
        src.iter().enumerate().any(|(i, t)| match t {
            TokenTree::Group(g) => calls(&trees(g.stream()), name),
            TokenTree::Ident(id) => {
                id == name
                    && matches!(src.get(i + 1),
                        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis)
            }
            _ => false,
        })
    }

    /// The rules `src` routes: those a function spells that also calls
    /// `notify_rule`, and D11 where a function calls its helper (which names
    /// the rule once). Read as Rust tokens, so a string or a comment that
    /// names a rule is no site, and a name is never found inside a longer one.
    fn routed(src: &[TokenTree], out: &mut BTreeSet<String>) {
        for (i, t) in src.iter().enumerate() {
            match t {
                TokenTree::Group(g) => routed(&trees(g.stream()), out),
                // `fn name`, not a `fn(..)` type; a body ends at its braces, a bodiless one at `;`.
                TokenTree::Ident(id)
                    if id == "fn" && matches!(src.get(i + 1), Some(TokenTree::Ident(_))) =>
                {
                    let body = src[i + 1..]
                        .iter()
                        .take_while(|t| !matches!(t, TokenTree::Punct(p) if p.as_char() == ';'))
                        .find_map(|t| match t {
                            TokenTree::Group(g) if g.delimiter() == Delimiter::Brace => {
                                Some(trees(g.stream()))
                            }
                            _ => None,
                        });
                    let Some(body) = body else { continue };
                    if calls(&body, "notify_rule") || calls(&body, "stage_rule") {
                        spelled(&body, out);
                    }
                    if calls(&body, "notify_estimate_refused") {
                        out.insert("D11".to_string());
                    }
                }
                _ => {}
            }
        }
    }

    fn routed_by(src: &str) -> BTreeSet<String> {
        let stream: TokenStream = src.parse().unwrap_or_else(|e| panic!("does not lex: {e}"));
        let mut out = BTreeSet::new();
        routed(&trees(stream), &mut out);
        out
    }

    /// What this census proves: for every rule not in `EXEMPT`, some function
    /// in the crate's source calls `notify_rule` or `stage_rule` and spells the
    /// rule whole, and no exempt rule has such a site. A source census only.
    /// What it does not prove: that the call is reached. Removing the *call* to
    /// a function that holds the `notify_rule` call, and keeping the function,
    /// leaves this test green (the compiler says only `dead_code`); a planted
    /// revert like that was caught by the behaviour test alone. Two rules
    /// have a behaviour test that reads the staged post and asserts its text:
    /// F1 (`aws::month_warn::tests`) and A4 (`tests_money`); D14
    /// is read by `tests_routines::a_skipped_run_names_its_rule`.
    /// The other rules rest on this census alone.
    #[test]
    fn every_rule_is_routed() {
        assert_eq!(
            RULES.len(),
            19,
            "the table has every id of the spending table"
        );
        let mut seen = BTreeSet::new();
        for (p, src) in sources()
            .iter()
            .filter(|(p, _)| !p.ends_with("rule_notice.rs"))
        {
            let stream: TokenStream = src
                .parse()
                .unwrap_or_else(|e| panic!("{} does not lex: {e}", p.display()));
            routed(&trees(stream), &mut seen);
        }
        let (mut count, mut missing) = (0, Vec::new());
        for sp in RULES {
            let name = format!("{:?}", sp.rule);
            if let Some((_, why)) = EXEMPT.iter().find(|(r, _)| *r == sp.rule) {
                assert!(why.len() > 20, "{} is exempt without a reason", sp.id);
                assert!(
                    !seen.contains(&name),
                    "rule {} has a notify_rule site now: delete its EXEMPT entry",
                    sp.id
                );
                continue;
            }
            match seen.contains(&name) {
                true => count += 1,
                false => missing.push(format!("{} ({})", sp.id, sp.stopped)),
            }
        }
        assert!(missing.is_empty(), "no notify_rule site: {missing:?}");
        assert_eq!(count, RULES.len() - EXEMPT.len());
    }

    /// The reader's own holds: `every_rule_is_routed` was once satisfied by
    /// `Rule::D10` for D1 (a `contains`), so the planted removal of D1's one
    /// site went unseen. Every rule that is the start of a longer one is
    /// tried against each longer one.
    #[test]
    fn a_rule_is_never_routed_by_a_longer_name() {
        let mut pairs = 0;
        for short in RULES {
            for long in RULES {
                let (a, b) = (format!("{:?}", short.rule), format!("{:?}", long.rule));
                if a == b || !b.starts_with(&a) {
                    continue;
                }
                pairs += 1;
                let src = format!(
                    "fn f(o: &Outbox) {{ o.notify_rule(None, Notice {{ rule: crate::rule_notice::Rule::{b} }}); }}"
                );
                let got = routed_by(&src);
                assert!(got.contains(&b), "{b} is a site: {got:?}");
                assert!(!got.contains(&a), "{a} found inside {b}: {got:?}");
            }
        }
        assert_eq!(
            pairs, 8,
            "D1 begins D10 to D18, and no other rule begins another"
        );
    }

    #[test]
    fn a_site_is_a_call_that_spells_the_rule() {
        let site = "fn f(o: &Outbox) { o.notify_rule(None, Notice { rule: crate::rule_notice::Rule::D1 }); }";
        assert_eq!(routed_by(site), BTreeSet::from(["D1".to_string()]));
        let staged = "fn f(o: &Outbox) { o.stage_rule(None, Notice { rule: crate::rule_notice::Rule::F1 }); }";
        assert_eq!(routed_by(staged), BTreeSet::from(["F1".to_string()]));
        for (why, src) in [
            (
                "a string and a comment are not code",
                "fn f(o: &Outbox) { o.notify_rule(None, n); let _ = \"Rule::D1\"; /* Rule::D1 */ } // Rule::D1",
            ),
            (
                "a mention beside another function's call is not a call",
                "fn f() -> Rule { Rule::D1 } fn g(o: &Outbox) { o.notify_rule(None, n); }",
            ),
            (
                "a longer function name is another function",
                "fn f(o: &Outbox) { o.not_notify_rule(Rule::D1); }",
            ),
            (
                "a longer name than stage_rule is another function",
                "fn f(o: &Outbox) { o.not_stage_rule(None, Notice { rule: Rule::F1 }); }",
            ),
            (
                "a name of another type is another name",
                "fn f(o: &Outbox) { o.notify_rule(None, Notice { rule: PlaceRule::D1 }); }",
            ),
            (
                "a bodiless declaration is no site",
                "trait T { fn f(o: &Outbox) -> Rule; } const R: Rule = Rule::D1;",
            ),
        ] {
            assert!(routed_by(src).is_empty(), "{why}: {:?}", routed_by(src));
        }
        let helper =
            "impl X { fn f(&self) { self.outbox.notify_estimate_refused(\"replay\", 1.0, 2.0); } }";
        assert_eq!(routed_by(helper), BTreeSet::from(["D11".to_string()]));
        // A site nested in an impl, a closure and a macro is still found.
        let nested = "impl X { fn f(&self) { let g = || { m!(self.o.notify_rule(None, Notice { rule: Rule::D6 })) }; } }";
        assert_eq!(routed_by(nested), BTreeSet::from(["D6".to_string()]));
    }

    /// A day's line is told once at each multiple across a restart, a post that was not written is told by the next, and the
    /// stop is told once; another day begins afresh.
    #[test]
    fn a_lines_notices_outlive_a_restart() {
        let r = crate::tests_day_ceiling::rig(vec![], |_| {});
        let start = || Outbox::new(r.core.store.clone(), r.core.kernel.clone());
        let over = |scope: &'static str, spent| Over {
            what: "Today's writing of Theseus's own notes",
            scope,
            key: "[initiative] day_usd",
            line: 1_000_000,
            spent,
            stop: 5_000_000,
        };
        let o = start();
        r.core.store.fail_plain_frame(|_| true);
        assert!(!o.notify_over(over("d1", 1_200_000)), "not written");
        assert!(o.notify_over(over("d1", 1_300_000)), "so not told");
        assert!(!o.notify_over(over("d1", 1_900_000)));
        let o = start();
        assert!(
            !o.notify_over(over("d1", 1_950_000)),
            "a restart repeats nothing"
        );
        assert!(o.notify_over(over("d1", 4_000_000)));
        assert!(o.notify_line_stopped(over("d1", 4_900_000), 200_000));
        assert!(!start().notify_line_stopped(over("d1", 4_900_000), 200_000));
        assert!(start().notify_over(over("d2", 1_000_000)), "a new day");
        let said: Vec<String> = (r
            .core
            .outbox
            .open_for(crate::outbox::OPERATOR_TARGET)
            .iter())
        .map(|a| {
            crate::outbox::body_of(a)["text"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect();
        let has = |w: &str| said.iter().any(|t| t.contains(w));
        assert!(
            has("is at 4 times its $1.00 line, and goes on"),
            "{said:#?}"
        );
        assert!(has("2 to 4 times the line"), "{said:#?}");
        assert!(has("It stops at $5.00."), "{said:#?}");
        assert!(has("notes has stopped"), "{said:#?}");
    }

    /// Money that is only held is not said to be spent, and a tool that used exactly what it may did not cost more than that.
    #[test]
    fn what_is_held_is_not_said_to_be_spent() {
        let held = |rule, or_held| {
            text(&Notice {
                rule,
                limit_usd: 10.0,
                spent_usd: 6.0,
                or_held,
                next_usd: 6.0,
                name: "self/tide",
                ..Notice::default()
            })
        };
        for rule in [Rule::D2, Rule::D3, Rule::D1] {
            let t = held(rule, true);
            assert!(
                t.contains(" is spent or set aside; the next step could have cost up to $6.00."),
                "{t}"
            );
        }
        let t = held(Rule::D7, false);
        assert!(t.contains("$6.00 of $10.00 a day is spent; "), "{t}");
        assert!(
            t.contains("If you asked for it just now, ask again then."),
            "{t}"
        );
        let used = text(&Notice {
            rule: Rule::D4,
            limit_usd: 1.0,
            spent_usd: 1.0,
            name: "tide-check",
            ..Notice::default()
        });
        assert!(
            used.contains("$1.00 of $1.00 is spent.\nWhat one new tool may cost is used up."),
            "{used}"
        );
    }
}

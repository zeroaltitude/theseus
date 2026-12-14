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

use crate::outbox::Outbox;
use crate::owner_note::{note, Kind};

/// A rule of the spending table that stops, refuses or skips.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    /// The hard multiple of a session's limit.
    A4,
    /// Jev's shadow day budget.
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
    /// Project reviews' run and month.
    D15,
    /// The owner card job, per day (an estimate).
    D16,
    /// Thread import, per day: the importer is gone (2026-11-21), the row stays
    /// in the spending table (`EXEMPT`).
    D17,
    /// Route-bench replay, per day and whole.
    D18,
    /// The AWS month.
    F1,
}

/// What the rule did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Stopped,
    Refused,
    Skipped,
}

impl Outcome {
    fn past(self) -> &'static str {
        match self {
            Outcome::Stopped => "stopped",
            Outcome::Refused => "refused",
            Outcome::Skipped => "skipped",
        }
    }
}

/// One rule's identity: its id, what it limits, its config key.
pub struct Spec {
    pub rule: Rule,
    pub id: &'static str,
    pub what: &'static str,
    pub key: &'static str,
}

const fn s(rule: Rule, id: &'static str, what: &'static str, key: &'static str) -> Spec {
    Spec {
        rule,
        id,
        what,
        key,
    }
}

/// Every rule, once.
pub const RULES: &[Spec] = &[
    s(
        Rule::A4,
        "A4",
        "a session's hard stop",
        "[kernel] spend_limit_hard_multiple",
    ),
    s(
        Rule::D1,
        "D1",
        "the day's budget for Theseus's practice judgments",
        "[judge] shadow_limit_usd_per_day",
    ),
    s(
        Rule::D2,
        "D2",
        "self-improvement's branch budget",
        "[self.budget] branch_usd",
    ),
    s(
        Rule::D3,
        "D3",
        "self-improvement's day budget",
        "[self.budget] day_usd",
    ),
    s(Rule::D4, "D4", "minting a tool", "[self.mint] usd"),
    s(Rule::D5, "D5", "sealing an item", "[self.sealed] item_usd"),
    s(
        Rule::D6,
        "D6",
        "initiative's day budget",
        "[initiative] day_usd",
    ),
    s(
        Rule::D7,
        "D7",
        "consolidation's day budget",
        "[memory] synth_limit_usd_per_day",
    ),
    s(
        Rule::D8,
        "D8",
        "the people sweep's day budget",
        "[people] sweep_usd_per_day",
    ),
    s(
        Rule::D9,
        "D9",
        "the ontology sweep's day budget",
        "[ontology] sweep_usd_per_day",
    ),
    s(
        Rule::D10,
        "D10",
        "the judge's learning writer",
        "[judge.learn] writer_limit_usd_per_day",
    ),
    s(
        Rule::D11,
        "D11",
        "one judge replay or backfill",
        "[judge] replay_limit_usd",
    ),
    s(
        Rule::D12,
        "D12",
        "one judge audit",
        "[judge] audit_limit_usd",
    ),
    s(
        Rule::D13,
        "D13",
        "an MCP-opened session's limit",
        "[mcp_server] spend_limit_usd",
    ),
    s(
        Rule::D14,
        "D14",
        "a routine's own budget",
        "theseus routine update <id> --month <usd>",
    ),
    s(
        Rule::D15,
        "D15",
        "a project review's budget",
        "[projects] review_run_usd / review_month_usd",
    ),
    s(
        Rule::D16,
        "D16",
        "the owner card job's day budget",
        "[card] day_usd",
    ),
    s(
        Rule::D17,
        "D17",
        "thread import's day budget",
        "[threads] import_day_usd",
    ),
    s(
        Rule::D18,
        "D18",
        "route-bench replay",
        "[route_bench] replay_day_usd / whole_usd",
    ),
    s(
        Rule::F1,
        "F1",
        "the AWS month",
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
                | Rule::D15
                | Rule::D18
        )
    }

    pub fn spec(self) -> &'static Spec {
        RULES
            .iter()
            .find(|r| r.rule == self)
            .expect("every rule is in RULES")
    }
}

/// The local day, a scope for a rule that speaks once a day.
pub fn today() -> String {
    crate::owner_note::day(theseus_protocol::now_unix_ms())
}

fn usd(v: f64) -> String {
    format!("${v:.2}")
}

/// The notice: the rule's id and name, what it did, the limit, the figure
/// that tripped it, and the config key to change. `detail` names the thing
/// stopped (a branch, a run), or is empty.
pub fn text(rule: Rule, outcome: Outcome, limit_usd: f64, figure_usd: f64, detail: &str) -> String {
    let sp = rule.spec();
    let title = format!("Rule {} {} {}", sp.id, outcome.past(), sp.what);
    let trigger = format!(
        "{} against a limit of {} (`{}`)",
        usd(figure_usd),
        usd(limit_usd),
        sp.key
    );
    let body = if detail.is_empty() {
        "Nothing else changed: the rule did what it always does, and this tells you.".to_string()
    } else {
        format!("{detail}\nThe rule did what it always does; this tells you.")
    };
    let kind = if rule.background() {
        Kind::Fyi
    } else {
        Kind::Alert
    };
    note(kind, &title, &trigger, &body)
}

/// A rule notice's post: an announcement when the rule bounds background work ([`Rule::background`]).
pub fn body_of(n: &Notice<'_>) -> serde_json::Value {
    let mut body = json!({
        "kind": "spend_ceiling",
        "text": text(n.rule, n.outcome, n.limit_usd, n.figure_usd, n.detail),
    });
    if n.rule.background() {
        body[crate::outbox::ANNOUNCE_KEY] = true.into();
    }
    body
}

/// One notice: the rule, what it did, the limit and the figure that tripped
/// it, the scope it speaks once for (a day, a branch, a session: the
/// caller's word), and what was stopped (see [`text`]).
pub struct Notice<'a> {
    pub rule: Rule,
    pub outcome: Outcome,
    pub limit_usd: f64,
    pub figure_usd: f64,
    pub scope: &'a str,
    pub detail: &'a str,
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
        let detail = format!("The {what} was refused on its estimate before anything was sent.");
        self.notify_rule(
            None,
            Notice {
                rule: Rule::D11,
                outcome: Outcome::Refused,
                limit_usd,
                figure_usd: estimate_usd,
                scope: &scope,
                detail: &detail,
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
        let t = text(Rule::D1, Outcome::Skipped, 2.0, 2.31, "a judgment");
        assert!(t.contains("Rule D1 skipped"), "{t}");
        assert!(t.contains("$2.31") && t.contains("$2.00"), "{t}");
        assert!(t.contains("shadow_limit_usd_per_day"), "{t}");
        assert!(crate::owner_note::is_headed(&t), "{t}");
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
                outcome: Outcome::Stopped,
                limit_usd: 1.0,
                figure_usd: 1.5,
                scope: "today",
                detail: "",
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
        // The owner's example: "Rule D18 stopped route-bench replay" goes to the notify channel.
        let d18 = text(Rule::D18, Outcome::Stopped, 3.0, 3.1, "");
        assert!(
            d18.starts_with("ℹ️ FYI · Rule D18 stopped route-bench replay\n"),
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
    /// F1 (`aws::month_warn::tests`) and A4 (`tests_money`); D14 and D15
    /// are read by `tests_routines::a_skipped_run_names_d14_for_a_routine_and_d15_for_a_review`.
    /// The other rules rest on this census alone.
    #[test]
    fn every_rule_is_routed() {
        assert_eq!(
            RULES.len(),
            20,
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
                false => missing.push(format!("{} ({})", sp.id, sp.what)),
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
                    "fn f(o: &Outbox) {{ o.notify_rule(None, Notice {{ rule: crate::rule_notice::Rule::{b}, outcome: Outcome::Skipped }}); }}"
                );
                let got = routed_by(&src);
                assert!(got.contains(&b), "{b} is a site: {got:?}");
                assert!(!got.contains(&a), "{a} found inside {b}: {got:?}");
            }
        }
        assert_eq!(
            pairs, 9,
            "D1 begins D10 to D18, and no other rule begins another"
        );
    }

    #[test]
    fn a_site_is_a_call_that_spells_the_rule() {
        let site = "fn f(o: &Outbox) { o.notify_rule(None, Notice { rule: crate::rule_notice::Rule::D1, outcome }); }";
        assert_eq!(routed_by(site), BTreeSet::from(["D1".to_string()]));
        let staged = "fn f(o: &Outbox) { o.stage_rule(None, Notice { rule: crate::rule_notice::Rule::F1, outcome }); }";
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
}

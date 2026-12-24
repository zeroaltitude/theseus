//! A running task's budget, changed by `task.update { patch: { budget_usd } }`
//! (issue 90). The owner's word, in the turn that does it, is the authority:
//! "I'm permitting you to go to double that budget" is one act on one task,
//! and the call that does it cites his message (`said`).
//!
//! **Two ways in, and no third.**
//! - **His own words, no card** ([`by_words`]): the call cites his message in
//!   this turn's own exchange, which carries the owner's mark, typed in person
//!   in a place he is alone in, in a conversation (never a task's own session:
//!   a task cannot raise its own budget on words it was handed), with nothing
//!   from outside or another person admitted since; the message names the
//!   figure (`$18`, "18 dollars") or a factor of the task's budget it works
//!   out to ("double", "half"); and it has not authorised a change already.
//!   Every fact is read here, never taken from the call.
//! - **His yes on the card**: any other call raises the Approve button, as
//!   every owner-only act does (`Plan::authority`). A task's own call, a
//!   guest's turn, a figure his words do not name, all land here.
//!
//! **Consumed.** A message that authorised a change is spent by it: a receipt
//! (`task.budget.said.<node>`) written in the call's frame, so the same words
//! cannot raise a second budget, and capture is told the message was an act
//! asked, not a rule (`Core::settled_by_act`): it is not offered as "Keep as a
//! standing order", and an offer already made is withdrawn.
//!
//! **The change** is the kernel's (`Kernel::change_task_limit`): the task's
//! limit, its parent's carve and one `budget.limit_changed` row with the old
//! and new figures, in one frame. An open pursuit of the task keeps its own
//! budget (`pursuit.budget_micros`, where it stops to ask), which follows in
//! the same frame. The task's notice thresholds follow the new limit
//! (`SpendMarks`, which re-arms when a limit moves).

use serde::Deserialize;
use serde_json::{json, Value};
use theseus_kernel::{micros_to_usd, usd, usd_to_micros, Micros};
use theseus_memory::gate::Present;
use theseus_store::{kinds, NewRecord, Store as _};
use theseus_tools::parse;

use super::tools::{cas, locked, Done};
use super::words::{Evidence, Records};
use super::TaskRecord;
use crate::exchange::OWNER;
use crate::toolrun::TurnCtx;

/// A spent message's receipt: `task.budget.said.<node>`.
pub const SAID_PREFIX: &str = "task.budget.said.";

/// What a change of the budget was about to do, written before the kernel's frame commits: a call run
/// again after a crash between the frame and the receipt finds the limit already at its figure, and this
/// says what it was before, so his words are read against the figure he heard and not the one now.
const PENDING_PREFIX: &str = "task.budget.pending.";

/// Whether a `task.update` call changes a task's budget.
pub fn is_budget(input: &Value) -> bool {
    input.pointer("/patch/budget_usd").is_some()
}

/// The card's words for a budget change: before it, in the owner's terms.
pub fn authority_of(input: &Value) -> Option<String> {
    let id = input.get("id")?.as_str()?;
    let to = input.pointer("/patch/budget_usd")?.as_f64()?;
    Some(format!(
        "changing task {id}'s budget to {} is the owner's to accept",
        usd(usd_to_micros(to))
    ))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct In {
    id: String,
    version: u64,
    patch: Patch,
    #[serde(default)]
    said: Option<String>,
    #[serde(default, rename = "kind")]
    _kind: Option<Value>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Patch {
    budget_usd: f64,
}

fn read_in(input: &Value) -> Result<(In, Micros), String> {
    let i: In = parse(input).map_err(|e| {
        format!("{e}: a budget changes alone, `patch` holding only `budget_usd`; send other edits as another call")
    })?;
    let to = usd_to_micros(i.patch.budget_usd);
    if !i.patch.budget_usd.is_finite() || to == 0 {
        return Err(format!(
            "budget_usd must be more than $0, not {}",
            i.patch.budget_usd
        ));
    }
    Ok((i, to))
}

/// What a card shows of the change: the task, its title, the budget now and
/// after. None for a call that is no budget change, or whose task cannot be
/// read (its run refuses it).
pub fn change_of(
    store: &crate::store::Store,
    input: &Value,
) -> Option<theseus_protocol::tasks::TaskChange> {
    let (i, to) = read_in(input).ok()?;
    let all = super::all(store).ok()?;
    let rec = super::resolve(&all, &i.id).ok()?;
    // A budget is a run's: a task with none is not named on a card.
    rec.session.as_ref()?;
    let now = super::execution_of(rec)
        .and_then(|e| {
            store
                .inner()
                .latest_by_key(kinds::EXECUTION, &e)
                .ok()
                .flatten()
        })
        .and_then(|r| r.decode::<theseus_kernel::Execution>().ok())
        .map_or_else(
            || "its budget now".to_string(),
            |e| usd(e.budget.limit_micros),
        );
    Some(theseus_protocol::tasks::TaskChange {
        task: rec.id.clone(),
        title: rec.title.clone(),
        field: "budget".into(),
        before: now,
        after: usd(to),
    })
}

/// Why a change keeps the card: what [`by_words`] could not prove.
pub type Why = &'static str;

/// The message the change rests on, when his own words in this turn do the
/// whole of it; why not otherwise.
pub fn by_words(tc: &TurnCtx<'_>, input: &Value) -> Result<String, Why> {
    let (i, to) = read_in(input).map_err(|_| "the call is not one budget change")?;
    let said = i
        .said
        .as_deref()
        .ok_or("the call cites no message of his")?;
    let ev = Records::of(tc);
    let said = said_node(&ev, said).ok_or("the call cites no message of this turn's own")?;
    let said = said.as_str();
    let all = super::all(tc.store).map_err(|_| "the task graph cannot be read")?;
    let rec = super::resolve(&all, &i.id).map_err(|_| "the call does not name one task")?;
    let now = limit_of(tc, rec).ok_or("the task has no running session")?;
    sole_task(tc, rec)?;
    if ev.is_task() {
        return Err("a task's own session never changes a budget on words");
    }
    if tc.others_turn() {
        return Err("this turn is another participant's");
    }
    if ev.outside() {
        return Err("text from outside was read since his last message");
    }
    let mark = match ev.mark(said) {
        Ok(Some(m)) if m.node == said => m,
        _ => return Err("the message carries no owner's mark"),
    };
    if !mark.in_person || mark.person().as_deref() != Some(OWNER) {
        return Err("the message is not the owner's own, in person");
    }
    let current = match ev.exchange() {
        Ok(Some(ex)) => {
            ex.session_id == ev.session()
                && mark.ran_session == ev.session()
                && (ex.ask.as_deref() == Some(said) || ex.messages.iter().any(|m| m == said))
        }
        _ => false,
    };
    if !current {
        return Err("the message is not one of this turn's own");
    }
    // A message he sent after it may take it back: only the last of the exchange is a yes.
    let last = match ev.exchange() {
        Ok(Some(ex)) => ex.messages.last().cloned().or(ex.ask),
        _ => None,
    };
    if last.as_deref() != Some(said) {
        return Err("he said more after that message");
    }
    if spent(tc, said) {
        return Err("that message has authorised a change already");
    }
    if ev.present(&mark) != Present::OwnerAlone {
        return Err("the owner is not alone in this place");
    }
    let his = match ev.text(said) {
        Ok(Some(t)) => t,
        _ => return Err("the message's words cannot be read"),
    };
    // A crash between the kernel's change and its receipt leaves the limit at the figure asked for:
    // his words are then read against the limit they were about, and the call is run to its end.
    let now = read_against(now, to, pending(tc, said, &rec.id));
    match grants(&his) && names(&his, to, now) {
        true => Ok(said.to_string()),
        false => Err("his message does not name that figure"),
    }
}

/// The message of this turn's own exchange the call cites: its node id, or a
/// quote of its words, which only one message holds.
fn said_node(ev: &Records<'_>, said: &str) -> Option<String> {
    let ex = ev.exchange().ok().flatten()?;
    let nodes: std::collections::BTreeSet<String> =
        ex.ask.iter().chain(ex.messages.iter()).cloned().collect();
    if nodes.contains(said.trim()) {
        return Some(said.trim().to_string());
    }
    let quote = said.trim();
    if quote.chars().count() < 8 {
        return None;
    }
    let mut hits = nodes
        .iter()
        .filter(|n| ev.text(n).ok().flatten().is_some_and(|t| t.contains(quote)));
    match (hits.next(), hits.next()) {
        (Some(one), None) => Some(one.clone()),
        _ => None,
    }
}

/// His words are about this task: it is this conversation's own, and the only one of its tasks
/// that has not ended, so "that budget" and "it" can mean no other.
fn sole_task(tc: &TurnCtx<'_>, rec: &TaskRecord) -> Result<(), Why> {
    let id = super::execution_of(rec).ok_or("the task has no running session")?;
    let open = tc
        .kernel
        .open_tasks()
        .map_err(|_| "the open tasks cannot be read")?;
    let mine: Vec<&theseus_kernel::Execution> = open
        .iter()
        .filter(|t| t.parent.as_deref() == Some(tc.execution_id))
        .collect();
    match mine.as_slice() {
        [only] if only.id == id => Ok(()),
        _ => Err("this conversation has no one task running that his words can be about"),
    }
}

/// The task's budget as it stands: its execution's limit.
fn limit_of(tc: &TurnCtx<'_>, rec: &TaskRecord) -> Option<Micros> {
    let id = super::execution_of(rec)?;
    let e = tc.kernel.execution(&id).ok().flatten()?;
    Some(e.budget.limit_micros)
}

/// His message has authorised a budget change already, or its receipt cannot
/// be read.
fn spent(tc: &TurnCtx<'_>, node: &str) -> bool {
    !matches!(
        tc.store.get_meta::<Value>(&format!("{SAID_PREFIX}{node}")),
        Ok(None)
    )
}

/// The figure his words are read against: the limit the task has, unless a change of this message
/// to this very figure was begun and the limit is already there, a call run again after a crash,
/// when it is the limit his words were about.
pub fn read_against(now: Micros, to: Micros, pending: Option<(Micros, Micros)>) -> Micros {
    match pending {
        Some((from, was_to)) if was_to == now && was_to == to => from,
        _ => now,
    }
}

/// The change this message began for this task, when one was begun: its figures before and after.
fn pending(tc: &TurnCtx<'_>, node: &str, task: &str) -> Option<(Micros, Micros)> {
    let v = tc
        .store
        .get_meta::<Value>(&format!("{PENDING_PREFIX}{node}"))
        .ok()??;
    if v.get("task").and_then(Value::as_str) != Some(task) {
        return None;
    }
    Some((v.get("from")?.as_u64()?, v.get("to")?.as_u64()?))
}

/// Whether the message gives the budget, and does not only speak of money or ask about it. It must say
/// "budget", say it plainly (no question, nothing hypothetical, tentative, past, reported or abbreviated:
/// no "$10k"), and in one clause have a verb that gives or sets ("permit", "raise", "set", "go to"), then
/// only filler words, then the figure or the factor ("I'm permitting you to go to double that budget",
/// "set the budget to $18"); or a factor said of the budget itself ("half of that budget"). Anything else
/// goes to the card: a missed yes costs a click, a false one costs a budget.
pub fn grants(text: &str) -> bool {
    let lower = text.to_lowercase().replace(['\u{2019}', '\u{2018}'], "'");
    if lower.contains('?') {
        return false;
    }
    let all = grant_words(&lower);
    if !all.iter().any(|w| w == "budget") {
        return false;
    }
    if all
        .first()
        .is_some_and(|w| GRANT_ASKS.contains(&w.as_str()))
        || all.iter().any(|w| hedged(w))
    {
        return false;
    }
    lower
        .split(['.', ',', ';', '!', ':', '\n'])
        .any(clause_grants)
}

/// A first word that makes a sentence a question or a supposition.
const GRANT_ASKS: [&str; 21] = [
    "would", "could", "should", "might", "may", "if", "whether", "suppose", "what", "how", "why",
    "when", "can", "will", "do", "does", "did", "is", "are", "was", "were",
];

/// The words of a message: letters, digits, and the marks a figure or a contraction carries.
fn grant_words(t: &str) -> Vec<String> {
    t.split(|c: char| {
        !(c.is_alphanumeric() || c == '\'' || c == '-' || c == '$' || c == '.' || c == ',')
    })
    .map(|w| {
        w.trim_matches(|c: char| c == '.' || c == ',' || c == '-')
            .to_string()
    })
    .filter(|w| !w.is_empty())
    .collect()
}

/// Tentative, past, reported or later: not an act of his now.
fn hedged(w: &str) -> bool {
    matches!(
        w,
        "would" | "could" | "should" | "shall" | "might" | "may" | "must" | "maybe" | "perhaps"
            | "possibly" | "if" | "whether" | "suppose" | "can" | "will" | "have" | "had"
            | "has" | "been" | "next" | "later" | "tomorrow" | "want" | "wants" | "wanted"
            | "said" | "says" | "told" | "asked" | "asks" | "think" | "thinks" | "suggest"
            | "suggests" | "recommend" | "recommends" | "million" | "thousand" | "k" | "by"
    ) || w.ends_with("'d")
        || w.ends_with("'ll")
        || w.ends_with("'ve")
        // "10k", "2m": an abbreviated figure reads as the wrong one.
        || (w.trim_start_matches('$').chars().next().is_some_and(|c| c.is_ascii_digit())
            && w.ends_with(|c: char| c.is_alphabetic())
            && !matches!(
                w.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.' || c == ','),
                "x" | "usd"
            ))
}

/// A word that gives or sets.
fn gives(w: &str) -> bool {
    [
        "permit", "allow", "authoriz", "authoris", "approv", "grant", "rais", "increas", "bump",
        "lower", "reduc", "extend", "giv",
    ]
    .iter()
    .any(|p| w.starts_with(p))
        || matches!(w, "cut" | "set" | "make" | "go")
}

/// What may stand between the verb and the figure or factor: nothing that says what is being set.
fn filler(w: &str) -> bool {
    matches!(
        w,
        "it" | "that"
            | "this"
            | "its"
            | "the"
            | "your"
            | "my"
            | "a"
            | "an"
            | "budget"
            | "to"
            | "at"
            | "up"
            | "you"
            | "me"
            | "go"
            | "be"
            | "of"
            | "for"
            | "as"
            | "now"
            | "ahead"
            | "please"
    )
}

/// Whether one clause gives the budget: it says "budget", and a verb then only filler then the figure
/// or the factor, or a factor said of the budget itself.
fn clause_grants(clause: &str) -> bool {
    let w = grant_words(clause);
    if !w.iter().any(|x| x == "budget") {
        return false;
    }
    let target = |x: &str| x.starts_with('$') || factors(x).len() == 1;
    // A verb, then only filler, then the figure or factor.
    let by_verb = w.iter().enumerate().any(|(at, x)| {
        if !gives(x) {
            return false;
        }
        let rest = &w[at + 1..];
        let Some(k) = rest.iter().position(|y| !filler(y)) else {
            return false;
        };
        let y = rest[k].as_str();
        let dollars = !y.is_empty()
            && y.chars()
                .all(|c| c.is_ascii_digit() || c == '.' || c == ',')
            && rest
                .get(k + 1)
                .is_some_and(|u| matches!(u.as_str(), "dollars" | "dollar" | "usd" | "bucks"));
        target(y) || dollars
    });
    // A factor said of the budget itself: "half of that budget", "double the budget".
    let by_factor = w.iter().enumerate().any(|(at, x)| {
        if factors(x).len() != 1 {
            return false;
        }
        let mut rest = w[at + 1..].iter().map(String::as_str).peekable();
        if rest.peek() == Some(&"of") {
            rest.next();
        }
        if matches!(
            rest.peek(),
            Some(&"that" | &"this" | &"the" | &"your" | &"its" | &"my")
        ) {
            rest.next();
        }
        rest.next() == Some("budget")
    });
    by_verb || by_factor
}

/// Whether `his` names `to`: the one dollar figure it holds, to the cent, or the one factor of
/// `now` it holds, to a hundredth.
///
/// A message that says no anywhere in it names nothing ("don't double it", "no, not $18"), and a
/// yes that carries a "not" goes to the card, the safe side. So does a message with two figures
/// ("the invoice is $100; make it $18"), two different factors, or a figure and a factor: which one
/// is the budget is a thing only he can say, at the card.
pub fn names(his: &str, to: Micros, now: Micros) -> bool {
    let cent = 10_000;
    if negated(his) {
        return false;
    }
    let (mut figs, mut facs) = (figures(his), factors(his));
    figs.sort_by(f64::total_cmp);
    figs.dedup_by(|a, b| (*a - *b).abs() < 0.005);
    facs.sort_by(f64::total_cmp);
    facs.dedup();
    match (figs.as_slice(), facs.as_slice()) {
        ([f], []) => usd_to_micros(*f).abs_diff(to) <= cent,
        ([], [k]) => {
            let want = (now as f64 * k).round();
            (want - to as f64).abs() <= (want / 100.0).max(cent as f64)
        }
        _ => false,
    }
}

/// Whether `his` says that a piece of work may cost `to`: one figure and no other, no refusal, and right beside it a word
/// that makes it a bound ("for $40 at most", "up to $40", "a budget of $40"). "The $40 charge" is a thing he talks about.
pub fn caps(his: &str, to: Micros) -> bool {
    let [f] = figures(his)[..] else { return false };
    if usd_to_micros(f) != to || negated(his) {
        return false;
    }
    let low = his.to_lowercase();
    let w: Vec<&str> = (low.split_whitespace())
        .map(|x| x.trim_matches(|c: char| !(c.is_alphanumeric() || c == '$')))
        .collect();
    let bounds = |x: &&str| {
        matches!(
            *x,
            "most" | "max" | "maximum" | "budget" | "limit" | "cap" | "spend" | "tops" | "under"
        )
    };
    w.iter().enumerate().any(|(at, x)| {
        let digits = x.trim_start_matches('$');
        let bare = digits.len() == x.len();
        let unit = |u: &&str| matches!(*u, "dollars" | "dollar" | "usd" | "bucks");
        let end = at + 1 + usize::from(bare);
        if !digits.starts_with(|c: char| c.is_ascii_digit())
            || (bare && !w.get(at + 1).is_some_and(unit))
        {
            return false;
        }
        let before = &w[at.saturating_sub(2)..at];
        before == ["up", "to"]
            || before.iter().any(bounds)
            || w.iter().skip(end).take(2).any(bounds)
    })
}

/// Whether a message refuses anything: a negation, a stop, a swap.
fn negated(text: &str) -> bool {
    text.to_lowercase()
        .replace(['\u{2019}', '\u{2018}', '`', '\u{b4}'], "'")
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .any(|w| {
            w.ends_with("n't")
                || matches!(
                    w,
                    "no" | "not"
                        | "never"
                        | "nor"
                        | "without"
                        | "stop"
                        | "instead"
                        | "cancel"
                        | "dont"
                        | "wont"
                        | "cant"
                        | "cannot"
                        | "hold"
                        | "wait"
                        | "except"
                        | "but"
                        | "unless"
                        | "rather"
                )
        })
}

/// The dollar figures a message names: `$18`, `$1,000.50`, `18 dollars`,
/// `18 usd`.
pub fn figures(text: &str) -> Vec<f64> {
    let number = |s: &str| -> Option<f64> {
        let digits: String = s
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == ',')
            .filter(|c| *c != ',')
            .collect();
        let n: f64 = digits.trim_end_matches('.').parse().ok()?;
        (n.is_finite() && n > 0.0).then_some(n)
    };
    let mut out = Vec::new();
    for part in text.split('$').skip(1) {
        out.extend(number(part));
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    for w in words.windows(2) {
        let unit = w[1]
            .trim_matches(|c: char| !c.is_alphanumeric())
            .to_lowercase();
        if matches!(unit.as_str(), "dollars" | "dollar" | "usd" | "bucks") {
            out.extend(number(w[0].trim_start_matches('~')));
        }
    }
    out
}

/// The factors of a budget a message names: "double", "half".
pub fn factors(text: &str) -> Vec<f64> {
    text.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '-'))
        .filter_map(|w| match w {
            "double" | "doubled" | "twice" | "2x" => Some(2.0),
            "triple" | "tripled" | "3x" => Some(3.0),
            "quadruple" | "4x" => Some(4.0),
            "half" | "halve" | "halved" => Some(0.5),
            _ => None,
        })
        .collect()
}

/// An open pursuit's own budget, the figure it stops and asks at, follows the task's in the call's frame.
fn follow_pursuit(
    tc: &TurnCtx<'_>,
    rec: &TaskRecord,
    to: Micros,
    done: &mut Done<'_>,
) -> Result<(), String> {
    let Some(sess) = rec.session.as_deref() else {
        return Ok(());
    };
    if let Ok(Some(mut p)) = crate::pursuit::read(tc.store, sess) {
        if p.is_open() {
            p.budget_micros = to;
            done.records.push(p.record().map_err(|e| format!("{e:#}"))?);
        }
    }
    Ok(())
}

/// Run the change (the harness's side), under the task's lock and his
/// message's: the words read again, the kernel's frame, the receipt and the
/// open pursuit's budget in the call's.
pub fn run<'a>(
    core: Option<std::sync::Arc<crate::rpc::Core>>,
    tc: &TurnCtx<'a>,
    input: &Value,
    correlation_id: &str,
    approved: bool,
) -> Result<Done<'a>, String> {
    let (i, to) = read_in(input)?;
    let mut done = Done::default();
    let (lock, rec) = locked(tc, &i.id)?;
    done.locks.push(lock);
    let cited = i
        .said
        .as_deref()
        .and_then(|s| said_node(&Records::of(tc), s));
    if let Some(node) = cited.as_deref() {
        done.locks.push(super::judged::lock_said(tc, node));
    }
    cas(tc, &rec, i.version)?;
    if rec.state.is_closed() {
        return Err(format!(
            "Refused: task {} is {}; a closed task has no budget to change",
            rec.id,
            rec.state.as_str()
        ));
    }
    let Some(exec) = super::execution_of(&rec) else {
        return Err(format!(
            "Refused: task {} is a plan item, with no session working on it, so it has no budget; \
             start a task session for it with `brief`",
            rec.id
        ));
    };
    let words = by_words(tc, input);
    if !approved {
        if let Err(why) = &words {
            return Err(format!(
                "Refused: changing a task's budget is the owner's act. It runs on his own words in \
                 the turn that does it, naming the figure, or on his yes at the card ({why}). Ask \
                 him, or say what budget you need and why."
            ));
        }
    }
    // Before the kernel's frame: the figure the task has now, for a call run again after a crash.
    if let Some(node) = cited.as_deref() {
        if let Some(now) = limit_of(tc, &rec) {
            if now != to {
                let _ = tc.store.put_meta(
                    &format!("{PENDING_PREFIX}{node}"),
                    &json!({"task": rec.id, "from": now, "to": to}),
                );
            }
        }
    }
    let changed = tc
        .kernel
        .change_task_limit(&exec, to, correlation_id)
        .map_err(|e| format!("Not changed: {e:#}"))?;
    let now_ms = theseus_protocol::now_unix_ms();
    // The message the change rests on is spent by it, by his words or by his
    // yes alike, once it is proved his.
    let spent_node = match (&words, cited.as_deref()) {
        (Ok(node), _) => Some(node.as_str()),
        (Err(_), Some(said)) if owner_message(tc, said) => Some(said),
        _ => None,
    };
    // His yes at a card for a call that cited nothing: the card was the question put to him for the
    // message that began this turn, as a settings question is (issue 22), so those words are set aside too.
    if spent_node.is_none() && approved {
        if let Some(core) = &core {
            if let Some(node) = core.turn_input(tc.turn_id) {
                core.settled_by_act(tc.session_id, &node);
            }
        }
    }
    if let Some(node) = spent_node {
        done.records.push(
            NewRecord::json(
                kinds::META,
                Some(&format!("{SAID_PREFIX}{node}")),
                &json!({"node": node, "task": rec.id, "execution": exec,
                        "from_usd": micros_to_usd(changed.from), "to_usd": micros_to_usd(changed.to),
                        "turn": tc.turn_id, "call": correlation_id,
                        "by": if words.is_ok() { "his words" } else { "his yes" },
                        "at_ms": now_ms}),
            )
            .map_err(|e| format!("{e:#}"))?,
        );
        if let Some(core) = &core {
            core.settled_by_act(tc.session_id, node);
        }
    }
    follow_pursuit(tc, &rec, to, &mut done)?;
    let past = past_note(tc, &exec, &changed);
    done.text = match (changed.unchanged, changed.to < changed.from) {
        (true, _) => format!(
            "Task {}'s budget is {} already; nothing was changed.",
            crate::task::short(&rec.session.clone().unwrap_or_default()),
            usd(changed.to)
        ),
        (_, lowered) => change_text(&rec, &changed, lowered, &past),
    };
    done.meta = json!({"task": rec.id, "execution": exec, "from_usd": micros_to_usd(changed.from),
        "to_usd": micros_to_usd(changed.to), "spent_usd": micros_to_usd(changed.spent),
        "past_parent_limit": changed.past_parent, "by_words": words.is_ok()});
    Ok(done)
}

/// The result of a raise or a cut, in the words the model passes on.
fn change_text(
    rec: &TaskRecord,
    c: &theseus_kernel::LimitChanged,
    lowered: bool,
    past: &str,
) -> String {
    let short = crate::task::short(rec.session.as_deref().unwrap_or_default());
    match lowered {
        true => format!(
            "Lowered task {short}'s budget from {} to {}.{}",
            usd(c.from),
            usd(c.to),
            match c.spent > c.to {
                true => format!(
                    " It has spent {} already, past the new budget: it notifies at its next check \
                     and goes on, and the hard multiple of the new budget still stops it.",
                    usd(c.spent)
                ),
                false => String::new(),
            }
        ),
        false => format!(
            "Raised task {short}'s budget from {} to {} ({} spent so far).{past}",
            usd(c.from),
            usd(c.to),
            usd(c.spent)
        ),
    }
}

/// A node that is the owner's own message of this conversation.
fn owner_message(tc: &TurnCtx<'_>, node: &str) -> bool {
    let ev = Records::of(tc);
    matches!(ev.mark(node), Ok(Some(m)) if m.node == node && m.person().as_deref() == Some(OWNER))
        && matches!(ev.text(node), Ok(Some(_)))
}

/// What a raise past the parent's limit says of it.
fn past_note(tc: &TurnCtx<'_>, exec: &str, c: &theseus_kernel::LimitChanged) -> String {
    if !c.past_parent {
        return String::new();
    }
    let parent = tc
        .kernel
        .execution(exec)
        .ok()
        .flatten()
        .and_then(|t| t.parent)
        .and_then(|p| tc.kernel.execution(&p).ok().flatten());
    let (limit, hard) = (
        parent.map_or(0, |p| p.budget.limit_micros),
        tc.kernel.config().spend_hard_multiple,
    );
    format!(
        " That is past the limit of the session above it, {}: that limit only notifies, the \
         task's spend counts in that session's as it is spent, and{} the hard multiple still \
         ends a runaway.",
        usd(limit),
        match hard {
            0 => " (no hard multiple is set,)".to_string(),
            h => format!(" {h} times that limit,"),
        }
    )
}

#[cfg(test)]
#[path = "tests_budget.rs"]
mod tests;

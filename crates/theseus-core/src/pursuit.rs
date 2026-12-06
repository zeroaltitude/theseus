//! The pursuit (issue 73, Phase 2; `docs/design/tasking.md`): the owner's yes
//! to work that outlasts a turn becomes one task, and the harness drives it
//! turn after turn until it reaches a terminal state.
//!
//! - **Opening.** `task_create` with `pursue: true` and `approval`, an exact
//!   quote of the owner's yes in this conversation. The quote must match one
//!   message, and that message must be the owner's (`exchange::mark`): the yes
//!   on the record is provable, not the model's say-so ([`yes_of`]). The task
//!   carries its brief, the plan (`plan`, recorded as plan items under its own
//!   record), the lane (`lane`), and its budget: `budget_usd`, else a sum the
//!   yes names ("Please do, $40"), else the task default (a quarter of what
//!   the conversation has left). Its first line names the budget and the lane.
//! - **The record.** META `pursuit.<task session>` ([`Pursuit`]): the yes and
//!   the reply it answered, the scope, the lane, the budget, and the driver's
//!   counters. META means no store-format step.
//! - **Driving** (`turn/pursuit_step.rs`). A pursuit's turn that would end and
//!   report instead parks on a wake the harness sets on its execution: 60 s
//!   out after a turn that made progress (a plan item closed, a file changed, a
//!   command run), 5 minutes after one that made none. The wake's turn opens
//!   with [`wake_note`]: the yes, what is done, the budget, and "do not ask
//!   whether to start or continue". On the second idle turn delay.v1's adviser
//!   is asked (`DelayKind::Pursuit`); on the third, or on its stop, the
//!   pursuit waits on one named question to the owner.
//! - **Ending.** The task closes itself (`task_close` with its evidence, done
//!   or failed): its turn reports, once. The owner's Stop (`/cancel`,
//!   `theseus cancel`, 🛑) closes the record `abandoned`; `task_close` on a
//!   pursuit from its conversation stops its session too.
//! - **Bounds** ([`MAX_OPEN_HERE`], [`MAX_OPEN`], [`MAX_DRIVEN_A_DAY`],
//!   [`MAX_IDLE`]): at most 3 open in a conversation and 6 in all; at least 60
//!   s between driven turns and at most 40 a day; 3 idle turns. A pursuit
//!   cannot open a pursuit, and the same yes opens one pursuit (a second call
//!   naming it is told the first).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use theseus_store::{kinds, NewRecord, Store as _};

use crate::store::Store;

/// The META family: `pursuit.<task session>`.
pub const KEY_PREFIX: &str = "pursuit.";

/// The most open pursuits one conversation may hold, and the daemon.
pub const MAX_OPEN_HERE: usize = 3;
pub const MAX_OPEN: usize = 6;
/// The fewest ms between two driven turns: after a turn that made progress.
pub const NEXT_MS: u64 = 60_000;
/// After a turn that made none.
pub const IDLE_NEXT_MS: u64 = 5 * 60_000;
/// The most driven turns of one pursuit in a local day.
pub const MAX_DRIVEN_A_DAY: u32 = 40;
/// The idle turns after which the pursuit asks the owner.
pub const MAX_IDLE: u32 = 3;
/// The idle turn on which delay.v1's adviser is asked.
pub const ASK_AT_IDLE: u32 = 2;
/// The quietest the conversation hears of one pursuit: one line per 5
/// minutes, except a line that waits on the owner or ends it.
pub const LINE_PACE_MS: u64 = 5 * 60_000;
/// The stop reason of a pursuit's turn that reached its budget at a loop
/// boundary (`turn/pursuit_step.rs`): no call is made past it.
pub const BUDGET_STOP: &str = "pursuit_budget";

/// What the owner's ▶️ adds to a pursuit that spent its budget.
pub const MORE_MICROS: u64 = 10_000_000;
/// When a failed turn is tried again: 1, 5 and 15 minutes out.
pub const RETRY_MS: [u64; 3] = [60_000, 300_000, 900_000];

/// What the opening call's result says first: the work is the task's now.
pub const STARTED: &str = "Pursuing it: the harness drives this task turn after turn until it \
    closes itself done or failed, the owner stops it, or it asks him one question. Do not build it \
    here, and do not ask him again whether to start; say in a line that it is under way.";

/// What `task_create` says with `[tasks] pursue = false`.
pub const OFF: &str = "Not started: pursuits are off here (`[tasks] pursue = false`). Start the \
    task without `pursue`; it reports once, and its conversation picks the work up from there.";

/// A pursuit's task view's `purpose` on the board and in the agenda.
pub const PURPOSE: &str = "pursuit";

/// The most steps a pursuit's `plan` takes.
pub const MAX_PLAN: usize = 20;

/// The META key of the pursuit of task session `session`.
pub fn key(session: &str) -> String {
    format!("{KEY_PREFIX}{session}")
}

/// `task_create`'s pursuit fields, before anything is read: `pursue` needs a
/// `brief` and the owner's yes quoted; the rest belong to a pursuit.
pub fn check_input(
    pursue: bool,
    approval: Option<&str>,
    plan: usize,
    lane_or_scope: bool,
    brief: bool,
) -> Result<(), String> {
    if !pursue {
        if approval.is_some() || plan > 0 || lane_or_scope {
            return Err("`approval`, `plan`, `lane` and `scope` belong to `pursue: true`".into());
        }
        return Ok(());
    }
    if !brief {
        return Err("a pursuit is a task session: give it a `brief`".into());
    }
    if approval.is_none_or(|a| a.trim().is_empty()) {
        return Err(
            "`pursue` needs `approval`: the owner's yes in this conversation, quoted exactly"
                .into(),
        );
    }
    if plan > MAX_PLAN {
        return Err(format!("a plan takes at most {MAX_PLAN} steps, not {plan}"));
    }
    Ok(())
}

/// What an opening found before it opens anything.
pub enum Prepared {
    /// The owner's yes, proved: open the pursuit.
    New(Yes),
    /// The same yes already opened this pursuit: the call is told of it.
    Same(String),
}

/// Everything an opening checks before it writes (the design's §3.2,
/// runaways): a private place, a caller that is not a pursuit, the yes
/// proved ([`yes_of`]), the same yes told the pursuit it opened, the limits.
pub fn prepare(
    tc: &crate::toolrun::TurnCtx<'_>,
    approval: &str,
    nodes: &crate::store::Transcript,
    holder: Option<&str>,
) -> Result<Prepared, String> {
    if tc.class == crate::places::PlaceClass::Shared {
        return Err(
            "Not started: a pursuit starts on the owner's yes in a private place, and this one \
             is shared. Start the task without `pursue`."
                .into(),
        );
    }
    let caller = read(tc.store, tc.session_id)
        .map_err(|e| format!("Not started: {e:#}"))?
        .is_some();
    let yes = yes_of(tc.store, nodes, holder, approval, &tc.scrubber.cuts())?;
    let every = all(tc.store).map_err(|e| format!("Not started: {e:#}"))?;
    // The yes is the key, for good: one yes opens one pursuit, and one that ended is not opened again on it.
    if let Some(first) = of_yes(&every, &yes.node) {
        if !first.is_open() {
            return Err(format!(
                "Not started: that yes was pursued already: task {} (\"{}\") ended {}. Another \
                 pursuit needs a new yes from the owner.",
                first.short(),
                first.title,
                first.ended.as_deref().unwrap_or("before")
            ));
        }
        return Ok(Prepared::Same(format!(
            "That yes is already pursued: task {} (\"{}\"), {}. Nothing new was started; it \
             goes on, and its lines come here.",
            first.short(),
            first.title,
            first.state.as_str()
        )));
    }
    let open: Vec<Pursuit> = every.into_iter().filter(Pursuit::is_open).collect();
    if let Some(why) = refusal(&open, tc.session_id, caller) {
        return Err(why);
    }
    Ok(Prepared::New(yes))
}

/// A pursuit's plan, as plan items under its record, each with its
/// `created` row: written in the frame that opens it.
pub fn plan_records(
    tc: &crate::toolrun::TurnCtx<'_>,
    p: &Pursuit,
    plan: &[String],
    call_id: &str,
) -> anyhow::Result<Vec<NewRecord>> {
    use crate::task_graph as g;
    let now = theseus_protocol::now_unix_ms();
    let mut out = Vec::new();
    for (k, step) in plan.iter().enumerate() {
        let title = step.trim();
        if title.is_empty() {
            continue;
        }
        let item = g::NewTask {
            id: g::id_from(&format!("{call_id}p{k}")),
            title,
            objective: title.to_string(),
            acceptance: vec![],
            parent: Some(p.record.clone()),
            deps: vec![],
            session: None,
            origin: g::TaskOrigin {
                session: p.session.clone(),
                principal: g::principal_of(tc.kernel, tc.execution_id),
                by_model: true,
                ..Default::default()
            },
            state: g::TaskState::Accepted,
        }
        .build(now);
        let created = g::tools::change(tc, &item, None, serde_json::json!({"pursuit": p.session}));
        out.push(g::record(&item)?);
        out.push(crate::fact::task_graph::row_of(
            &tc.rec(),
            "created",
            &created,
        )?);
    }
    Ok(out)
}

/// After the open: its row, and its first line to the conversation.
pub fn opened(tc: &crate::toolrun::TurnCtx<'_>, p: &Pursuit) {
    tc.record(&crate::fact::pursuit::PursuitOpened { pursuit: p });
    crate::pursuit_lines::stage(tc.outbox, tc.store, p, &Line::Opened);
}

/// The owner's yes, as the pursuit holds it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Yes {
    /// The owner's message, by node, and the quote that found it.
    pub node: String,
    pub quote: String,
    pub at_ms: u64,
    /// The reply it answered: the agent's message before it, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposal: Option<String>,
}

/// Where a pursuit is. Its task's state reads from its execution as any
/// task's does; this says what the driver last decided.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Running, or parked on its driver's wake.
    #[default]
    InProgress,
    /// One named question to the owner is open ([`Pursuit::question`]).
    WaitingHuman,
    /// Ended: `done`, `failed` or `abandoned` ([`Pursuit::ended`]).
    Ended,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::InProgress => "in_progress",
            State::WaitingHuman => "waiting_human",
            State::Ended => "ended",
        }
    }
}

/// A pursuit: META `pursuit.<task session>`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pursuit {
    /// The task's session and execution, and its record in the task graph.
    pub session: String,
    pub execution: String,
    pub record: String,
    /// The conversation that opened it.
    pub conversation: String,
    pub title: String,
    pub yes: Yes,
    /// What the yes did not cover, as the model quoted it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    /// Where it works: a path, and a branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lane: Option<String>,
    pub budget_micros: u64,
    pub opened_ms: u64,
    #[serde(default)]
    pub state: State,
    /// For `waiting_human`: the question.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<String>,
    /// For `ended`: `done`, `failed` or `abandoned`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<String>,
    /// Driven turns, the idle ones in a row, and the plan items done of all.
    #[serde(default)]
    pub turns: u32,
    #[serde(default)]
    pub idle: u32,
    #[serde(default)]
    pub items_done: u32,
    #[serde(default)]
    pub items: u32,
    /// The local day (`YYYY-MM-DD`) and its driven turns.
    #[serde(default)]
    pub day: String,
    #[serde(default)]
    pub today: u32,
    /// Failed turns tried again in a row (1, 5 and 15 minutes out).
    #[serde(default)]
    pub retries: u32,
    /// What the open question asks about: `budget`, `stall`, `day` or `failed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked_for: Option<String>,
    /// The adviser's last course, for the next turn's note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub advice: Option<String>,
    /// The driver's next turn, when one is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_at_ms: Option<u64>,
    /// When the conversation last heard of it.
    #[serde(default)]
    pub line_ms: u64,
}

impl Pursuit {
    pub fn is_open(&self) -> bool {
        self.state != State::Ended
    }

    /// Its META record.
    pub fn record(&self) -> anyhow::Result<NewRecord> {
        NewRecord::json(kinds::META, Some(&key(&self.session)), self)
    }

    /// The short id people name it by: its task's.
    pub fn short(&self) -> String {
        crate::task::short(&self.session)
    }

    /// The budget, as a line says it: `$25.00`.
    pub fn budget(&self) -> String {
        format!("${:.2}", theseus_kernel::micros_to_usd(self.budget_micros))
    }
}

/// The pursuit of task session `session`, if it is one.
pub fn read(store: &Store, session: &str) -> anyhow::Result<Option<Pursuit>> {
    store.get_meta(&key(session))
}

/// Every pursuit on record, open or ended.
pub fn all(store: &Store) -> anyhow::Result<Vec<Pursuit>> {
    let records =
        theseus_store::blocking(|| store.inner().latest_with_prefix(kinds::META, KEY_PREFIX))?;
    Ok(records
        .into_iter()
        .filter_map(|r| r.decode::<Pursuit>().ok())
        .collect())
}

/// The open ones.
pub fn open(store: &Store) -> anyhow::Result<Vec<Pursuit>> {
    Ok(all(store)?.into_iter().filter(Pursuit::is_open).collect())
}

/// What keeps the work of `session` going, when a pursuit does: `session` is
/// an open pursuit's task, or the conversation that opened one (a promise of
/// either is backed; `turn/promise_step.rs`).
pub fn driving(store: &Store, session: &str) -> anyhow::Result<Option<String>> {
    if let Some(p) = read(store, session)?.filter(Pursuit::is_open) {
        return Ok(Some(format!("the pursuit {} goes on", p.short())));
    }
    Ok(open(store)?
        .into_iter()
        .find(|p| p.conversation == session)
        .map(|p| format!("the pursuit {} goes on", p.short())))
}

/// The pursuits whose yes covers the work of `session` while they go on
/// (issue 73, Phase 3), newest first: `session`'s own when it is one's task,
/// else those of the conversation that opened them. One whose record waits on
/// the owner is not among them: its own question to him is the open one, and a
/// reply that relays it asks nothing again (the re-ask check, which reads them,
/// also asks each task's live wait: `turn/reask_step.rs`).
pub fn going_here(store: &Store, session: &str) -> anyhow::Result<Vec<Pursuit>> {
    let going = |p: &Pursuit| p.state == State::InProgress;
    if let Some(p) = read(store, session)? {
        return Ok(going(&p).then_some(p).into_iter().collect());
    }
    let mut here: Vec<Pursuit> = open(store)?
        .into_iter()
        .filter(|p| p.conversation == session && going(p))
        .collect();
    here.sort_by_key(|p| std::cmp::Reverse(p.opened_ms));
    Ok(here)
}

/// A sum the owner's yes names, in dollars: "Please do, $40" is 40.
pub fn named_sum(quote: &str) -> Option<f64> {
    let at = quote.find('$')?;
    let digits: String = quote[at + 1..]
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let usd: f64 = digits.trim_end_matches('.').parse().ok()?;
    (usd.is_finite() && usd > 0.0).then_some(usd)
}

/// Why an opening is refused, before anything is written: the limits, and a
/// pursuit opening another. `here` is the calling conversation's session;
/// `same_yes` the open pursuit the same yes already opened, which the call is
/// told instead.
pub fn refusal(open: &[Pursuit], here: &str, caller_is_pursuit: bool) -> Option<String> {
    if caller_is_pursuit {
        return Some(
            "Not started: a pursuit cannot open a pursuit. Start its pieces as tasks without \
             `pursue`; they spend from its budget."
                .into(),
        );
    }
    let mine: Vec<&Pursuit> = open.iter().filter(|p| p.conversation == here).collect();
    let names = |ps: &[&Pursuit]| {
        ps.iter()
            .map(|p| format!("{} (\"{}\")", p.short(), p.title))
            .collect::<Vec<_>>()
            .join(", ")
    };
    if mine.len() >= MAX_OPEN_HERE {
        return Some(format!(
            "Not started: this conversation already pursues {MAX_OPEN_HERE}: {}. Finish or stop \
             one first.",
            names(&mine)
        ));
    }
    if open.len() >= MAX_OPEN {
        let every: Vec<&Pursuit> = open.iter().collect();
        return Some(format!(
            "Not started: {MAX_OPEN} pursuits are open, the most there may be: {}. Finish or stop \
             one first.",
            names(&every)
        ));
    }
    None
}

/// The pursuit the yes `node` already opened, open or ended, if any.
pub fn of_yes<'a>(pursuits: &'a [Pursuit], node: &str) -> Option<&'a Pursuit> {
    pursuits.iter().find(|p| p.yes.node == node)
}

/// The yes the call quotes, proved: one message of this conversation holds
/// the quote, and it is the owner's (its mark, written as it arrived).
pub fn yes_of(
    store: &Store,
    nodes: &crate::store::Transcript,
    holder: Option<&str>,
    approval: &str,
    cuts: &crate::scrub::Cuts,
) -> Result<Yes, String> {
    use crate::arrangement::{resolve_shown, Input, PieceRef, Role};
    // A yes too short to quote alone ("yes", "1") is named by its node, as a failed quote's reason gives it.
    let by_node = approval.trim().starts_with("msg_");
    let input = Input {
        pieces: vec![PieceRef {
            quote: (!by_node).then(|| approval.into()),
            node: by_node.then(|| approval.trim().into()),
            role: Role::Context,
        }],
        trust: vec![],
        supersedes: vec![],
    };
    let piece = resolve_shown(store, &input, nodes, holder, cuts)
        .map_err(|r| format!("Not started: the approval {}", r.message))?
        .into_iter()
        .next()
        .ok_or("Not started: the approval matched no message")?;
    let owners = crate::exchange::mark(store, &piece.node)
        .map_err(|e| format!("Not started: {e:#}"))?
        .and_then(|m| m.person())
        .is_some_and(|p| p == crate::exchange::OWNER);
    if !owners {
        return Err(format!(
            "Not started: `approval` must quote the owner's own yes in this conversation; \
             \"{}\" is not his message. Without his yes, ask him, or start the task without \
             `pursue`.",
            crate::scrub::safe::head(approval, 80).0
        ));
    }
    let at = nodes.iter().position(|(_, n)| n.id == piece.node);
    let proposal = at.and_then(|i| {
        nodes[..i]
            .iter()
            .rev()
            .find(|(_, n)| n.kind == crate::stub::Kind::AssistantMessage)
            .map(|(_, n)| n.id.clone())
    });
    // A yes named by its node keeps the owner's own words, not the id.
    let quote = match by_node {
        true => piece.first_line.trim().to_string(),
        false => approval.trim().to_string(),
    };
    Ok(Yes {
        node: piece.node,
        quote,
        at_ms: piece.at_ms,
        proposal,
    })
}

/// The first lines a pursuit's brief opens with, and every driven turn's
/// note repeats: the yes, what it does not cover, the budget, the lane, and
/// that the work is not to be asked about again (the design's §3.4).
pub fn header(p: &Pursuit) -> String {
    let when = crate::wake::local(p.yes.at_ms);
    let lane = p
        .lane
        .as_deref()
        .map_or(String::new(), |l| format!(" Lane: {l}."));
    let scope = p
        .scope
        .as_deref()
        .map_or(String::new(), |s| format!(" It does not cover: \"{s}\"."));
    // The words come from a macro, so the lane and the scope are passed, not
    // captured: `format!` cannot capture names in a string a macro made.
    format!(
        concat!(
            "[The harness: this task pursues work the owner said yes to ({} {}, \"{}\"). Budget: {}.{}{} \
             Don't ask whether to start or continue. Ask only about what the yes did not cover \
             (merging, installing and restarting stay the owner's), a choice that changes what is \
             built, or spending past the budget; ask with `owner_ask`, as one named question. When \
             the work is done, close your own task with `task_close` and its evidence; if it cannot \
             be done, close it `abandoned` and say why. ",
            crate::content::not_for_the_person!(),
            "]"
        ),
        when.weekday(),
        when.hm(),
        crate::scrub::safe::head(&p.yes.quote, 120).0,
        p.budget(),
        lane,
        scope,
    )
}

/// The note a driven turn's wake carries, which its turn reads as its input.
pub fn wake_note(p: &Pursuit, spent_micros: u64) -> String {
    let items = match p.items {
        0 => String::new(),
        n => format!(" Plan items done: {} of {n}.", p.items_done),
    };
    let advice = p
        .advice
        .as_deref()
        .map_or(String::new(), |a| format!(" The adviser says: {a}."));
    format!(
        "Continue the pursuit \"{}\".{items} Spent {} of {}.{advice} {}",
        p.title,
        format_args!("${:.2}", theseus_kernel::micros_to_usd(spent_micros)),
        p.budget(),
        header(p)
    )
}

/// What a line to the conversation says, by what happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line<'a> {
    Opened,
    Item,
    Waits(&'a str),
    Resumed,
    Ended(&'a str),
}

impl Line<'_> {
    /// Whether the line may wait for the pace: an item done.
    pub fn paced(&self) -> bool {
        matches!(self, Line::Item)
    }

    /// Whether the line goes without a ping: all but one that waits on the
    /// owner or ends the pursuit (the design's pacing: only those two ping).
    pub fn quiet(&self) -> bool {
        matches!(self, Line::Opened | Line::Item | Line::Resumed)
    }
}

/// A line to the conversation about pursuit `p`.
pub fn line(p: &Pursuit, what: &Line<'_>) -> String {
    let name = format!("▶ {} \"{}\"", p.short(), p.title);
    match what {
        Line::Opened => {
            let lane = p
                .lane
                .as_deref()
                .map_or(String::new(), |l| format!(", in {l}"));
            format!(
                "{name}: pursuing it on your yes (\"{}\"), up to {}{lane}. ⏸ pauses it; 🛑 to \
                 stop it.",
                crate::scrub::safe::head(&p.yes.quote, 60).0,
                p.budget()
            )
        }
        Line::Item => format!("{name}: {} of {} plan items done.", p.items_done, p.items),
        Line::Waits(q) => format!("{name} waits on you: {q} ▶️ keeps it going; 🛑 to stop it."),
        Line::Resumed => format!("{name}: going on."),
        Line::Ended(how) => format!("{name} {how}."),
    }
}

/// How the line says a pursuit ended: `done`, `failed` or `abandoned`.
pub fn ended_words(how: &str) -> &'static str {
    match how {
        "done" => "is done; its report follows",
        "failed" => "failed; its report says why",
        _ => "was stopped",
    }
}

/// The owner stopped a pursuit's task (`/cancel`, `theseus cancel`, 🛑): in
/// the cancel's frame, its record `abandoned` (a cancel alone leaves a task
/// reading `suspended`), its graph record closed `abandoned` with who stopped
/// it, and its `pursuit.ended` row. Nothing for a task that is no open
/// pursuit. The pursuit is returned for its line.
pub fn abandoned(
    store: &Store,
    e: &theseus_kernel::Execution,
    by: &str,
) -> anyhow::Result<(Vec<NewRecord>, Option<Pursuit>)> {
    let Some(mut p) = read(store, &e.session_id)?.filter(Pursuit::is_open) else {
        return Ok((vec![], None));
    };
    // Closed `done` from its conversation (`task_close`), it ended done; else it was stopped.
    let record = crate::task_graph::get(store, &p.record)?;
    let done = record
        .as_ref()
        .is_some_and(|r| r.state == theseus_protocol::tasks::TaskState::Done);
    let how = if done { "done" } else { "abandoned" };
    (p.state, p.ended) = (State::Ended, Some(how.into()));
    (p.question, p.next_at_ms) = (None, None);
    let mut out = vec![p.record()?];
    if let Some(mut rec) = record.filter(|r| !r.state.is_closed()) {
        let now = theseus_protocol::now_unix_ms();
        rec.version += 1;
        rec.state = theseus_protocol::tasks::TaskState::Abandoned;
        rec.claim = None;
        rec.updated_at_ms = now;
        rec.evidence.push(theseus_protocol::tasks::TaskEvidence {
            node: None,
            identity: format!("cancel:{}", e.session_id),
            note: Some(format!("stopped by {by}")),
            by: by.into(),
            at_ms: now,
        });
        out.push(crate::task_graph::record(&rec)?);
    }
    let ended = crate::fact::pursuit::PursuitEnded {
        session: &p.session,
        how,
        turns: p.turns,
    };
    out.push(crate::fact::row(&ended, Some(&e.session_id), None)?);
    Ok((out, Some(p)))
}

/// Once after serving (off the start path, the FAST rule): an open pursuit in
/// progress whose task is parked on input with nothing to wake it (no wake, no
/// result, no hold) gets its next driven turn now, as its driver would have
/// set it. The count it woke.
pub fn catch_up(
    store: &Store,
    kernel: &theseus_kernel::Kernel,
    held: &dyn Fn(&str) -> bool,
) -> anyhow::Result<u32> {
    use theseus_kernel::{ExecState, NewWake, Wake};
    let mut woke = 0;
    for mut p in open(store)? {
        let Some(e) = kernel.execution(&p.execution)? else {
            continue;
        };
        // Its task ended while its record said open (a path that missed it, or a crash between the two):
        // the record follows the task, so it backs no promise and holds no slot (review R3).
        if e.state.is_terminal() {
            let how = match e.state {
                ExecState::Complete => "done",
                ExecState::Cancelled => "abandoned",
                _ => "failed",
            };
            (p.state, p.ended, p.next_at_ms) = (State::Ended, Some(how.into()), None);
            store.append(&[p.record()?])?;
            continue;
        }
        if p.state != State::InProgress {
            continue;
        }
        let stranded = e.state == ExecState::Waiting
            && e.wake == Some(Wake::Input)
            && e.wakes.is_empty()
            && e.queued_results.is_empty()
            && e.outstanding.is_empty()
            && !held(&p.session);
        if !stranded {
            continue;
        }
        let new = NewWake {
            due_at_ms: kernel.now_ms().saturating_add(NEXT_MS),
            note: wake_note(&p, e.budget.spent_micros),
            ..Default::default()
        };
        let by = theseus_kernel::new_id(crate::wake::PURSUIT_BY);
        kernel.create_wake(&p.execution, None, new, &by)?;
        woke += 1;
    }
    Ok(woke)
}

impl crate::rpc::Core {
    /// The task's lock a cancel of execution `id` takes before its frame when
    /// the task is an open pursuit, whose record that frame closes; none for
    /// any other execution.
    pub(crate) fn pursuit_lock(
        &self,
        id: &str,
    ) -> anyhow::Result<Option<crate::store::SessionLock<'_>>> {
        let pursued = (self.kernel.execution(id)?)
            .and_then(|e| read(&self.store, &e.session_id).ok().flatten())
            .is_some_and(|p| p.is_open());
        Ok(pursued.then(|| self.store.lock_task(&crate::task_graph::id_from(id))))
    }

    /// [`catch_up`], once after serving, said in the log.
    pub(crate) fn pursuits_left(&self) {
        let held = |s: &str| self.runner.task_paused(s);
        match catch_up(&self.store, &self.kernel, &held) {
            Ok(0) => {}
            Ok(n) => tracing::info!(
                pursuits = n,
                "pursuits with nothing to wake them were given their next turn"
            ),
            Err(e) => tracing::warn!(error = %format!("{e:#}"), "the pursuits left were not read"),
        }
    }
}

/// `task_close` on a pursuit's record from another session (its
/// conversation): the record is closed, and its session is cancelled too, off
/// the tool's frame (a cancel takes the task's lock and its own frame). The
/// cancel finds the pursuit's record closed and leaves it as it is. A pursuit
/// that closes itself is not cancelled: its turn reports.
pub fn closed_elsewhere(
    core: Option<std::sync::Arc<crate::rpc::Core>>,
    tc: &crate::toolrun::TurnCtx<'_>,
    changes: &[(&'static str, crate::fact::task_graph::Change)],
) {
    for (_, c) in changes.iter().filter(|(verb, _)| *verb == "closed") {
        let Some(session) = c.task.session.as_deref().filter(|s| *s != tc.session_id) else {
            continue;
        };
        if !read(tc.store, session)
            .ok()
            .flatten()
            .is_some_and(|p| p.is_open())
        {
            continue;
        }
        let (Some(core), Some(exec)) = (core.clone(), crate::task_graph::execution_of(&c.task))
        else {
            continue;
        };
        let by = format!("task_close by {}", tc.session_id);
        tokio::spawn(async move {
            if let Err(e) = core.cancel_execution(&exec, &by).await {
                tracing::warn!(error = %format!("{e:#}"), execution_id = %exec,
                    "a closed pursuit's session was not stopped");
            }
        });
    }
}

/// The owner let a waiting pursuit go on (▶️, `task.resume`): in the
/// resume's frame, its record `in_progress` again with a fresh count, and,
/// when it waited on its budget, $10 more ([`MORE_MICROS`]) from that moment
/// (review R1). None for a task that is no waiting pursuit.
pub fn resumed(store: &Store, session: &str) -> anyhow::Result<Option<(Pursuit, NewRecord)>> {
    let Some(mut p) = read(store, session)?.filter(|p| p.state == State::WaitingHuman) else {
        return Ok(None);
    };
    if p.asked_for.as_deref() == Some("budget") {
        p.budget_micros = p.budget_micros.saturating_add(MORE_MICROS);
    }
    // The day's question: ▶️ grants the day's turns afresh, else the next turn's end (the record is `InProgress`
    // now, so the driven turn's own resume branch no longer fires) asks the same question again (review B1).
    if p.asked_for.as_deref() == Some("day") {
        p.today = 0;
    }
    (p.state, p.question, p.asked_for) = (State::InProgress, None, None);
    (p.idle, p.retries) = (0, 0);
    let r = p.record()?;
    Ok(Some((p, r)))
}

/// The local day of `ms`, as the counters keep it.
pub fn day_of(ms: u64) -> String {
    let l = crate::wake::local(ms);
    format!("{:04}-{:02}-{:02}", l.year, l.month, l.day)
}

/// The data a pursuit's opening row and its META share with the task's
/// facts.
pub fn opened_row(p: &Pursuit) -> Value {
    serde_json::json!({
        "session": p.session, "record": p.record, "title": p.title,
        "yes": {"node": p.yes.node, "at_ms": p.yes.at_ms},
        "budget_micros": p.budget_micros, "lane": p.lane, "items": p.items,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(conversation: &str, n: usize) -> Pursuit {
        Pursuit {
            session: format!("ses_task{n}"),
            conversation: conversation.into(),
            title: format!("Tide card {n}"),
            ..Default::default()
        }
    }

    #[test]
    fn a_sum_the_yes_names_is_its_budget() {
        assert_eq!(named_sum("Please do, $40"), Some(40.0));
        assert_eq!(named_sum("go for it ($12.50 at most)."), Some(12.5));
        assert_eq!(named_sum("Please do"), None);
        assert_eq!(named_sum("$ is fine"), None);
        assert_eq!(named_sum("$0"), None);
    }

    #[test]
    fn the_limits_name_the_open_ones() {
        let here: Vec<Pursuit> = (0..3).map(|n| p("ses_dm", n)).collect();
        let why = refusal(&here, "ses_dm", false).expect("three here");
        assert!(
            why.contains("already pursues 3") && why.contains("Tide card 2"),
            "{why}"
        );
        assert!(
            refusal(&here, "ses_other", false).is_none(),
            "three elsewhere"
        );
        let six: Vec<Pursuit> = (0..6).map(|n| p(&format!("ses_{n}"), n)).collect();
        assert!(refusal(&six, "ses_new", false)
            .unwrap()
            .contains("6 pursuits are open"));
        assert!(refusal(&[], "ses_dm", true)
            .unwrap()
            .contains("cannot open a pursuit"));
    }

    #[test]
    fn the_lines_say_what_happened() {
        let mut q = p("ses_dm", 1);
        q.yes.quote = "Please do".into();
        q.budget_micros = 25_000_000;
        q.lane = Some("~/lanes/tide on feat/tide".into());
        let opened = line(&q, &Line::Opened);
        assert!(
            opened.contains("\"Please do\"") && opened.contains("$25.00"),
            "{opened}"
        );
        assert!(opened.contains("~/lanes/tide on feat/tide") && opened.contains("🛑"));
        (q.items_done, q.items) = (2, 4);
        assert!(line(&q, &Line::Item).ends_with("2 of 4 plan items done."));
        assert!(line(&q, &Line::Waits("Keep going or stop?")).contains("waits on you"));
        assert!(Line::Item.paced() && !Line::Waits("").paced() && !Line::Ended("is done").paced());
        // Only a line that waits on the owner, or ends it, pings.
        assert!(Line::Opened.quiet() && Line::Item.quiet() && Line::Resumed.quiet());
        assert!(!Line::Waits("").quiet() && !Line::Ended("is done").quiet());
    }

    #[test]
    fn the_header_says_do_not_ask_again() {
        let mut q = p("ses_dm", 1);
        q.yes.quote = "Please do".into();
        q.budget_micros = 25_000_000;
        let h = header(&q);
        assert!(h.contains("Don't ask whether to start or continue"), "{h}");
        assert!(h.contains("\"Please do\"") && h.contains("$25.00"), "{h}");
        // A note the model acts on says whose it is, in the shared words.
        assert!(
            h.ends_with(&format!("{}]", crate::content::NOT_FOR_THE_PERSON)),
            "{h}"
        );
        q.lane = Some("docs".into());
        q.scope = Some("the release".into());
        let h = header(&q);
        assert!(
            h.contains("Budget: $25.00. Lane: docs. It does not cover: \"the release\". Don't"),
            "{h}"
        );
        let w = wake_note(&q, 3_100_000);
        assert!(
            w.starts_with("Continue the pursuit \"Tide card 1\"."),
            "{w}"
        );
        assert!(w.contains("Spent $3.10 of $25.00"), "{w}");
    }

    /// Review B1: the owner's ▶️ on the day's question grants the day's turns afresh; on another question it
    /// leaves the day's count alone.
    #[test]
    fn the_resume_of_the_days_question_resets_the_days_count() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::store::Store::open(&dir.path().join("store")).unwrap();
        let waiting = |n: usize, asked: &str| {
            let q = Pursuit {
                state: State::WaitingHuman,
                asked_for: Some(asked.into()),
                question: Some("Keep going, or stop?".into()),
                day: "2026-12-06".into(),
                today: MAX_DRIVEN_A_DAY,
                ..p("ses_dm", n)
            };
            store.put_meta(&key(&q.session), &q).unwrap();
            q.session
        };
        let day = waiting(1, "day");
        let (on, _) = resumed(&store, &day).unwrap().expect("a waiting pursuit");
        assert_eq!((on.state, on.today), (State::InProgress, 0), "{on:?}");
        assert!(on.asked_for.is_none() && on.question.is_none(), "{on:?}");
        let idle = waiting(2, "idle");
        let (on, _) = resumed(&store, &idle).unwrap().expect("a waiting pursuit");
        assert_eq!(on.today, MAX_DRIVEN_A_DAY, "{on:?}");
    }
}

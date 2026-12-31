//! `wake.cancel` and `wake.move`: the model changes the wakes it set
//! (theseus-lherl; the horizon row HZ1). `wake.at` could only set, so asked to
//! "make that 4 pm" the model set a second wake. Its pending wakes are in the
//! last block of every request (`commitments.rs`), and these two act on them
//! by the id the block shows.
//!
//! - **Its own wakes only.** A name is resolved among this conversation's
//!   pending wakes, and another conversation's wake is not found. The
//!   operator's cancel (`theseus cancel`, `/cancel`) reaches every wake; the
//!   model's reaches its own.
//! - **A wake that fired says so** (issue 79). A wake that ran is no longer
//!   pending, and the model reaching for it, often from the very turn it
//!   opened, was told the wake was another conversation's. Its node
//!   (`wake:<short>`, written by the turn that took it) is found instead, and
//!   the error says when it fired, that it opened this turn when it did, and
//!   that a new one is set with `wake_at`.
//! - **Private places only.** The tools are not public (`places::public_tool`),
//!   so a shared place is not offered them and its gate refuses them, and each
//!   asks the place rule again before it acts, with the same words.
//! - **One frame each, with its row**: `wake.cancelled { by: "model" }`, and
//!   `wake.moved { from, to }`; the wake keeps its id. The harness runs them
//!   (`Backend::Harness`), and each hands the turn the list it leaves
//!   (`TurnCtx::commitments`), so the next loop's block is right.
//! - **A series.** `wake.move` moves the next occurrence, and the series goes
//!   on from where it was; with `series: true` it moves the series' time, its
//!   occurrences falling on the new one, with its `every`, `days` and `until`
//!   kept. A cancel ends the series.

use serde::Deserialize;
use serde_json::{json, Value};
use theseus_kernel::{MoveTo, PendingWake, Repeat};
use theseus_tools::{parse, Backend, Plan, Retry, Tool, ToolClass, ToolCtx};

use crate::toolrun::TurnCtx;
use crate::wake::{local, series_of, span, MIN_AHEAD_MS};

pub const CANCEL: &str = "wake.cancel";
pub const MOVE: &str = "wake.move";

/// The model's name in a wake's cancel row (`wake.cancelled`'s `by`).
const BY: &str = "model";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CancelInput {
    id: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MoveInput {
    id: String,
    #[serde(default)]
    at: Option<String>,
    #[serde(default)]
    after: Option<String>,
    #[serde(default)]
    series: bool,
}

fn id_schema() -> Value {
    json!({
        "type": "string",
        "description": "The wake's id as the pending-wakes block shows it (six characters, such as a8cebb), or its whole id."
    })
}

pub struct WakeCancel;

impl Tool for WakeCancel {
    fn name(&self) -> &'static str {
        CANCEL
    }

    fn description(&self) -> &'static str {
        "Cancel one of this conversation's pending wakes, by the id the pending-wakes block in \
         the last block shows. A series ends with it. Only your own wakes, and only from a \
         private place."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {"id": id_schema()},
            "required": ["id"],
            "additionalProperties": false
        })
    }

    fn class(&self) -> ToolClass {
        ToolClass::Write
    }

    fn backend(&self) -> Backend {
        Backend::Harness
    }

    fn retry(&self) -> Retry {
        // Run again after a crash, the wake is gone: the repeat says so.
        Retry::NonRepeatable
    }

    fn plan(&self, input: &Value, _ctx: &ToolCtx) -> Result<Plan, String> {
        let i: CancelInput = parse(input)?;
        Ok(Plan {
            summary: format!("cancel wake {}", i.id.trim()),
            ..Default::default()
        })
    }
}

pub struct WakeMove;

impl Tool for WakeMove {
    fn name(&self) -> &'static str {
        MOVE
    }

    fn description(&self) -> &'static str {
        "Move one of this conversation's pending wakes, by the id the pending-wakes block shows, \
         to `at` (RFC 3339 with its offset) or `after` (a duration from now): it keeps its id and \
         note. For a series it moves the next one; with `series` true, the series' time. Only \
         your own wakes, and only from a private place."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "id": id_schema(),
                "at": {
                    "type": "string",
                    "description": "The new time, as an RFC 3339 time with its offset, such as 2026-09-30T15:00:00-07:00."
                },
                "after": {
                    "type": "string",
                    "description": "The new time as a duration from now, such as 10m, 2h, or 1d."
                },
                "series": {
                    "type": "boolean",
                    "description": "For a series: move its time, not only its next occurrence."
                }
            },
            "required": ["id"],
            "additionalProperties": false
        })
    }

    fn class(&self) -> ToolClass {
        ToolClass::Write
    }

    fn backend(&self) -> Backend {
        Backend::Harness
    }

    fn retry(&self) -> Retry {
        // A relative `after` moved again would move it twice.
        Retry::NonRepeatable
    }

    fn plan(&self, input: &Value, _ctx: &ToolCtx) -> Result<Plan, String> {
        let i: MoveInput = parse(input)?;
        let to = match (&i.after, &i.at) {
            (Some(a), _) => format!("to in {a}"),
            (None, Some(at)) => format!("to {at}"),
            (None, None) => String::new(),
        };
        Ok(Plan {
            summary: format!("move wake {} {to}", i.id.trim())
                .trim_end()
                .to_string(),
            ..Default::default()
        })
    }
}

/// The place rule, asked again by the tool itself (its words are the gate's).
fn private_only(tc: &TurnCtx<'_>, name: &str) -> Result<(), String> {
    match crate::places::refusal(tc.class, name, &Plan::default(), &[]) {
        Some(why) => Err(format!("Refused: {why}.")),
        None => Ok(()),
    }
}

/// A wake's name as the model gives it, its decoration off: `…a8cebb` and
/// `wake a8cebb` name `a8cebb`.
fn bare(name: &str) -> &str {
    name.trim()
        .trim_start_matches('…')
        .trim_start_matches("wake ")
}

/// What a refusal says of the conversation's pending wakes.
fn own_of(wakes: &[PendingWake]) -> String {
    if wakes.is_empty() {
        "this conversation has no pending wake".to_string()
    } else {
        let ids: Vec<String> = wakes.iter().map(|w| crate::task::short(&w.id)).collect();
        format!("this conversation's pending wakes are {}", ids.join(", "))
    }
}

/// This conversation's pending wake that `name` names: its id, or the end
/// of it (four characters at least), when exactly one matches.
pub fn resolve_own<'a>(wakes: &'a [PendingWake], name: &str) -> Result<&'a PendingWake, String> {
    let n = bare(name);
    let own = || own_of(wakes);
    if n.len() < 4 {
        return Err(format!(
            "`{name}` is too short to name a wake: give at least four characters of its id; {}",
            own()
        ));
    }
    if let Some(one) = wakes.iter().find(|w| w.id == n) {
        return Ok(one);
    }
    let ends: Vec<&PendingWake> = wakes.iter().filter(|w| w.id.ends_with(n)).collect();
    match ends.as_slice() {
        [one] => Ok(one),
        [] => Err(format!(
            "no pending wake of this conversation is named `{name}`: {}. A wake that fired or \
             was cancelled is no longer pending, and a new one is set with `wake_at`; another \
             conversation's wake is not yours to change",
            own()
        )),
        many => Err(format!(
            "`{name}` names {} of this conversation's wakes: give more of its id",
            many.len()
        )),
    }
}

/// A wake of this conversation's that already fired (issue 79), found by the
/// node the turn that took it wrote (`wake:<short>`, `turn::catch_up`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fired {
    pub short: String,
    /// When it fired: its node's time.
    pub at_ms: u64,
    /// The turn asking is the one it opened.
    pub this_turn: bool,
}

/// The fired wake of this conversation's that `name` names, among the
/// session's `nodes`, as `turn_id` asks: a whole id or one ending in a
/// wake's short id, or the end of a short id (four characters at least). The
/// latest, when a series fired more than once. None when no fired wake has
/// that name: a pending one, another conversation's, or none at all.
pub fn fired_own(nodes: &[(u64, crate::stub::Stub)], turn_id: &str, name: &str) -> Option<Fired> {
    let n = bare(name);
    if n.len() < 4 {
        return None;
    }
    let names = |short: &str| {
        if n.len() >= short.len() {
            n.ends_with(short)
        } else {
            short.ends_with(n)
        }
    };
    // Only the harness writes a wake's node: the other nodes stay unread.
    let harness = nodes
        .iter()
        .rev()
        .filter(|(_, s)| s.origin == crate::node::Origin::Harness);
    harness.map(|(_, s)| &**s).find_map(|node| {
        let short = node.author.as_deref()?.strip_prefix("wake:")?;
        names(short).then(|| Fired {
            short: short.to_string(),
            at_ms: node.created_at_ms,
            this_turn: node.turn_id.as_deref() == Some(turn_id),
        })
    })
}

impl Fired {
    /// The refusal of `act` (`move` or `cancel`) on it, at `now_ms`, with
    /// what is pending (`own_of`).
    pub fn refusal(&self, act: &str, now_ms: u64, own: &str) -> String {
        let when = format!(
            "{} ({} ago)",
            local(self.at_ms).full(),
            span(now_ms.saturating_sub(self.at_ms))
        );
        let opened = if self.this_turn {
            ", and this turn is the one it opened"
        } else {
            ""
        };
        let next = if act == "move" {
            " To be woken again, set a new wake with `wake_at`, giving its time and its note."
        } else {
            " It will not run again."
        };
        format!(
            "Wake {} already fired, at {when}{opened}: it is no longer pending, so there is \
             nothing to {act}.{next} Now {own}.",
            self.short
        )
    }
}

/// `resolve_own` for a call that `act`s (`move`, `cancel`), and when nothing
/// pending has the name, whether a wake by that name already fired here: its
/// refusal says so (issue 79), where the refusal of a name no wake of this
/// conversation's ever had stays as it was.
fn resolve_or_fired<'a>(
    tc: &TurnCtx<'_>,
    pending: &'a [PendingWake],
    name: &str,
    act: &str,
) -> Result<&'a PendingWake, String> {
    let n = bare(name);
    let missing = n.len() >= 4 && !pending.iter().any(|w| w.id.ends_with(n));
    resolve_own(pending, name).map_err(|why| {
        if !missing {
            return why;
        }
        let fired = tc
            .store
            .transcript(tc.session_id)
            .ok()
            .and_then(|nodes| fired_own(&nodes, tc.turn_id, name));
        match fired {
            Some(f) => f.refusal(act, tc.kernel.now_ms(), &own_of(pending)),
            None => why,
        }
    })
}

/// This turn's execution's pending wakes, soonest first.
fn pending_of(tc: &TurnCtx<'_>) -> Result<Vec<PendingWake>, String> {
    tc.kernel
        .execution(tc.execution_id)
        .map_err(|e| format!("Not changed: {e:#}"))?
        .map(|e| e.wakes)
        .ok_or_else(|| "Not changed: this conversation has no execution".to_string())
}

/// The reminder of a task on his list is changed on the task, which says when it reminds (`project/remind.rs`).
fn of_a_task(tc: &TurnCtx<'_>, w: &PendingWake) -> Result<(), String> {
    let t = crate::project::remind::task_of(tc.store, &w.id).map_err(|e| format!("{e:#}"))?;
    match t {
        Some(t) => Err(format!(
            "Not changed: that is the reminder of the task \u{201c}{}\u{201d} ({}) on the owner's list. Change it there: \
             task_update with `remind` and a time, or `none`.",
            t.title,
            t.short()
        )),
        None => Ok(()),
    }
}

fn when_of(w: &PendingWake, now_ms: u64) -> String {
    format!(
        "{} (in {})",
        local(w.due_at_ms).full(),
        span(w.due_at_ms.saturating_sub(now_ms))
    )
}

/// Run `wake.cancel` for the turn `tc`: end the wake, and say what is left.
pub fn cancel(tc: &TurnCtx<'_>, input: &Value) -> Result<(String, Value), String> {
    private_only(tc, CANCEL)?;
    let i: CancelInput = parse(input)?;
    let pending = pending_of(tc)?;
    let w = resolve_or_fired(tc, &pending, &i.id, "cancel")?.clone();
    of_a_task(tc, &w)?;
    let short = crate::task::short(&w.id);
    let Some((e, _)) = tc
        .kernel
        .cancel_wake(tc.execution_id, &w.id, BY)
        .map_err(|e| format!("Not cancelled: {e:#}"))?
    else {
        return Err(format!(
            "Wake {short} is no longer pending: it ran, or was cancelled, just now."
        ));
    };
    tc.commitments.set(e.wakes.clone());
    let now = tc.kernel.now_ms();
    tc.record(&crate::fact::tool::WakeCancelled {
        short: &short,
        note: &w.note,
        pending: e.wakes.len(),
    });
    let series = w.repeat.is_some();
    let max = tc.kernel.config().wakes.max_wakes;
    Ok((
        format!(
            "Cancelled wake {short}, due {}: \"{}\" will not run{}. {} of {max} wakes \
             are pending.",
            when_of(&w, now),
            crate::session::title_from(&w.note, &tc.scrubber.cuts()),
            if series {
                ", and its series is ended"
            } else {
                ""
            },
            crate::wake::checks(&e.wakes)
        ),
        json!({"wake_id": w.id, "short": short, "cancelled": true, "series": series,
               "pending": e.wakes.len()}),
    ))
}

/// Where `i` moves `w`, from `now_ms`, or why it cannot.
fn target(
    w: &PendingWake,
    i: &MoveInput,
    now_ms: u64,
    (zone, max_ahead_ms): (&theseus_kernel::TimeZone, u64),
) -> Result<MoveTo, String> {
    let due = match (&i.at, &i.after) {
        (None, None) => {
            return Err(
                "give `after` (a duration such as 10m or 2h) or `at` (an RFC 3339 time)".into(),
            )
        }
        (Some(_), Some(_)) => return Err("give `at` or `after`, not both".into()),
        (at, after) => {
            crate::wake::due_from(at.as_deref(), after.as_deref(), now_ms, max_ahead_ms)?
        }
    };
    if !i.series {
        // The next occurrence alone; a series ends at `until`.
        if let Some(until) = w.repeat.as_ref().and_then(|r| r.until_ms) {
            if due > until {
                return Err(format!(
                    "that is past the series' end ({}): move it earlier, or move the series",
                    local(until).full()
                ));
            }
        }
        return Ok(MoveTo {
            due_at_ms: due,
            repeat: None,
        });
    }
    let Some(r) = &w.repeat else {
        return Err(
            "this wake does not repeat, so it has no series to move: leave out \
                    `series` to move it"
                .into(),
        );
    };
    let moved = Repeat {
        first_ms: due,
        ..r.clone()
    };
    let Some(first) = moved.first(zone) else {
        return Err(format!(
            "the series' `until` ({}) comes before that time: nothing would run",
            r.until_ms.map(|u| local(u).full()).unwrap_or_default()
        ));
    };
    if first.saturating_sub(now_ms) > max_ahead_ms || first.saturating_sub(now_ms) < MIN_AHEAD_MS {
        return Err(format!(
            "a series' next time must be between 1 s and {} days from now",
            max_ahead_ms / 86_400_000
        ));
    }
    Ok(MoveTo {
        due_at_ms: first,
        repeat: Some(moved),
    })
}

/// Run `wake.move` for the turn `tc`: the wake keeps its id, and its next
/// time, or its series', is the new one.
pub fn move_to(tc: &TurnCtx<'_>, input: &Value) -> Result<(String, Value), String> {
    private_only(tc, MOVE)?;
    let i: MoveInput = parse(input)?;
    let pending = pending_of(tc)?;
    let w = resolve_or_fired(tc, &pending, &i.id, "move")?.clone();
    of_a_task(tc, &w)?;
    let short = crate::task::short(&w.id);
    if w.probe().is_some() {
        return Err(format!(
            "Wake {short} is a watch: it checks on its own interval until it gives up, and its \
             time is not moved. Cancel it (`wake_cancel`) and set another if it should differ."
        ));
    }
    let now = tc.kernel.now_ms();
    let kc = tc.kernel.config();
    let to = target(&w, &i, now, (&kc.zone, kc.wakes.max_ahead_ms))?;
    // Whose doing its turn is, is this turn's too.
    let mover = crate::exchange::cause::Cause::Turn(tc.turn_id.into());
    crate::exchange::cause::also(tc.store, &w, mover).map_err(|e| format!("Not moved: {e:#}"))?;
    let Some(moved) = tc
        .kernel
        .move_wake(tc.guard, &w.id, to, BY)
        .map_err(|e| format!("Not moved: {e:#}"))?
    else {
        return Err(format!(
            "Wake {short} is no longer pending: it ran, or was cancelled, just now."
        ));
    };
    tc.commitments.set(moved.list.clone());
    // A wake this turn moved is one it set: it backs the turn's promise (issue 79).
    tc.commitments
        .scheduled_one(crate::commitments::Scheduled::wake(
            &w.id,
            format!("wake {short} moved"),
        ));
    let (old, new) = (when_of(&moved.from, now), when_of(&moved.wake, now));
    let series = moved
        .wake
        .repeat
        .as_ref()
        .map(|r| format!(", {}", series_of(r)));
    tc.record(&crate::fact::tool::WakeMoved {
        short: &short,
        from: &old,
        to: &new,
        series: series.as_deref(),
    });
    let max = tc.kernel.config().wakes.max_wakes;
    Ok((
        format!(
            "Moved wake {short} from {old} to {new}; it keeps its id{}. {} of {max} \
             wakes are pending.",
            series.as_deref().unwrap_or(""),
            crate::wake::checks(&moved.list)
        ),
        json!({"wake_id": w.id, "short": short, "from_ms": moved.from.due_at_ms,
               "due_at_ms": moved.wake.due_at_ms, "due_local": local(moved.wake.due_at_ms).full(),
               "in_ms": moved.wake.due_at_ms.saturating_sub(now), "series": i.series,
               "pending": moved.list.len()}),
    ))
}

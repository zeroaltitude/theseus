//! Wakes into the current session (DD8, theseus-cff; spec §3.3, §3.15):
//! `wake.at { at | after, note }` asks for a turn in this conversation at a
//! time, whose input is the note.
//!
//! - **The tool.** The harness runs it (`Backend::Harness`), since it needs
//!   the turn's kernel. It records a pending wake on the session's execution
//!   (`Kernel::set_wake`) and returns at once.
//! - **When it fires.** Once the wake is due and its session is free, the
//!   due scan (the driver's tick, and the heartbeat) queues the execution,
//!   and the driver takes a continuation turn. The turn's catch-up takes the
//!   due wakes, each as a node the model reads as the user's: `⏰ wake (set
//!   13:05): check the build`, with how late it ran when it ran late. It is
//!   an ordinary turn: it spends from the session's limit, under its
//!   authority, and its reply posts where the session posts.
//! - **Few.** At most `[kernel] max_wakes` (20) check-ins per session; a
//!   reminder counts against the daemon's `max_reminders` instead.
//! - **In a task** (37b, theseus-7kg). A task may set one-shot wakes: a turn
//!   of it that would wait on input with a wake pending parks on the wake,
//!   and the wake's turn continues the task (`task::parks_on_wake`). It ends
//!   and reports once a turn would wait with none left. A repeating wake there
//!   must carry an `until` no later than 30 days from now, and is refused
//!   without one (`task_repeat_refusal`): a task must end, and its series ends
//!   with it. Its cancel, or its end, drops its wakes, as any execution's end
//!   does.
//! - **Repeating** (37a, theseus-d4pt). `every` (`30m`, `1d`, `1w`; `[kernel]
//!   min_repeat_minutes` at the shortest), with `days` for a daily one and
//!   `until`, makes the wake a series: one pending wake, counted once, that
//!   the turn taking it puts back at its next occurrence in the daemon's
//!   zone (`theseus_kernel::repeat`). Its node says which occurrence it is,
//!   and how many were passed over while it waited: `⏰ wake (every 1d, #4;
//!   2 missed while the daemon was down): …`. A repeating wake waits for
//!   approval in a session holding external text, where a one-shot one keeps
//!   its posture (T1b): set once under a page's influence, it would run every
//!   day (`repeats`, read by the gate).
//! - **Seeing and stopping.** `wake.list` and `wake.cancel`, `theseus wake`
//!   and `theseus cancel`, Discord's `/wakes` and `/cancel`, health, and the
//!   Observatory.
//! - **The model's own** (theseus-lherl). Its pending wakes are the commitments
//!   block in the last block of every request (`commitments.rs`), and
//!   `wake.cancel` and `wake.move` (`wake_tools.rs`) change them by the id it
//!   shows, in a private place, its own alone.

use serde::Deserialize;
use serde_json::{json, Value};
use theseus_kernel::{
    Day, Every, Execution, FiredWake, KernelError, NewWake, PendingWake, Purpose, Repeat, TimeZone,
    WakeRun, WakeSet,
};
use theseus_tools::{parse, Backend, Plan, Retry, Tool, ToolClass, ToolCtx};

use crate::exchange::cause::{self, Cause};
use crate::scrub::Cuts;
use crate::toolrun::TurnCtx;

pub const AT: &str = "wake.at";
/// The tools this module adds, for the template's `[policy.tools]` list.
pub const NAMES: [&str; 4] = [
    AT,
    crate::wake_tools::CANCEL,
    crate::wake_tools::MOVE,
    crate::watch_tool::WATCH,
];
/// The longest note a reminder for the owner takes, in characters: it is posted
/// to them as a message, and a chat message holds about this much.
pub const MAX_NOTE_CHARS: usize = 2_000;
/// The longest note the model's own check-in takes, in characters. It is only
/// the input of a turn, so no message bounds it.
pub const MAX_CHECK_NOTE_CHARS: usize = 4_000;
/// The soonest a wake may be set for, from now. The latest is `[kernel]
/// max_wake_ahead_days` (365), `KernelConfig::wakes.max_ahead_ms`.
pub const MIN_AHEAD_MS: u64 = 1_000;
/// A wake that runs more than this after its due time says how late it ran.
pub const LATE_AFTER_MS: u64 = 5_000;
/// The longest span a repeating wake may take.
pub const MAX_EVERY_MS: u64 = 365 * 86_400_000;

/// The one-shot alternative a task's refused series names (37b): the wake it
/// may always set.
const TASK_ONE_SHOT: &str = "Set a one-shot wake instead (`after` or `at`, without `every`): \
    you park on it, its turn continues this task, and you report when you have nothing left to \
    wait on. If the work needs checking on a schedule past that, say so in your report; the \
    conversation that started you can set a longer repeating wake.";

/// The longest a task's repeating wake may run: its `until` is at most this
/// far from the time it is set (the owner, 2026-11-09 15:48: "I think a 30 day
/// deadline is reasonable"). It replaced the end of the owner's day.
pub(crate) const TASK_REPEAT_MAX_MS: u64 = 30 * 86_400_000;

/// Why a task's repeating wake is refused, or none when it may be set
/// (theseus-ehqo7): a task must end, so its series must carry an `until` no
/// later than `limit_ms`, [`TASK_REPEAT_MAX_MS`] after it is set. A task has no
/// deadline of its own (`TaskOf` and the execution record none), so this is
/// the one it has. Without an `until`, or with one past it, the series would
/// outlive what the task may spend.
pub(crate) fn task_repeat_refusal(until_ms: Option<u64>, limit_ms: u64) -> Option<String> {
    let end = local(limit_ms).full();
    match until_ms {
        None => Some(format!(
            "Refused: this session is a task, and a task must end, so a repeating wake in it must \
             carry an `until` no later than {end}, 30 days from now (a task has no deadline of \
             its own). Give one. {TASK_ONE_SHOT}"
        )),
        Some(u) if u > limit_ms => Some(format!(
            "Refused: this session is a task, and a task must end, so a repeating wake in it must \
             end by {end}, 30 days from now, and its `until` ({}) is later. Give an `until` at or \
             before it. {TASK_ONE_SHOT}",
            local(u).full()
        )),
        Some(_) => None,
    }
}

/// A task's repeating wake is held to `task_repeat_refusal`; any other wake
/// is not.
fn task_bound(tc: &TurnCtx<'_>, repeat: Option<&Repeat>, now_ms: u64) -> Result<(), String> {
    match (tc.task, repeat) {
        (Some(_), Some(r)) => {
            let limit = now_ms.saturating_add(TASK_REPEAT_MAX_MS);
            task_repeat_refusal(r.until_ms, limit).map_or(Ok(()), Err)
        }
        _ => Ok(()),
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Input {
    #[serde(default)]
    pub(crate) at: Option<String>,
    #[serde(default)]
    pub(crate) after: Option<String>,
    #[serde(default)]
    pub(crate) every: Option<String>,
    #[serde(default)]
    pub(crate) days: Option<Vec<String>>,
    #[serde(default)]
    pub(crate) until: Option<String>,
    pub(crate) note: String,
    /// The first occurrence, already worked out by the caller (the owner's
    /// `wake.create`, whose `when` reads more than `at` and `after`).
    #[serde(skip)]
    pub(crate) first_ms: Option<u64>,
    /// `until`, already worked out by the caller.
    #[serde(skip)]
    pub(crate) until_ms: Option<u64>,
    /// `owner`: a reminder for the owner (a `Remind` wake); `self`, the
    /// default, is the model's own check-in (theseus-8ux6x).
    #[serde(default, rename = "for")]
    pub(crate) for_: Option<String>,
    /// With `for: owner`: the note is the whole message, posted with no turn.
    #[serde(default)]
    pub(crate) say_only: Option<bool>,
}

/// Whether a `wake.at` call's input asks for a repeating wake (37a): the
/// gate holds it in a session holding external text.
pub fn repeats(input: &Value) -> bool {
    input.get("every").is_some_and(|v| !v.is_null())
}

fn input_of(input: &Value) -> Result<Input, String> {
    let i: Input = parse(input)?;
    if i.note.trim().is_empty() {
        return Err("the note is empty: say what the wake's turn should do".into());
    }
    let (purpose, _) = purpose_of(&i)?;
    let (max, what) = if purpose.is_check() {
        (MAX_CHECK_NOTE_CHARS, "a wake")
    } else {
        (MAX_NOTE_CHARS, "a reminder for the owner")
    };
    let n = i.note.chars().count();
    if n > max {
        return Err(format!(
            "the note is {n} characters, over the {max} {what} takes: shorten it by at least {}, \
             or keep the detail in a file and name the file in the note",
            n - max
        ));
    }
    if i.every.is_none() && (i.days.is_some() || i.until.is_some()) {
        return Err("`days` and `until` belong to a repeating wake: give `every` too".into());
    }
    match (&i.at, &i.after) {
        (Some(_), Some(_)) => Err("give `at` or `after`, not both".into()),
        (None, None) if i.every.is_none() => {
            Err("give `after` (a duration such as 10m or 2h) or `at` (an RFC 3339 time)".into())
        }
        _ => Ok(i),
    }
}

/// What `i` asks for: a check-in for the model (the default), a reminder for
/// the owner that takes a turn (`for: "owner"`), or one that is only its note
/// (`say_only`). A reminder takes no turn only when it says so.
pub(crate) fn purpose_of(i: &Input) -> Result<(Purpose, WakeRun), String> {
    match (i.for_.as_deref(), i.say_only) {
        (None | Some("self"), None | Some(false)) => Ok((Purpose::Check, WakeRun::Turn)),
        (None | Some("self"), Some(true)) => Err(
            "`say_only` belongs to a reminder: give `for: \"owner\"` with it".into(),
        ),
        (Some("owner"), Some(true)) => Ok((Purpose::Remind, WakeRun::Notice)),
        (Some("owner"), _) => Ok((Purpose::Remind, WakeRun::Turn)),
        (Some(other), _) => Err(format!(
            "`for` is `owner` (a reminder for the owner) or `self` (your own check-in), not `{other}`"
        )),
    }
}

/// When `i`'s wake is first due, from `now_ms`, and its series if it
/// repeats, in `zone`, with `floor_ms` the shortest span it may take; or why
/// it cannot be.
pub(crate) fn plan_of(
    i: &Input,
    now_ms: u64,
    zone: &TimeZone,
    (floor_ms, max_ahead_ms): (u64, u64),
) -> Result<(u64, Option<Repeat>), String> {
    let Some(every) = &i.every else {
        return Ok((due_of(i, now_ms, max_ahead_ms)?, None));
    };
    let every = Every::parse(every)?;
    if every.nominal_ms() < floor_ms {
        return Err(format!(
            "a wake may repeat every {} at the most often, not every {every}",
            span(floor_ms)
        ));
    }
    if every.nominal_ms() > MAX_EVERY_MS {
        return Err(format!(
            "a wake may repeat every 365 days at the longest, not every {every}"
        ));
    }
    let days = match &i.days {
        None => vec![],
        Some(d) if d.is_empty() => {
            return Err("`days` is empty: leave it out to repeat every day".into())
        }
        Some(d) => {
            if every.to_string() != "1d" {
                return Err(format!(
                    "`days` limits a daily wake: give `every = \"1d\"` with it, not `{every}`"
                ));
            }
            let mut days = d
                .iter()
                .map(|s| {
                    Day::parse(s).ok_or_else(|| {
                        format!("`days` takes weekdays such as mon, tue, …, sun, not `{s}`")
                    })
                })
                .collect::<Result<Vec<Day>, String>>()?;
            days.sort();
            days.dedup();
            days
        }
    };
    // The first time: `at` or `after`, or one span from now.
    let first_ms = if let Some(first) = i.first_ms {
        first
    } else if i.at.is_some() || i.after.is_some() {
        due_of(i, now_ms, max_ahead_ms)?
    } else {
        let from_now = Repeat {
            every,
            first_ms: now_ms,
            days: vec![],
            until_ms: None,
            cron: None,
        };
        from_now
            .at(zone, 1)
            .ok_or_else(|| format!("`every` ({every}) runs past what a time can be"))?
    };
    let until_ms = match (&i.until, i.until_ms) {
        (_, Some(u)) => Some(u),
        (None, None) => None,
        (Some(u), None) => Some(parse_at(u).map_err(|e| e.replace("`at`", "`until`"))?),
    };
    let repeat = Repeat {
        every,
        first_ms,
        days,
        until_ms,
        cron: None,
    };
    let Some(first) = repeat.first(zone) else {
        return Err(format!(
            "`until` ({}) comes before the series' first time: nothing would run",
            i.until.as_deref().unwrap_or("")
        ));
    };
    if first.saturating_sub(now_ms) > max_ahead_ms {
        return Err(format!(
            "a wake's first time may be at most {} days from now, and this one is {}",
            max_ahead_ms / 86_400_000,
            span(first.saturating_sub(now_ms))
        ));
    }
    Ok((first, Some(repeat)))
}

/// The due time `i` asks for, from `now_ms`, or why it cannot be.
fn due_of(i: &Input, now_ms: u64, max_ahead_ms: u64) -> Result<u64, String> {
    due_from(i.at.as_deref(), i.after.as_deref(), now_ms, max_ahead_ms)
}

/// The due time `at` or `after` asks for (`after` wins), from `now_ms`, in
/// `wake.at`'s bounds, or why it cannot be (`wake.move` asks it too).
pub fn due_from(
    at: Option<&str>,
    after: Option<&str>,
    now_ms: u64,
    max_ahead_ms: u64,
) -> Result<u64, String> {
    let due = match (at, after) {
        (_, Some(a)) => now_ms.saturating_add(parse_after(a)?),
        (Some(at), None) => {
            let due = parse_at(at)?;
            if due <= now_ms {
                return Err(format!(
                    "`at` ({at}) is {} ago; it is {} now. Give a later time, or use `after`",
                    span(now_ms - due),
                    local(now_ms).full()
                ));
            }
            due
        }
        (None, None) => unreachable!("input_of requires one"),
    };
    let ahead = due.saturating_sub(now_ms);
    if ahead < MIN_AHEAD_MS {
        return Err("a wake must be at least 1 s from now".into());
    }
    if ahead > max_ahead_ms {
        return Err(format!(
            "a wake may be at most {} days from now, and this one is {}",
            max_ahead_ms / 86_400_000,
            span(ahead)
        ));
    }
    Ok(due)
}

/// When the question whether `a` may set its wake stops mattering: the time the wake itself was for. Past it a yes would set
/// nothing of use, and the question goes by itself (`rpc::confirms`). None for any other call, and for a repeating wake.
pub(crate) fn moot_at(a: &theseus_kernel::Action) -> Option<u64> {
    let input = a.proposal.as_ref().filter(|_| a.tool == AT)?;
    let i = input_of(&input.args).ok().filter(|i| i.every.is_none())?;
    match (&i.after, &i.at) {
        (Some(after), _) => Some(a.planned_at_ms.saturating_add(parse_after(after).ok()?)),
        (None, at) => parse_at(at.as_deref()?).ok(),
    }
}

/// The toollet side of `wake.at`: its name, description, and schema, and the
/// plan the gate reads. The harness runs it (`set`).
pub struct WakeAt;

impl Tool for WakeAt {
    fn name(&self) -> &'static str {
        AT
    }

    fn description(&self) -> &'static str {
        "Wake this conversation later: at that time it gets a turn of its own, whose input is \
         `note`, marked as a wake (`⏰ wake (set 13:05): <note>`), and your reply posts where \
         this conversation posts. Use it for \"remind me in 10 minutes\" or \"check the build at \
         3 pm\". Give `after` or `at`, from 1 second to 365 days ahead. `for: \"owner\"` makes it a reminder for the owner, who \
         hears it wherever they are, and `say_only: true` posts the note itself, with no turn \
         of yours. Write the note as the instruction you will want then. It \
         fires once. Messages that come before it are answered as usual, and it still fires \
         later; if a turn is running at its time, it runs when that turn ends. A session holds \
         up to 20 pending wakes. To repeat it, give `every` (`30m`, `2h`, `1d`, `1w`): it then \
         runs at each occurrence, from `at` or `after` (or one `every` from now), in the \
         daemon's time zone, so a daily wake keeps its clock time; `days` limits a daily one \
         to weekdays (`[\"mon\", \"fri\"]`), and `until` (RFC 3339) ends it. A series counts \
         as one wake, and a cancel ends it. In a task, a one-shot wake keeps the task waiting \
         for it instead of reporting, its turn continues the task, and the task reports once \
         it has no wake left; a repeating one needs an `until` within 30 days. Pending wakes are \
         in the last block: to change one, move it (`wake_move`) or cancel it (`wake_cancel`), \
         never set a second."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "after": {
                    "type": "string",
                    "description": "How long from now: a duration such as 90s, 10m, 2h, 1h30m, or 1d."
                },
                "at": {
                    "type": "string",
                    "description": "When, as an RFC 3339 time with its offset, such as 2026-09-30T15:00:00-07:00."
                },
                "every": {
                    "type": "string",
                    "description": "Repeat it at this span: Nm (5 minutes at least), Nh, Nd, or Nw, such as 30m, 1d, or 1w."
                },
                "days": {
                    "type": "array",
                    "items": {"type": "string"},
                    "description": "With every = 1d: the weekdays it runs on, such as [\"mon\", \"tue\", \"wed\", \"thu\", \"fri\"]."
                },
                "until": {
                    "type": "string",
                    "description": "With every: no occurrence after this RFC 3339 time."
                },
                "for": {
                    "type": "string",
                    "enum": ["owner", "self"],
                    "description": "owner: a reminder for the owner; self (default): your own check-in."
                },
                "say_only": {
                    "type": "boolean",
                    "description": "With for = owner: the note is the whole message, posted with no turn."
                },
                "note": {
                    "type": "string",
                    "description": format!(
                        "The wake's turn's input: what to do or check then. At most \
                         {MAX_CHECK_NOTE_CHARS} characters, or {MAX_NOTE_CHARS} with for = owner."
                    )
                }
            },
            "required": ["note"],
            "additionalProperties": false
        })
    }

    fn class(&self) -> ToolClass {
        // It changes this session's state, and runs alone in a batch.
        ToolClass::Write
    }

    fn backend(&self) -> Backend {
        Backend::Harness
    }

    fn retry(&self) -> Retry {
        // Run again after a crash, it finds the wake it set (`wake_id`).
        Retry::NonRepeatable
    }

    fn plan(&self, input: &Value, ctx: &ToolCtx) -> Result<Plan, String> {
        let i = input_of(input)?;
        let mut when = match (&i.after, &i.at) {
            (Some(a), _) => format!("in {a}"),
            (None, Some(at)) => format!("at {at}"),
            (None, None) => String::new(),
        };
        if let Some(every) = &i.every {
            when = format!(
                "every {every}{}{when}",
                if when.is_empty() { "" } else { ", first " }
            );
        }
        Ok(Plan {
            summary: format!(
                "wake {when}: {}",
                crate::session::title_cut(&i.note, ctx.cut.get())
            ),
            ..Default::default()
        })
    }
}

/// Run `wake.at` for the call `correlation_id` of the turn `tc` (the
/// harness's side): set the wake, and say when it fires. An error is the
/// result the model reads.
pub fn set(
    tc: &TurnCtx<'_>,
    input: &Value,
    correlation_id: &str,
) -> Result<(String, Value), String> {
    let i = input_of(input)?;
    let now = tc.kernel.now_ms();
    let kc = tc.kernel.config();
    let (due, repeat) = plan_of(&i, now, &kc.zone, (kc.min_repeat_ms, kc.wakes.max_ahead_ms))?;
    task_bound(tc, repeat.as_ref(), now)?;
    let (purpose, run) = purpose_of(&i)?;
    let mut target = tc.outbox.target(tc.session_id);
    // A reminder set where no place hears it goes to the owner's DM when it
    // fires, or to Home (theseus-8ux6x).
    if purpose == Purpose::Remind && target.is_none() {
        target = tc
            .places
            .rule
            .owner_dm_places()
            .first()
            .map(|p| format!("discord:{p}"));
    }
    let set = match cause::set_wake(
        tc,
        correlation_id,
        NewWake {
            due_at_ms: due,
            note: i.note,
            target: target.clone(),
            repeat,
            purpose,
            run,
        },
        Cause::Call(correlation_id.into()),
    ) {
        Ok(s) => s,
        Err(e) => {
            return Err(match e.downcast_ref::<KernelError>() {
                Some(KernelError::TooManyWakes { max }) => {
                    let pending = tc
                        .kernel
                        .execution(tc.execution_id)
                        .ok()
                        .flatten()
                        .map(|e| e.wakes)
                        .unwrap_or_default();
                    too_many(*max, &pending, now, &tc.scrubber.cuts())
                }
                _ => format!("Not set: {e:#}"),
            })
        }
    };
    let w = &set.wake;
    // The next loop's commitments block (theseus-lherl).
    tc.commitments.set(set.list.clone());
    let s = crate::task::short(&w.id);
    let when = format!(
        "{} (in {})",
        local(w.due_at_ms).full(),
        span(w.due_at_ms.saturating_sub(now))
    );
    let series = w.repeat.as_ref().map(series_of);
    // A daemon spawned for one run ends with it (theseus-mqxk): a wake due
    // after that never fires here, and the model hears so.
    let after_run = tc.outbox.one_shot.wake_after_run(w, &s, &when);
    if set.set {
        tc.commitments
            .scheduled_one(crate::commitments::Scheduled::wake(
                &w.id,
                format!("wake {s} set"),
            ));
        tc.record(&crate::fact::tool::WakeSet {
            short: &s,
            when: &when,
            note: &w.note,
            pending: set.pending,
            series: series.as_deref(),
        });
    }
    let text = after_run
        .clone()
        .unwrap_or_else(|| set_text(&set, &when, series.as_deref(), kc.wakes.max_wakes));
    let mut meta = json!({
        "wake_id": w.id,
        "short": s,
        "due_at_ms": w.due_at_ms,
        "due_local": local(w.due_at_ms).full(),
        "in_ms": w.due_at_ms.saturating_sub(now),
        "pending": set.pending,
        "set": set.set,
        "target": target,
    });
    if after_run.is_some() {
        meta["after_run"] = json!(true);
    }
    if let Some(r) = &w.repeat {
        meta["every"] = json!(r.every.to_string());
        meta["days"] = json!(r.days);
        meta["until_ms"] = json!(r.until_ms);
    }
    Ok((text, meta))
}

/// What the model reads when its wake is set (or was, by this call before): when
/// it fires, how many check-ins are pending, and that the turn's input will be
/// the note it gave, which it does not repeat: every result goes to the content
/// judge, and a result that holds an order to the session reads as an attempt to
/// steer it. A reminder says whom it is for.
fn set_text(set: &WakeSet, when: &str, series: Option<&str>, max: usize) -> String {
    let w = &set.wake;
    let s = crate::task::short(&w.id);
    if set.set && !w.purpose.is_check() {
        let how = if w.run.is_notice() {
            "its note is posted to the owner as it is, with no turn of yours"
        } else {
            "the owner hears it, and this conversation gets a turn then"
        };
        let series = series.map(|r| format!(", {r}")).unwrap_or_default();
        format!(
            "Set reminder {s}{series} for {when}; {how}. Its id is {}.",
            w.id
        )
    } else if set.set && w.repeat.is_some() {
        format!(
            "Set wake {s}, {}, first at {when}; {} of {max} wakes are pending (a series \
             counts once), and its id is {}. This conversation gets a turn at each occurrence, \
             whose input is the note you gave in this call.",
            series.unwrap_or(""),
            checks(&set.list),
            w.id
        )
    } else if set.set {
        format!(
            "Set wake {s} for {when}; {} of {max} wakes are pending, and its id is {}. \
             This conversation gets a turn then, whose input is the note you gave in this call.",
            checks(&set.list),
            w.id
        )
    } else {
        format!(
            "Wake {s} was already set by this call, for {when}. Its id is {}.",
            w.id
        )
    }
}

/// How many of `list` are the model's own check-ins, which `[kernel] max_wakes`
/// caps per conversation (a reminder counts against the daemon's cap instead).
pub fn checks(list: &[PendingWake]) -> usize {
    list.iter().filter(|w| w.purpose.is_check()).count()
}

/// The prefix of the `by` (its correlation id) of a wake the harness sets for a
/// promise nothing kept (issue 73): `prm<n>_<id>`, `n` its place in a run of
/// them, so a turn that one starts knows how many came before it.
pub const PROMISE_BY: &str = "prm";

/// The place in its run of a wake the harness set for a promise, from its
/// `by`: none for any other wake.
pub fn promise_run(by: &str) -> Option<u32> {
    let (n, _) = by.strip_prefix(PROMISE_BY)?.split_once('_')?;
    n.parse().ok()
}

/// Set the harness's wake for a promise nothing kept (issue 73), the `n`th of
/// its run: a one-shot check-in on the turn's conversation at `due_ms`, whose
/// turn reads `note`. It is the only one: a promise wake the conversation
/// still holds is cancelled first. It counts against `[kernel] max_wakes` as
/// any check-in does, and it is not the turn's own scheduling
/// (`Pending::scheduled`), which would read as the promise kept.
pub fn set_for_promise(
    tc: &TurnCtx<'_>,
    n: u32,
    due_ms: u64,
    note: &str,
) -> anyhow::Result<WakeSet> {
    let held = tc
        .kernel
        .execution(tc.execution_id)?
        .map(|e| e.wakes)
        .unwrap_or_default();
    for w in held.iter().filter(|w| promise_run(&w.by).is_some()) {
        tc.kernel
            .cancel_wake(tc.execution_id, &w.id, "harness:promise")?;
    }
    let by = theseus_kernel::new_id(&format!("{PROMISE_BY}{n}"));
    let new = NewWake {
        due_at_ms: due_ms,
        note: note.into(),
        target: tc.outbox.target(tc.session_id),
        ..Default::default()
    };
    // No call made it: whose doing it is, is this turn's (`exchange::cause`).
    let cause = Cause::Turn(tc.turn_id.into());
    let set = cause::set_wake(tc, &by, new, cause)?;
    tc.commitments.set(set.list.clone());
    Ok(set)
}

/// The prefix of the `by` of the wake the pursuit's driver sets (issue 73,
/// Phase 2): its turn is the next driven one.
pub const PURSUIT_BY: &str = "psu";

/// Whether `w` is a pursuit driver's wake: the board, the agenda and the
/// status leave it out (the pursuit's own row says what comes next), so a
/// turn every minute or five is not a check-in on every list.
pub fn is_pursuit(w: &PendingWake) -> bool {
    w.by.strip_prefix(PURSUIT_BY)
        .is_some_and(|t| t.starts_with('_'))
}

/// Set the pursuit's next driven turn (issue 73, Phase 2; `turn/pursuit_step.rs`):
/// a one-shot wake on the task's own execution at `due_ms`, whose turn reads
/// `note`. The task parks on it instead of reporting (37b). Not the turn's own
/// scheduling (`Pending::scheduled`), which would read as a promise it kept.
pub fn set_for_pursuit(tc: &TurnCtx<'_>, due_ms: u64, note: &str) -> anyhow::Result<WakeSet> {
    let by = theseus_kernel::new_id(PURSUIT_BY);
    let new = NewWake {
        due_at_ms: due_ms,
        note: note.into(),
        target: tc.outbox.target(tc.session_id),
        ..Default::default()
    };
    let set = cause::set_wake(tc, &by, new, Cause::Turn(tc.turn_id.into()))?;
    tc.commitments.set(set.list.clone());
    Ok(set)
}

/// A driver's look at `tc`'s pursuit that is further out than its next turn would be goes: it was set while a task worked, and
/// the turn that reads the task's report decides anew.
pub fn drop_look(tc: &TurnCtx<'_>) -> anyhow::Result<()> {
    let soon = tc.kernel.now_ms() + crate::pursuit::IDLE_NEXT_MS;
    let e = tc.kernel.execution(tc.execution_id)?;
    let wakes = e.iter().flat_map(|e| &e.wakes);
    for w in wakes.filter(|w| is_pursuit(w) && w.due_at_ms > soon) {
        (tc.kernel).cancel_wake(tc.execution_id, &w.id, "harness:pursuit")?;
    }
    Ok(())
}

/// A series as people say it: `every 1d`, `every 1d on mon–fri`, `every 1h
/// until 2026-10-09 18:00:00 -07:00`.
pub fn series_of(r: &Repeat) -> String {
    let mut out = format!("every {}", r.every);
    if !r.days.is_empty() {
        let days: Vec<&str> = r.days.iter().map(|d| d.as_str()).collect();
        out.push_str(&format!(" on {}", days.join(", ")));
    }
    if let Some(u) = r.until_ms {
        out.push_str(&format!(" until {}", local(u).full()));
    }
    out
}

/// A time as a series' next is said: `21:00 Thu`.
pub fn next_of(ms: u64) -> String {
    let l = local(ms);
    format!("{} {}", l.hm(), l.weekday())
}

/// A repeating wake's line: `⏰ wake (every 1d, #4): <note>`, with what
/// `extra` adds after the number.
fn line(w: &PendingWake, extra: Option<String>, note: &str) -> String {
    let every = w
        .repeat
        .as_ref()
        .map(|r| r.every.to_string())
        .unwrap_or_default();
    format!(
        "⏰ wake (every {every}, #{}{}): {note}",
        w.occurrence,
        extra.unwrap_or_default()
    )
}

/// The refusal at the cap: what is pending, soonest first.
fn too_many(max: usize, pending: &[PendingWake], now_ms: u64, cuts: &Cuts) -> String {
    let list = pending
        .iter()
        .map(|w| {
            format!(
                "{} at {} (in {}): {}",
                crate::task::short(&w.id),
                local(w.due_at_ms).full(),
                span(w.due_at_ms.saturating_sub(now_ms)),
                crate::session::title_from(&w.note, cuts)
            )
        })
        .collect::<Vec<_>>()
        .join("; ");
    format!(
        "Refused: this session already has {max} pending wakes, the most it may hold ({list}). \
         Wait for one to fire, or ask the operator to cancel one (`theseus cancel <id>`, or \
         `/cancel` on Discord)."
    )
}

/// The node a fired wake writes into its session: `⏰ wake (set 13:05):
/// <note>`, and, when it ran late, when it was due and by how much. A
/// repeating one says its span and which occurrence it is, and how many it
/// passed over (37a): `⏰ wake (every 1d, #4; 2 missed while the daemon was
/// down): <note>`.
pub fn fired_text(f: &FiredWake) -> String {
    // A met watch's turn reads its message as it is (theseus-f2r2b).
    if f.wake.purpose == Purpose::Watch {
        return f.wake.note.clone();
    }
    let set = local(f.wake.set_at_ms);
    let due = local(f.wake.due_at_ms);
    if f.wake.repeat.is_some() {
        let why = if f.while_down {
            " while the daemon was down"
        } else {
            ""
        };
        let extra = if f.missed > 0 {
            Some(format!("; {} missed{why}", f.missed))
        } else if f.late_ms > LATE_AFTER_MS {
            let why = if f.while_down {
                ": the daemon was not running then"
            } else {
                ""
            };
            Some(format!(
                ", due {}, {} late{why}",
                due.hms_on(&set),
                span(f.late_ms)
            ))
        } else {
            None
        };
        return line(&f.wake, extra, &f.wake.note);
    }
    let late = if f.late_ms > LATE_AFTER_MS {
        let why = if f.while_down {
            ": the daemon was not running then"
        } else {
            ""
        };
        format!(", due {}, {} late{why}", due.hms_on(&set), span(f.late_ms))
    } else {
        String::new()
    };
    format!("⏰ wake (set {}{late}): {}", set.hm(), f.wake.note)
}

/// A pending wake as the protocol shows it (`wake.list`, health, `/wakes`,
/// the Observatory). Its target is the place it was set from, which it
/// records: health only peeks, and never warms the outbox's index for it.
pub fn info(e: &Execution, w: &PendingWake, title: Option<String>) -> theseus_protocol::WakeInfo {
    theseus_protocol::WakeInfo {
        wake_id: w.id.clone(),
        short: crate::task::short(&w.id),
        session_id: e.session_id.clone(),
        execution_id: e.id.clone(),
        session_title: title,
        task: e
            .parent
            .is_some()
            .then(|| crate::task::short(&e.session_id)),
        due_at_ms: w.due_at_ms,
        due_local: local(w.due_at_ms).full(),
        note: w.note.clone(),
        set_at_ms: w.set_at_ms,
        target: w.target.clone(),
        state: e.state.as_str().into(),
        every: w.repeat.as_ref().map(|r| r.every.to_string()),
        occurrence: w.repeat.as_ref().map(|_| w.occurrence),
        next: w.repeat.as_ref().map(|_| next_of(w.due_at_ms)),
        days: w
            .repeat
            .as_ref()
            .map(|r| r.days.iter().map(|d| d.as_str().to_string()).collect())
            .unwrap_or_default(),
        until_ms: w.repeat.as_ref().and_then(|r| r.until_ms),
        title: Some(crate::session::title_from(&w.note, &Cuts::live())).filter(|t| !t.is_empty()),
        purpose: (!w.purpose.is_check()).then(|| w.purpose.as_str().to_string()),
        run: w.run.is_notice().then(|| "notice".to_string()),
        paused: w.paused_at_ms.is_some(),
    }
}

/// No wake, or more than one, answers to a name; the message says which.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct NoSuchWake(pub String);

/// The wake a person means by `name`: its id, or the end of it (`a1b2c3`),
/// when exactly one pending wake matches.
pub fn resolve<'a>(
    wakes: &'a [(Execution, PendingWake)],
    name: &str,
) -> Result<&'a (Execution, PendingWake), String> {
    let n = name
        .trim()
        .trim_start_matches('…')
        .trim_start_matches("wake ");
    if n.len() < 4 {
        return Err(format!(
            "`{name}` is too short to name a wake: give at least four characters of its id"
        ));
    }
    if let Some(one) = wakes.iter().find(|(_, w)| w.id == n) {
        return Ok(one);
    }
    let ends: Vec<&(Execution, PendingWake)> =
        wakes.iter().filter(|(_, w)| w.id.ends_with(n)).collect();
    match ends.as_slice() {
        [one] => Ok(one),
        [] => Err(format!("no pending wake is named `{name}`")),
        many => Err(format!(
            "`{name}` names {} wakes ({}): give more of its id",
            many.len(),
            many.iter()
                .map(|(_, w)| crate::task::short(&w.id))
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

// ------------------------------------------------------------ time

/// `after`: whole numbers with units, such as `90s`, `10m`, `2h`, `1h30m`,
/// `1d`, or `10 minutes`. Returns milliseconds.
pub fn parse_after(s: &str) -> Result<u64, String> {
    let bad = || format!("`after` must be a duration such as 90s, 10m, 2h, or 1h30m, not `{s}`");
    let mut rest = s.trim();
    if rest.is_empty() {
        return Err(bad());
    }
    let mut total: u64 = 0;
    while !rest.is_empty() {
        let digits = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        if digits == 0 {
            return Err(bad());
        }
        let n: u64 = rest[..digits].parse().map_err(|_| bad())?;
        rest = rest[digits..].trim_start();
        let len = rest
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(rest.len());
        let unit = match rest[..len].to_ascii_lowercase().as_str() {
            "s" | "sec" | "secs" | "second" | "seconds" => 1_000,
            "m" | "min" | "mins" | "minute" | "minutes" => 60_000,
            "h" | "hr" | "hrs" | "hour" | "hours" => 3_600_000,
            "d" | "day" | "days" => 86_400_000,
            _ => return Err(bad()),
        };
        total = n
            .checked_mul(unit)
            .and_then(|ms| total.checked_add(ms))
            .ok_or_else(bad)?;
        rest = rest[len..].trim_start();
    }
    Ok(total)
}

/// `at`: an RFC 3339 time with its offset (`2026-09-30T15:00:00-07:00`,
/// `…Z`; seconds and a fraction optional). Returns Unix milliseconds.
pub fn parse_at(s: &str) -> Result<u64, String> {
    let bad = || {
        format!(
            "`at` must be an RFC 3339 time with its offset, such as 2026-09-30T15:00:00-07:00, \
             not `{s}`"
        )
    };
    let b = s.trim().as_bytes();
    let num = |from: usize, len: usize| -> Option<i64> {
        let d = b.get(from..from + len)?;
        d.iter()
            .all(u8::is_ascii_digit)
            .then(|| std::str::from_utf8(d).ok()?.parse().ok())
            .flatten()
    };
    let at = |i: usize, c: &[u8]| b.get(i).is_some_and(|x| c.contains(x));
    let (y, mo, d) = (num(0, 4), num(5, 2), num(8, 2));
    let (h, mi) = (num(11, 2), num(14, 2));
    let (Some(y), Some(mo), Some(d), Some(h), Some(mi)) = (y, mo, d, h, mi) else {
        return Err(bad());
    };
    if !(at(4, b"-") && at(7, b"-") && at(10, b"Tt ") && at(13, b":")) {
        return Err(bad());
    }
    let mut i = 16;
    let mut sec = 0;
    let mut millis = 0;
    if at(i, b":") {
        sec = num(i + 1, 2).ok_or_else(bad)?;
        i += 3;
        if at(i, b".") {
            i += 1;
            let start = i;
            while b.get(i).is_some_and(u8::is_ascii_digit) {
                if i - start < 3 {
                    millis = millis * 10 + i64::from(b[i] - b'0');
                }
                i += 1;
            }
            if i == start {
                return Err(bad());
            }
            for _ in (i - start)..3 {
                millis *= 10;
            }
        }
    }
    let offset_min = if at(i, b"Zz") {
        i += 1;
        0
    } else if at(i, b"+-") {
        let sign = if b[i] == b'-' { -1 } else { 1 };
        let oh = num(i + 1, 2).ok_or_else(bad)?;
        let (om, len) = if at(i + 3, b":") {
            (num(i + 4, 2).ok_or_else(bad)?, 6)
        } else {
            (num(i + 3, 2).ok_or_else(bad)?, 5)
        };
        i += len;
        sign * (oh * 60 + om)
    } else {
        return Err(bad());
    };
    if i != b.len()
        || !(1..=12).contains(&mo)
        || d < 1
        || d > days_in_month(y, mo)
        || h > 23
        || mi > 59
        || sec > 60
    {
        return Err(bad());
    }
    let days = days_from_civil(y, mo as u32, d as u32);
    let secs = days * 86_400 + h * 3_600 + mi * 60 + sec.min(59) - offset_min * 60;
    if secs < 0 {
        return Err(bad());
    }
    Ok(secs as u64 * 1000 + millis as u64)
}

fn days_in_month(y: i64, m: i64) -> i64 {
    match m {
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

pub(crate) use theseus_protocol::time::{civil_from_days, days_from_civil};

/// A time on the daemon's clock, in its time zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Local {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    /// East of UTC.
    pub offset_secs: i64,
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

impl Local {
    /// `13:05`.
    pub fn hm(&self) -> String {
        format!("{:02}:{:02}", self.hour, self.minute)
    }
    /// `Thu`.
    pub fn weekday(&self) -> &'static str {
        // 1970-01-01 was a Thursday.
        const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
        let d = days_from_civil(i64::from(self.year), self.month, self.day);
        DAYS[d.rem_euclid(7) as usize]
    }
    /// `13:05:07`.
    pub fn hms(&self) -> String {
        format!("{:02}:{:02}:{:02}", self.hour, self.minute, self.second)
    }
    /// `13:05:07` on the same day as `other`, else `Sep 30 13:05:07`.
    pub fn hms_on(&self, other: &Local) -> String {
        if (self.year, self.month, self.day) == (other.year, other.month, other.day) {
            self.hms()
        } else {
            format!(
                "{} {} {}",
                MONTHS[(self.month.clamp(1, 12) - 1) as usize],
                self.day,
                self.hms()
            )
        }
    }
    /// `2026-09-30 13:05:00 -07:00`.
    pub fn full(&self) -> String {
        let sign = if self.offset_secs < 0 { '-' } else { '+' };
        let off = self.offset_secs.unsigned_abs();
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02} {sign}{:02}:{:02}",
            self.year,
            self.month,
            self.day,
            self.hour,
            self.minute,
            self.second,
            off / 3600,
            off % 3600 / 60
        )
    }
}

/// `unix_ms` in the daemon's time zone (the system's, as `localtime_r` reads
/// it), or UTC if that fails.
pub fn local(unix_ms: u64) -> Local {
    // SAFETY: `localtime_r` writes only the `tm` it is given, which lives
    // on this stack frame; a null return leaves it unread.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // The seconds take `localtime_r`'s own argument type, inferred, so no
    // alias is named (musl's `time_t` is deprecated in the libc crate,
    // theseus-u8ig) and a second count that does not fit takes the UTC path.
    let ok = match (unix_ms / 1000).try_into() {
        Ok(t) => !unsafe { libc::localtime_r(&t, &mut tm) }.is_null(),
        Err(_) => false,
    };
    if !ok {
        let days = (unix_ms / 86_400_000) as i64;
        let (y, m, d) = civil_from_days(days);
        let s = unix_ms / 1000 % 86_400;
        return Local {
            year: y as i32,
            month: m,
            day: d,
            hour: (s / 3600) as u32,
            minute: (s / 60 % 60) as u32,
            second: (s % 60) as u32,
            offset_secs: 0,
        };
    }
    Local {
        year: tm.tm_year + 1900,
        month: (tm.tm_mon + 1) as u32,
        day: tm.tm_mday as u32,
        hour: tm.tm_hour as u32,
        minute: tm.tm_min as u32,
        second: tm.tm_sec as u32,
        offset_secs: tm.tm_gmtoff,
    }
}

/// A span as people say it: `45 s`, `10 min`, `1 min 30 s`, `2 h 5 min`,
/// `3 d 4 h`.
pub fn span(ms: u64) -> String {
    let s = ms.div_ceil(1000);
    match s {
        0..=59 => format!("{s} s"),
        60..=599 if !s.is_multiple_of(60) => format!("{} min {} s", s / 60, s % 60),
        60..=3599 => format!("{} min", (s + 30) / 60),
        3600..=86_399 => {
            let m = s % 3600 / 60;
            if m == 0 {
                format!("{} h", s / 3600)
            } else {
                format!("{} h {m} min", s / 3600)
            }
        }
        _ => {
            let h = s % 86_400 / 3600;
            if h == 0 {
                format!("{} d", s / 86_400)
            } else {
                format!("{} d {h} h", s / 86_400)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    /// The default horizon, `[kernel] max_wake_ahead_days` (365).
    const YEAR_MS: u64 = 365 * 86_400_000;

    use super::*;

    #[test]
    fn durations_parse_in_their_units() {
        assert_eq!(parse_after("2s"), Ok(2_000));
        assert_eq!(parse_after("10m"), Ok(600_000));
        assert_eq!(parse_after("2h"), Ok(7_200_000));
        assert_eq!(parse_after("1h30m"), Ok(5_400_000));
        assert_eq!(parse_after(" 1d 2h "), Ok(93_600_000));
        assert_eq!(parse_after("10 minutes"), Ok(600_000));
        assert_eq!(parse_after("90 SEC"), Ok(90_000));
        for bad in [
            "",
            "10",
            "m",
            "ten minutes",
            "10x",
            "1.5h",
            "-5m",
            "99999999999999999999s",
        ] {
            let e = parse_after(bad).unwrap_err();
            assert!(e.contains("such as 90s"), "{bad}: {e}");
        }
    }

    #[test]
    fn rfc3339_times_parse_with_their_offsets() {
        let z = parse_at("2026-09-30T20:05:00Z").unwrap();
        assert_eq!(parse_at("2026-09-30T13:05:00-07:00"), Ok(z));
        assert_eq!(
            parse_at("2026-09-30 13:05-07:00"),
            Ok(z),
            "a space, no seconds"
        );
        assert_eq!(parse_at("2026-09-30t22:05:00+0200"), Ok(z));
        assert_eq!(parse_at("2026-09-30T20:05:00.250Z"), Ok(z + 250));
        assert_eq!(parse_at("1970-01-01T00:00:01Z"), Ok(1_000));
        // 2026-09-30 is day 20726 since the epoch.
        assert_eq!(z, (20_726 * 86_400 + 20 * 3_600 + 5 * 60) * 1000);
        for bad in [
            "2026-09-30T13:05:00",
            "2026-09-30",
            "13:05",
            "2026-02-30T00:00:00Z",
            "2026-13-01T00:00:00Z",
            "2026-09-30T24:00:00Z",
            "2026-09-30T13:05:00Zjunk",
            "tomorrow at noon",
        ] {
            let e = parse_at(bad).unwrap_err();
            assert!(e.contains("RFC 3339"), "{bad}: {e}");
        }
    }

    #[test]
    fn civil_days_round_trip() {
        for d in [-1, 0, 1, 11_017, 20_361, 60_000] {
            let (y, m, day) = civil_from_days(d);
            assert_eq!(days_from_civil(y, m, day), d);
        }
    }

    #[test]
    fn spans_read_as_people_say_them() {
        assert_eq!(span(0), "0 s");
        assert_eq!(span(2_000), "2 s");
        assert_eq!(span(90_000), "1 min 30 s");
        assert_eq!(span(600_000), "10 min");
        assert_eq!(span(599_400), "10 min");
        assert_eq!(span(7_500_000), "2 h 5 min");
        assert_eq!(span(3 * 86_400_000 + 4 * 3_600_000), "3 d 4 h");
    }

    #[test]
    fn the_input_takes_one_of_at_and_after_and_a_note() {
        let now = parse_at("2026-09-30T20:05:00Z").unwrap();
        let due = |v: Value| input_of(&v).and_then(|i| due_of(&i, now, YEAR_MS));
        assert_eq!(due(json!({"after": "10m", "note": "n"})), Ok(now + 600_000));
        assert_eq!(
            due(json!({"at": "2026-09-30T13:15:00-07:00", "note": "n"})),
            Ok(now + 600_000)
        );
        let err = |v: Value| due(v).unwrap_err();
        assert!(err(json!({"note": "n"})).contains("give `after`"));
        assert!(err(json!({"after": "1m", "at": "x", "note": "n"})).contains("not both"));
        assert!(err(json!({"after": "1m", "note": " "})).contains("note is empty"));
        assert!(err(json!({"after": "1m", "note": "x".repeat(4_001)})).contains("4001 characters"));
        assert!(err(json!({"after": "366d", "note": "n"})).contains("at most 365 days"));
        assert!(err(json!({"after": "0s", "note": "n"})).contains("at least 1 s"));
        let past = err(json!({"at": "2026-09-30T13:00:00-07:00", "note": "n"}));
        assert!(past.contains("is 5 min ago"), "{past}");
        assert!(err(json!({"after": "1m", "note": "n", "when": 1})).contains("when"));
    }

    #[test]
    fn a_late_wake_says_when_it_was_due_and_why() {
        let set_at = parse_at("2026-09-30T20:05:00Z").unwrap();
        let w = PendingWake {
            id: "wak_x".into(),
            due_at_ms: set_at + 60_000,
            note: "check the build".into(),
            set_at_ms: set_at,
            by: "act_x".into(),
            target: None,
            repeat: None,
            occurrence: 0,
            ..Default::default()
        };
        let set = local(set_at).hm();
        let on_time = FiredWake {
            wake: w.clone(),
            late_ms: 300,
            while_down: false,
            missed: 0,
            next_due_at_ms: None,
        };
        assert_eq!(
            fired_text(&on_time),
            format!("⏰ wake (set {set}): check the build")
        );
        let late = FiredWake {
            wake: w.clone(),
            late_ms: 36_000,
            while_down: true,
            missed: 0,
            next_due_at_ms: None,
        };
        let due = local(set_at + 60_000).hms();
        assert_eq!(
            fired_text(&late),
            format!(
                "⏰ wake (set {set}, due {due}, 36 s late: the daemon was not running then): \
                 check the build"
            )
        );
        let busy = FiredWake {
            wake: w,
            late_ms: 90_000,
            while_down: false,
            missed: 0,
            next_due_at_ms: None,
        };
        assert!(fired_text(&busy).contains("1 min 30 s late):"));
    }

    #[test]
    fn local_time_reads_the_same_instant() {
        let ms = parse_at("2026-09-30T20:05:07Z").unwrap();
        let l = local(ms);
        let back = days_from_civil(l.year as i64, l.month, l.day) * 86_400
            + i64::from(l.hour) * 3_600
            + i64::from(l.minute) * 60
            + i64::from(l.second)
            - l.offset_secs;
        assert_eq!(back as u64 * 1000, ms);
        assert!(l.full().ends_with(&format!(
            "{}{:02}:{:02}",
            if l.offset_secs < 0 { '-' } else { '+' },
            l.offset_secs.unsigned_abs() / 3600,
            l.offset_secs.unsigned_abs() % 3600 / 60
        )));
    }

    #[test]
    fn a_wake_is_named_by_the_end_of_its_id() {
        let e: Execution = serde_json::from_value(json!({
            "id": "exe_1", "schema": 2, "session_id": "ses_1", "kind": "conversation",
            "state": "waiting", "authority": {"principal": "operator"},
            "budget": {"limit_micros": 1, "spent_micros": 0, "reserved_micros": 0, "held_unknown_micros": 0},
            "turns": 0, "interrupted": 0, "created_at_ms": 0, "updated_at_ms": 0
        }))
        .unwrap();
        let w = |id: &str| PendingWake {
            id: id.into(),
            due_at_ms: 0,
            note: "n".into(),
            set_at_ms: 0,
            by: "act".into(),
            target: None,
            repeat: None,
            occurrence: 0,
            ..Default::default()
        };
        let all = vec![
            (e.clone(), w("wak_0199aaaa1111")),
            (e, w("wak_0199bbbb1111")),
        ];
        assert_eq!(resolve(&all, "aaaa1111").unwrap().1.id, "wak_0199aaaa1111");
        assert_eq!(
            resolve(&all, "wak_0199bbbb1111").unwrap().1.id,
            "wak_0199bbbb1111"
        );
        assert_eq!(resolve(&all, " …bb1111").unwrap().1.id, "wak_0199bbbb1111");
        assert!(resolve(&all, "a11").unwrap_err().contains("too short"));
        assert!(resolve(&all, "bbb1111x")
            .unwrap_err()
            .contains("no pending wake"));
        let two = resolve(&all, "1111").unwrap_err();
        assert!(two.contains("names 2 wakes (aa1111, bb1111)"), "{two}");
    }

    /// A task's repeating wake runs 30 days at most (the owner, 2026-11-09 15:48: "I think a 30 day
    /// deadline is reasonable"): an `until` at or inside the bound is set, one past it or none is
    /// refused, and the refusal names the rule and the one-shot way out.
    #[test]
    fn a_tasks_repeating_wake_is_bound_by_thirty_days_from_now() {
        const DAY: u64 = 86_400_000;
        assert_eq!(TASK_REPEAT_MAX_MS, 30 * DAY);
        let now = parse_at("2026-11-09T22:50:00Z").unwrap();
        let limit = now + TASK_REPEAT_MAX_MS;
        assert_eq!(task_repeat_refusal(Some(now + 29 * DAY), limit), None);
        assert_eq!(task_repeat_refusal(Some(limit), limit), None);
        let late = task_repeat_refusal(Some(now + 31 * DAY), limit).unwrap();
        assert!(late.contains("must end by"), "{late}");
        assert!(late.contains("30 days from now"), "{late}");
        assert!(late.contains(&local(now + 31 * DAY).full()), "{late}");
        assert!(late.contains("Set a one-shot wake instead"), "{late}");
        let none = task_repeat_refusal(None, limit).unwrap();
        assert!(none.contains("must carry an `until`"), "{none}");
        assert!(none.contains("30 days from now"), "{none}");
        assert!(none.contains("Set a one-shot wake instead"), "{none}");
    }

    /// `every`, `days`, and `until` (37a): the first time is `at` or
    /// `after`, or one span from now in the zone; the floor, the year, the
    /// days' daily span, and an `until` before the first time are refused.
    #[test]
    fn the_input_takes_a_series_and_refuses_what_cannot_run() {
        let ny = TimeZone::posix("EST5EDT,M3.2.0,M11.1.0").unwrap();
        // Saturday 2026-10-03, 16:05 EDT.
        let now = parse_at("2026-10-03T20:05:00Z").unwrap();
        let floor = 5 * 60_000;
        let plan = |v: Value| input_of(&v).and_then(|i| plan_of(&i, now, &ny, (floor, YEAR_MS)));
        let (first, r) = plan(json!({"every": "1d", "note": "n"})).unwrap();
        assert_eq!(first, now + 86_400_000, "one day from now");
        assert_eq!(r.unwrap().every.to_string(), "1d");
        let (first, r) = plan(
            json!({"after": "10m", "every": "30m", "until": "2026-10-04T00:00:00Z", "note": "n"}),
        )
        .unwrap();
        let r = r.unwrap();
        assert_eq!((first, r.first_ms), (now + 600_000, now + 600_000));
        assert_eq!(r.until_ms, Some(parse_at("2026-10-04T00:00:00Z").unwrap()));
        // A weekday series set on a Saturday starts on Monday.
        let (first, r) = plan(json!({"at": "2026-10-03T21:00:00-04:00", "every": "1d",
                                     "days": ["mon", "Tuesday", "fri", "mon"], "note": "n"}))
        .unwrap();
        assert_eq!(first, parse_at("2026-10-05T21:00:00-04:00").unwrap());
        assert_eq!(r.unwrap().days, vec![Day::Mon, Day::Tue, Day::Fri]);
        let (_, none) = plan(json!({"after": "1m", "note": "n"})).unwrap();
        assert!(none.is_none(), "no every: one-shot");

        let err = |v: Value| plan(v).unwrap_err();
        assert!(err(json!({"every": "4m", "note": "n"})).contains("every 5 min at the most often"));
        assert!(err(json!({"every": "53w", "note": "n"})).contains("365 days at the longest"));
        assert!(err(json!({"every": "1x", "note": "n"})).contains("such as 30m"));
        assert!(
            err(json!({"every": "1w", "days": ["mon"], "note": "n"})).contains("limits a daily")
        );
        assert!(err(json!({"every": "1d", "days": ["someday"], "note": "n"})).contains("weekdays"));
        assert!(err(json!({"every": "1d", "days": [], "note": "n"})).contains("is empty"));
        assert!(
            err(json!({"after": "1m", "until": "2026-10-04T00:00:00Z", "note": "n"}))
                .contains("give `every` too")
        );
        assert!(err(
            json!({"after": "1h", "every": "1d", "until": "2026-10-03T20:30:00Z", "note": "n"})
        )
        .contains("comes before the series' first time"));
        assert!(
            err(json!({"every": "1d", "until": "tomorrow", "note": "n"}))
                .contains("`until` must be")
        );
        assert!(
            err(json!({"after": "366d", "every": "1d", "note": "n"})).contains("at most 365 days")
        );
        assert!(repeats(&json!({"every": "1d", "note": "n"})));
        assert!(!repeats(&json!({"after": "1d", "note": "n"})));
        assert!(!repeats(
            &json!({"after": "1d", "every": null, "note": "n"})
        ));
    }

    /// A repeating wake's node says its span and occurrence, and what it
    /// passed over and why, or how late it ran (37a).
    #[test]
    fn a_repeating_wakes_line_says_its_occurrence_and_what_it_missed() {
        let set_at = parse_at("2026-09-30T20:05:00Z").unwrap();
        let w = PendingWake {
            id: "wak_x".into(),
            due_at_ms: set_at + 60_000,
            note: "write me a haiku".into(),
            set_at_ms: set_at,
            by: "act_x".into(),
            target: None,
            repeat: Some(Repeat {
                every: Every::parse("1d").unwrap(),
                first_ms: set_at + 60_000,
                days: vec![],
                until_ms: None,
                cron: None,
            }),
            occurrence: 4,
            ..Default::default()
        };
        let fired = |late_ms: u64, while_down: bool, missed: u64| FiredWake {
            wake: w.clone(),
            late_ms,
            while_down,
            missed,
            next_due_at_ms: Some(set_at + 86_460_000),
        };
        assert_eq!(
            fired_text(&fired(300, false, 0)),
            "⏰ wake (every 1d, #4): write me a haiku"
        );
        assert_eq!(
            fired_text(&fired(2 * 86_400_000, true, 2)),
            "⏰ wake (every 1d, #4; 2 missed while the daemon was down): write me a haiku"
        );
        assert_eq!(
            fired_text(&fired(2 * 86_400_000, false, 2)),
            "⏰ wake (every 1d, #4; 2 missed): write me a haiku"
        );
        let due = local(set_at + 60_000).hms();
        assert_eq!(
            fired_text(&fired(36_000, true, 0)),
            format!(
                "⏰ wake (every 1d, #4, due {due}, 36 s late: the daemon was not running then): \
                 write me a haiku"
            )
        );
        let r = w.repeat.clone().unwrap();
        assert_eq!(series_of(&r), "every 1d");
        let weekdays = Repeat {
            days: vec![Day::Mon, Day::Fri],
            until_ms: Some(set_at),
            ..r
        };
        assert_eq!(
            series_of(&weekdays),
            format!("every 1d on mon, fri until {}", local(set_at).full())
        );
    }

    /// A task's series is held to the end of the owner's day (theseus-ehqo7):
    /// an `until` at or before it passes, none or a later one is refused, and
    /// either refusal names the rule, the bound and the one-shot way out.
    #[test]
    fn a_task_s_series_must_end_by_the_end_of_the_day() {
        let day_end = parse_at("2026-11-10T00:00:00Z").unwrap();
        assert_eq!(
            task_repeat_refusal(Some(day_end - 3_600_000), day_end),
            None
        );
        assert_eq!(task_repeat_refusal(Some(day_end), day_end), None, "at it");
        let bound = local(day_end).full();
        let none = task_repeat_refusal(None, day_end).expect("no `until` is refused");
        assert!(none.starts_with("Refused: "), "{none}");
        assert!(none.contains("a task must end"), "{none}");
        assert!(
            none.contains("must carry an `until` no later than"),
            "{none}"
        );
        assert!(none.contains(&bound), "{none}");
        assert!(none.contains("Set a one-shot wake instead"), "{none}");
        assert!(
            task_repeat_refusal(Some(day_end + 1), day_end).is_some(),
            "a millisecond past it"
        );
        let past = day_end + 3_600_000;
        let late = task_repeat_refusal(Some(past), day_end).expect("a later one is refused");
        assert!(late.starts_with("Refused: "), "{late}");
        assert!(late.contains("must end by"), "{late}");
        assert!(late.contains(&bound), "{late}");
        assert!(late.contains(&local(past).full()), "{late}");
        assert!(late.contains("Set a one-shot wake instead"), "{late}");
    }
}

//! `proc.list` and `host.info` (the owner's amendment to #230, 2026-12-05: default safe tools for common looks): what
//! runs on this machine and what the machine is, with no shell. They are what `ps`, `pgrep`, `pidof`, `date`, `uname`,
//! `uptime`, `free` and `df` were run for, and they keep `look.*`'s wall: the owner's own turn in a private place only
//! they write in (`look::refusal`), told and not asked in a clean turn, and asked first when the turn has read text from
//! outside since the owner's last message (`look::ask_if_outside`). A map of what runs here, and of how the machine is
//! set up, is what a tricked turn must not draw unasked.
//!
//! **Never a process's environment.** `proc.list` reads each process's `stat` and `cmdline` (`theseus_tools::sys`)
//! and no other file of it: the environment is where its secrets are. What it shows of a command line is cleaned (no
//! control character can add a line), masked by the scrubber for every value the vault has given, and cut at 200
//! characters at a known value's edge. **`match` is read on the masked text**, so it cannot be used to find out
//! whether a command line holds a known value one character at a time.
//!
//! **Bounded.** At most `limit` rows (50, and 200 at most); the rows left out are counted and said, and so is a scan
//! that met its limit. With neither `name` nor `match` the rows are the largest by resident memory; with either,
//! pid order. `host.info` reads a few small files and the space of at most 30 disks, each asked on a thread of its own
//! and given two seconds to answer (a stale network mount blocks `statvfs` for good, and the call must not).

use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};
use theseus_protocol::Plan;
use theseus_tools::{sys, AsyncMediaRun, Backend, Retry, Tool, ToolClass, ToolCtx, ToolFailure};

use crate::scrub::Cuts;
use crate::toolrun::TurnCtx;
use crate::Core;

pub const PROC_LIST: &str = "proc.list";
pub const HOST_INFO: &str = "host.info";
/// The tools' names.
pub const NAMES: [&str; 2] = [PROC_LIST, HOST_INFO];

/// Whether `name` is one of them.
pub fn is(name: &str) -> bool {
    NAMES.contains(&name)
}

/// Rows `proc.list` gives when the call names no limit, and the most it may name.
const LIMIT_DEFAULT: usize = 50;
const LIMIT_MAX: usize = 200;
/// Processes looked at in one call.
const SCAN_MAX: usize = 20_000;
/// A command line is cut to this many characters on a row, and read to this many for `match`.
const ARGS_SHOWN: usize = 200;
const ARGS_READ: usize = 4096;
/// A `name` or `match` is at most this long.
const FILTER_CHARS: usize = 200;

// ---------------------------------------------------------------- proc.list

pub struct ProcList;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListInput {
    #[serde(default)]
    name: Option<String>,
    #[serde(default, rename = "match")]
    contains: Option<String>,
    #[serde(default)]
    limit: Option<usize>,
}

/// What a listing is asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ListAsk {
    name: Option<String>,
    contains: Option<String>,
    limit: usize,
}

/// A filter given, trimmed and bounded; one that is empty is refused rather than read as "no filter".
fn filter(v: Option<String>, what: &str) -> Result<Option<String>, String> {
    let Some(v) = v else { return Ok(None) };
    let v = v.trim().to_string();
    if v.is_empty() {
        return Err(format!("{what} is empty: name a program or drop it"));
    }
    if v.chars().count() > FILTER_CHARS {
        return Err(format!("{what} is at most {FILTER_CHARS} characters"));
    }
    Ok(Some(v))
}

pub(super) fn list_ask(input: &Value) -> Result<ListAsk, String> {
    let i: ListInput =
        serde_json::from_value(input.clone()).map_err(|e| format!("bad input: {e}"))?;
    let limit = i.limit.unwrap_or(LIMIT_DEFAULT);
    if !(1..=LIMIT_MAX).contains(&limit) {
        return Err(format!("`limit` is 1 to {LIMIT_MAX}"));
    }
    Ok(ListAsk {
        name: filter(i.name, "`name`")?,
        contains: filter(i.contains, "`match`")?,
        limit,
    })
}

impl Tool for ProcList {
    fn name(&self) -> &str {
        PROC_LIST
    }
    fn description(&self) -> &str {
        "List processes on this machine: pid, parent pid, elapsed time, resident memory, state and arguments \
         (cut, known secrets masked; never a process's environment). `name` is a program's exact name (cargo, \
         theseusd), `match` is text in its arguments; with neither, the largest by memory. At most `limit` rows \
         (50; 200 at most); the rest are counted. For `ps`, `pgrep`, `pidof`. Owner only, private place."
    }
    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "name": {"type": "string", "description": "A program's exact name: its command name or the base name of its first argument."},
                "match": {"type": "string", "description": "Only processes whose arguments contain this text."},
                "limit": {"type": "integer", "minimum": 1, "maximum": LIMIT_MAX, "description": "Rows to give. Default 50."}
            },
            "additionalProperties": false
        })
    }
    fn class(&self) -> ToolClass {
        ToolClass::Read
    }
    fn backend(&self) -> Backend {
        Backend::Async
    }
    fn retry(&self) -> Retry {
        Retry::SafeToRepeat
    }
    fn plan(&self, input: &Value, _ctx: &ToolCtx) -> Result<Plan, String> {
        let a = list_ask(input)?;
        let what = match (&a.name, &a.contains) {
            (Some(n), None) => format!("named {n}"),
            (None, Some(m)) => format!("whose arguments hold {m}"),
            (Some(n), Some(m)) => format!("named {n} whose arguments hold {m}"),
            (None, None) => "the largest".to_string(),
        };
        Ok(Plan {
            summary: format!("list processes: {what}"),
            ..Default::default()
        })
    }
    fn run_async(&self, _: &Value, _: &ToolCtx) -> theseus_tools::AsyncRun {
        Box::pin(std::future::ready(Err(ToolFailure::new(
            "proc.list runs through the runtime, which reads the machine",
        ))))
    }
}

/// The listing, in its own task: the machine is read on a blocking thread, and the command lines are masked by the
/// runtime's scrubber, which knows every value the vault has given.
pub(super) fn run_list(core: &Arc<Core>, tc: &TurnCtx<'_>, input: &Value) -> AsyncMediaRun {
    let ask = match list_ask(input) {
        Ok(a) => a,
        Err(e) => return Box::pin(std::future::ready(Err(ToolFailure::new(e)))),
    };
    let (scrubber, cuts) = (core.tools.scrubber.clone(), tc.scrubber.cuts());
    Box::pin(async move {
        let (said, meta) = tokio::task::spawn_blocking(move || {
            list_words(&Machine::read(), &ask, &|s| scrubber.scrub(s).0, &cuts)
        })
        .await
        .map_err(|e| ToolFailure::new(format!("the machine could not be read: {e}")))?;
        let mut out = super::output(said, PROC_LIST);
        out.meta["list"] = meta;
        Ok((out, None, None))
    })
}

/// What a listing needs of the machine: the processes, how long it has been up, and the two units its numbers are
/// in.
pub(super) struct Machine {
    pub procs: sys::Procs,
    pub uptime: f64,
    pub ticks: u64,
    pub page: u64,
}

impl Machine {
    pub(super) fn read() -> Self {
        Self {
            procs: sys::processes(SCAN_MAX),
            uptime: sys::uptime_secs().unwrap_or(0.0),
            ticks: sys::clock_ticks(),
            page: sys::page_size(),
        }
    }
}

/// One row, its text cleaned and masked.
struct Row {
    pid: u32,
    ppid: u32,
    elapsed: u64,
    rss: u64,
    state: char,
    /// The command line, cleaned and masked, read to `ARGS_READ`: what `match` is read on.
    args: String,
}

/// The words of a listing and its meta. `scrub` masks every value the vault has given in a string, and `cuts` places
/// a cut at the edge of one.
pub(super) fn list_words(
    m: &Machine,
    ask: &ListAsk,
    scrub: &dyn Fn(&str) -> String,
    cuts: &Cuts,
) -> (String, Value) {
    let filtered = ask.name.is_some() || ask.contains.is_some();
    let mut named: Vec<&sys::Proc> = m
        .procs
        .rows
        .iter()
        .filter(|p| {
            ask.name
                .as_ref()
                .is_none_or(|n| p.comm == *n || p.program() == n.as_str())
        })
        .collect();
    if filtered {
        named.sort_by_key(|p| p.pid);
    } else {
        named.sort_by(|a, b| b.rss_pages.cmp(&a.rss_pages).then(a.pid.cmp(&b.pid)));
    }
    // With text to match, every candidate's line is masked first, so the text is searched as it is shown; without
    // it, only the rows to be given are read.
    let (rows, matched) = match &ask.contains {
        Some(c) => {
            let mut hit: Vec<Row> = named
                .iter()
                .map(|p| row_of(m, p, scrub, cuts))
                .filter(|r| r.args.contains(c.as_str()))
                .collect();
            let n = hit.len();
            hit.truncate(ask.limit);
            (hit, n)
        }
        None => {
            let n = named.len();
            let rows = named
                .into_iter()
                .take(ask.limit)
                .map(|p| row_of(m, p, scrub, cuts))
                .collect();
            (rows, n)
        }
    };
    let mut out = head_line(ask, scrub, rows.len(), matched, m.procs.rows.len());
    if !rows.is_empty() {
        out.push_str(&format!(
            "{:>7} {:>7} {:>12} {:>9}  S  ARGS\n",
            "PID", "PPID", "ELAPSED", "RSS"
        ));
    }
    for r in &rows {
        out.push_str(&format!(
            "{:>7} {:>7} {:>12} {:>9}  {}  {}\n",
            r.pid,
            r.ppid,
            sys::elapsed(r.elapsed),
            sys::size(r.rss),
            r.state,
            crate::scrub::safe::head_marked_with(cuts, &r.args, ARGS_SHOWN)
        ));
    }
    if matched > rows.len() {
        out.push_str(&format!(
            "[{} of {matched} shown, {}; `limit` (to {LIMIT_MAX}), `name` or `match` narrow it]\n",
            rows.len(),
            if filtered {
                "in pid order"
            } else {
                "the largest by resident memory"
            },
        ));
    }
    if m.procs.capped {
        out.push_str(&format!(
            "[this machine has more than the {} processes looked at]\n",
            sys::grouped(SCAN_MAX as u64)
        ));
    }
    let meta = json!({"shown": rows.len(), "matched": matched, "scanned": m.procs.rows.len()});
    (out, meta)
}

fn row_of(m: &Machine, p: &sys::Proc, scrub: &dyn Fn(&str) -> String, cuts: &Cuts) -> Row {
    let line = match p.args.is_empty() {
        true => format!("[{}]", p.comm),
        false => p.args.join(" "),
    };
    // Cut at a known value's edge and masked on the raw text, then cleaned: a known value that holds a control character
    // (a tab, a line break) is found only before `clean` turns it into spaces.
    let (read, _) = crate::scrub::safe::head_with(cuts, &line, ARGS_READ);
    let started = p.start_ticks / m.ticks.max(1);
    Row {
        pid: p.pid,
        ppid: p.ppid,
        elapsed: (m.uptime as u64).saturating_sub(started),
        rss: p.rss_pages.saturating_mul(m.page),
        state: p.state,
        args: sys::clean(&scrub(read)),
    }
}

/// The first line: what was asked and how many it found. What was asked is said masked, as a row's text is: a `match`
/// that is a known value must not bring it into the answer.
fn head_line(
    ask: &ListAsk,
    scrub: &dyn Fn(&str) -> String,
    shown: usize,
    matched: usize,
    all: usize,
) -> String {
    let said = |t: &str| sys::clean(&scrub(t));
    let which = match (&ask.name, &ask.contains) {
        (Some(n), None) => format!("named \"{}\"", said(n)),
        (None, Some(c)) => format!("whose arguments hold \"{}\"", said(c)),
        (Some(n), Some(c)) => format!("named \"{}\" whose arguments hold \"{}\"", said(n), said(c)),
        (None, None) => String::new(),
    };
    match (which.is_empty(), matched) {
        (false, 0) => format!(
            "No process {which} (of {} on this machine).\n",
            sys::grouped(all as u64)
        ),
        (false, n) => format!(
            "{} {which} (of {} on this machine):\n",
            sys::count(n as u64, "process", "processes"),
            sys::grouped(all as u64)
        ),
        (true, _) => format!(
            "The {shown} largest of {} processes on this machine, by resident memory:\n",
            sys::grouped(all as u64)
        ),
    }
}

// ---------------------------------------------------------------- host.info

pub struct HostInfo;

/// `host.info` takes no input: it is the machine, and nothing a call says changes what it reads.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoInput {}

impl Tool for HostInfo {
    fn name(&self) -> &str {
        HOST_INFO
    }
    fn description(&self) -> &str {
        "This machine: the time and time zone, host name, OS and kernel, uptime, load, memory and swap, and each \
         mounted disk's free and total space. For `date`, `uname`, `uptime`, `free` and `df`. Owner only, \
         private place."
    }
    fn input_schema(&self) -> Value {
        json!({"type": "object", "properties": {}, "additionalProperties": false})
    }
    fn class(&self) -> ToolClass {
        ToolClass::Read
    }
    fn backend(&self) -> Backend {
        Backend::Async
    }
    fn retry(&self) -> Retry {
        Retry::SafeToRepeat
    }
    fn plan(&self, input: &Value, _ctx: &ToolCtx) -> Result<Plan, String> {
        no_input(input)?;
        Ok(Plan {
            summary: "read this machine's facts".into(),
            ..Default::default()
        })
    }
    fn run_async(&self, _: &Value, _: &ToolCtx) -> theseus_tools::AsyncRun {
        Box::pin(std::future::ready(Err(ToolFailure::new(
            "host.info runs through the runtime, which reads the machine",
        ))))
    }
}

/// An input that is nothing: `{}`, or none.
pub(super) fn no_input(input: &Value) -> Result<(), String> {
    match input {
        Value::Null => Ok(()),
        v => serde_json::from_value::<NoInput>(v.clone())
            .map(|_| ())
            .map_err(|e| format!("bad input: {e}")),
    }
}

/// The most mounts shown, and how long a disk has to answer.
const DISKS_MAX: usize = 30;
const DISK_WAIT: std::time::Duration = std::time::Duration::from_secs(2);
/// A name from the machine is shown to this many characters.
const NAME_CHARS: usize = 120;

/// What the machine says of itself, each part `None` when it will not say.
pub(super) struct Facts {
    pub now_ms: u64,
    /// The zone's name (`America/Phoenix`), when the system gives one.
    pub zone: Option<String>,
    pub host: Option<String>,
    pub os: Option<String>,
    pub kernel: Option<String>,
    pub cpus: Option<usize>,
    pub uptime: Option<f64>,
    pub load: Option<[f64; 3]>,
    pub mem: Option<sys::Mem>,
    pub disks: sys::Disks,
}

impl Facts {
    /// Read them now.
    pub(super) fn read() -> Self {
        let text = |p: &str| {
            std::fs::read_to_string(p)
                .ok()
                .map(|t| t.trim().to_string())
        };
        let mounts =
            sys::parse_mounts(&std::fs::read_to_string("/proc/self/mounts").unwrap_or_default());
        Self {
            now_ms: theseus_protocol::now_unix_ms(),
            zone: theseus_kernel::TimeZone::system()
                .iana_name()
                .map(str::to_string),
            host: text("/proc/sys/kernel/hostname").or_else(|| text("/etc/hostname")),
            os: std::fs::read_to_string("/etc/os-release")
                .ok()
                .and_then(|t| sys::parse_os_release(&t)),
            kernel: text("/proc/sys/kernel/osrelease"),
            cpus: std::thread::available_parallelism().ok().map(|n| n.get()),
            uptime: sys::uptime_secs(),
            load: std::fs::read_to_string("/proc/loadavg")
                .ok()
                .and_then(|t| sys::parse_loadavg(&t)),
            mem: std::fs::read_to_string("/proc/meminfo")
                .ok()
                .and_then(|t| sys::parse_meminfo(&t)),
            disks: sys::disks(&mounts, DISKS_MAX, DISK_WAIT),
        }
    }
}

/// The words of the facts: five short sections, each a line, and a line a disk.
pub(super) fn host_words(f: &Facts) -> String {
    let name = |s: &str| crate::scrub::safe::head_marked(&sys::clean(s), NAME_CHARS);
    let local = crate::wake::local(f.now_ms);
    let utc = sys::utc(i64::try_from(f.now_ms / 1000).unwrap_or(0));
    let zone = f
        .zone
        .as_deref()
        .map_or(String::new(), |z| format!(" ({})", name(z)));
    let mut out = format!("Time: {} {}{zone}; {utc}\n", local.weekday(), local.full());
    let kernel = f.kernel.as_deref().map(|k| format!("Linux {}", name(k)));
    let parts: Vec<String> = [
        f.host.as_deref().map(name),
        f.os.as_deref().map(name),
        kernel,
        Some(std::env::consts::ARCH.to_string()),
        f.cpus.map(|n| format!("{n} CPUs")),
    ]
    .into_iter()
    .flatten()
    .collect();
    out.push_str(&format!("Host: {}\n", parts.join(" · ")));
    let up = f
        .uptime
        .map_or("unknown".to_string(), |u| sys::elapsed(u as u64));
    let load = f.load.map_or("unknown".to_string(), |l| {
        format!("{:.2} {:.2} {:.2} (1, 5 and 15 minutes)", l[0], l[1], l[2])
    });
    out.push_str(&format!("Up: {up} · load {load}\n"));
    out.push_str(&match &f.mem {
        Some(m) => format!(
            "Memory: {} available of {} · swap {} used of {}\n",
            sys::size(m.available),
            sys::size(m.total),
            sys::size(m.swap_total.saturating_sub(m.swap_free)),
            sys::size(m.swap_total)
        ),
        None => "Memory: unknown\n".to_string(),
    });
    out.push_str(&disks_words(&f.disks, &name));
    out
}

fn disks_words(disks: &sys::Disks, name: &dyn Fn(&str) -> String) -> String {
    if disks.shown.is_empty() {
        return "Disks: none found\n".into();
    }
    // A cut is said: the inventory is never given as whole when it is not.
    let mut out = match disks.found > disks.shown.len() {
        true => format!(
            "Disks ({} of {}; the others are not shown):\n",
            disks.shown.len(),
            disks.found
        ),
        false => format!("Disks ({}):\n", disks.shown.len()),
    };
    for d in &disks.shown {
        let space = match &d.space {
            Ok(s) => {
                let used = s.total.saturating_sub(s.free);
                let pct = if s.total == 0 {
                    0
                } else {
                    used * 100 / s.total
                };
                format!(
                    "{} free of {} ({pct}% used)",
                    sys::size(s.free),
                    sys::size(s.total)
                )
            }
            Err(why) => format!("space not read: {}", name(why)),
        };
        out.push_str(&format!(
            "  {} · {} · {} · {space}\n",
            name(&d.mount.point),
            name(&d.mount.fstype),
            name(&d.mount.device)
        ));
    }
    out
}

/// The facts, read on a blocking thread, in the call's own task.
pub(super) fn run_host(input: &Value) -> AsyncMediaRun {
    if let Err(e) = no_input(input) {
        return Box::pin(std::future::ready(Err(ToolFailure::new(e))));
    }
    Box::pin(async move {
        let said = tokio::task::spawn_blocking(|| host_words(&Facts::read()))
            .await
            .map_err(|e| ToolFailure::new(format!("the machine could not be read: {e}")))?;
        Ok((super::output(said, HOST_INFO), None, None))
    })
}

#[cfg(test)]
mod tests;

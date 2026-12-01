//! `theseus-sim bench turn`, `bench idle`, and `bench size` (theseus-goa8;
//! review 2's S4 and consideration 8): what a running daemon costs, beside the
//! lifecycle bench's start and stop.
//!
//! - **`turn`**: a plain turn and a tool-call turn on the stand-in model, each
//!   run N times on one warm session: wall time by this clock and by the
//!   daemon's, and **frames per turn**, counted from the WAL (`walcount`). A
//!   frame is one `fdatasync`, so frames are §9's per-turn overhead in a unit
//!   that does not depend on the disk (each turn's own count, on its trace,
//!   must agree, theseus-wz4y): each kind's count is a gated budget (the
//!   plain turn's 5, with a floor of 2, review 2's S5; the tool-call turn's
//!   9 since Tier 7.1), the way the cold start is. The rest is measured with
//!   no budget: the disk's own `fdatasync`
//!   (so the harness's share of a turn can be read off), and the daemon's
//!   resident memory after the start and after a burst of turns.
//! - **`idle`**: a daemon with nothing to do, over a window (30 s by
//!   default): the CPU time it used, how often its threads woke, and the
//!   frames it wrote (QUIET BY CONSTRUCTION says none), on an empty store or
//!   a synthetic one of parked sessions (`--sessions 10000`).
//! - **`size`**: the shipped binaries' sizes, against §9's 60 MB.
//!
//! Each appends a row to the bench history (`--record`), the file the
//! lifecycle bench keeps (`history`). The scratch daemon has Discord, the web
//! UI, and the judge off, so what runs is the core and nothing else; `bench
//! turn --judge` measures the judge's cost beside it, at the fake Jev
//! (`judge`, theseus-0j2.8).

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use clap::Args;
use serde::Serialize;
use serde_json::{json, Value};
use theseus_core::tender::START_AFTER;

use crate::fake_model::{FakeModel, BATCH_CALLS, BATCH_MARK, BATCH_SLEEP_SECS, TOOL_MARK};
use crate::history;
use crate::lifecycle::{self, Rig, Summary, Vault, Verdict};
use crate::procfs::{self, Sample};
use crate::walcount::{Frame, Tail};
use counted::{Counted, Counter};

mod agenda;
mod budgets;
#[cfg(test)]
mod burst;
mod concurrency;
mod counted;
mod judge;
mod long;
mod overhead;
mod prompt;
mod runs;
mod soak;
mod status;

pub use agenda::{agenda_cmd, AgendaArgs};
pub use concurrency::{concurrency_cmd, ConcurrencyArgs};
pub use prompt::{prompt_cmd, PromptArgs};
use runs::Run;
pub use status::{status_cmd, StatusArgs};

/// §9's per-turn overhead, restated as frames (review 2, consideration 8): a
/// plain one-loop turn writes at most this many. 5 since theseus-l6y, 4 since
/// theseus-2uby (the admission rides the input's frame); the floor is 2
/// (review 2's S5: everything up to the dispatch is one frame, and the
/// completion with the turn's end is the other). A step that writes fewer
/// lowers this number in the same commit, so it only goes down.
pub const PLAIN_TURN_FRAMES: f64 = 4.0;

/// The syncs a plain turn pays before its model's first byte: the frames it
/// wrote up to its first call's dispatch, that one included, as its trace
/// counts them (`attrs.syncs_before_call`, theseus-2uby). 2 since
/// theseus-2uby (the admission with the input, then the call's dispatch);
/// the stopping point's rule is 1, the dispatch's frame carrying the input.
/// It only goes down, as the frames do.
pub const PLAIN_SYNCS_BEFORE_CALL: f64 = 2.0;

/// A turn whose first loop runs the bench's job (`proc.run` of `true`) writes
/// at most this many: the plain turn's 4, and 4 for the loop with the job:
/// its plan and dispatch, its completion with its result (the turn takes the
/// completion itself), and the second provider call's two. 9 since Tier 7.1
/// (theseus-kpfv); 11 or 12 before, as the drain usually took the completion
/// first, and the turn's own look could then write a duplicate. 8 since
/// theseus-2uby.
pub const TOOL_TURN_FRAMES: f64 = 8.0;

/// A turn whose first loop runs [`BATCH_CALLS`] programs of one response
/// (`proc.run` of `sleep 2`, each its own job; theseus-d1hi) writes at most
/// this many: the tool turn's [`TOOL_TURN_FRAMES`] (8 since theseus-2uby), and
/// the plan and the completion of each call past the first. The calls' frames
/// do not depend on their group.
pub const BATCH_TURN_FRAMES: f64 = TOOL_TURN_FRAMES + 2.0 * (BATCH_CALLS as f64 - 1.0);

/// That turn's wall time at the p50 may pass one sleep and the tool turn's
/// own p50 (one call, measured beside it, so the machine's load is in both)
/// by this many ms: the programs run together. One at a time, it is
/// [`BATCH_CALLS`] sleeps, six seconds over.
pub const BATCH_OVER_ONE_CALL_MS: f64 = 300.0;

/// The batch turn's wall budget at the p50, in ms, beside a tool turn whose
/// p50 was `tool_p50`.
pub fn batch_wall_budget(tool_p50: f64) -> f64 {
    BATCH_SLEEP_SECS as f64 * 1000.0 + tool_p50 + BATCH_OVER_ONE_CALL_MS
}

/// Measured batch turns, at most: each holds a sleep, so fewer than the
/// other kinds' runs.
const BATCH_RUNS: usize = 3;

/// §9's binary size, in MB (10^6 bytes): under 60.
pub const BINARY_MB: f64 = 60.0;

/// How long the WAL must be still, after a turn answers, before the turn's
/// frames are counted: a write that follows the answer is the turn's too.
const QUIET: Duration = Duration::from_millis(50);

/// A single reading, as the history's p50 and p95.
fn single(x: f64) -> Summary {
    Summary {
        n: 1,
        p50: x,
        p95: x,
        min: x,
        max: x,
    }
}

fn ms_since(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

// ------------------------------------------------------------------ the rig

/// A scratch daemon for a bench: its own state directory, socket, and config;
/// the stand-in model; the fake `op`. It lives as long as this does.
struct Scratch {
    rig: Rig,
    model: FakeModel,
    /// The stand-in's count of the head-to-head's counted rows.
    counter: Arc<Counter>,
    _tmp: Option<tempfile::TempDir>,
    work: PathBuf,
}

impl Scratch {
    /// The WAL's directory, `<state>/store/wal`.
    fn wal(&self) -> PathBuf {
        self.rig.state.join("store").join("wal")
    }
}

/// The lifecycle bench's config with Discord and the judge off as well as the
/// web UI: a bench of the core's own cost has no background work reaching for
/// a service nothing serves. The binding would try a port nothing listens on,
/// which would be its own wakeups. The judge would judge each plain turn's
/// end against a Jev nothing serves, and its sink's frame of failed calls
/// would land inside a measured turn, which the frame check counts
/// (theseus-0j2.3). The judge's own tests cover the judge, and the lifecycle
/// bench keeps it on. The memory pass stays on (`[memory]` in shadow): its
/// frames are written only between turns, so the frame check proves that no
/// pass frame lands inside a measured turn (theseus-ms5m).
fn quiet_config(model: &str, state: &Path, sock: &Path, projects: &Path) -> Result<String> {
    let mut t: toml::Table = lifecycle::bench_config(model, state, sock, projects)?.parse()?;
    for section in ["discord", "judge"] {
        t.entry(section)
            .or_insert_with(|| toml::Value::Table(Default::default()))
            .as_table_mut()
            .with_context(|| format!("[{section}] is a table"))?
            .insert("enabled".into(), false.into());
    }
    Ok(toml::to_string(&t)?)
}

fn scratch(theseusd: &Path, dir: Option<&Path>) -> Result<Scratch> {
    scratch_with(theseusd, dir, |_| Ok(()))
}

/// [`scratch`], its quiet config changed by `edit` before it is written (the
/// judge-on bench's `[judge]`, `judge`).
fn scratch_with(
    theseusd: &Path,
    dir: Option<&Path>,
    edit: impl FnOnce(&mut toml::Table) -> Result<()>,
) -> Result<Scratch> {
    // The scratch's directory first: the counter (theseus-7gir.13) reads its
    // WAL, and the stand-in it watches is made before `scratch_on` writes the
    // config that names it.
    let (tmp, work) = match dir {
        Some(d) => (None, d.to_path_buf()),
        None => {
            let t = tempfile::tempdir()?;
            let w = t.path().to_path_buf();
            (Some(t), w)
        }
    };
    // A tool call that finishes at once: `true`, started through the product's
    // own path for a job. The counter counts a streamed turn's syncs.
    let counter = Arc::new(Counter::new(work.join("state").join("store").join("wal")));
    let model = FakeModel::start_mixed_watched(vec!["true".to_string()], counter.clone())?;
    let mut s = scratch_on(theseusd, Some(&work), model, edit)?;
    s.counter = counter;
    s._tmp = tmp;
    Ok(s)
}

/// [`scratch_with`], on a stand-in of the bench's own (`bench concurrency`'s
/// held calls).
fn scratch_on(
    theseusd: &Path,
    dir: Option<&Path>,
    model: FakeModel,
    edit: impl FnOnce(&mut toml::Table) -> Result<()>,
) -> Result<Scratch> {
    let (tmp, work) = match dir {
        Some(d) => {
            std::fs::create_dir_all(d)?;
            (None, d.to_path_buf())
        }
        None => {
            let t = tempfile::tempdir()?;
            let w = t.path().to_path_buf();
            (Some(t), w)
        }
    };
    let (state, projects, bin) = (work.join("state"), work.join("projects"), work.join("bin"));
    for d in [&state, &projects, &bin] {
        std::fs::create_dir_all(d)?;
    }
    let sock = work.join("sock");
    // A stand-in of the bench's own (`bench concurrency`'s) is watched by no
    // counter: this one counts nothing (`scratch_with` puts its own here).
    let counter = Arc::new(Counter::new(state.join("store").join("wal")));
    let config = work.join("config.toml");
    let mut t: toml::Table = quiet_config(&model.base(), &state, &sock, &projects)?.parse()?;
    edit(&mut t)?;
    std::fs::write(&config, toml::to_string(&t)?)?;
    let op = bin.join("op");
    // The fake `op` answers at once: a bench of turns waits for no secret.
    std::fs::write(&op, lifecycle::fake_op(0, &config))?;
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&op, std::fs::Permissions::from_mode(0o755))?;
    }
    let rig = Rig {
        theseusd: theseusd.to_path_buf(),
        config,
        state,
        sock,
        vault: Vault::Fake(bin),
        log: work.join("theseusd.log"),
    };
    Ok(Scratch {
        rig,
        model,
        counter,
        _tmp: tmp,
        work,
    })
}

/// [`QUIET`] on a quiet machine, and in proportion to how slowly this one gives a thread its turn (at most ten
/// times): the writes that follow a turn land when the machine lets them, and one that landed after a 50 ms look
/// was counted as the next turn's frame (theseus-20). Measured once, at the first look.
fn quiet() -> Duration {
    static QUIET_NOW: std::sync::OnceLock<Duration> = std::sync::OnceLock::new();
    *QUIET_NOW.get_or_init(|| QUIET * theseus_tools::busy_factor().min(10) as u32)
}

/// The WAL read until it has been still for [`quiet`]: every frame written
/// since the last read, whatever wrote it. An error when it never settles,
/// since a bench of a quiet daemon then measures a busy one.
fn until_quiet(tail: &mut Tail) -> Result<Vec<Frame>> {
    let quiet = quiet();
    let mut seen = Vec::new();
    let mut still_since = Instant::now();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let more = tail.read()?;
        if more.is_empty() {
            if still_since.elapsed() >= quiet {
                return Ok(seen);
            }
        } else {
            seen.extend(more);
            still_since = Instant::now();
        }
        if Instant::now() > deadline {
            bail!("the WAL was still growing after 10 s: the daemon is not idle");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The start's own work after serving, read off the WAL until it is done:
/// the index tender starts [`START_AFTER`] after serving and records its
/// start (`ledger:index.tender`) in a frame of its own, which a measured
/// turn would otherwise count (theseus-u55z; the join gate's six-frame plain
/// turn at 11:08 on 2026-10-02). A daemon whose tender is off writes no such
/// row, so its wait ends at its deadline; either way the WAL is then quiet.
/// (The L1 probe's row, 3 s after serving, went with the probe:
/// theseus-gyin.)
fn after_serving(tail: &mut Tail) -> Result<()> {
    let t0 = Instant::now();
    // Each row the start's aftermath writes, and when it is due: the index
    // tender's start.
    let mut due = [("ledger:index.tender", START_AFTER, false)];
    loop {
        for f in tail.read()? {
            for (row, _, seen) in &mut due {
                *seen |= f.records.iter().any(|r| r == row);
            }
        }
        // A row that never comes (its tender is off) ends its wait 8 s past
        // its time.
        let waited = |after: Duration| t0.elapsed() > after + Duration::from_secs(8);
        if due.iter().all(|(_, after, seen)| *seen || waited(*after)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    until_quiet(tail).map(drop)
}

/// The frames a turn's window read, apart from the background passes in it: a
/// frame whose records are all `ledger:memory.*` (`memory.labeled`,
/// `memory.gated`) is a pass that ran between turns, and one whose records are
/// all the ladder writer's (`is_ladders`) is its job after the exchange, as the
/// judge bench reads them. A turn's frame that also holds such a row stays the
/// turn's. Returns (the turn's, the passes).
fn split_background_frames(frames: Vec<Frame>) -> (Vec<Frame>, Vec<Frame>) {
    frames
        .into_iter()
        .partition(|f| !is_memory_pass(f) && !is_ladders(f))
}

/// The cancel rig has no turn in the request. The judge may finish labelling
/// an earlier exchange there; only a frame entirely its own is excluded.
pub(crate) fn split_cancel_frames(frames: Vec<Frame>) -> (Vec<Frame>, Vec<Frame>) {
    frames
        .into_iter()
        .partition(|f| !is_memory_pass(f) && !is_ladders(f) && !judge::is_judges(f))
}

/// Whether a frame is a memory pass alone: every record a `ledger:memory.*` row.
pub(crate) fn is_memory_pass(f: &Frame) -> bool {
    !f.records.is_empty() && f.records.iter().all(|r| r.starts_with("ledger:memory."))
}

/// Whether a frame is the ladder writer's alone (issue 44): a background job after an exchange, its
/// `did` line, its folds and its day's purse (META `did.`, `fold.`, `foldh.`, `rung.`, `ladder.`); never
/// the turn's.
pub(crate) fn is_ladders(f: &Frame) -> bool {
    const KEYS: [&str; 5] = [
        "meta:did.",
        "meta:fold.",
        "meta:foldh.",
        "meta:rung.",
        "meta:ladder.",
    ];
    !f.records.is_empty() && (f.records.iter()).all(|r| KEYS.iter().any(|k| r.starts_with(k)))
}

fn labels(frames: &[Frame]) -> Vec<String> {
    frames.iter().map(Frame::label).collect()
}

// ------------------------------------------------------------------ the turn bench

pub struct TurnOpts {
    pub theseusd: PathBuf,
    /// Measured turns of each kind.
    pub runs: usize,
    /// Turns in the burst whose memory is read afterwards.
    pub burst: usize,
    /// Work here and keep it; otherwise in a temporary directory.
    pub dir: Option<PathBuf>,
}

/// One kind of turn, measured.
#[derive(Debug, Serialize)]
pub struct Kind {
    pub name: String,
    /// `turn.submit` sent to its answer, by this clock, in ms.
    pub wall_ms: Summary,
    /// The same turn by the daemon's clock (`elapsed_ms`).
    pub daemon_ms: Summary,
    /// Frames written from before the turn to a quiet stretch after it.
    pub frames: Summary,
    /// Each measured turn's frames, in order.
    pub frames_each: Vec<u64>,
    /// The syncs before each turn's first model byte, from its trace
    /// (`attrs.syncs_before_call`, theseus-2uby).
    pub syncs: Summary,
    /// Each measured turn, in order: its wall time and the daemon's, its
    /// frames, and its slowest frame (theseus-w7dk).
    pub runs: Vec<Run>,
    /// The last turn's frames, each by what it holds.
    pub last_frames: Vec<String>,
    /// The harness's overhead, the turn less its model and its tools, from
    /// each turn's trace, part by part (theseus-4w1h).
    pub overhead: overhead::Overhead,
}

#[derive(Debug, Serialize)]
pub struct Burst {
    pub turns: usize,
    pub sessions: usize,
    pub tool_turns: usize,
    pub wall_ms: f64,
    pub per_turn_ms: f64,
    pub frames: u64,
}

#[derive(Debug, Serialize)]
pub struct TurnReport {
    pub theseusd: String,
    pub runs: usize,
    /// Spawn to the first `health` answer, in ms.
    pub start_ms: f64,
    pub plain: Kind,
    pub tool: Kind,
    /// A response of [`BATCH_CALLS`] programs (theseus-d1hi).
    pub batch: Kind,
    /// One `fdatasync` of a 4 KiB append on this disk, in ms: the quieter of
    /// two probes, one before the daemon starts and one after it stops, since
    /// a disk another process is using changes in seconds.
    pub fsync_ms: Summary,
    /// Each probe's p50 (before, after), in ms.
    pub fsync_probes_ms: [f64; 2],
    pub rss_start: Sample,
    pub rss_burst: Sample,
    pub burst: Burst,
    /// The head-to-head's counted rows (theseus-7gir.13).
    pub counted: Counted,
    pub verdicts: Vec<Verdict>,
    pub wall_ms: f64,
}

impl TurnReport {
    pub fn ok(&self) -> bool {
        self.verdicts.iter().all(|v| v.ok)
    }

    /// What the history keeps of the run.
    pub fn columns(&self) -> Vec<(String, Summary)> {
        vec![
            ("turn_plain".to_string(), self.plain.wall_ms),
            ("frames_plain".to_string(), self.plain.frames),
            ("turn_tool".to_string(), self.tool.wall_ms),
            ("frames_tool".to_string(), self.tool.frames),
            ("turn_batch".to_string(), self.batch.wall_ms),
            ("frames_batch".to_string(), self.batch.frames),
            ("syncs_plain".to_string(), self.plain.syncs),
            ("rss_start".to_string(), single(self.rss_start.rss_mb())),
            ("rss_burst".to_string(), single(self.rss_burst.rss_mb())),
        ]
    }
}

/// The verdicts of a turn bench: each kind's frames against its budget. A
/// count is exact, so the margin is none.
pub fn turn_verdicts(plain_frames: &Summary, tool_frames: &Summary) -> Vec<Verdict> {
    [
        ("frames_plain", plain_frames, PLAIN_TURN_FRAMES),
        ("frames_tool", tool_frames, TOOL_TURN_FRAMES),
    ]
    .into_iter()
    .map(|(phase, frames, budget)| Verdict {
        phase: phase.to_string(),
        measured: frames.p95,
        budget,
        margin: 0.0,
        ok: frames.p95 <= budget,
    })
    .collect()
}

/// The batch turn's verdicts (theseus-d1hi): its frames, exactly, and its
/// wall time at the p50 against one sleep and the tool turn's (`tool`), which
/// only programs that ran together meet.
pub fn batch_verdicts(batch: &Kind, tool: &Kind) -> Vec<Verdict> {
    let wall = batch_wall_budget(tool.wall_ms.p50);
    vec![
        Verdict {
            phase: "frames_batch".to_string(),
            measured: batch.frames.p95,
            budget: BATCH_TURN_FRAMES,
            margin: 0.0,
            ok: batch.frames.p95 <= BATCH_TURN_FRAMES,
        },
        Verdict {
            phase: "turn_batch_p50".to_string(),
            measured: batch.wall_ms.p50,
            budget: wall,
            margin: 0.0,
            ok: batch.wall_ms.p50 <= wall,
        },
    ]
}

/// The verdict on a plain turn's syncs before its model's first byte, held
/// exactly as its frames are.
pub fn syncs_verdict(syncs: &Summary) -> Verdict {
    Verdict {
        phase: "syncs_plain".to_string(),
        measured: syncs.p95,
        budget: PLAIN_SYNCS_BEFORE_CALL,
        margin: 0.0,
        ok: syncs.p95 <= PLAIN_SYNCS_BEFORE_CALL,
    }
}

/// One `fdatasync` of an append of 4 KiB, as the WAL pays for each frame: `n`
/// of them, after two that are not counted, in `dir` (the bench's store is on
/// the same disk).
fn fsync_probe(dir: &Path, n: usize) -> Result<Summary> {
    let path = dir.join("fsync-probe");
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)?;
    let block = vec![0x5au8; 4096];
    let mut ms = Vec::with_capacity(n);
    for i in 0..n + 2 {
        let t = Instant::now();
        f.write_all(&block)?;
        f.sync_data()?;
        if i >= 2 {
            ms.push(ms_since(t));
        }
    }
    drop(f);
    let _ = std::fs::remove_file(&path);
    Summary::of(&ms).context("no fsync samples")
}

/// A bench's driver of one session's turns: the rig, and the WAL's tail.
struct Driver<'a> {
    rig: &'a Rig,
    tail: Tail,
}

impl Driver<'_> {
    fn open_session(&self, label: &str) -> Result<String> {
        let r = self.rig.call("session.open", json!({ "label": label }))?;
        Ok(r["session_id"]
            .as_str()
            .context("session.open gave no session id")?
            .to_string())
    }

    fn submit(&self, session: &str, input: &str) -> Result<Value> {
        self.rig.call(
            "turn.submit",
            json!({"session_id": session, "input": input, "author": "bench", "attachments": []}),
        )
    }

    /// One measured turn: what it answered, its wall time here, and the
    /// frames from just before it to a quiet stretch after it. Whatever the
    /// WAL held before it, a straggler of the last turn's among it, is not
    /// this turn's.
    ///
    /// A frame made only of `ledger:memory.*` rows is a memory pass between
    /// turns, not the turn's: it comes back apart, fourth, and the turn's
    /// count and budgets leave it out (theseus-2x5y).
    fn measured(
        &mut self,
        session: &str,
        input: &str,
    ) -> Result<(Value, f64, Vec<Frame>, Vec<Frame>)> {
        until_quiet(&mut self.tail)?;
        let t = Instant::now();
        let r = self.submit(session, input)?;
        let wall = ms_since(t);
        let (frames, passes) = split_background_frames(until_quiet(&mut self.tail)?);
        Ok((r, wall, frames, passes))
    }

    /// `runs` measured turns of `input` (`loops` and `tool_calls` as the
    /// stand-in makes them: a bench that measured another shape would be
    /// measuring something else).
    fn kind(
        &mut self,
        name: &str,
        session: &str,
        input: &str,
        runs: usize,
        shape: (u64, u64),
    ) -> Result<Kind> {
        let (mut wall, mut daemon, mut frames_each) = (Vec::new(), Vec::new(), Vec::new());
        let mut syncs = Vec::new();
        let (mut each, mut last, mut splits) = (Vec::new(), Vec::new(), Vec::new());
        for i in 0..runs {
            let (r, w, frames, passes) = self.measured(session, &format!("{input} {i}"))?;
            let got = (
                r["loops"].as_u64().unwrap_or(0),
                r["tool_calls"].as_u64().unwrap_or(0),
            );
            if got != shape {
                bail!(
                    "a {name} turn ran {} loop(s) and {} tool call(s), not {} and {}: the stand-in \
                     did not make the turn this bench means to measure; it answered {:?}",
                    got.0,
                    got.1,
                    shape.0,
                    shape.1,
                    r["output"]
                );
            }
            // The daemon's own count of the turn, on its trace (theseus-wz4y),
            // is the WAL's: a count that differs is a bug in one of them.
            let counted = r["trace"]["attrs"]["frames"].as_u64();
            if counted != Some(frames.len() as u64) {
                bail!(
                    "a {name} turn's trace counts {counted:?} frames, and the WAL holds {}: {}",
                    frames.len(),
                    labels(&frames).join(" ")
                );
            }
            let Some(synced) = r["trace"]["attrs"]["syncs_before_call"].as_u64() else {
                bail!(
                    "a {name} turn's trace counts no syncs before its call: {}",
                    r["trace"]["attrs"]
                );
            };
            syncs.push(synced as f64);
            each.push(Run::of(i + 1, &r, w, &frames));
            splits.push(overhead::Split::of(&r["trace"]));
            wall.push(w);
            daemon.push(r["elapsed_ms"].as_f64().unwrap_or(0.0));
            frames_each.push(frames.len() as u64);
            last = labels(&frames);
            if !passes.is_empty() {
                last.push(format!(
                    "+{} background pass frame{}",
                    passes.len(),
                    if passes.len() == 1 { "" } else { "s" }
                ));
            }
        }
        let frames: Vec<f64> = frames_each.iter().map(|n| *n as f64).collect();
        Ok(Kind {
            name: name.to_string(),
            wall_ms: Summary::of(&wall).context("no runs")?,
            daemon_ms: Summary::of(&daemon).context("no runs")?,
            frames: Summary::of(&frames).context("no runs")?,
            frames_each,
            syncs: Summary::of(&syncs).context("no runs")?,
            runs: each,
            last_frames: last,
            overhead: overhead::Overhead::of(&splits),
        })
    }
}

pub fn run_turn(o: &TurnOpts) -> Result<TurnReport> {
    let wall = Instant::now();
    // The lifecycle bench's daemon answers a job in the background after 1 s;
    // the batch's sleeps are answered in their turn, as the product's 60 s
    // would answer them (theseus-d1hi).
    let s = scratch_with(&o.theseusd, o.dir.as_deref(), |t| {
        let tools = t.get_mut("tools").and_then(toml::Value::as_table_mut);
        let tools = tools.context("the bench's config has [tools]")?;
        tools.insert("proc_sync_secs".into(), 10.into());
        Ok(())
    })?;
    let fsync_before = fsync_probe(&s.work, 20)?;
    let (mut daemon, start) = s.rig.start()?;
    let pid = daemon.0.id();
    // The start's own background work is done before a turn is timed.
    let mut tail = Tail::at_start(&s.wal());
    after_serving(&mut tail)?;
    let rss_start = procfs::sample(pid)?;
    let mut d = Driver { rig: &s.rig, tail };
    let session = d.open_session("bench turns")?;
    // Warm-ups, unmeasured: the first turn of a session builds its context,
    // and the first tool call starts the job path.
    for input in ["warm up", "warm up again", "warm up with bench-tool"] {
        d.submit(&session, input)?;
    }
    let counted = counted::run(&mut d, &s.counter, &s.model.base(), |n| {
        s.model.entries_at_least(n)
    })?;
    // Said at once: a later check that bails leaves these standing.
    for l in counted.lines() {
        println!("{l}");
    }
    let plain = d.kind("plain", &session, "a plain turn", o.runs, (1, 0))?;
    let tool = d.kind(
        "tool-call",
        &session,
        &format!("a turn with a call, {TOOL_MARK}"),
        o.runs,
        (2, 1),
    )?;
    let batch = d.kind(
        "batch",
        &session,
        &format!("a turn of {BATCH_CALLS} programs, {BATCH_MARK}"),
        o.runs.min(BATCH_RUNS),
        (2, BATCH_CALLS as u64),
    )?;
    let burst = burst(&mut d, o.burst)?;
    std::thread::sleep(Duration::from_millis(300));
    let rss_burst = procfs::sample(pid)?;
    s.rig.stop(&mut daemon)?;
    let fsync_after = fsync_probe(&s.work, 20)?;
    let fsync_probes_ms = [fsync_before.p50, fsync_after.p50];
    let fsync_ms = if fsync_after.p50 < fsync_before.p50 {
        fsync_after
    } else {
        fsync_before
    };
    let mut verdicts = turn_verdicts(&plain.frames, &tool.frames);
    verdicts.push(syncs_verdict(&plain.syncs));
    verdicts.extend(batch_verdicts(&batch, &tool));
    verdicts.extend(counted.verdicts());
    Ok(TurnReport {
        theseusd: o.theseusd.display().to_string(),
        runs: o.runs,
        start_ms: start.ms,
        plain,
        tool,
        batch,
        fsync_ms,
        fsync_probes_ms,
        rss_start,
        rss_burst,
        burst,
        counted,
        verdicts,
        wall_ms: ms_since(wall),
    })
}

/// `turns` turns back to back across six sessions, every fifth with a tool
/// call, with the WAL's frames counted over the lot: what a busy hour would
/// leave resident. No turns, no burst.
fn burst(d: &mut Driver<'_>, turns: usize) -> Result<Burst> {
    const SESSIONS: usize = 6;
    if turns == 0 {
        return Ok(Burst {
            turns: 0,
            sessions: 0,
            tool_turns: 0,
            wall_ms: 0.0,
            per_turn_ms: 0.0,
            frames: 0,
        });
    }
    let ids: Vec<String> = (0..SESSIONS)
        .map(|i| d.open_session(&format!("bench burst {i}")))
        .collect::<Result<_>>()?;
    until_quiet(&mut d.tail)?;
    let mut tool_turns = 0;
    let t = Instant::now();
    for i in 0..turns {
        let tool = i % 5 == 4;
        tool_turns += usize::from(tool);
        let input = if tool {
            format!("burst turn {i}, {TOOL_MARK}")
        } else {
            format!("burst turn {i}")
        };
        d.submit(&ids[i % SESSIONS], &input)?;
    }
    let wall_ms = ms_since(t);
    let frames = until_quiet(&mut d.tail)?.len() as u64;
    Ok(Burst {
        turns,
        sessions: SESSIONS,
        tool_turns,
        wall_ms,
        per_turn_ms: wall_ms / turns.max(1) as f64,
        frames,
    })
}

pub fn print_turn(r: &TurnReport) {
    println!(
        "bench turn · {} · {} runs of each kind, on the stand-in model, Discord, the web UI, and the judge off",
        r.theseusd, r.runs
    );
    println!(
        "  {:<10} {:>7} {:>9} {:>9} {:>9} {:>11}",
        "turn", "frames", "wall p50", "wall p95", "max", "daemon p50"
    );
    for k in [&r.plain, &r.tool, &r.batch] {
        let budget = match k.name.as_str() {
            "plain" => PLAIN_TURN_FRAMES,
            "batch" => BATCH_TURN_FRAMES,
            _ => TOOL_TURN_FRAMES,
        };
        let budget = format!(" (budget {budget})");
        println!(
            "  {:<10} {:>7} {:>6.1} ms {:>6.1} ms {:>6.1} ms {:>8.1} ms{budget}",
            k.name,
            frames_text(&k.frames_each),
            k.wall_ms.p50,
            k.wall_ms.p95,
            k.wall_ms.max,
            k.daemon_ms.p50
        );
    }
    for k in [&r.plain, &r.tool, &r.batch] {
        println!(
            "  each {} run, by the bench's clock and the daemon's (a run over {}x the p50 is flagged; \
             its slowest frame is the writer's time over a frame it wrote, synced and indexed):",
            k.name,
            runs::OUTLIER_TIMES
        );
        for run in &k.runs {
            println!("{}", run.line(k.wall_ms.p50));
        }
    }
    let fsync = r.fsync_ms.p50;
    let plain_frames = r.plain.frames.p50;
    println!(
        "  this disk's fdatasync: p50 {fsync:.1} ms, the quieter of two probes ({:.1} before the turns, {:.1} after). \
         A plain turn's {plain_frames} frames are about {:.1} ms of its {:.1} ms, so the harness's own share is at \
         most {:.1} ms",
        r.fsync_probes_ms[0],
        r.fsync_probes_ms[1],
        plain_frames * fsync,
        r.plain.wall_ms.p50,
        (r.plain.wall_ms.p50 - plain_frames * fsync).max(0.0)
    );
    if r.burst.turns == 0 {
        println!(
            "  resident memory: {:.1} MB after the start; {:.1} MB (peak {:.1}) after the measured turns",
            r.rss_start.rss_mb(),
            r.rss_burst.rss_mb(),
            r.rss_burst.hwm_mb()
        );
    } else {
        println!(
            "  resident memory: {:.1} MB after the start; {:.1} MB (peak {:.1}) after a burst of {} turns \
             ({} with a tool call, over {} sessions) in {:.0} ms, {:.1} ms a turn, {} frames",
            r.rss_start.rss_mb(),
            r.rss_burst.rss_mb(),
            r.rss_burst.hwm_mb(),
            r.burst.turns,
            r.burst.tool_turns,
            r.burst.sessions,
            r.burst.wall_ms,
            r.burst.per_turn_ms,
            r.burst.frames
        );
    }
    println!(
        "  a plain turn's frames: {}",
        r.plain.last_frames.join("  ")
    );
    println!(
        "  a tool-call turn's frames: {}",
        r.tool.last_frames.join("  ")
    );
    println!(
        "  a batch turn's frames ({BATCH_CALLS} programs of `sleep {BATCH_SLEEP_SECS}` in one response): {}",
        r.batch.last_frames.join("  ")
    );
    for v in &r.verdicts {
        println!(
            "  {}: {}: {}",
            v.phase,
            verdict_words(v),
            if v.ok { "ok" } else { "MISSED" }
        );
    }
    println!("  the bench took {:.1} s", r.wall_ms / 1000.0);
}

/// A turn-bench verdict's reading and budget: the batch turn's wall time at
/// its p50 in ms, any other row at its p95 in its own unit (frames, syncs,
/// KB, deltas missing: `counted::unit`).
fn verdict_words(v: &Verdict) -> String {
    if v.phase.starts_with("turn_") {
        format!(
            "{:.1} ms at the p50, budget {:.1} ms (one sleep, the tool turn's p50, and {BATCH_OVER_ONE_CALL_MS} ms)",
            v.measured, v.budget
        )
    } else {
        format!(
            "{} {} at the p95, budget {}",
            v.measured,
            counted::unit(&v.phase),
            v.budget
        )
    }
}

/// Each kind's harness overhead from its turns' traces (theseus-4w1h); the
/// counted rows are said as they are measured.
pub fn print_counted(r: &TurnReport) {
    for k in [&r.plain, &r.tool] {
        println!("{}", k.overhead.line(&k.name));
    }
}

/// The frames of each run, `5` when every run wrote the same count and
/// `5..6` when they differed.
fn frames_text(each: &[u64]) -> String {
    let (lo, hi) = (
        each.iter().min().copied().unwrap_or(0),
        each.iter().max().copied().unwrap_or(0),
    );
    if lo == hi {
        lo.to_string()
    } else {
        format!("{lo}..{hi}")
    }
}

// ------------------------------------------------------------------ the idle bench

pub struct IdleOpts {
    pub theseusd: PathBuf,
    /// The window, in seconds.
    pub seconds: u64,
    /// How long the daemon may take to go quiet after its first answer before
    /// the window begins anyway, in seconds.
    pub settle_secs: u64,
    /// A synthetic store of this many parked sessions (0: empty).
    pub sessions: u64,
    /// Or a copy of this store directory.
    pub store: Option<PathBuf>,
    pub dir: Option<PathBuf>,
    /// After the window, this many sessions opened and a turn in each.
    pub active: usize,
}

#[derive(Debug, Serialize)]
pub struct IdleReport {
    pub theseusd: String,
    pub store: String,
    pub sessions: u64,
    pub window_s: f64,
    /// Seconds from the first answer until the daemon's CPU was quiet; the
    /// window began then.
    pub settled_s: f64,
    /// Whether it settled within the limit; if not, the window began anyway.
    pub settled: bool,
    /// The CPU used in each ten seconds of the wait, as a share of one core
    /// (%), so a daemon that does not go quiet shows whether it is slowing.
    pub settle_trace: Vec<f64>,
    pub cpu_ms: f64,
    pub cpu_percent: f64,
    pub wakeups: u64,
    pub wakeups_per_s: f64,
    /// Frames written in the window: a quiet daemon writes none.
    pub frames: u64,
    pub frame_shapes: Vec<String>,
    pub threads: u64,
    pub rss: Sample,
    /// The index tender's resident memory at the window's end, in kB.
    pub tender_kb: u64,
    /// `--active`'s sessions, and the memory after a turn in each, the
    /// daemon's and the tender's (kB).
    pub active: usize,
    pub rss_active: Option<Sample>,
    pub tender_active_kb: u64,
    pub wall_ms: f64,
}

impl IdleReport {
    pub fn columns(&self) -> Vec<(String, Summary)> {
        let mut out = vec![
            ("idle_cpu".to_string(), single(self.cpu_ms)),
            ("idle_wakeups".to_string(), single(self.wakeups_per_s)),
            ("idle_frames".to_string(), single(self.frames as f64)),
            ("rss_idle".to_string(), single(self.rss.rss_mb())),
            (
                "rss_tender".to_string(),
                single(self.tender_kb as f64 / 1024.0),
            ),
        ];
        if let Some(r) = self.rss_active {
            out.push((
                "rss_active".to_string(),
                single((r.rss_kb + self.tender_active_kb) as f64 / 1024.0),
            ));
        }
        out
    }
}

/// How long the daemon may take to go quiet after its start, in seconds, by
/// default: a 10,000-session store checks its history after serving.
const SETTLE_MAX_S: u64 = 60;

/// CPU in a half second at or under this is quiet, in ns (2 ms).
const QUIET_CPU_NS: u64 = 2_000_000;

pub fn run_idle(o: &IdleOpts) -> Result<IdleReport> {
    let wall = Instant::now();
    let s = scratch(&o.theseusd, o.dir.as_deref())?;
    let (label, sessions) = match (&o.store, o.sessions) {
        (Some(src), _) => {
            lifecycle::copy_dir(src, &s.rig.state.join("store"))?;
            (format!("a copy of {}", src.display()), 0)
        }
        (None, 0) => ("empty".to_string(), 0),
        (None, n) => {
            let g = crate::synth::generate(&s.rig.state.join("store"), n)?;
            (format!("synthetic, {n} parked sessions"), g.sessions)
        }
    };
    let (mut daemon, _) = s.rig.start()?;
    let pid = daemon.0.id();
    let first_answer = Instant::now();
    // Quiet: four half-second stretches in a row that used under 2 ms of CPU.
    // Every tenth second the CPU used since the last one is kept, as a
    // percentage of one core, so a daemon that never goes quiet shows whether
    // it is slowing down.
    let (mut settled, mut quiet_run) = (false, 0);
    let mut last = procfs::sample(pid)?;
    let (mut trace, mut mark) = (Vec::new(), (Instant::now(), last.cpu_ns));
    while first_answer.elapsed() < Duration::from_secs(o.settle_secs) {
        std::thread::sleep(Duration::from_millis(500));
        let now = procfs::sample(pid)?;
        if now.cpu_ns.saturating_sub(last.cpu_ns) <= QUIET_CPU_NS {
            quiet_run += 1;
        } else {
            quiet_run = 0;
        }
        last = now;
        if mark.0.elapsed() >= Duration::from_secs(10) {
            let secs = mark.0.elapsed().as_secs_f64();
            trace.push(now.cpu_ns.saturating_sub(mark.1) as f64 / 1e9 / secs * 100.0);
            mark = (Instant::now(), now.cpu_ns);
        }
        if quiet_run >= 4 {
            settled = true;
            break;
        }
    }
    let settled_s = first_answer.elapsed().as_secs_f64();
    let mut tail = Tail::at_end(&s.wal())?;
    let before = procfs::sample(pid)?;
    let t = Instant::now();
    std::thread::sleep(Duration::from_secs(o.seconds));
    let window_s = t.elapsed().as_secs_f64();
    let after = procfs::sample(pid)?;
    let frames = tail.read()?;
    let tender_kb = long::tender_rss_kb(pid);
    let (rss_active, tender_active_kb) = match o.active {
        0 => (None, 0),
        n => long::active(&s.rig, pid, n).map(|(r, t)| (Some(r), t))?,
    };
    s.rig.stop(&mut daemon)?;
    let cpu_ms = after.cpu_ns.saturating_sub(before.cpu_ns) as f64 / 1e6;
    let wakeups = after.wakeups.saturating_sub(before.wakeups);
    Ok(IdleReport {
        theseusd: o.theseusd.display().to_string(),
        store: label,
        sessions,
        window_s,
        settled_s,
        settled,
        settle_trace: trace,
        cpu_ms,
        cpu_percent: cpu_ms / (window_s * 1000.0) * 100.0,
        wakeups,
        wakeups_per_s: wakeups as f64 / window_s,
        frames: frames.len() as u64,
        frame_shapes: labels(&frames),
        threads: after.threads,
        rss: after,
        tender_kb,
        active: o.active,
        rss_active,
        tender_active_kb,
        wall_ms: ms_since(wall),
    })
}

pub fn print_idle(r: &IdleReport) {
    println!(
        "bench idle · {} · {} store · a {:.0} s window, begun {:.1} s after the first answer{}",
        r.theseusd,
        r.store,
        r.window_s,
        r.settled_s,
        if r.settled {
            ""
        } else {
            " (the daemon never went quiet: measured anyway)"
        }
    );
    if !r.settle_trace.is_empty() {
        println!(
            "  CPU while it settled, % of one core by ten seconds: {}",
            r.settle_trace
                .iter()
                .map(|p| format!("{p:.1}"))
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    println!(
        "  CPU {:.1} ms ({:.3} % of one core) · {} wakeups ({:.1} a second) over {} threads · {} frame(s) written",
        r.cpu_ms, r.cpu_percent, r.wakeups, r.wakeups_per_s, r.threads, r.frames
    );
    if !r.frame_shapes.is_empty() {
        println!("  frames written while idle: {}", r.frame_shapes.join("  "));
    }
    println!(
        "  resident memory {:.1} MB (peak {:.1} MB), and the index tender's {:.1} MB",
        r.rss.rss_mb(),
        r.rss.hwm_mb(),
        r.tender_kb as f64 / 1024.0
    );
    if let Some(a) = r.rss_active {
        println!(
            "  after a turn in each of {} more sessions: {:.1} MB (peak {:.1} MB), the tender's {:.1} MB, {:.1} MB together",
            r.active,
            a.rss_mb(),
            a.hwm_mb(),
            r.tender_active_kb as f64 / 1024.0,
            (a.rss_kb + r.tender_active_kb) as f64 / 1024.0
        );
    }
    println!("  the bench took {:.1} s", r.wall_ms / 1000.0);
}

// ------------------------------------------------------------------ the size bench

/// The binaries a build ships, and whether §9's size budget holds each. The
/// simulator is a tool beside them, measured without one.
const BINARIES: [(&str, Option<&str>); 4] = [
    ("theseusd", Some("size_theseusd")),
    ("theseus", Some("size_theseus")),
    ("theseus-tui", Some("size_theseus_tui")),
    ("theseus-sim", None),
];

#[derive(Debug, Serialize)]
pub struct SizeRow {
    pub binary: String,
    pub bytes: u64,
    pub mb: f64,
}

#[derive(Debug, Serialize)]
pub struct SizeReport {
    pub dir: String,
    pub rows: Vec<SizeRow>,
    /// Binaries the directory lacks.
    pub missing: Vec<String>,
    /// Each binary against §9's 60 MB. A miss is printed with its gap and
    /// fails nothing; see `growth`.
    pub verdicts: Vec<Verdict>,
    /// Each binary with a recorded size, against that size plus
    /// `budgets::GROWTH_MB`: what `--check` fails on (theseus-2m7jg).
    pub growth: Vec<Growth>,
}

/// A binary's growth over the last recorded size.
#[derive(Debug, Serialize)]
pub struct Growth {
    pub verdict: Verdict,
    pub last: f64,
}

impl SizeReport {
    /// Every binary within §9's 60 MB.
    pub fn ok(&self) -> bool {
        self.verdicts.iter().all(|v| v.ok)
    }

    /// No binary grew more than 1 MB over its last recorded size: what the
    /// check judges. The 60 MB target is [`SizeReport::ok`]'s, printed only.
    pub fn grew_ok(&self) -> bool {
        self.growth.iter().all(|g| g.verdict.ok)
    }

    /// Judge growth against the last passed run in `history` (of this build
    /// profile, by `tag` in its label).
    pub fn judge_growth(&mut self, history: Option<&history::History>, tag: Option<&str>) {
        let Some(h) = history else { return };
        for (column, mb) in self
            .columns()
            .into_iter()
            .map(|(c, s)| (c, s.p50))
            .collect::<Vec<_>>()
        {
            if let Some(last) = budgets::last_size(h, &column, tag) {
                self.growth.push(Growth {
                    verdict: budgets::growth_verdict(&column, mb, last),
                    last,
                });
            }
        }
    }

    pub fn columns(&self) -> Vec<(String, Summary)> {
        BINARIES
            .iter()
            .filter_map(|(bin, col)| {
                let row = self.rows.iter().find(|r| r.binary == *bin)?;
                Some((col.as_ref()?.to_string(), single(round3(row.mb))))
            })
            .collect()
    }
}

fn round3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

/// The sizes of the binaries in `dir`, each against §9's 60 MB. A directory
/// with none of them is an error: there is nothing to measure.
pub fn run_size(dir: &Path) -> Result<SizeReport> {
    let (mut rows, mut missing, mut verdicts) = (Vec::new(), Vec::new(), Vec::new());
    for (bin, col) in BINARIES {
        match std::fs::metadata(dir.join(bin)) {
            Ok(m) if m.is_file() => {
                let mb = m.len() as f64 / 1e6;
                if let Some(col) = col {
                    verdicts.push(Verdict {
                        phase: col.to_string(),
                        measured: round3(mb),
                        budget: BINARY_MB,
                        margin: 0.0,
                        ok: mb <= BINARY_MB,
                    });
                }
                rows.push(SizeRow {
                    binary: bin.to_string(),
                    bytes: m.len(),
                    mb,
                });
            }
            _ => missing.push(bin.to_string()),
        }
    }
    if rows.is_empty() {
        bail!(
            "none of {:?} is in {}: build a release first (`cargo build --release`)",
            BINARIES.map(|(b, _)| b),
            dir.display()
        );
    }
    Ok(SizeReport {
        dir: dir.display().to_string(),
        rows,
        missing,
        verdicts,
        growth: Vec::new(),
    })
}

pub fn print_size(r: &SizeReport) {
    println!("bench size · {} · §9: under {BINARY_MB} MB", r.dir);
    for row in &r.rows {
        println!(
            "  {:<12} {:>12} bytes  {:>7.2} MB",
            row.binary, row.bytes, row.mb
        );
    }
    for b in &r.missing {
        println!("  {b:<12} not built");
    }
    for (bin, col) in BINARIES {
        let Some(col) = col else { continue };
        if let Some(row) = r.rows.iter().find(|row| row.binary == bin) {
            println!("{}", budgets::target_line(col, row.mb, BINARY_MB));
        }
    }
    if r.ok() {
        println!("  §9: every binary with a budget is under {BINARY_MB} MB");
    }
    for g in &r.growth {
        println!("{}", budgets::growth_line(&g.verdict, g.last));
    }
    if r.growth.is_empty() {
        println!("  growth: no recorded size of this build to compare with; this run becomes it");
    }
}

// ------------------------------------------------------------------ the commands

/// `--theseusd`, or the one beside this binary.
fn theseusd_or_beside(given: Option<PathBuf>) -> Result<PathBuf> {
    match given {
        Some(p) => Ok(p),
        None => Ok(std::env::current_exe()?
            .parent()
            .context("locating this binary's directory")?
            .join("theseusd")),
    }
}

/// Where a bench's report goes besides the terminal: JSON where `--json`
/// says, and a row in the history where `--record` says, labelled `--label`.
struct Output<'a> {
    json: Option<&'a Path>,
    record: Option<&'a Path>,
    label: Option<&'a str>,
}

fn emit<T: Serialize>(
    bench: &str,
    out: &Output<'_>,
    report: &T,
    columns: &[(String, Summary)],
    verdicts: &[Verdict],
    passed: bool,
) -> Result<()> {
    if let Some(path) = out.json {
        std::fs::write(path, serde_json::to_vec_pretty(report)?)?;
    }
    if let Some(path) = out.record {
        history::record(
            path,
            bench,
            out.label.unwrap_or_default(),
            columns,
            verdicts,
            passed,
        );
    }
    // Drift shows before it fails: a warning, never a failure.
    if passed {
        for line in history::near_limits_of(bench, verdicts) {
            println!("{line}");
        }
    }
    Ok(())
}

#[derive(Args)]
pub struct TurnArgs {
    /// The daemon to measure (default: the `theseusd` beside this binary).
    #[arg(long)]
    theseusd: Option<PathBuf>,
    /// Measured turns of each kind, after three that are not.
    #[arg(long, default_value_t = 10)]
    runs: usize,
    /// Turns in the burst whose memory is read afterwards (0: none, and the
    /// memory is read after the measured turns).
    #[arg(long, default_value_t = 30)]
    burst: usize,
    /// Exit 1 when a turn writes more frames than its kind's budget.
    #[arg(long)]
    check: bool,
    /// Also write the report as JSON here.
    #[arg(long)]
    json: Option<PathBuf>,
    /// Work in this directory and keep it (default: a temporary one).
    #[arg(long)]
    dir: Option<PathBuf>,
    /// Append the run's row to this history, the CSV `bench history` reads.
    #[arg(long)]
    record: Option<PathBuf>,
    /// The run's label in the history (the gate's: the branch and the commit).
    #[arg(long, requires = "record")]
    label: Option<String>,
    /// Measure turns in one long session of this many nodes instead (step 33),
    /// written before the daemon starts; a list (`2000,5000,10000`) measures
    /// each size in turn, a fresh daemon each.
    #[arg(long, value_delimiter = ',')]
    session_nodes: Vec<u64>,
    /// Grow one session by this many turns instead, sampling the daemon's CPU
    /// and memory every 50 (theseus-0l3g); `--check` judges the slope.
    #[arg(long, default_value_t = 0, conflicts_with = "session_nodes")]
    soak_turns: usize,
    /// With `--session-nodes`: exit 1 when a session's first turn after the
    /// start takes longer than this many ms (theseus-0l3g: 12,000 on a debug
    /// build, about 12 times the release target's 1,000).
    #[arg(long)]
    first_turn_ms: Option<f64>,
    /// The long session's tool results, in bytes each.
    #[arg(long, default_value_t = 8192)]
    result_bytes: usize,
    /// Measure the judge's cost beside the judge-off turns (theseus-0j2.8):
    /// the judge on at the fake Jev, with the inbound point's packs off and
    /// with every pack as wired, each frame told the judge's or the turn's.
    /// `--check` judges the judge-off turns alone; the judged ones go to
    /// `--record` under columns of their own.
    #[arg(long, conflicts_with = "session_nodes")]
    judge: bool,
}

/// `bench turn --session-nodes`: each size's long session, a fresh daemon each
/// (theseus-0l3g).
fn turn_long(a: TurnArgs, sizes: Vec<u64>) -> Result<()> {
    let theseusd = theseusd_or_beside(a.theseusd)?;
    let out = Output {
        json: a.json.as_deref(),
        record: a.record.as_deref(),
        label: a.label.as_deref(),
    };
    for nodes in sizes {
        let report = long::run_long(&long::LongOpts {
            theseusd: theseusd.clone(),
            runs: a.runs.max(1),
            nodes,
            result_bytes: a.result_bytes,
            dir: a.dir.clone(),
        })?;
        long::print_long(&report);
        emit("turn", &out, &report, &report.columns(), &[], true)?;
        let first = report.wall_each.first().copied().unwrap_or(0.0);
        if let Some(max) = a.first_turn_ms.filter(|max| first > *max) {
            println!("  the first turn took {first:.0} ms, over {max:.0}");
            std::process::exit(1);
        }
    }
    Ok(())
}

/// `bench turn --soak-turns`: one session grown turn by turn (theseus-0l3g).
fn turn_soak(a: TurnArgs) -> Result<()> {
    let report = soak::run_soak(&soak::SoakOpts {
        theseusd: theseusd_or_beside(a.theseusd)?,
        turns: a.soak_turns,
        dir: a.dir,
    })?;
    soak::print_soak(&report);
    let out = Output {
        json: a.json.as_deref(),
        record: a.record.as_deref(),
        label: a.label.as_deref(),
    };
    // No history column: the soak is measured by hand, not by the gate.
    emit("turn", &out, &report, &[], &[], report.ok())?;
    if a.check && !report.ok() {
        std::process::exit(1);
    }
    Ok(())
}

pub fn turn_cmd(a: TurnArgs) -> Result<()> {
    let sizes: Vec<u64> = a.session_nodes.iter().copied().filter(|n| *n > 0).collect();
    if !sizes.is_empty() {
        return turn_long(a, sizes);
    }
    if a.soak_turns > 0 {
        return turn_soak(a);
    }
    if a.judge {
        let report = judge::run_judge(&judge::JudgeOpts {
            theseusd: theseusd_or_beside(a.theseusd)?,
            runs: a.runs.max(1),
            dir: a.dir,
        })?;
        judge::print_judge(&report);
        let out = Output {
            json: a.json.as_deref(),
            record: a.record.as_deref(),
            label: a.label.as_deref(),
        };
        emit(
            "turn",
            &out,
            &report,
            &report.columns(),
            &report.verdicts,
            report.ok(),
        )?;
        if a.check && !report.ok() {
            std::process::exit(1);
        }
        return Ok(());
    }
    let report = run_turn(&TurnOpts {
        theseusd: theseusd_or_beside(a.theseusd)?,
        runs: a.runs.max(1),
        burst: a.burst,
        dir: a.dir,
    })?;
    print_turn(&report);
    print_counted(&report);
    let mut columns = report.columns();
    if a.check && a.burst > 0 {
        let past = baseline_history(None, a.record.as_deref());
        if let Some(w) = budgets::rss_warning(report.rss_burst.rss_mb(), past.as_ref()) {
            println!("{}", w.line());
            columns.push((
                budgets::RSS_OVER_COLUMN.to_string(),
                single(round3(w.over_percent)),
            ));
        }
    }
    let out = Output {
        json: a.json.as_deref(),
        record: a.record.as_deref(),
        label: a.label.as_deref(),
    };
    emit(
        "turn",
        &out,
        &report,
        &columns,
        &report.verdicts,
        report.ok(),
    )?;
    if a.check && !report.ok() {
        std::process::exit(1);
    }
    Ok(())
}

#[derive(Args)]
pub struct IdleArgs {
    /// The daemon to measure (default: the `theseusd` beside this binary).
    #[arg(long)]
    theseusd: Option<PathBuf>,
    /// The window, in seconds.
    #[arg(long, default_value_t = 30)]
    seconds: u64,
    /// How long to wait for the daemon to go quiet before the window begins
    /// anyway, in seconds (a long wait shows whether it ever does).
    #[arg(long, default_value_t = SETTLE_MAX_S)]
    settle: u64,
    /// A synthetic store of this many parked sessions (0: empty).
    #[arg(long, default_value_t = 0)]
    sessions: u64,
    /// Or a copy of this store directory (e.g. a copy of ~/.theseus/store).
    #[arg(long, conflicts_with = "sessions")]
    store: Option<PathBuf>,
    /// After the window, open this many sessions and run a turn in each, and
    /// read the memory again (step 33: 10,000 parked and 50 active).
    #[arg(long, default_value_t = 0)]
    active: usize,
    /// Also write the report as JSON here.
    #[arg(long)]
    json: Option<PathBuf>,
    /// Work in this directory and keep it (default: a temporary one).
    #[arg(long)]
    dir: Option<PathBuf>,
    /// Append the run's row to this history, the CSV `bench history` reads.
    #[arg(long)]
    record: Option<PathBuf>,
    /// The run's label in the history (the gate's: the branch and the commit).
    #[arg(long, requires = "record")]
    label: Option<String>,
}

pub fn idle_cmd(a: IdleArgs) -> Result<()> {
    let report = run_idle(&IdleOpts {
        theseusd: theseusd_or_beside(a.theseusd)?,
        seconds: a.seconds.max(1),
        settle_secs: a.settle,
        sessions: a.sessions,
        store: a.store,
        dir: a.dir,
        active: a.active,
    })?;
    print_idle(&report);
    let out = Output {
        json: a.json.as_deref(),
        record: a.record.as_deref(),
        label: a.label.as_deref(),
    };
    emit("idle", &out, &report, &report.columns(), &[], true)
}

#[derive(Args)]
pub struct SizeArgs {
    /// The directory of the built binaries (default: the one this binary is in).
    #[arg(long)]
    dir: Option<PathBuf>,
    /// Exit 1 when a binary grew more than 1 MB over its last recorded size
    /// (theseus-2m7jg). §9's 60 MB is printed with its gap, and fails nothing.
    #[arg(long)]
    check: bool,
    /// Also write the report as JSON here.
    #[arg(long)]
    json: Option<PathBuf>,
    /// Append the run's row to this history, the CSV `bench history` reads.
    #[arg(long)]
    record: Option<PathBuf>,
    /// The run's label in the history (the gate's: the branch and the commit).
    #[arg(long, requires = "record")]
    label: Option<String>,
    /// The history the last recorded size is read from (default: `--record`'s,
    /// else `$THESEUS_BENCH_HISTORY`, else the default file).
    #[arg(long)]
    history: Option<PathBuf>,
    /// Compare only with runs whose label holds this (the build profile, as
    /// `size:release-thin`), so a thin build is not judged against a fat one.
    #[arg(long)]
    baseline_tag: Option<String>,
    /// Growth the owner accepts: judged and printed, but recorded as passed,
    /// so this run becomes the baseline.
    #[arg(long)]
    accept_growth: bool,
}

/// The history to read a baseline from, if there is one.
fn baseline_history(given: Option<&Path>, record: Option<&Path>) -> Option<history::History> {
    let path = match given.or(record) {
        Some(p) => p.to_path_buf(),
        None => match std::env::var_os("THESEUS_BENCH_HISTORY") {
            Some(p) => p.into(),
            None => history::default_path().ok()?,
        },
    };
    history::read(&path).ok().flatten()
}

pub fn size_cmd(a: SizeArgs) -> Result<()> {
    let dir = match a.dir {
        Some(d) => d,
        None => std::env::current_exe()?
            .parent()
            .context("locating this binary's directory")?
            .to_path_buf(),
    };
    let mut report = run_size(&dir)?;
    let past = baseline_history(a.history.as_deref(), a.record.as_deref());
    report.judge_growth(past.as_ref(), a.baseline_tag.as_deref());
    print_size(&report);
    let grew_ok = report.grew_ok() || a.accept_growth;
    if !report.grew_ok() && a.accept_growth {
        println!("  growth accepted (--accept-growth): recorded as passed");
    }
    let growth: Vec<Verdict> = report.growth.iter().map(|g| g.verdict.clone()).collect();
    let out = Output {
        json: a.json.as_deref(),
        record: a.record.as_deref(),
        label: a.label.as_deref(),
    };
    emit("size", &out, &report, &report.columns(), &growth, grew_ok)?;
    if a.check && !grew_ok {
        std::process::exit(1);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frames(each: &[f64]) -> Summary {
        Summary::of(each).unwrap()
    }

    #[test]
    fn each_turns_frames_are_held_to_their_budget_exactly() {
        let tool = frames(&[8.0; 10]);
        let ok = turn_verdicts(&frames(&[4.0; 10]), &tool);
        assert!(ok[0].ok && ok[0].budget == 4.0 && ok[0].margin == 0.0);
        assert!(ok[1].ok && ok[1].budget == 8.0 && ok[1].phase == "frames_tool");
        // One run of ten that wrote a fifth frame is the p95: a miss, as the
        // admission's frame of its own before theseus-2uby was.
        let mut some = vec![4.0; 9];
        some.push(5.0);
        assert!(!turn_verdicts(&frames(&some), &tool)[0].ok);
        // A tool-call turn whose completion the drain took first, and its
        // turn's look wrote again: 10 or 11, as before Tier 7.1.
        let raced = frames(&[10.0, 8.0, 11.0, 8.0, 8.0, 8.0, 8.0, 8.0, 8.0, 8.0]);
        assert!(!turn_verdicts(&frames(&[4.0; 10]), &raced)[1].ok);
        // The syncs before the first byte: 2 passes, a third (the input's
        // frame apart from the admission's) is a miss.
        assert!(syncs_verdict(&frames(&[2.0; 10])).ok);
        assert!(!syncs_verdict(&frames(&[3.0; 10])).ok);
        // Fewer frames than the budget passes: a step that gets to 2 is a gain.
        assert!(turn_verdicts(&frames(&[2.0; 10]), &tool)[0].ok);
    }

    /// The batch turn (theseus-d1hi): its frames exactly, and its wall time at
    /// the p50 against one sleep and one call's turn, which four programs one
    /// at a time miss.
    #[test]
    fn a_batch_turn_is_held_to_its_frames_and_one_sleeps_time() {
        let batch = |frames: f64, wall: &[f64]| Kind {
            name: "kind".to_string(),
            wall_ms: Summary::of(wall).unwrap(),
            daemon_ms: Summary::of(wall).unwrap(),
            frames: single(frames),
            syncs: single(2.0),
            frames_each: vec![frames as u64],
            runs: Vec::new(),
            last_frames: Vec::new(),
            overhead: overhead::Overhead::default(),
        };
        let tool = batch(8.0, &[250.0, 280.0, 300.0]);
        assert_eq!(BATCH_TURN_FRAMES, 14.0);
        assert_eq!(batch_wall_budget(280.0), 2580.0);
        let ok = batch_verdicts(&batch(14.0, &[2400.0, 2450.0, 2900.0]), &tool);
        assert!(ok.iter().all(|v| v.ok), "{ok:?}");
        let slow = batch_verdicts(&batch(14.0, &[2600.0, 2650.0, 2500.0]), &tool);
        assert!(slow[0].ok && !slow[1].ok, "{slow:?}");
        let serial = batch_verdicts(&batch(14.0, &[8100.0, 8150.0, 8120.0]), &tool);
        assert!(serial[0].ok && !serial[1].ok, "{serial:?}");
        assert!(!batch_verdicts(&batch(15.0, &[2100.0]), &tool)[0].ok);
    }

    fn frame(first: u64, records: &[&str]) -> Frame {
        Frame {
            first,
            records: records.iter().map(|r| r.to_string()).collect(),
        }
    }

    #[test]
    fn a_memory_pass_between_a_turns_frames_is_not_the_turns() {
        let tail = vec![
            frame(1, &["ledger:turn.started", "node"]),
            frame(3, &["ledger:memory.labeled"]),
            frame(4, &["ledger:memory.gated", "ledger:memory.labeled"]),
            frame(6, &["node", "ledger:turn.finished"]),
        ];
        let (turn, passes) = split_background_frames(tail);
        assert_eq!(turn.len(), 2);
        assert_eq!(passes.len(), 2);
        assert!(turn.iter().all(|f| f.first == 1 || f.first == 6));
    }

    #[test]
    fn the_ladders_frames_after_a_turn_are_not_the_turns() {
        let tail = vec![
            frame(1, &["ledger:turn.started", "node"]),
            frame(3, &["node", "ledger:turn.ended"]),
            frame(4, &["meta:ladder.day"]),
            frame(5, &["meta:did.x", "meta:fold.y"]),
            frame(6, &["node", "meta:ladder.day"]),
        ];
        let (turn, passes) = split_background_frames(tail);
        assert_eq!((turn.len(), passes.len()), (3, 2));
        assert!(turn.iter().all(|f| [1, 3, 6].contains(&f.first)));
    }

    #[test]
    fn a_turn_frame_that_also_holds_a_memory_row_still_counts() {
        let tail = vec![
            frame(1, &["ledger:turn.started", "ledger:memory.labeled"]),
            frame(3, &["node"]),
        ];
        let (turn, passes) = split_background_frames(tail);
        assert_eq!((turn.len(), passes.len()), (2, 0));
    }

    #[test]
    fn cancel_attribution_keeps_empty_unknown_and_mixed_frames() {
        let tail = vec![
            frame(1, &[]),
            frame(2, &["unknown"]),
            frame(3, &["ledger:memory.labeled", "action"]),
            frame(4, &["meta:ladder.day", "execution"]),
            frame(5, &["ledger:content.unjudged", "session", "node"]),
            frame(6, &["ledger:content.unjudged", "unknown"]),
            frame(7, &["session"]),
            frame(8, &["ledger:memory.labeled"]),
            frame(9, &["meta:ladder.day"]),
            frame(
                10,
                &["ledger:content.unjudged", "meta:labels.trs_1", "session"],
            ),
        ];
        let (owned, background) = split_cancel_frames(tail);
        assert_eq!(
            owned.iter().map(|f| f.first).collect::<Vec<_>>(),
            (1..=7).collect::<Vec<_>>()
        );
        assert_eq!(
            background.iter().map(|f| f.first).collect::<Vec<_>>(),
            vec![8, 9, 10]
        );
    }

    #[test]
    fn a_run_of_frames_reads_as_one_count_or_a_range() {
        assert_eq!(frames_text(&[5, 5, 5]), "5");
        assert_eq!(frames_text(&[5, 6, 5]), "5..6");
        assert_eq!(frames_text(&[]), "0");
    }

    /// The turn and idle benches run the lifecycle bench's config with
    /// Discord and the judge off (theseus-0j2.3): a judgment's frame would
    /// land inside a measured turn. The lifecycle bench keeps both on.
    #[test]
    fn the_quiet_config_turns_discord_and_the_judge_off() {
        let d = tempfile::tempdir().unwrap();
        let (state, sock) = (d.path().join("state"), d.path().join("sock"));
        let model = "http://127.0.0.1:9";
        let quiet = quiet_config(model, &state, &sock, d.path()).unwrap();
        let (cfg, _warnings) = theseus_core::Config::parse(&quiet).unwrap();
        assert!(!cfg.discord.enabled && !cfg.judge.enabled && !cfg.web.enabled);
        let full = lifecycle::bench_config(model, &state, &sock, d.path()).unwrap();
        let (cfg, _warnings) = theseus_core::Config::parse(&full).unwrap();
        assert!(cfg.discord.enabled && cfg.judge.enabled);
    }

    #[test]
    fn a_single_reading_is_its_own_p50_and_p95() {
        let s = single(41.5);
        assert_eq!(
            (s.n, s.p50, s.p95, s.min, s.max),
            (1, 41.5, 41.5, 41.5, 41.5)
        );
    }

    #[test]
    fn sizes_are_judged_against_sixty_megabytes() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("theseusd"), vec![0u8; 21_700_000]).unwrap();
        std::fs::write(d.path().join("theseus"), vec![0u8; 61_000_000]).unwrap();
        std::fs::write(d.path().join("theseus-sim"), vec![0u8; 3_000_000]).unwrap();
        let r = run_size(d.path()).unwrap();
        assert_eq!(r.rows.len(), 3);
        assert_eq!(r.missing, ["theseus-tui"]);
        assert_eq!(r.verdicts.len(), 2, "the simulator has no budget");
        assert!(!r.ok(), "61 MB is over 60");
        let cols = r.columns();
        assert_eq!(
            cols.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(),
            ["size_theseusd", "size_theseus"]
        );
        assert_eq!(cols[0].1.p50, 21.7);
        assert!(run_size(&d.path().join("nowhere")).is_err());
    }

    #[test]
    fn every_column_a_bench_records_has_a_history_column() {
        let columns: Vec<&str> = crate::history::columns().collect();
        let report = IdleReport {
            theseusd: String::new(),
            store: String::new(),
            sessions: 0,
            window_s: 30.0,
            settled_s: 1.0,
            settled: true,
            settle_trace: Vec::new(),
            cpu_ms: 3.0,
            cpu_percent: 0.01,
            wakeups: 40,
            wakeups_per_s: 1.3,
            frames: 0,
            frame_shapes: Vec::new(),
            threads: 12,
            rss: Sample::default(),
            tender_kb: 0,
            active: 50,
            rss_active: Some(Sample::default()),
            tender_active_kb: 0,
            wall_ms: 0.0,
        };
        for (name, _) in report.columns().into_iter().chain(long::sample_columns()) {
            assert!(columns.contains(&name.as_str()), "{name} has no column");
        }
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("theseusd"), [0u8; 10]).unwrap();
        for (name, _) in run_size(d.path()).unwrap().columns() {
            assert!(columns.contains(&name.as_str()), "{name} has no column");
        }
        let kind = |name: &str| Kind {
            name: name.to_string(),
            wall_ms: single(1.0),
            daemon_ms: single(1.0),
            frames: single(4.0),
            frames_each: vec![4],
            syncs: single(2.0),
            runs: Vec::new(),
            last_frames: Vec::new(),
            overhead: overhead::Overhead::default(),
        };
        let turn = TurnReport {
            theseusd: String::new(),
            runs: 1,
            start_ms: 1.0,
            plain: kind("plain"),
            tool: kind("tool-call"),
            batch: kind("batch"),
            fsync_ms: single(7.0),
            fsync_probes_ms: [7.0, 8.0],
            rss_start: Sample::default(),
            rss_burst: Sample::default(),
            burst: Burst {
                turns: 0,
                sessions: 0,
                tool_turns: 0,
                wall_ms: 0.0,
                per_turn_ms: 0.0,
                frames: 0,
            },
            counted: Counted::default(),
            verdicts: turn_verdicts(&single(4.0), &single(8.0)),
            wall_ms: 0.0,
        };
        assert!(turn.ok());
        for (name, _) in turn.columns() {
            assert!(columns.contains(&name.as_str()), "{name} has no column");
        }
    }
}

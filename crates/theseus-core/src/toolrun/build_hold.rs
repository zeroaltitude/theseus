//! A build or test run waits while the machine is short of memory (issue 84,
//! line 2). On 2026-12-07 a turn's own build ran on a machine already out of
//! memory, and everything on it slowed, the turn's answers included. The self
//! pipeline's capacity guard (`rsi/capacity.rs`) already holds its builds on
//! memory pressure; this is the same reading for the builds and test runs an
//! ordinary turn starts through `proc.run`.
//!
//! - **What is held.** A command that is, by its argv, a cargo build, check,
//!   clippy, test, nextest, bench or doc run, or a repository's gate script
//!   ([`is_build`]); a shell's script counts when it names one. Nothing else
//!   waits, and nothing is held on a kernel without PSI.
//! - **The reading.** Memory pressure, `some avg10` of `/proc/pressure/memory`,
//!   at or over [`BUSY`], the capacity guard's own line. It is read every
//!   [`LOOK`] (PSI's averages move every two seconds), on the runtime's timer.
//! - **How long.** At most [`WAIT`]. A machine that is still short of memory
//!   then is the turn's to know about: the call is answered, not started, and
//!   says so; a build is never started onto a machine that stays out of
//!   memory.
//! - **What ends the wait early.** A message waiting for the turn (the steer,
//!   as a `job.wait` yields to it: the call is not started, and the model
//!   reads the message first) and a stop or a cancel that reached the call.
//! - **What it says.** A build that waited and then started carries one line at
//!   the head of its result, the job's notice (`Launched::note`): how long it
//!   waited and the pressure that held it. A build that did not wait says
//!   nothing.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::rsi::capacity::MEMORY_BUSY;

/// Memory pressure (`some avg10`, in %) at or over which a build waits: the
/// self pipeline's own line.
pub const BUSY: f64 = MEMORY_BUSY;
/// How often a held build looks again.
pub const LOOK: Duration = Duration::from_secs(2);
/// The longest a build waits for memory before the call is answered.
pub const WAIT: Duration = Duration::from_secs(300);

/// What a held call's wait came to.
#[derive(Debug, PartialEq)]
pub(super) enum Held {
    /// Start it; the line says how long it waited, when it did.
    Go(Option<String>),
    /// A message waits for the turn: the call is not started.
    Message(String),
    /// Still short of memory after [`WAIT`]: the call is not started.
    Short(String),
    /// A stop or a cancel reached the call.
    Stopped,
}

/// The reading and its bounds. The daemon reads the host; a test sets them.
pub struct BuildHold {
    state: Mutex<State>,
}

struct State {
    /// A reading standing in for the host's (tests).
    forced: Option<f64>,
    look: Duration,
    wait: Duration,
}

impl Default for BuildHold {
    fn default() -> Self {
        Self {
            state: Mutex::new(State {
                forced: None,
                look: LOOK,
                wait: WAIT,
            }),
        }
    }
}

impl BuildHold {
    /// Memory pressure now, in %; none without PSI.
    fn reading(&self) -> Option<f64> {
        let forced = self.state.lock().unwrap().forced;
        forced.or_else(|| theseus_store::pressure::some_avg10_of("memory"))
    }

    fn bounds(&self) -> (Duration, Duration) {
        let s = self.state.lock().unwrap();
        (s.look, s.wait)
    }

    /// A test's reading and bounds; `None` reads the host again.
    #[cfg(test)]
    pub fn set(&self, forced: Option<f64>, look: Duration, wait: Duration) {
        *self.state.lock().unwrap() = State { forced, look, wait };
    }

    /// A test's reading alone.
    #[cfg(test)]
    pub fn force(&self, forced: Option<f64>) {
        self.state.lock().unwrap().forced = forced;
    }

    /// Wait, while `argv` is a build and memory is short, until it is not, a
    /// message waits (`message`), the call is stopped (`stopped`), or
    /// [`WAIT`] ends. Anything that is no build is `Go(None)` at once.
    pub(super) async fn hold(
        &self,
        argv: &[String],
        message: impl Fn() -> bool,
        stopped: impl Fn() -> bool,
    ) -> Held {
        if !is_build(argv) {
            return Held::Go(None);
        }
        let (look, wait) = self.bounds();
        let t0 = Instant::now();
        let mut first = None;
        loop {
            let Some(p) = self.reading().filter(|p| *p >= BUSY) else {
                return Held::Go(first.map(|p| line(t0.elapsed(), p)));
            };
            first.get_or_insert(p);
            if stopped() {
                return Held::Stopped;
            }
            if message() {
                return Held::Message(format!(
                    "Not started: a message arrived while this build waited for memory \
                     (pressure {p:.1}%, at or over {BUSY}%). Nothing ran; read the message, and \
                     start the build again when it should go on."
                ));
            }
            if t0.elapsed() >= wait {
                return Held::Short(format!(
                    "Not started: the machine is still short of memory after {} s \
                     (pressure {p:.1}%, at or over {BUSY}%, the self pipeline's own line). \
                     Nothing ran; free memory, or ask where this build should run.",
                    wait.as_secs()
                ));
            }
            tokio::time::sleep(look.min(wait.saturating_sub(t0.elapsed()))).await;
        }
    }
}

/// The job's notice for a build that waited.
fn line(waited: Duration, pressure: f64) -> String {
    format!(
        "[This build waited {} s for memory before it started: pressure was {pressure:.1}% \
         (some avg10), at or over {BUSY}%.]",
        waited.as_secs().max(1)
    )
}

/// Whether `argv` is a build or a test run: a cargo build, check, clippy, test,
/// nextest, bench or doc (a `+toolchain` word may sit before the subcommand),
/// or a gate script; or a shell whose script names one.
pub fn is_build(argv: &[String]) -> bool {
    let Some(prog) = argv.first().map(|a| base(a)) else {
        return false;
    };
    match prog {
        "cargo" => argv
            .iter()
            .skip(1)
            .find(|a| !a.starts_with('+'))
            .is_some_and(|sub| CARGO.contains(&sub.as_str())),
        "gate.sh" | "precheck.sh" => true,
        "sh" | "bash" | "zsh" | "dash" => argv
            .iter()
            .skip(1)
            .any(|script| script.contains(' ') && script_builds(script)),
        _ => false,
    }
}

/// The cargo subcommands that compile or run a test binary.
const CARGO: [&str; 14] = [
    "build", "b", "check", "c", "clippy", "test", "t", "nextest", "bench", "doc", "rustc",
    "llvm-cov", "install", "run",
];

fn base(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// A shell script that runs one of them: a word `cargo` (or a gate script)
/// followed, past any `+toolchain`, by a subcommand in [`CARGO`].
fn script_builds(script: &str) -> bool {
    let words: Vec<&str> = script
        .split(|c: char| c.is_whitespace() || matches!(c, ';' | '&' | '|' | '(' | ')' | '"' | '\''))
        .filter(|w| !w.is_empty())
        .collect();
    words.iter().enumerate().any(|(i, w)| match base(w) {
        "cargo" => words[i + 1..]
            .iter()
            .find(|a| !a.starts_with('+'))
            .is_some_and(|sub| CARGO.contains(sub)),
        "gate.sh" | "precheck.sh" => true,
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn builds_and_test_runs_are_told_from_the_rest() {
        for yes in [
            v(&["cargo", "build"]),
            v(&["/usr/bin/cargo", "test", "-p", "x"]),
            v(&["cargo", "+nightly", "clippy", "--workspace"]),
            v(&["cargo", "nextest", "run"]),
            v(&["scripts/gate.sh"]),
            v(&["bash", "-lc", "cd work && cargo test --lib 2>&1 | tail"]),
            v(&["sh", "-c", "echo hi; cargo check"]),
        ] {
            assert!(is_build(&yes), "{yes:?}");
        }
        for no in [
            v(&[]),
            v(&["ls", "-la"]),
            v(&["cargo", "--version"]),
            v(&["cargo", "fmt"]),
            v(&["cargo", "metadata"]),
            v(&["git", "log"]),
            v(&["echo", "cargo", "build"]),
            v(&["bash", "-lc", "echo cargo is not run here"]),
            v(&["bash", "script.sh"]),
        ] {
            assert!(!is_build(&no), "{no:?}");
        }
    }

    #[tokio::test]
    async fn a_build_waits_while_memory_is_short_and_says_so() {
        let h = BuildHold::default();
        h.set(
            Some(40.0),
            Duration::from_millis(10),
            Duration::from_secs(5),
        );
        let argv = v(&["cargo", "build"]);
        let freed = AtomicBool::new(false);
        let go = async { h.hold(&argv, || false, || false).await };
        let release = async {
            tokio::time::sleep(Duration::from_millis(120)).await;
            h.force(Some(1.0));
            freed.store(true, Ordering::SeqCst);
        };
        let (held, ()) = tokio::join!(go, release);
        let Held::Go(Some(note)) = held else {
            panic!("{held:?}");
        };
        assert!(freed.load(Ordering::SeqCst));
        assert!(note.contains("waited") && note.contains("40.0%"), "{note}");
    }

    #[tokio::test]
    async fn no_build_and_no_pressure_wait_for_nothing() {
        let h = BuildHold::default();
        h.set(
            Some(90.0),
            Duration::from_millis(10),
            Duration::from_secs(5),
        );
        assert_eq!(
            h.hold(&v(&["ls"]), || false, || false).await,
            Held::Go(None)
        );
        h.force(Some(2.0));
        assert_eq!(
            h.hold(&v(&["cargo", "test"]), || false, || false).await,
            Held::Go(None),
            "under the line it starts, saying nothing"
        );
    }

    #[tokio::test]
    async fn a_build_is_refused_at_the_bound_and_yields_to_a_message_or_a_stop() {
        let h = BuildHold::default();
        h.set(
            Some(55.0),
            Duration::from_millis(10),
            Duration::from_millis(80),
        );
        let argv = v(&["cargo", "test"]);
        assert!(matches!(
            h.hold(&argv, || false, || false).await,
            Held::Short(w) if w.contains("still short of memory")
        ));
        assert!(matches!(
            h.hold(&argv, || true, || false).await,
            Held::Message(w) if w.contains("a message arrived")
        ));
        assert_eq!(h.hold(&argv, || true, || true).await, Held::Stopped);
    }
}

//! A build or test run waits while the machine is short of memory (issue 84,
//! line 2). On 2026-12-07 a turn's own build ran on a machine already out of
//! memory, and everything on it slowed, the turn's answers included. The self
//! pipeline's capacity guard (`rsi/capacity.rs`) already holds its builds on
//! memory pressure; this is the same reading for the builds and test runs an
//! ordinary turn starts through `proc.run`.
//!
//! - **What is held.** A command that is, by its argv, a cargo build, check,
//!   clippy, test, nextest, bench or doc run, or one of a repository's scripts that build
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
//! - **`background: true` waits too.** The one exception to its answering at
//!   once: a build is never started onto a machine out of memory, and no job
//!   exists yet to hand a handle for, so the call waits (the same bounds, the
//!   same early exits) and then answers with the handle. It is written here,
//!   not in the tool's description: that text rides in every request.
//! - **And its turn** (issue 171): what the self loop runs waits for its turn first, before it is held here for memory
//!   (`crate::rsi::turns`, which keeps the book of every build this tool starts).
//! - **What it says.** A build that waited and then started carries one line at
//!   the head of its result, the job's notice (`Launched::note`): how long it
//!   waited and the pressure that held it. A build that did not wait says
//!   nothing.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::Value;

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
            let held = self.reading().filter(|p| *p >= BUSY);
            let seen = held.or(first);
            // A call that has waited yields to a stop or a message before it
            // goes on, even when the pressure cleared in the same breath: the
            // message is read first, as the wait promised.
            if first.is_some() || held.is_some() {
                if stopped() {
                    return Held::Stopped;
                }
                if message() {
                    let p = seen.unwrap_or(BUSY);
                    return Held::Message(format!(
                        "Not started: a message arrived while this build waited for memory \
                         (pressure {p:.1}%, at or over {BUSY}%). Read the message, and start \
                         the build again when it should go on."
                    ));
                }
            }
            let Some(p) = held else {
                return Held::Go(first.map(|p| line(t0.elapsed(), p)));
            };
            first.get_or_insert(p);
            if t0.elapsed() >= wait {
                return Held::Short(format!(
                    "Not started: the machine is still short of memory after {} s \
                     (pressure {p:.1}%, at or over {BUSY}%, the self pipeline's own line). \
                     Free memory, or ask where this build should run.",
                    wait.as_secs()
                ));
            }
            tokio::time::sleep(look.min(wait.saturating_sub(t0.elapsed()))).await;
        }
    }

    /// Seconds the call's deadline grows by for the waits its builds may
    /// make (the hold runs after the call is dispatched, and its deadline
    /// counts from there): [`WAIT`] for each build in `input`.
    pub(super) fn grace_secs(&self, input: &Value) -> u64 {
        let wait = self.bounds().1.as_secs();
        wait * builds_in(input) as u64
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

/// How many of a `proc.run` input's jobs are builds: its `argv`, its `command`
/// line (run as `bash -c`), or each of its `steps`.
pub(super) fn builds_in(input: &Value) -> usize {
    let one = |v: &Value| -> bool {
        if let Some(line) = v.get("command").and_then(Value::as_str) {
            return script_runs(line).held();
        }
        let argv: Vec<String> = v
            .get("argv")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        is_build(&argv)
    };
    match input.get("steps").and_then(Value::as_array) {
        Some(steps) => steps.iter().filter(|s| one(s)).count(),
        None => usize::from(one(input)),
    }
}

/// Whether `argv` is a build or a test run: a cargo build, check, clippy, test,
/// nextest, bench or doc (a `+toolchain` word may sit before the subcommand),
/// or a gate script; or a shell that runs one: as its script file, or as a
/// command of its `-c` script (a word that is only an argument of another
/// command, quoted or not, is no build).
pub fn is_build(argv: &[String]) -> bool {
    runs(argv).held()
}

/// What a command runs, of what compiles or tests: `is_build`'s one reading, kept apart for a surface that names the
/// two (`changes`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Runs {
    pub build: bool,
    pub test: bool,
    /// The tests are every crate's: the gate, or a run that says so.
    pub whole: bool,
    /// The cockpit's build and its tests, which the hold does not count.
    pub web_build: bool,
    pub web_test: bool,
}

impl Runs {
    fn held(self) -> bool {
        self.build || self.test
    }

    fn and(self, o: Self) -> Self {
        Self {
            build: self.build || o.build,
            test: self.test || o.test,
            whole: self.whole || o.whole,
            web_build: self.web_build || o.web_build,
            web_test: self.web_test || o.web_test,
        }
    }

    fn one(test: bool) -> Self {
        Self {
            build: !test,
            test,
            ..Self::default()
        }
    }
}

/// What `argv` runs: [`Runs`].
pub fn runs(argv: &[String]) -> Runs {
    let words: Vec<&str> = argv.iter().map(String::as_str).collect();
    command_runs(&words)
}

/// Of [`CARGO`], those that run tests; and of [`SCRIPTS`].
const CARGO_TESTS: [&str; 5] = ["test", "t", "nextest", "bench", "llvm-cov"];
const SCRIPT_TESTS: [&str; 6] = [
    "gate.sh",
    "precheck.sh",
    "routine-test.sh",
    "flake-hunt.sh",
    "repro.sh",
    "smoke.sh",
];

/// The cargo subcommands that compile or run a test binary.
const CARGO: [&str; 14] = [
    "build", "b", "check", "c", "clippy", "test", "t", "nextest", "bench", "doc", "rustc",
    "llvm-cov", "install", "run",
];

/// The scripts that compile: this repository's own (a test holds the list to what `scripts/` has), and a precheck's.
const SCRIPTS: [&str; 10] = [
    "clock-ahead.sh",
    "gate.sh",
    "precheck.sh",
    "routine-test.sh",
    "build.sh",
    "features.sh",
    "flake-hunt.sh",
    "repro.sh",
    "setup.sh",
    "smoke.sh",
];

fn base(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Words before a command word that do not change what the command is.
const KEYWORDS: [&str; 8] = ["then", "do", "else", "!", "if", "elif", "while", "until"];

/// Programs that run the command that follows them, with the options of theirs
/// that take the next word as an operand (so `nice -n 10 cargo build` reads
/// `10` as the niceness, not as the program).
const WRAPPERS: [(&str, &[&str]); 8] = [
    (
        "env",
        &[
            "-u",
            "--unset",
            "-C",
            "--chdir",
            "-S",
            "--split-string",
            "-a",
        ],
    ),
    ("exec", &["-a"]),
    ("time", &["-f", "--format", "-o", "--output"]),
    ("nice", &["-n", "--adjustment"]),
    ("ionice", &["-c", "-n", "-p"]),
    ("timeout", &["-s", "--signal", "-k", "--kill-after"]),
    ("nohup", &[]),
    ("setsid", &[]),
];

/// A variable assignment word: `NAME=value`, the name a shell identifier (the
/// value may hold anything, a path included).
fn is_assignment(w: &str) -> bool {
    let Some((name, _)) = w.split_once('=') else {
        return false;
    };
    let mut c = name.chars();
    c.next()
        .is_some_and(|f| f.is_ascii_alphabetic() || f == '_')
        && c.all(|x| x.is_ascii_alphanumeric() || x == '_')
}

/// Whether the command `words` (its first word the program) is a build.
fn command_runs(words: &[&str]) -> Runs {
    // Variable assignments, keywords and wrappers (with their options) before
    // the program.
    let mut at = 0;
    while let Some(&w) = words.get(at) {
        at += 1;
        if is_assignment(w) || KEYWORDS.contains(&w) {
            continue;
        }
        let name = base(w);
        if name == "command" {
            // `command -v cargo` looks cargo up and runs nothing.
            if words[at..]
                .iter()
                .take_while(|a| a.starts_with('-'))
                .any(|a| a.contains('v') || a.contains('V'))
            {
                return Runs::default();
            }
            while words.get(at).is_some_and(|a| a.starts_with('-')) {
                at += 1;
            }
            continue;
        }
        let Some((_, takes)) = WRAPPERS.iter().find(|(n, _)| *n == name) else {
            at -= 1;
            break;
        };
        while let Some(&o) = words.get(at) {
            if !o.starts_with('-') || o == "-" {
                // `timeout` takes its duration before the command; `env`
                // takes its assignments, which the loop above skips.
                if name == "timeout" && !is_assignment(o) {
                    at += 1;
                }
                break;
            }
            at += 1;
            if takes.contains(&o) {
                at += 1; // its operand
            }
        }
    }
    let words = &words[at.min(words.len())..];
    let Some(prog) = words.first().map(|a| base(a)) else {
        return Runs::default();
    };
    match prog {
        "cargo" => {
            // Its own options stand before the subcommand, some with a word of theirs.
            let mut rest = words.iter().skip(1);
            while let Some(a) = rest.next() {
                match *a {
                    "--color" | "--config" | "-C" | "-Z" => drop(rest.next()),
                    a if a.starts_with(['+', '-']) => {}
                    sub if CARGO.contains(&sub) => {
                        let test = CARGO_TESTS.contains(&sub);
                        let all = |w: &&str| matches!(*w, "--workspace" | "--all");
                        return Runs {
                            whole: test && words.iter().any(all),
                            ..Runs::one(test)
                        };
                    }
                    _ => return Runs::default(),
                }
            }
            Runs::default()
        }
        p if SCRIPTS.contains(&p) => script_named(p),
        "sh" | "bash" | "zsh" | "dash" => shell_runs(&words[1..]),
        "npm" | "npx" | "pnpm" | "yarn" => {
            let says = |w: &str| words[1..].contains(&w);
            Runs {
                web_build: says("build"),
                web_test: ["test", "vitest", "playwright"].iter().any(|w| says(w)),
                ..Runs::default()
            }
        }
        _ => Runs::default(),
    }
}

/// What one of [`SCRIPTS`] runs.
fn script_named(name: &str) -> Runs {
    Runs {
        whole: name == "gate.sh",
        ..Runs::one(SCRIPT_TESTS.contains(&name))
    }
}

/// A shell's arguments: its `-c` script, or the script file it is given.
fn shell_runs(args: &[&str]) -> Runs {
    let mut i = 0;
    while let Some(a) = args.get(i) {
        let flags = a
            .strip_prefix('-')
            .filter(|f| !f.is_empty() && !f.starts_with('-'));
        match flags {
            Some(f) if f.contains('c') => {
                return args
                    .get(i + 1)
                    .map(|script| script_runs(script))
                    .unwrap_or_default();
            }
            Some(_) => i += 1,
            None if a.starts_with("--") => i += 1,
            // A script file: only these are known to build.
            None if SCRIPTS.contains(&base(a)) => return script_named(base(a)),
            None => return Runs::default(),
        }
    }
    Runs::default()
}

/// A shell script, one of whose commands is a build. Commands are cut at
/// unquoted `;`, `&`, `|`, parentheses, braces, backticks and newlines; a
/// quoted word, or a word after the command's own, is an argument. A comment
/// (`#` at the start of a word) and a here-document's body are text, not
/// commands.
fn script_runs(script: &str) -> Runs {
    let chars: Vec<char> = script.chars().collect();
    let mut commands: Vec<Vec<String>> = vec![Vec::new()];
    let (mut word, mut open, mut quote) = (String::new(), false, None::<char>);
    // Here-documents whose body starts at the next newline: (delimiter, `<<-`).
    let mut docs: Vec<(String, bool)> = Vec::new();
    let end = |word: &mut String, open: &mut bool, commands: &mut Vec<Vec<String>>| {
        if std::mem::take(open) {
            commands.last_mut().unwrap().push(std::mem::take(word));
        }
    };
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        i += 1;
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') => {
                if let Some(&n) = chars.get(i) {
                    word.push(n);
                    i += 1;
                }
            }
            (Some(_), c) => word.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                open = true;
            }
            (None, '\\') => {
                open = true;
                if let Some(&n) = chars.get(i) {
                    word.push(n);
                    i += 1;
                }
            }
            (None, '#') if !open => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
            (None, '<') if chars.get(i) == Some(&'<') && chars.get(i + 1) != Some(&'<') => {
                end(&mut word, &mut open, &mut commands);
                // `<<DELIM`, `<<-DELIM`, `<<'DELIM'`: read the delimiter word.
                i += 1;
                let dash = chars.get(i) == Some(&'-');
                if dash {
                    i += 1;
                }
                while chars.get(i).is_some_and(|c| *c == ' ' || *c == '\t') {
                    i += 1;
                }
                let mut delim = String::new();
                let mut q = None::<char>;
                while let Some(&d) = chars.get(i) {
                    match (q, d) {
                        (Some(x), d) if d == x => q = None,
                        (Some(_), d) => delim.push(d),
                        (None, '\'' | '"') => q = Some(d),
                        (None, d) if d.is_whitespace() || ";&|()<>".contains(d) => break,
                        (None, d) => delim.push(d),
                    }
                    i += 1;
                }
                docs.push((delim, dash));
            }
            (None, c) if c.is_whitespace() && c != '\n' => end(&mut word, &mut open, &mut commands),
            (None, ';' | '&' | '|' | '(' | ')' | '{' | '}' | '`' | '\n') => {
                end(&mut word, &mut open, &mut commands);
                commands.push(Vec::new());
                if c == '\n' {
                    // The bodies of the here-documents opened on this line.
                    for (delim, dash) in docs.drain(..) {
                        while i < chars.len() {
                            let at = chars[i..]
                                .iter()
                                .position(|x| *x == '\n')
                                .map_or(chars.len(), |p| i + p);
                            let line: String = chars[i..at].iter().collect();
                            i = (at + 1).min(chars.len());
                            let line = if dash {
                                line.trim_start_matches('\t')
                            } else {
                                line.as_str()
                            };
                            if line == delim {
                                break;
                            }
                        }
                    }
                }
            }
            (None, c) => {
                open = true;
                word.push(c);
            }
        }
    }
    end(&mut word, &mut open, &mut commands);
    commands.iter().fold(Runs::default(), |all, words| {
        let w: Vec<&str> = words.iter().map(String::as_str).collect();
        all.and(command_runs(&w))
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
            v(&["cargo", "-q", "test"]),
            v(&["cargo", "--offline", "test", "-p", "x"]),
            v(&["cargo", "+nightly", "--color", "never", "--locked", "build"]),
            v(&["sh", "-c", "if cargo test; then echo green; fi"]),
            v(&["sh", "-c", "until cargo --offline check; do sleep 1; done"]),
            v(&["scripts/gate.sh"]),
            v(&["scripts/routine-test.sh", "-p", "x"]),
            v(&["bash", "-lc", "cd work && cargo test --lib 2>&1 | tail"]),
            v(&["sh", "-c", "echo hi; cargo check"]),
            v(&["bash", "scripts/gate.sh"]),
            v(&["bash", "-lc", "scripts/gate.sh"]),
            v(&["bash", "-c", "cd w && ./scripts/precheck.sh --fast"]),
            v(&["sh", "-c", "FOO=1 cargo +nightly test 2>&1 | tail -5"]),
            v(&["bash", "-c", "if true; then cargo build; fi"]),
            v(&["bash", "-c", "cargo() { echo stub; }; cargo build"]),
            v(&["sh", "-c", "bash -c 'cargo test'"]),
            v(&["sh", "-c", "CARGO_TARGET_DIR=/tmp/build cargo test"]),
            v(&["nice", "-n", "10", "cargo", "build"]),
            v(&["sh", "-c", "nice -n 10 cargo build"]),
            v(&["sh", "-c", "env -u FOO BAR=1 cargo check"]),
            v(&["sh", "-c", "timeout -s KILL 600 cargo test"]),
            v(&["sh", "-c", "time -p cargo test"]),
            v(&["sh", "-c", "cat <<'EOF' > /tmp/x\nnotes\nEOF\ncargo build"]),
            v(&["sh", "-c", "# a comment\ncargo build"]),
        ] {
            assert!(is_build(&yes), "{yes:?}");
        }
        for no in [
            v(&[]),
            v(&["ls", "-la"]),
            v(&["cargo", "--version"]),
            v(&["cargo", "fmt"]),
            v(&["cargo", "-C", "test", "fmt"]),
            v(&["cargo", "metadata"]),
            v(&["git", "log"]),
            v(&["echo", "cargo", "build"]),
            v(&["bash", "-lc", "echo cargo is not run here"]),
            v(&["bash", "script.sh"]),
            v(&["sh", "-c", "cat scripts/gate.sh"]),
            v(&["sh", "-c", "echo cargo build"]),
            v(&[
                "bash",
                "-c",
                "grep 'cargo test' README; echo \"cargo build\"",
            ]),
            v(&["bash", "-c", "ls scripts/precheck.sh"]),
            v(&["bash", "-c", "cargo --version && cargo fmt"]),
            v(&["sh", "-c", "cat <<'EOF'\ncargo build\nEOF"]),
            v(&["sh", "-c", "cat <<-EOF\n\tcargo test\n\tEOF\nls"]),
            v(&["sh", "-c", "ls # cargo build"]),
            v(&["sh", "-c", "command -v cargo build"]),
            v(&["sh", "-c", "FOO=cargo ls"]),
            v(&["nice", "-n", "10", "ls"]),
        ] {
            assert!(!is_build(&no), "{no:?}");
        }
    }

    /// Every script of this repository that runs a cargo build by its own text is known as one.
    #[test]
    fn the_repositorys_own_scripts_that_build_are_known() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts");
        let mut unknown = Vec::new();
        for e in std::fs::read_dir(dir).unwrap() {
            let (name, path) = e.map(|e| (e.file_name(), e.path())).unwrap();
            let name = name.to_string_lossy().into_owned();
            if name.ends_with(".sh")
                && script_runs(&std::fs::read_to_string(path).unwrap()).held()
                && !SCRIPTS.contains(&name.as_str())
            {
                unknown.push(name);
            }
        }
        assert!(unknown.is_empty(), "add them to SCRIPTS: {unknown:?}");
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

    #[tokio::test]
    async fn a_message_that_comes_as_the_pressure_clears_is_read_before_the_build_starts() {
        let h = BuildHold::default();
        h.set(
            Some(60.0),
            Duration::from_millis(10),
            Duration::from_secs(5),
        );
        let argv = v(&["cargo", "build"]);
        let message = AtomicBool::new(false);
        let go = async {
            h.hold(&argv, || message.load(Ordering::SeqCst), || false)
                .await
        };
        let both = async {
            tokio::time::sleep(Duration::from_millis(60)).await;
            // The message and the freed memory in the same breath.
            message.store(true, Ordering::SeqCst);
            h.force(Some(1.0));
        };
        let (held, ()) = tokio::join!(go, both);
        assert!(
            matches!(held, Held::Message(ref w) if w.contains("60.0%")),
            "{held:?}"
        );
    }

    #[test]
    fn the_deadline_grows_by_a_wait_for_each_build() {
        let h = BuildHold::default();
        let w = WAIT.as_secs();
        assert_eq!(h.grace_secs(&serde_json::json!({"argv": ["ls"]})), 0);
        assert_eq!(
            h.grace_secs(&serde_json::json!({"argv": ["cargo", "test"]})),
            w
        );
        assert_eq!(
            h.grace_secs(&serde_json::json!({"command": "cargo build"})),
            w
        );
        assert_eq!(
            h.grace_secs(&serde_json::json!({"steps": [
                {"argv": ["cargo", "check"]}, {"argv": ["ls"]}, {"command": "bash scripts/gate.sh"}
            ]})),
            2 * w
        );
    }
}

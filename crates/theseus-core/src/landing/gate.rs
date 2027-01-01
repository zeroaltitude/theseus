//! Main's gate on the landing's merge, and the line count that it asks for.
//!
//! What runs is **main's own copy** of a script, written out of the tree, so the branch's `gate.sh` judges nothing. It runs on the
//! machine as the daemon's user, with nothing of the daemon's own in its environment, at the background priority. A suite that is red
//! only in tests that all pass when they are run once more, one at a time, is green, and says which they were.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use theseus_kernel::{machine_run, own_runs};

use super::{git, Place};
use crate::owner_proof::door::PRESSED_ENV;
use crate::owner_proof::press::Pressed;

/// How long a run may print nothing before it is stopped: a cold build of everything beside busy neighbours took 22 minutes.
pub const SILENCE: Duration = Duration::from_secs(2 * 3600);
/// The most failed tests that are run again: more is no flake.
const AGAIN: usize = 10;
/// How the gate says that it ended because its tree changed under it: no word on the code.
const ABORTED: i32 = 75;
/// What the checks after the suite read. A suite that fails ends the gate before them, so a merge that changes one of these is
/// gated whole once more.
const AFTER_THE_SUITE: [&str; 3] = ["Cargo.lock", "deny.toml", "scripts/gate.sh"];

/// What a gate came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Judged {
    Green(Green),
    /// Why not, for whoever has to mend it.
    Red(String),
    /// The daemon's own stop ended it: nothing was judged, and the next start begins again.
    Stopped,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Green {
    pub secs: u64,
    /// Which of main's gates it was: its blob.
    pub gate: String,
    /// The tests that passed only when they ran alone.
    pub again: Vec<String>,
}

/// One command in the landing's tree.
struct Run<'a> {
    argv: Vec<String>,
    env: Vec<(String, String)>,
    log: &'a Path,
}

/// `r` to its end, on this thread. Its exit status.
fn run(p: &Place, r: Run<'_>) -> Result<Option<i32>> {
    let mut env = crate::sandbox::build_env(&crate::config::expand("~"), &p.target());
    env.extend(r.env);
    let argv = [&["nice".into(), "-n".into(), "19".into()], &r.argv[..]].concat();
    let log = std::fs::File::create(r.log).context("the run's log")?;
    let ms = SILENCE.as_millis() as u64;
    let ran = machine_run::run_logged(&argv, &p.tree(), env, log, ms);
    match (ran.failed, ran.timed_out) {
        (Some(why), _) => bail!("{why}"),
        (_, true) => bail!("it was stopped: it printed nothing for two hours, or did not end"),
        _ => Ok(ran.code),
    }
}

fn words(line: &str) -> Vec<String> {
    line.split(' ').map(str::to_string).collect()
}

/// `path` as `main` has it, in a file of its own, and its blob.
fn mains(p: &Place, main: &str, path: &str) -> Result<(PathBuf, String)> {
    use std::os::unix::fs::PermissionsExt as _;
    let blob = p.git_ok(
        &p.repo,
        &["rev-parse", "--verify", &format!("{main}:{path}")],
    );
    let blob = blob.with_context(|| format!("main has no {path}"))?;
    let text = p.git(&p.repo, &["cat-file", "blob", &blob])?.stdout;
    std::fs::create_dir_all(p.gates())?;
    let name = path.rsplit('/').next().unwrap_or(path);
    let (at, new) = (
        p.gates().join(format!("{blob}-{name}")),
        p.gates().join("script.new"),
    );
    // Written anew each time, since what runs in the tree could reach it. The gate starts itself again, so it must be a program.
    let _ = std::fs::remove_file(&new);
    std::fs::write(&new, text)?;
    std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o700))?;
    std::fs::rename(&new, &at)?;
    Ok((at, blob))
}

/// Count the lines of the merge in the tree into its STATS.md, with main's counter: main's gate refuses a wrong count.
pub fn count(p: &Place, main: &str) -> Result<()> {
    let (script, _) = mains(p, main, "scripts/stats.py")?;
    let (root, script) = (p.tree(), script.to_string_lossy().into_owned());
    let argv = [
        "python3",
        &script,
        "--count-head",
        "--root",
        &root.to_string_lossy(),
    ]
    .map(str::to_string);
    let log = p.gates().join("landing-count.log");
    let r = Run {
        argv: argv.to_vec(),
        env: vec![],
        log: &log,
    };
    match run(p, r)? {
        Some(0) => Ok(()),
        code => bail!(
            "the lines could not be counted (exit {code:?}): {}",
            tail(&log, 5)
        ),
    }
}

/// Main's gate over the merge in the tree, made on `main`; `pressed` is what stands for the owner's word on what is guarded in it.
pub fn judge(p: &Place, main: &str, pressed: Option<&Pressed>, log: &Path) -> Result<Judged> {
    let (script, gate) = mains(p, main, "scripts/gate.sh")?;
    let t0 = Instant::now();
    // The gate builds offline. What the merge's lock file names beside main's, and this machine may lack, is fetched before.
    if changes(p, main, &["Cargo.lock"])? {
        let fetched = log.with_extension("fetch.log");
        let r = Run {
            argv: words("cargo fetch --locked"),
            env: vec![("CARGO_NET_OFFLINE".into(), "false".into())],
            log: &fetched,
        };
        if run(p, r)? != Some(0) {
            let why = tail(&fetched, 5);
            return Ok(Judged::Red(format!(
                "its packages could not be fetched: {why}"
            )));
        }
    }
    let whole = || {
        let mut env = vec![(
            "THESEUS_GATE_ROOT".to_string(),
            p.tree().to_string_lossy().into_owned(),
        )];
        env.extend(pressed.map(|his| (PRESSED_ENV.to_string(), his.commit().to_string())));
        let argv = vec!["bash".into(), script.to_string_lossy().into_owned()];
        run(p, Run { argv, env, log })
    };
    let (mut code, mut again) = (whole()?, vec![]);
    if let Some(failed) = (code != Some(0)).then(|| failed(log)).flatten() {
        if alone(p, &failed, &log.with_extension("again.log"))? {
            again = failed;
            code = match changes(p, main, &AFTER_THE_SUITE)? {
                true => whole()?,
                false => Some(0),
            };
        }
    }
    if own_runs::stopping() {
        return Ok(Judged::Stopped);
    }
    let secs = t0.elapsed().as_secs();
    Ok(match code {
        Some(0) => Judged::Green(Green { secs, gate, again }),
        Some(ABORTED) => Judged::Red("the gate ended because its tree changed while it ran".into()),
        _ => Judged::Red(format!(
            "main's gate is red on it (the log: {}): {}",
            log.display(),
            why(log)
        )),
    })
}

/// Whether the merge in the tree changes one of `files`.
fn changes(p: &Place, main: &str, files: &[&str]) -> Result<bool> {
    let args = [&["diff", "--name-only", main, "HEAD", "--"], files].concat();
    Ok(!p.git_ok(&p.tree(), &args)?.is_empty())
}

/// Run `tests` alone, one at a time: whether each of them ran, and passed.
fn alone(p: &Place, tests: &[String], log: &Path) -> Result<bool> {
    let each = tests.iter().filter_map(|t| t.split_once(' '));
    let filter: Vec<String> = each
        .map(|(b, t)| format!("(binary_id(={b}) & test(={t}))"))
        .collect();
    let mut argv = words("cargo nextest run --workspace --no-fail-fast --test-threads 1 -E");
    argv.push(filter.join(" | "));
    // As the gate built them, or every crate is built once more.
    let env = vec![("CARGO_INCREMENTAL".into(), "0".into())];
    let code = run(p, Run { argv, env, log })?;
    let text = std::fs::read_to_string(log).unwrap_or_default();
    let all = format!(
        "{} test{} run: {} passed",
        tests.len(),
        if tests.len() == 1 { "" } else { "s" },
        tests.len()
    );
    Ok(code == Some(0) && text.lines().any(|l| l.contains(&all)))
}

/// The tests a red gate failed in, each `<binary> <test>`: none when it failed in anything but the suite, in too many, or when the log
/// does not name as many as it counts. The log is the branch's own output: a line a test forged makes the count wrong.
fn failed(log: &Path) -> Option<Vec<String>> {
    let text = std::fs::read_to_string(log).ok()?;
    let phase = text
        .lines()
        .rev()
        .find_map(|l| l.strip_prefix("gate: FAILED in "))?;
    if !matches!(phase.trim(), "suite" | "suite filtered") {
        return None;
    }
    let from = text.rfind(" tests across ")?;
    let mut all: Vec<String> = vec![];
    let mut counted = 0;
    for line in text[from..].lines().map(str::trim_start) {
        let word = line.split_whitespace().next().unwrap_or_default();
        if line.starts_with("Summary [") {
            counted += count_of(line, " failed") + count_of(line, " timed out");
        } else if matches!(word, "FAIL" | "TIMEOUT" | "LEAK-FAIL") || word.starts_with("SIG") {
            let at = line.split_once(']')?.1.trim();
            // `( 683/16059) theseus-core tests::one`, or without the count.
            let at = at
                .strip_prefix('(')
                .map_or(at, |r| r.split_once(')').map_or(at, |(_, r)| r))
                .trim();
            let (binary, test) = at.split_once(' ')?;
            let plain = |s: &str| {
                s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "_:-./".contains(c))
            };
            let name = format!("{binary} {}", test.trim());
            if !plain(binary) || !plain(test.trim()) {
                return None;
            }
            if !all.contains(&name) {
                all.push(name);
            }
        }
    }
    (!all.is_empty() && all.len() <= AGAIN && all.len() == counted).then_some(all)
}

/// The number before `what` in nextest's summary line.
fn count_of(line: &str, what: &str) -> usize {
    let before = line.split_once(what).map_or("", |(b, _)| b);
    before
        .rsplit(' ')
        .next()
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

/// What of a red gate's log says why: the tests that failed, or else its last lines.
fn why(log: &Path) -> String {
    match failed(log) {
        Some(all) => format!("{} failed, also alone: {}", all.len(), all.join(", ")),
        None => tail(log, 12),
    }
}

fn tail(log: &Path, n: usize) -> String {
    let text = std::fs::read_to_string(log).unwrap_or_default();
    let last: Vec<&str> = text
        .lines()
        .rev()
        .filter(|l| !l.trim().is_empty())
        .take(n)
        .collect();
    last.into_iter().rev().collect::<Vec<_>>().join("\n")
}

/// The release build, for as long as the file it is given is there; what ends the command ends all that it started. It takes the
/// time that nobody else wants, the gate included.
const RELEASE: &str = "chrt -i -p 0 $$ 2>/dev/null\n\
scripts/build.sh --profile release &\n\
while kill -0 $! 2>/dev/null; do [ -e \"$0\" ] || exit 3; sleep 1; done\n\
wait $!\n";

/// Build the programs of `merge` for its install, in a tree of their own, for as long as the file `go` is there. Where they are.
pub fn release(p: &Place, merge: &str, go: &Path) -> Result<PathBuf> {
    let p = &p.releases();
    git::tree(p, merge)?;
    let log = p
        .gates()
        .join(format!("landing-{}-release.log", super::short(merge)));
    let r = Run {
        argv: ["bash", "-c", RELEASE, &go.to_string_lossy()]
            .map(str::to_string)
            .to_vec(),
        env: vec![("THESEUS_COMMIT".into(), merge.into())],
        log: &log,
    };
    let built = run(p, r);
    git::close(p)?;
    match built? {
        Some(0) => Ok(p.target().join("release")),
        code => bail!(
            "its programs could not be built (exit {code:?}; the log: {}): {}",
            log.display(),
            tail(&log, 5)
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log(text: &str) -> (tempfile::TempDir, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let at = d.path().join("gate.log");
        std::fs::write(&at, text).unwrap();
        (d, at)
    }

    const RED: &str = "    Starting 3 tests across 2 binaries\n        PASS [   0.1s] (1/3) tide a::ok\n        \
        FAIL [   0.4s] (2/3) tide::quay moors::in_wind\n     TIMEOUT [ 120.0s] (3/3) tide b::slow\n────────────\n     \
        Summary [ 121.0s] 3 tests run: 1 passed (1 slow), 1 failed, 1 timed out, 0 skipped\n        \
        FAIL [   0.4s] (2/3) tide::quay moors::in_wind\ngate: FAILED in suite\n";

    #[test]
    fn a_red_suite_names_its_tests_once_and_only_when_the_count_is_right() {
        let (_d, at) = log(RED);
        assert_eq!(
            failed(&at).unwrap(),
            ["tide::quay moors::in_wind", "tide b::slow"]
        );
        // A test that prints a line of its own like nextest's makes one too many.
        let forged = RED.replace(
            "────────────",
            "        FAIL [   0.1s] (9/9) tide c::made_up",
        );
        assert_eq!(failed(&log(&forged).1), None);
        for other in [
            RED.replace("FAILED in suite", "FAILED in clippy"),
            RED.replace("in_wind", "in_wind;rm"),
        ] {
            let (_d, at) = log(&other);
            assert_eq!(failed(&at), None, "{other}");
        }
    }
}

// The commit a program is built from: the part its build script shares with the others' (`theseus`, `theseusd`, `theseus-sim`),
// taken in by `include!`, so `CARGO_MANIFEST_DIR` is each one's own. `THESEUS_COMMIT` in the build's own environment wins (a
// build outside a git checkout can name its commit); otherwise git's `HEAD`, or nothing at all when there is no git. The
// script runs again when `HEAD` moves: a commit, a checkout, or a reset changes `HEAD` or the branch it names.

use std::path::Path;
use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    let s = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// The commit, and cargo told of what moves it.
fn commit() -> String {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../build_stamp.rs");
    println!("cargo:rerun-if-env-changed=THESEUS_COMMIT");
    let commit = std::env::var("THESEUS_COMMIT")
        .ok()
        .filter(|c| !c.trim().is_empty())
        .map(|c| c.trim().to_string())
        .or_else(|| git(&["rev-parse", "HEAD"]));
    // A path that does not exist is not watched: cargo would run the script on every build.
    let path = |name: &str| {
        git(&["rev-parse", "--path-format=absolute", "--git-path", name])
            .filter(|p| Path::new(p).exists())
    };
    let branch = git(&["symbolic-ref", "-q", "HEAD"]);
    for name in moves_head(branch.as_deref(), |name| path(name).is_some()) {
        if let Some(p) = path(name) {
            println!("cargo:rerun-if-changed={p}");
        }
    }
    commit.unwrap_or_default()
}

/// What moves HEAD, each where git keeps it: HEAD itself, and the file of the branch it names. `packed-refs` only for a branch
/// that has no file of its own: every worktree of the repository shares it, so a neighbour's `git fetch` or deleted branch
/// would compile these programs, and the core's tests with them, a second time, under the gate's lock (issue 7). Such a branch
/// gets its file at the next commit, which touches neither HEAD nor `packed-refs`, but always HEAD's own log.
fn moves_head<'a>(branch: Option<&'a str>, is_there: impl Fn(&str) -> bool) -> Vec<&'a str> {
    match branch {
        None => vec!["HEAD"],
        Some(b) if is_there(b) => vec!["HEAD", b],
        Some(_) => vec!["HEAD", "packed-refs", "logs/HEAD"],
    }
}

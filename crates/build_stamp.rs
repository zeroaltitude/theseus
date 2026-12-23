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
    // What moves HEAD: HEAD itself, the branch it names (loose, or packed),
    // each where git keeps it (a worktree keeps its HEAD apart from the
    // refs). A path that does not exist is not watched: cargo would run the
    // script on every build.
    let mut watched = vec!["HEAD".to_string(), "packed-refs".to_string()];
    watched.extend(git(&["symbolic-ref", "-q", "HEAD"]));
    for name in &watched {
        if let Some(p) = git(&["rev-parse", "--path-format=absolute", "--git-path", name]) {
            if Path::new(&p).exists() {
                println!("cargo:rerun-if-changed={p}");
            }
        }
    }
    commit.unwrap_or_default()
}

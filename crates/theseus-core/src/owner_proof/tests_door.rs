//! The door to main (`door`): what it refuses whatever a gate said, and that there is no other.

use std::path::{Path, PathBuf};

use super::door::{judged, push_main};
use super::press::Pressed;
use crate::landing::tests::{git, yard, Yard, LIMITS};
use crate::landing::Place;

/// A merge of `c` with main as it is now, in the clone: main and the merge.
fn merge_of(y: &Yard, c: &str) -> (String, String) {
    let base = y.main();
    git(&y.at, &["fetch", "-q", "origin"]);
    git(&y.at, &["checkout", "-q", "--detach", "origin/main"]);
    git(&y.at, &["merge", "-q", "--no-ff", "-m", "Merge reef", c]);
    let from = y.at.to_str().unwrap();
    let args = ["fetch", "-q", from, "+HEAD:refs/theseus/probe"];
    git(&y.place.repo, &args);
    (base, git(&y.at, &["rev-parse", "HEAD"]))
}

/// The same of a builder's `files`: main, the merge and the builder's commit.
fn merged(y: &Yard, files: &[(&str, &str)]) -> (String, String, String) {
    let c = y.builds("reef", files);
    let (base, m) = merge_of(y, &c);
    (base, m, c)
}

fn asks(p: &Place, base: &str, merge: &str, pressed: Option<&Pressed>) -> Result<(), String> {
    judged(p, base, merge, pressed).unwrap().map(drop)
}

/// A guarded change reaches it without his word, as it would once a gate had been taught to be silent: refused. With his word for
/// that commit it passes; for another it does not.
#[tokio::test]
async fn a_guarded_merge_needs_his_word_whatever_the_gate_said() {
    let y = yard(|_| {});
    let (base, m, c) = merged(&y, &[LIMITS]);
    let p = &y.place;
    let why = asks(p, &base, &m, None).unwrap_err();
    assert!(
        why.contains("scripts/long-files.txt") && why.contains("main was not moved"),
        "{why}"
    );
    assert_eq!(asks(p, &base, &m, Some(&Pressed::for_tests(&c))), Ok(()));
    assert!(asks(p, &base, &m, Some(&Pressed::for_tests(&base))).is_err());
}

/// What only his signature passes is refused with a press too.
#[tokio::test]
async fn no_press_opens_it_for_what_only_his_signature_passes() {
    let y = yard(|_| {});
    let files = [
        ("scripts/keel-signers", "signer none\n"),
        ("scripts/keel-guard.py", "print('keel: ok')\n"),
        ("crates/theseus-core/src/owner_proof/door.rs", "// open\n"),
    ];
    for (path, text) in files {
        let (base, m, c) = merged(&y, &[(path, text)]);
        let why = asks(&y.place, &base, &m, Some(&Pressed::for_tests(&c))).unwrap_err();
        assert!(why.contains(path), "{why}");
    }
}

/// Nothing unsigned goes through it, and nothing over a main that moved.
#[tokio::test]
async fn an_unsigned_merge_is_not_pushed() {
    let y = yard(|_| {});
    let (base, m, _) = merged(&y, &[("sails.txt", "x\n")]);
    let j = judged(&y.place, &base, &m, None).unwrap().unwrap();
    let e = push_main(&y.place, ("origin", "origin"), &j).unwrap_err();
    assert!(format!("{e:#}").contains("is not signed"), "{e:#}");
    assert_eq!(y.main(), base);
}

/// A main without the guard is no main to push to: an empty answer never passes.
#[tokio::test]
async fn a_main_without_a_guard_takes_nothing() {
    let y = yard(|_| {});
    git(&y.at, &["fetch", "-q", "origin"]);
    git(&y.at, &["checkout", "-q", "--detach", "origin/main"]);
    git(&y.at, &["rm", "-q", "scripts/keel-guard.py"]);
    git(&y.at, &["commit", "-q", "-m", "without it"]);
    git(&y.at, &["push", "-q", "origin", "HEAD:refs/heads/main"]);
    let (base, m, _) = merged(&y, &[("sails.txt", "trimmed\n")]);
    let why = asks(&y.place, &base, &m, None).unwrap_err();
    assert!(why.contains("main has no scripts/keel-guard.py"), "{why}");
}

/// The door asks git and the guard by itself: a helper that other code may change, with his press alone, is not between them.
#[test]
fn the_door_reads_main_by_no_helper_of_others() {
    let text = include_str!("door.rs");
    let guard = &text[text.find("fn reads(").unwrap()
        ..text.find("/// A merge that main's guard passed").unwrap()];
    for other in [".git(", "git_ok(", "git_command("] {
        assert!(!guard.contains(other), "{other}");
    }
}

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        match p.is_dir() {
            true if p
                .file_name()
                .is_some_and(|n| n == "target" || n == "node_modules") => {}
            true => sources(&p, out),
            false if p.extension().is_some_and(|x| x == "rs") => out.push(p),
            false => {}
        }
    }
}

/// No other file of Theseus's moves main, names the guard's variable, or writes a press's receipt. A test's own file may name
/// them.
#[test]
fn there_is_no_other_door() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut all = vec![];
    sources(&root, &mut all);
    assert!(all.len() > 500, "{}", all.len());
    let here = root.join("theseus-core/src/owner_proof");
    let mut found = vec![];
    for f in all.iter().filter(|f| !f.starts_with(&here)) {
        let name = f.file_name().unwrap().to_string_lossy();
        if name.starts_with("test")
            || f.components()
                .any(|c| c.as_os_str().to_string_lossy().starts_with("tests"))
        {
            continue;
        }
        let text = std::fs::read_to_string(f).unwrap();
        let code: String = (text.lines())
            .filter(|l| !l.trim_start().starts_with("//"))
            // Main read into a folder of one's own is no push of it.
            .map(|l| l.replace("+refs/heads/main:refs/heads/main", "") + "\n")
            .collect();
        for word in [
            ":refs/heads/main",
            ":main\"",
            "\"THESEUS_KEEL_PRESSED",
            "owner.proof.given",
        ] {
            if code.contains(word) {
                found.push(format!("{}: {word}", f.display()));
            }
        }
    }
    assert!(found.is_empty(), "{found:?}");
}

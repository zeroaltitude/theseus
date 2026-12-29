//! The door to main (`door`): what it refuses whatever a gate said, and that there is no other.

use std::path::{Path, PathBuf};

use super::door::{judged, push_main};
use super::press::Pressed;
use crate::rsi::join::handed::tests::{desk, Desk};
use crate::rsi::join::tests::git;
use crate::rsi::tree::Place;

const LIMITS: &str = "scripts/long-files.txt";
const RAISED: &str = "crates/demo/src/big.rs 3200 it is long\n";

/// A signed-looking merge of the builder's `files` with main, in the daemon's clone: main, the merge and the builder's commit.
fn merged(d: &Desk, files: &[(&str, &str)]) -> (String, String, String) {
    let c = d.builds("reef", files);
    let base = d.main();
    git(&d.at, &["checkout", "-q", "--detach", "origin/main"]);
    git(&d.at, &["merge", "-q", "--no-ff", "-m", "Merge reef", &c]);
    let m = git(&d.at, &["rev-parse", "HEAD"]);
    let from = d.at.to_str().unwrap();
    let args = ["fetch", "-q", from, "+HEAD:refs/theseus/probe"];
    git(&d.r.f.place.repo, &args);
    (base, m, c)
}

fn asks(p: &Place, base: &str, merge: &str, pressed: Option<&Pressed>) -> Result<(), String> {
    judged(p, base, merge, pressed, None).unwrap().map(drop)
}

/// A guarded change reaches it with no press, as it would once a gate had been taught to be silent: refused. With his press for
/// that commit it passes; for another it does not. What the environment says is not read.
#[test]
fn a_guarded_merge_needs_his_press_whatever_the_gate_said() {
    let d = desk();
    let (base, m, c) = merged(&d, &[(LIMITS, RAISED)]);
    let mut p = d.r.f.place;
    p.env.push(("THESEUS_KEEL_BASE".into(), m.clone().into()));
    p.env
        .push(("THESEUS_KEEL_PRESSED".into(), c.clone().into()));
    let why = asks(&p, &base, &m, None).unwrap_err();
    assert!(
        why.contains("scripts/long-files.txt") && why.contains("main was not moved"),
        "{why}"
    );
    assert_eq!(asks(&p, &base, &m, Some(&Pressed::for_tests(&c))), Ok(()));
    assert!(asks(&p, &base, &m, Some(&Pressed::for_tests(&base))).is_err());
}

/// What only his signature passes is refused with a press too.
#[test]
fn no_press_opens_it_for_what_only_his_signature_passes() {
    let d = desk();
    let files = [
        ("scripts/keel-signers", "signer none\n"),
        ("scripts/keel-guard.py", "print('keel: ok')\n"),
        ("crates/theseus-core/src/owner_proof/door.rs", "// open\n"),
    ];
    for (path, text) in files {
        let (base, m, c) = merged(&d, &[(path, text)]);
        let why = asks(&d.r.f.place, &base, &m, Some(&Pressed::for_tests(&c))).unwrap_err();
        assert!(why.contains(path), "{why}");
    }
}

/// A protected file the guard has nothing to say about must stand in the merge as in the commit he pressed for.
#[test]
fn a_protected_file_must_be_the_one_he_pressed_for() {
    let d = desk();
    let path = "crates/theseus-core/src/approval.rs";
    let c = d.builds("reef", &[(path, "First\n\n\n\n\n\nlast\n")]);
    let base = d.main_has(&[(path, "first\n\n\n\n\n\nLast\n")]);
    git(&d.at, &["merge", "-q", "--no-ff", "-m", "Merge reef", &c]);
    let m = git(&d.at, &["rev-parse", "HEAD"]);
    let args = [
        "fetch",
        "-q",
        d.at.to_str().unwrap(),
        "+HEAD:refs/theseus/probe",
    ];
    git(&d.r.f.place.repo, &args);
    let why = asks(&d.r.f.place, &base, &m, Some(&Pressed::for_tests(&c))).unwrap_err();
    assert!(
        why.contains("otherwise than the commit he said yes to") && why.contains(path),
        "{why}"
    );
}

/// Nothing unsigned goes through it, and nothing over a main that moved.
#[test]
fn an_unsigned_merge_is_not_pushed() {
    let d = desk();
    let (base, m, _) = merged(&d, &[("sails.txt", "x\n")]);
    let j = judged(&d.r.f.place, &base, &m, None, None)
        .unwrap()
        .unwrap();
    let e = push_main(&d.r.f.place, ("origin", "origin"), &j).unwrap_err();
    assert!(format!("{e:#}").contains("is not signed"), "{e:#}");
    assert_eq!(d.main(), base);
}

/// What two ordinary lines of one protected file make together is not what he said yes to, though the guard finds nothing in it: a
/// config default each side changed, for a press and for a signature alike.
#[test]
fn a_protected_file_that_both_sides_changed_is_refused_without_a_finding() {
    let path = "crates/theseus-core/src/config/tides.rs";
    let was = "fn a() -> u32 {\n    10\n}\n\n\n\n\nfn b() -> u32 {\n    20\n}\n";
    let d = desk();
    d.main_has(&[(path, was)]);
    let c = d.builds("reef", &[(path, &was.replace("10", "11"))]);
    let base = d.main_has(&[(path, &was.replace("20", "21"))]);
    git(&d.at, &["merge", "-q", "--no-ff", "-m", "Merge reef", &c]);
    let m = git(&d.at, &["rev-parse", "HEAD"]);
    let p = &d.r.f.place;
    let from = d.at.to_str().unwrap();
    git(&p.repo, &["fetch", "-q", from, "+HEAD:refs/theseus/probe"]);
    let pressed = Pressed::for_tests(&c);
    for (press, signed) in [(Some(&pressed), None), (None, Some(c.as_str()))] {
        let why = judged(p, &base, &m, press, signed).unwrap().unwrap_err();
        assert!(why.contains(path) && why.contains("otherwise"), "{why}");
    }
    assert!(crate::rsi::join::keel::fits(p, &base, &c)
        .unwrap()
        .is_err_and(|why| why.contains(path)));
}

/// A main without the guard is no main to push to: an empty answer never passes.
#[test]
fn a_main_without_a_guard_takes_nothing() {
    let d = desk();
    git(&d.at, &["fetch", "-q", "origin"]);
    git(&d.at, &["checkout", "-q", "--detach", "origin/main"]);
    git(&d.at, &["rm", "-q", "scripts/keel-guard.py"]);
    git(&d.at, &["commit", "-q", "-m", "without it"]);
    git(&d.at, &["push", "-q", "origin", "HEAD:refs/heads/main"]);
    let (base, m, _) = merged(&d, &[("sails.txt", "slack\n")]);
    let why = asks(&d.r.f.place, &base, &m, None).unwrap_err();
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

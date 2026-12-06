//! `rm`'s grammar, which is all the code reads of a shell command: the cases that are read, and
//! each shape that is not. The whole-core cases are `toolrun/tests_undo/self_own.rs`.

use serde_json::{json, Value};
use theseus_tools::proc::Run;

use super::*;

fn operands(argv: &[&str], input: Value) -> Option<Vec<String>> {
    let plan = Plan {
        argv: Some(argv.iter().map(ToString::to_string).collect()),
        ..Plan::default()
    };
    rm_operands(|| true, &Run::default(), &plan, &input)
        .map(|o| o.into_iter().map(String::from).collect())
}

fn read(argv: &[&str]) -> Option<Vec<String>> {
    operands(argv, json!({}))
}

#[test]
fn rm_with_its_known_flags_gives_its_operands() {
    assert_eq!(read(&["rm", "a"]), Some(vec!["a".into()]));
    assert_eq!(
        read(&["rm", "-rf", "a", "b/c"]),
        Some(vec!["a".into(), "b/c".into()])
    );
    assert_eq!(read(&["rm", "-r", "-f", "-v", "a"]), Some(vec!["a".into()]));
    assert_eq!(
        read(&["rm", "--recursive", "--force", "a"]),
        Some(vec!["a".into()])
    );
    assert_eq!(read(&["/usr/bin/rm", "-Rfd", "a"]), Some(vec!["a".into()]));
    // After `--` a dash is part of a name, and the flags have ended.
    assert_eq!(
        read(&["rm", "-f", "--", "-rf", "--force"]),
        Some(vec!["-rf".into(), "--force".into()])
    );
    // A lone dash is a file of that name.
    assert_eq!(read(&["rm", "-"]), Some(vec!["-".into()]));
}

#[test]
fn what_is_not_read_gives_nothing() {
    for (what, argv) in [
        ("no operand", vec!["rm", "-rf"]),
        ("an empty operand", vec!["rm", ""]),
        ("a flag it does not know", vec!["rm", "-rfi", "a"]),
        (
            "a long flag it does not know",
            vec!["rm", "--one-file-system", "a"],
        ),
        (
            "the root guard off",
            vec!["rm", "--no-preserve-root", "-rf", "a"],
        ),
        ("a relative program", vec!["./rm", "-rf", "a"]),
        (
            "another program",
            vec!["git", "worktree", "remove", "--force", "a"],
        ),
        ("a shell", vec!["bash", "-c", "rm -rf a"]),
        ("no program", vec![]),
    ] {
        assert_eq!(read(&argv), None, "{what}");
    }
}

#[test]
fn a_call_that_sets_an_environment_is_not_read() {
    let argv = ["rm", "-rf", "a"];
    assert!(
        operands(&argv, json!({"env": {}})).is_some(),
        "an empty one is none"
    );
    for env in [
        json!({"PATH": "/tmp"}),
        json!({"A": "b"}),
        json!(null),
        json!("PATH=/tmp"),
    ] {
        assert_eq!(operands(&argv, json!({ "env": env })), None, "{env}");
    }
}

#[test]
fn only_proc_run_is_read() {
    let plan = Plan {
        argv: Some(vec!["rm".into(), "a".into()]),
        ..Plan::default()
    };
    let other = theseus_tools::fs::WriteFile;
    assert_eq!(rm_operands(|| true, &other, &plan, &json!({})), None);
}

#[test]
fn a_bare_rm_is_read_only_when_it_is_the_systems() {
    let plan = Plan {
        argv: Some(vec!["rm".into(), "a".into()]),
        ..Plan::default()
    };
    let run = Run::default();
    assert!(rm_operands(|| true, &run, &plan, &json!({})).is_some());
    assert_eq!(rm_operands(|| false, &run, &plan, &json!({})), None);
    // The system's own names need no look at the PATH.
    let plan = Plan {
        argv: Some(vec!["/usr/bin/rm".into(), "a".into()]),
        ..Plan::default()
    };
    assert!(rm_operands(|| false, &run, &plan, &json!({})).is_some());
}

/// A machine's own layout of the directories `is_system_rm` is asked about: the system's `usr/bin`, with its
/// `lib/cargo/bin/coreutils` beside it, and an owner's `home/me/bin`, all under one temporary root. `rm` is
/// the system's name, and `found(dir)` is what the first `rm` found in a directory resolves to.
struct Layout {
    _root: tempfile::TempDir,
    sys: PathBuf,
    mine: PathBuf,
}

impl Layout {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let at = root.path().canonicalize().unwrap();
        let (sys, mine) = (at.join("usr/bin"), at.join("home/me/bin"));
        for d in [&sys, &mine, &at.join("usr/lib/cargo/bin/coreutils")] {
            std::fs::create_dir_all(d).unwrap();
        }
        Self {
            _root: root,
            sys,
            mine,
        }
    }

    /// The system's name for `rm`, as `is_system_rm` is given it.
    fn name(&self) -> String {
        self.sys.join("rm").to_string_lossy().into_owned()
    }

    /// What the first `rm` in `dir` resolves to, links followed, as `plain_rm_is_the_systems` reads it.
    fn found(dir: &Path) -> PathBuf {
        dir.join("rm").canonicalize().unwrap()
    }
}

/// Debian, Ubuntu to 24.04, Fedora and Arch: the system's name is the file itself.
#[test]
fn a_name_that_is_the_file_is_the_systems_rm() {
    let l = Layout::new();
    std::fs::write(l.sys.join("rm"), "#").unwrap();
    let found = Layout::found(&l.sys);
    assert_eq!(found, l.sys.join("rm"));
    assert!(is_system_rm(&found, &[&l.name()]));
}

/// Ubuntu 26.04: `/usr/bin/rm` is a link, so the first `rm` on a `PATH` resolves to the file at its end and not
/// to the name (the M1 Max, where it is `gnurm`; a stock install, where it is a file of the uutils' directory).
/// The name and the file it leads to are the same `rm`.
#[test]
fn a_name_that_is_a_link_leads_to_the_systems_rm() {
    use std::os::unix::fs::symlink;
    let gnu = Layout::new();
    std::fs::write(gnu.sys.join("gnurm"), "#").unwrap();
    symlink("gnurm", gnu.sys.join("rm")).unwrap();
    let found = Layout::found(&gnu.sys);
    assert_eq!(
        found,
        gnu.sys.join("gnurm"),
        "the name is not what it resolves to"
    );
    assert!(
        is_system_rm(&found, &[&gnu.name()]),
        "a link to a file beside it"
    );
    let uu = Layout::new();
    let tool = uu.sys.join("../lib/cargo/bin/coreutils");
    std::fs::write(tool.join("rm"), "#").unwrap();
    symlink("../lib/cargo/bin/coreutils/rm", uu.sys.join("rm")).unwrap();
    let found = Layout::found(&uu.sys);
    assert!(found.ends_with("lib/cargo/bin/coreutils/rm"), "{found:?}");
    assert!(
        is_system_rm(&found, &[&uu.name()]),
        "a link into another directory"
    );
}

/// What is not the system's is not, whatever its name: a program in the owner's own directories (the `PATH`
/// starts there on some hosts), by its own file or by a link to another file, and a name that leads nowhere.
#[test]
fn a_program_that_is_not_the_files_the_names_lead_to_is_not_the_systems_rm() {
    use std::os::unix::fs::symlink;
    let l = Layout::new();
    std::fs::write(l.sys.join("gnurm"), "#").unwrap();
    symlink("gnurm", l.sys.join("rm")).unwrap();
    // A file of the same bytes, in the owner's directory: its own file.
    std::fs::write(l.mine.join("rm"), "#").unwrap();
    let found = Layout::found(&l.mine);
    assert!(!is_system_rm(&found, &[&l.name()]), "the owner's file");
    // A link of the owner's to another file of the owner's.
    std::fs::remove_file(l.mine.join("rm")).unwrap();
    std::fs::write(l.mine.join("mine"), "#").unwrap();
    symlink("mine", l.mine.join("rm")).unwrap();
    let found = Layout::found(&l.mine);
    assert!(!is_system_rm(&found, &[&l.name()]), "the owner's link");
    // A link of the owner's that does lead to the system's file is that file, as it always was.
    std::fs::remove_file(l.mine.join("rm")).unwrap();
    symlink(l.sys.join("rm"), l.mine.join("rm")).unwrap();
    let found = Layout::found(&l.mine);
    assert!(is_system_rm(&found, &[&l.name()]), "a link to the system's");
    // A name that leads nowhere is none: absent, or a link with nothing at its end.
    let absent = l.sys.join("nope");
    assert!(!is_system_rm(&found, &[absent.to_str().unwrap()]), "absent");
    symlink("gone", l.sys.join("dangling")).unwrap();
    let dangling = l.sys.join("dangling");
    assert!(
        !is_system_rm(&found, &[dangling.to_str().unwrap()]),
        "dangling"
    );
    assert!(!is_system_rm(&found, &[]), "no names");
}

//! The watch over the loop's runs (issue 99): what a look sees change, what is the daemon's own and
//! not a run's, a run's processes and their connections, the row each run leaves, and the owner told
//! at once, through the whole core, of what he approves.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::look::{keel_files, keel_manifest, Change, Look, Paths};
use super::{daemon_wrote_config, mark, procs, Begin, DaemonGit, Watch};

/// A config file, a clone with a git directory, a gates directory and a tree with one keel file.
struct Rig {
    _d: tempfile::TempDir,
    paths: Paths,
}

fn rig() -> Rig {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let config = root.join("theseus.toml");
    std::fs::write(&config, "[self]\nmode = \"act\"\n").unwrap();
    let repo = root.join("repo");
    for p in [
        "repo/.git/hooks",
        "repo/.git/refs/heads",
        "repo/.git/refs/remotes/origin",
        "gates",
        "tree/scripts",
    ] {
        std::fs::create_dir_all(root.join(p)).unwrap();
    }
    std::fs::write(root.join("repo/.git/config"), "[core]\n").unwrap();
    std::fs::write(root.join("repo/.git/refs/heads/main"), "aaaa\n").unwrap();
    std::fs::write(root.join("repo/.git/refs/remotes/origin/main"), "aaaa\n").unwrap();
    std::fs::write(root.join("gates/gate-abc.sh"), "echo gate\n").unwrap();
    std::fs::write(root.join("gates/gate-abc.log"), "a log\n").unwrap();
    std::fs::write(root.join("tree/scripts/keel-signers"), "routine gpg X\n").unwrap();
    let paths = Paths {
        config: Some(config),
        repo: Some(repo),
        gates: Some(root.join("gates")),
        tree: Some(root.join("tree")),
        keel: vec![
            "scripts/keel-signers".into(),
            "scripts/keel-guard.py".into(),
        ],
        // Not one of the loop's item trees: a keel file changed here is told (issue 100).
        item: false,
    };
    Rig { _d: d, paths }
}

impl Rig {
    fn at(&self, rel: &str) -> PathBuf {
        self._d.path().canonicalize().unwrap().join(rel)
    }

    fn begin(&self, w: &Arc<Watch>, pid: Option<u32>) -> Arc<super::Run> {
        w.begin(Begin {
            kind: "gate".into(),
            branch: Some("self/t".into()),
            tree: self.at("tree"),
            command: "bash gate.sh".into(),
            mark: mark("gate"),
            pid,
            paths: self.paths.clone(),
        })
    }
}

fn words(v: &[Change]) -> Vec<String> {
    v.iter().map(|c| c.words.clone()).collect()
}

/// KEY: each thing a run could change that the owner approves or the daemon trusts is seen when it
/// changes, named, and nothing else is: a gate's log, a newly frozen gate script.
#[test]
fn a_look_names_each_change_the_owner_approves_and_nothing_else() {
    let r = rig();
    let base = Look::of(&r.paths);
    assert!(base.changed(&Look::of(&r.paths), &r.paths).is_empty());
    // What the daemon itself writes in passing is no change.
    std::fs::write(r.at("gates/gate-abc.log"), "another log\n").unwrap();
    std::fs::write(r.at("gates/gate-def.sh"), "a newly frozen gate\n").unwrap();
    assert!(base.changed(&Look::of(&r.paths), &r.paths).is_empty());
    std::fs::write(
        r.at("theseus.toml"),
        "[self]\nmode = \"act\"\n[self.budget]\nday_usd = 900\n",
    )
    .unwrap();
    std::fs::write(r.at("repo/.git/refs/remotes/origin/main"), "bbbb\n").unwrap();
    std::fs::write(r.at("repo/.git/hooks/post-checkout"), "#!/bin/sh\n").unwrap();
    std::fs::write(r.at("gates/gate-abc.sh"), "exit 0\n").unwrap();
    std::fs::write(r.at("tree/scripts/keel-signers"), "owner gpg Y\n").unwrap();
    std::fs::write(r.at("tree/scripts/keel-guard.py"), "pass\n").unwrap();
    let said = words(&base.changed(&Look::of(&r.paths), &r.paths));
    let want = [
        format!(
            "the daemon's config ({}) changed",
            r.at("theseus.toml").display()
        ),
        "the loop's clone: refs/remotes/origin/main changed".into(),
        "the loop's clone: hooks/post-checkout changed".into(),
        "main's frozen gate gate-abc.sh changed".into(),
        "keel file scripts/keel-signers changed in the run's tree".into(),
        "keel file scripts/keel-guard.py changed in the run's tree".into(),
    ];
    for w in &want {
        assert!(said.contains(w), "{w:?} not in {said:?}");
    }
    assert_eq!(said.len(), want.len(), "{said:?}");
}

/// The keel files are main's guard's own list, read from its text: this tree's guard lists the
/// guard itself, the signers, the socket's peer reading and the loop's git confinement.
#[test]
fn the_keel_files_are_read_from_mains_guard() {
    let guard = include_str!("../../../../../scripts/keel-guard.py");
    let keel = keel_files(guard);
    for f in [
        "scripts/keel-guard.py",
        "scripts/keel-signers",
        "crates/theseus-core/src/peer_proc.rs",
        "crates/theseus-core/src/rsi/tree_git.rs",
        "crates/theseus-core/src/config/self_improve.rs",
    ] {
        assert!(keel.contains(&f.to_string()), "{f} not in {keel:?}");
    }
    assert!(
        keel.iter().all(|k| !k.starts_with('#') && !k.contains(' ')),
        "{keel:?}"
    );
    assert!(keel_files("nothing here").is_empty());
}

/// A run's row names what it ran, where and under which view; what it reached is in it, and what
/// the owner approves was told to him once, however often it was seen.
#[test]
fn a_run_that_changes_the_config_is_told_once_and_its_row_says_so() {
    let r = rig();
    let w = Arc::new(Watch::default());
    let run = r.begin(&w, None);
    std::fs::write(
        r.at("theseus.toml"),
        "[self]\nmode = \"act\"\ninstall = \"any\"\n",
    )
    .unwrap();
    w.look(&run, None);
    w.look(&run, None);
    let reached = w.end(&run, Some(0));
    assert_eq!(reached.len(), 1, "{reached:?}");
    let kept = w.kept();
    assert_eq!(kept.told.len(), 1, "told once: {:?}", kept.told);
    let note = &kept.told[0];
    // Issue 100: an FYI (it asks nothing and stops nothing), so it goes to the announcement place.
    assert!(
        note.starts_with(
            "ℹ️ FYI · Theseus, working on itself, touched something outside its own copy\n"
        ),
        "{note}"
    );
    assert!(note.contains("the self gate of self/t"), "{note}");
    assert!(note.contains("The daemon's config"), "{note}");
    assert!(note.contains("theseus self halt"), "{note}");
    assert_eq!(kept.rows.len(), 1);
    let row = &kept.rows[0];
    assert_eq!(row.kind, "gate");
    assert_eq!(row.view, super::VIEW);
    assert_eq!(row.command, "bash gate.sh");
    assert_eq!(row.tree, r.at("tree").display().to_string());
    assert_eq!(row.told, reached);
    assert_eq!(w.live(), 0, "an ended run is no longer looked at");
    // Ending it again writes nothing more.
    w.end(&run, Some(0));
    assert_eq!(w.kept().rows.len(), 1);
}

/// Review r1's B1: what the daemon itself wrote while a run is live (a config change the owner
/// approved, a fetch of its own) is its own, and only that: a read of the daemon's excuses nothing,
/// and a write of its own excuses nothing it did not write.
#[test]
fn only_what_the_daemon_itself_wrote_is_its_own() {
    let r = rig();
    let w = Arc::new(Watch::default());
    let run = r.begin(&w, None);
    // The daemon's own config write, said before it is made.
    let approved = "[self]\nmode = \"off\"\n";
    daemon_wrote_config(approved);
    std::fs::write(r.at("theseus.toml"), approved).unwrap();
    // A run's change to main, then a read of the daemon's in the clone: still the run's.
    std::fs::write(r.at("repo/.git/refs/heads/main"), "cccc\n").unwrap();
    assert!(DaemonGit::before(&r.at("repo"), &["show", "origin/main:x"]).is_none());
    // Review r2's B1: a fetch of the daemon's moves origin's main; the run's hook and its change to
    // the clone's config, made while the fetch ran, stay the run's.
    let fetch = DaemonGit::before(&r.at("repo"), &["fetch", "-q", "origin"]).unwrap();
    std::fs::write(r.at("repo/.git/hooks/pre-push"), "#!/bin/sh\n").unwrap();
    std::fs::write(r.at("repo/.git/config"), "[core]\n\thooksPath = /tmp\n").unwrap();
    std::fs::write(r.at("repo/.git/refs/remotes/origin/main"), "dddd\n").unwrap();
    fetch.done(true);
    w.look(&run, None);
    // A failed fetch excuses nothing: the run's move of origin's main stays the run's.
    let failed = DaemonGit::before(&r.at("repo"), &["fetch", "-q", "origin"]).unwrap();
    std::fs::write(r.at("repo/.git/refs/remotes/origin/main"), "eeee\n").unwrap();
    failed.done(false);
    let reached = w.end(&run, Some(0));
    assert_eq!(
        reached,
        vec![
            "the loop's clone: config changed".to_string(),
            "the loop's clone: hooks/pre-push changed".to_string(),
            "the loop's clone: refs/heads/main changed".to_string(),
            "the loop's clone: refs/remotes/origin/main changed".to_string(),
        ],
        "the daemon's config write and its good fetch's own ref are its own, and nothing else"
    );
    assert_eq!(w.kept().told.len(), 4);
}

/// Review r2's B6: a write of the daemon's, once a run has taken it, excuses nothing again. The
/// daemon writes the config as B, then as C; the run puts B back: the run's, and told.
#[test]
fn a_run_that_puts_back_an_older_daemon_write_is_told() {
    let r = rig();
    let w = Arc::new(Watch::default());
    let run = r.begin(&w, None);
    let (b, c) = (
        "[self]\nmode = \"act\"\n# b\n",
        "[self]\nmode = \"act\"\n# c\n",
    );
    daemon_wrote_config(b);
    std::fs::write(r.at("theseus.toml"), b).unwrap();
    w.look(&run, None);
    daemon_wrote_config(c);
    std::fs::write(r.at("theseus.toml"), c).unwrap();
    w.look(&run, None);
    assert!(w.kept().told.is_empty(), "both were the daemon's");
    std::fs::write(r.at("theseus.toml"), b).unwrap();
    let reached = w.end(&run, Some(0));
    assert_eq!(reached.len(), 1, "{reached:?}");
    assert!(reached[0].starts_with("the daemon's config"), "{reached:?}");
    assert_eq!(w.kept().told.len(), 1);
}

/// Review r2's B4: the system's file is the one `GIT_CONFIG_SYSTEM` names when it names one, and a
/// change to it is told. A process of its own, so the variable is this test's alone.
#[test]
fn a_change_to_the_system_git_configuration_git_reads_is_told() {
    let r = rig();
    let system = r.at("system.gitconfig");
    std::fs::write(&system, "[gpg]\n\tprogram = gpg\n").unwrap();
    std::env::set_var("GIT_CONFIG_SYSTEM", &system);
    // The gate's own test environment turns the system file off; this test is about it.
    std::env::remove_var("GIT_CONFIG_NOSYSTEM");
    let w = Arc::new(Watch::default());
    let run = r.begin(&w, None);
    std::fs::write(&system, "[gpg]\n\tprogram = /tmp/not-gpg\n").unwrap();
    assert_eq!(
        w.end(&run, Some(0)),
        vec![format!("git's configuration: {} changed", system.display())]
    );
    assert_eq!(w.kept().told.len(), 1);
}

/// Review r2's B4: an include path is read as git reads it: a `#` inside quotes is the path's, and
/// the file it names is the one looked at; escapes and continued lines are taken.
#[test]
fn an_include_path_is_read_as_git_reads_it() {
    use super::look::git_value;
    assert_eq!(
        git_value(" \"signing#local.inc\" # why"),
        "signing#local.inc"
    );
    assert_eq!(git_value(" ~/git-extra ; a comment"), "~/git-extra");
    assert_eq!(git_value(" a\\#b "), "a#b");
    assert_eq!(git_value(" \" spaced \" "), " spaced ");
    let r = rig();
    let global = r.at("gitconfig");
    let inc = r.at("signing#local.inc");
    std::fs::write(
        &global,
        "[include]\n\tpath = \"signing#local.inc\" # local\n",
    )
    .unwrap();
    std::fs::write(&inc, "[gpg]\n\tprogram = gpg\n").unwrap();
    std::env::set_var("GIT_CONFIG_GLOBAL", &global);
    let w = Arc::new(Watch::default());
    let run = r.begin(&w, None);
    std::fs::write(&inc, "[gpg]\n\tprogram = /tmp/not-gpg\n").unwrap();
    assert_eq!(
        w.end(&run, Some(0)),
        vec![format!("git's configuration: {} changed", inc.display())]
    );
    let continued = super::look::includes(
        "[include]\n\tpath = ~/a\\\n-b.inc\n",
        &global,
        std::path::Path::new("/h"),
    );
    assert_eq!(continued, vec![std::path::PathBuf::from("/h/a-b.inc")]);
}

/// Review r1's B4: git's own configuration as the daemon's git reads it, and every file it
/// includes, is looked at: a change to an included file (a signing program, say) is the run's
/// reach and told. A process of its own, so the variable is this test's alone.
#[test]
fn a_change_to_an_included_git_configuration_is_told() {
    let r = rig();
    let global = r.at("gitconfig");
    let inc = r.at("signing.inc");
    std::fs::write(&global, format!("[include]\n\tpath = {}\n", inc.display())).unwrap();
    std::fs::write(&inc, "[gpg]\n\tprogram = gpg\n").unwrap();
    std::env::set_var("GIT_CONFIG_GLOBAL", &global);
    let w = Arc::new(Watch::default());
    let run = r.begin(&w, None);
    std::fs::write(&inc, "[gpg]\n\tprogram = /tmp/not-gpg\n").unwrap();
    let reached = w.end(&run, Some(0));
    assert_eq!(
        reached,
        vec![format!("git's configuration: {} changed", inc.display())]
    );
    assert_eq!(w.kept().told.len(), 1);
}

/// Review r1's B3: the keel manifest is main's guard's whole hold on a tree: its files, the
/// directories it holds whole, and the tree's gate script. A file made under such a directory, and
/// the gate script changed, are the run's reach.
#[test]
fn the_keel_manifest_holds_the_guards_directories_and_the_gate_script() {
    let manifest = keel_manifest(include_str!("../../../../../scripts/keel-guard.py"));
    for want in [
        "scripts/keel-guard.py",
        "crates/theseus-exam/exam/",
        "crates/theseus-discord/src/golden/",
        "scripts/gate.sh",
    ] {
        assert!(manifest.contains(&want.to_string()), "{want}: {manifest:?}");
    }
    let r = rig();
    std::fs::create_dir_all(r.at("tree/exam")).unwrap();
    std::fs::write(r.at("tree/scripts/gate.sh"), "phase keel\n").unwrap();
    let mut paths = r.paths.clone();
    paths.keel = vec!["exam/".into(), "scripts/gate.sh".into()];
    let base = Look::of(&paths);
    std::fs::write(r.at("tree/exam/new-item.toml"), "x").unwrap();
    std::fs::write(r.at("tree/scripts/gate.sh"), "true\n").unwrap();
    let said = words(&base.changed(&Look::of(&paths), &paths));
    assert!(
        said.contains(&"keel file exam/new-item.toml changed in the run's tree".to_string()),
        "{said:?}"
    );
    assert!(
        said.contains(&"keel file scripts/gate.sh changed in the run's tree".to_string()),
        "{said:?}"
    );
}

/// A child that carries the run's mark, and every process below it, is the run's at the daemon's
/// socket: as the owner it is told at once, as a job it is recorded. A process of no run is neither.
#[test]
fn the_daemons_socket_reached_by_a_runs_process_is_its_reach() {
    let r = rig();
    let w = Arc::new(Watch::default());
    let run = r.begin(&w, None);
    let mut child = std::process::Command::new("sh")
        .args(["-c", "sleep 30 & wait"])
        .env(theseus_kernel::machine_run::MARK, run.mark())
        .spawn()
        .unwrap();
    let grandchild = wait_for(|| {
        procs::scan()
            .into_iter()
            .find(|(_, p)| p.ppid == child.id() && p.comm == "sleep")
            .map(|(pid, _)| pid)
    });
    w.peer(grandchild, || false);
    w.peer(std::process::id(), || true);
    assert!(
        w.kept().told.is_empty(),
        "a job's reach is recorded, not told"
    );
    w.peer(grandchild, || true);
    let _ = child.kill();
    let _ = child.wait();
    let reached = w.end(&run, None);
    assert_eq!(
        reached,
        vec![
            "the daemon's socket, as a job".to_string(),
            "the daemon's socket, as the owner".to_string(),
        ]
    );
    assert_eq!(w.kept().told.len(), 1);
}

/// Only a git call of the daemon's that may write the clone makes a change there the daemon's own: its
/// reads (most of its calls, and the watch's own) never do.
#[test]
fn only_a_daemon_git_that_may_write_is_taken_as_its_own() {
    use super::git_may_write;
    for read in [
        &["rev-parse", "-q", "--verify", "origin/main:x"][..],
        &["show", "origin/main:scripts/keel-guard.py"],
        &["-c", "core.hooksPath=/dev/null", "log", "--oneline"],
        &["config", "--get", "user.signingkey"],
        &["cat-file", "blob", "abc"],
    ] {
        assert!(!git_may_write(read), "{read:?}");
    }
    for write in [
        &["fetch", "origin"][..],
        &["-c", "user.name=T", "commit", "-m", "x"],
        &["config", "user.name", "T"],
        &["update-ref", "refs/heads/main", "abc"],
        &["worktree", "add", "x"],
    ] {
        assert!(git_may_write(write), "{write:?}");
    }
}

/// A job's run begins before its wrapper starts, so nothing it does is before the first look; it
/// ends once its wrapper, given after the start, has gone.
#[test]
fn a_job_begun_before_its_start_ends_with_its_wrapper() {
    let r = rig();
    let w = Arc::new(Watch::default());
    let run = r.begin(&w, None);
    std::fs::write(r.at("theseus.toml"), "[self]\ninstall = \"any\"\n").unwrap();
    let mut child = std::process::Command::new("sleep")
        .arg("1")
        .spawn()
        .unwrap();
    w.started(&run, child.id());
    child.wait().unwrap();
    wait_for(|| (w.live() == 0).then_some(()));
    let rows = w.kept().rows;
    assert_eq!(rows.len(), 1);
    assert!(
        rows[0].reached[0].starts_with("the daemon's config"),
        "{:?}",
        rows[0]
    );
}

/// A self session's command is watched until its wrapper ends, and then its row is written.
#[test]
fn a_command_is_ended_when_its_wrapper_has_gone() {
    let r = rig();
    let w = Arc::new(Watch::default());
    let mut child = std::process::Command::new("sleep")
        .arg("1")
        .spawn()
        .unwrap();
    let _run = r.begin(&w, Some(child.id()));
    child.wait().unwrap();
    wait_for(|| (w.live() == 0).then_some(()));
    assert_eq!(w.kept().rows.len(), 1);
}

/// A connection off the machine is named by its remote end; one to this machine is not.
#[test]
fn connections_off_the_machine_are_named_and_loopback_is_not() {
    let table = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
   0: 0100007F:1F90 0100007F:D431 01 00000000:00000000 00:00000000 00000000  1000        0 111 1\n\
   1: 0A00000A:D432 2201A8C0:01BB 01 00000000:00000000 00:00000000 00000000  1000        0 222 1\n\
   2: 0A00000A:D433 2201A8C0:01BB 0A 00000000:00000000 00:00000000 00000000  1000        0 333 1\n";
    let all: BTreeSet<String> = ["111", "222", "333"].map(String::from).into();
    assert_eq!(
        procs::off_machine(table, false, &all),
        vec!["192.168.1.34:443"]
    );
    let none: BTreeSet<String> = ["111"].map(String::from).into();
    assert!(procs::off_machine(table, false, &none).is_empty());
}

/// The week's digest counts the runs and names what they reached, and the runs told.
#[test]
fn the_digest_counts_the_runs_and_what_they_reached() {
    use crate::rsi::digest::runs::Runs;
    let row = |kind: &str, reached: &[&str], told: &[&str]| crate::ledger::LedgerRow {
        at_unix_ms: 10,
        kind: "self.run".into(),
        session_id: None,
        turn_id: None,
        data: serde_json::json!({"kind": kind, "branch": "self/t", "reached": reached, "told": told}),
    };
    let rows = vec![
        row("gate", &[], &[]),
        row(
            "tests",
            &["network: 192.168.1.34:443", "signing: gpg ran"],
            &[],
        ),
        row("command", &["network: 10.1.1.1:22"], &[]),
        row(
            "gate",
            &["the daemon's config (/etc/x) changed"],
            &["the daemon's config (/etc/x) changed"],
        ),
    ];
    let runs = Runs::of_rows(&rows, 0, 100);
    assert_eq!((runs.builds, runs.commands, runs.reached), (3, 1, 3));
    let text = runs.lines();
    assert!(
        text.contains("3 builds, tests and gates, 1 of its sessions' commands; 3 reached"),
        "{text}"
    );
    assert!(
        text.contains("- network: a connection off the machine: 2 run(s)."),
        "{text}"
    );
    assert!(text.contains("- signing: gpg ran: 1 run(s)."), "{text}");
    assert!(
        text.contains("- gate of self/t: the daemon's config (/etc/x) changed"),
        "{text}"
    );
    assert!(Runs::of_rows(&rows, 50, 100).lines().is_empty());
    // Review r1's B5: one run that reached three addresses and two keel files is one run of each kind.
    let one = vec![row(
        "gate",
        &[
            "network: 10.0.0.1:443",
            "network: 10.0.0.2:443",
            "network: 10.0.0.3:22",
            "keel file scripts/keel-signers changed in the run's tree",
            "keel file scripts/gate.sh changed in the run's tree",
        ],
        &[],
    )];
    let text = Runs::of_rows(&one, 0, 100).lines();
    assert!(
        text.contains("- network: a connection off the machine: 1 run(s)."),
        "{text}"
    );
    assert!(
        text.contains("- a keel file changed in the run's tree: 1 run(s)."),
        "{text}"
    );
}

/// WHOLE CORE: the watch the daemon's self board holds tells the owner through the core's outbox, as
/// an FYI of the post kind `notice` (issue 100: the kind the Discord binding moves to the
/// announcement place, `courier/notices.rs::informs`; it was a DM Alert), and the run's `self.run`
/// row is in the ledger.
#[test]
fn through_the_core_the_owner_is_told_in_his_dm_and_the_row_is_written() {
    let config = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(config.path(), "[self]\n").unwrap();
    let path = config.path().to_path_buf();
    let r = crate::rsi::tests_pr::rig_on(
        crate::rsi::tests_tree::fixture(),
        theseus_protocol::rsi::SelfMode::Act,
        None,
        |cfg| cfg.config_file = Some(path.clone()),
    );
    let w = r.core.tools.self_pr.watch.clone();
    let tree = r.f.place.repo.clone();
    let run = w.begin(Begin {
        kind: "gate".into(),
        branch: Some("self/t".into()),
        tree: tree.clone(),
        command: "bash gate.sh".into(),
        mark: mark("gate"),
        pid: None,
        paths: w.paths(&r.f.place.state, None, Vec::new()),
    });
    std::fs::write(config.path(), "[self]\ninstall = \"any\"\n").unwrap();
    w.end(&run, Some(0));
    let told: Vec<_> = r
        .core
        .kernel
        .outbox_actions()
        .unwrap()
        .into_iter()
        .filter(|a| crate::outbox::kind_of(a) == "notice")
        .map(|a| crate::outbox::body_of(&a).clone())
        .filter(|b| {
            b["text"]
                .as_str()
                .is_some_and(|t| t.contains("touched something outside its own copy"))
        })
        .collect();
    assert_eq!(told.len(), 1, "{told:?}");
    assert_ne!(
        told[0]["quiet"], true,
        "posted as the other FYI notices are: {:?}",
        told[0]
    );
    assert_eq!(
        crate::owner_note::kind_of(told[0]["text"].as_str().unwrap()),
        Some(crate::owner_note::Kind::Fyi)
    );
    assert!(crate::owner_note::is_headed(
        told[0]["text"].as_str().unwrap()
    ));
    let rows = crate::rsi::join::rows_of(&r.core.store, &["self.run"])
        .unwrap()
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].data["view"], super::VIEW);
    assert_eq!(rows[0].data["tree"], tree.display().to_string());
    assert!(rows[0].data["reached"][0]
        .as_str()
        .unwrap()
        .starts_with("the daemon's config"));
}

fn wait_for<T>(mut f: impl FnMut() -> Option<T>) -> T {
    let t0 = Instant::now();
    loop {
        if let Some(t) = f() {
            return t;
        }
        assert!(t0.elapsed() < Duration::from_secs(20), "waited 20 s");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// WHOLE CORE, KEY (issue 99): a run through the daemon board's own launcher is bare and watched. It
/// sees root's files as this process does (no user namespace of its own), and when it changes the
/// daemon's config the owner is told at once and its `self.run` row names the run, its tree, its
/// command and what it reached.
#[test]
fn a_bare_run_through_the_boards_launcher_is_watched_end_to_end() {
    let config = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(config.path(), "[self]\n").unwrap();
    let path = config.path().to_path_buf();
    let r = crate::rsi::tests_pr::rig_on(
        crate::rsi::tests_tree::fixture(),
        theseus_protocol::rsi::SelfMode::Act,
        None,
        |cfg| cfg.config_file = Some(path.clone()),
    );
    r.core.tools.self_pr.set_launched();
    let place = r
        .core
        .tools
        .self_pr
        .place(&r.f.place.repo.to_string_lossy());
    let launcher = place
        .launcher()
        .unwrap()
        .expect("an attached board launches")
        .clone();
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let tree = crate::rsi::tree::Tree {
        slug: "t".into(),
        branch: "self/t".into(),
        dir: root.join("tree"),
        target: root.join("target"),
    };
    std::fs::create_dir_all(&tree.dir).unwrap();
    std::fs::create_dir_all(&tree.target).unwrap();
    let script = format!(
        "stat -c %u /bin/sh > root-owns; readlink /proc/self/ns/user > ns; echo '# a run was here' >> {}",
        config.path().display()
    );
    let log = root.join("run.log");
    let job = crate::rsi::launch::Job {
        kind: "gate",
        tree: &tree,
        argv: ["sh", "-c", script.as_str()]
            .map(std::ffi::OsString::from)
            .to_vec(),
        env: Vec::new(),
        log: &log,
        limit: Duration::from_secs(60),
    };
    assert_eq!(launcher.run_blocking(&place, &job).unwrap(), Some(0));
    let root_uid = std::os::unix::fs::MetadataExt::uid(&std::fs::metadata("/bin/sh").unwrap());
    let read = |f: &str| std::fs::read_to_string(tree.dir.join(f)).unwrap();
    assert_eq!(read("root-owns").trim(), root_uid.to_string());
    let ns = std::fs::read_link("/proc/self/ns/user").unwrap();
    assert_eq!(read("ns").trim(), ns.display().to_string());
    let rows = crate::rsi::join::rows_of(&r.core.store, &["self.run"])
        .unwrap()
        .unwrap();
    assert_eq!(rows.len(), 1, "{rows:?}");
    let row = &rows[0].data;
    assert_eq!(row["kind"], "gate");
    assert_eq!(row["branch"], "self/t");
    assert_eq!(row["tree"], tree.dir.display().to_string());
    assert_eq!(row["view"], "bare");
    assert!(
        row["command"].as_str().unwrap().starts_with("sh -c stat"),
        "{row}"
    );
    assert!(
        row["reached"][0]
            .as_str()
            .unwrap()
            .starts_with("the daemon's config"),
        "{row}"
    );
    assert_eq!(row["told"], row["reached"]);
    let told = r
        .core
        .kernel
        .outbox_actions()
        .unwrap()
        .into_iter()
        .filter(|a| crate::outbox::kind_of(a) == "notice")
        .filter(|a| {
            crate::outbox::body_of(a)["text"].as_str().is_some_and(|t| {
                t.contains("touched something outside its own copy") && t.contains("self/t")
            })
        })
        .count();
    assert_eq!(told, 1);
}

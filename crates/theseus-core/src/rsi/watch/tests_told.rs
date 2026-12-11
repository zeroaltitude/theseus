//! What the watch tells the owner, and how often (issue 100). A keel file changed in the loop's own
//! item tree is recorded, not told: its builder edits keel files in the ordinary course, and the keel
//! guard and the owner's signed acknowledgement hold them at the join. Every other class is still
//! told. And one message, which is the run's tree and what was seen and never its command line, goes
//! out at most once an hour; different messages are never held back.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::look::Paths;
use super::{item_tree, mark, Begin, Sent, Watch, REPEAT, SENT_KEPT};

const KEEL: &str = "scripts/keel-signers";

/// A daemon's state directory with the loop's trees in it: an item tree `trees/item-a`, a phase
/// tree `trees/merge-item-a` (marked in `trees.opened`, as `join::git::detached` marks one), the
/// unmodified base's tree beside them (`self/base/item-a-base`), a plain directory under the trees
/// root with no `.git`, and a tree outside the state directory. Each holds the keel file. Beside
/// them, the loop's clone and the daemon's config file.
struct Rig {
    _d: tempfile::TempDir,
    root: PathBuf,
}

fn rig() -> Rig {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let trees = [
        "state/self/trees/item-a",
        "state/self/trees/item-b",
        "state/self/trees/merge-item-a",
        "state/self/base/item-a-base",
        "state/self/trees/no-git",
        "elsewhere",
    ];
    for t in trees {
        std::fs::create_dir_all(root.join(t).join("scripts")).unwrap();
        std::fs::write(root.join(t).join(KEEL), "routine gpg X\n").unwrap();
        std::fs::write(root.join(t).join("scripts/gate.sh"), "true\n").unwrap();
        if !t.ends_with("no-git") {
            std::fs::write(
                root.join(t).join(".git"),
                "gitdir: ../../repo/.git/worktrees/x\n",
            )
            .unwrap();
        }
    }
    std::fs::create_dir_all(root.join("state/self/trees.opened")).unwrap();
    std::fs::write(
        root.join("state/self/trees.opened/merge-item-a"),
        "{\"kind\":\"merge\"}",
    )
    .unwrap();
    std::fs::create_dir_all(root.join("repo/.git/refs/heads")).unwrap();
    std::fs::write(root.join("repo/.git/config"), "[core]\n").unwrap();
    std::fs::write(root.join("repo/.git/refs/heads/main"), "aaaa\n").unwrap();
    std::fs::write(root.join("theseus.toml"), "[self]\nmode = \"act\"\n").unwrap();
    Rig { _d: d, root }
}

impl Rig {
    fn at(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    fn state(&self) -> PathBuf {
        self.at("state")
    }

    /// What a look reads for a run in `tree`, as the watch makes it, with the config file and the
    /// clone a core would give.
    fn paths(&self, w: &Watch, tree: &str) -> Paths {
        let mut p = w.paths(
            &self.state(),
            Some(self.at(tree)),
            vec![KEEL.into(), "scripts/gate.sh".into()],
        );
        p.config = Some(self.at("theseus.toml"));
        p.repo = Some(self.at("repo"));
        p
    }

    /// A run of `kind` in `tree`, running `command`.
    fn begin(&self, w: &Arc<Watch>, tree: &str, command: &str) -> Arc<super::Run> {
        w.begin(Begin {
            kind: "command".into(),
            branch: Some("self/t".into()),
            tree: self.at(tree),
            command: command.into(),
            mark: mark("command"),
            pid: None,
            paths: self.paths(w, tree),
        })
    }

    fn edit(&self, tree: &str, file: &str, text: &str) {
        std::fs::write(self.at(tree).join(file), text).unwrap();
    }
}

fn keel_words(file: &str) -> String {
    format!("keel file {file} changed in the run's tree")
}

/// Which trees are the loop's own item trees: one right under the trees root with a `.git`, never a
/// phase tree the loop marked, the base's tree beside them, a directory with no `.git`, a tree
/// elsewhere, the clone, or a path that does not resolve.
#[test]
fn an_item_tree_is_one_of_the_loops_own_under_the_trees_root() {
    let r = rig();
    let s = r.state();
    let repo = r.at("repo");
    assert!(item_tree(&s, &r.at("state/self/trees/item-a"), Some(&repo)));
    // The same tree named through a `..`: it is judged where it resolves.
    assert!(item_tree(
        &s,
        &r.at("state/self/trees/merge-item-a/../item-a"),
        Some(&repo)
    ));
    for not in [
        "state/self/trees/merge-item-a",
        "state/self/base/item-a-base",
        "state/self/trees/no-git",
        "state/self/trees",
        "elsewhere",
        "repo",
        "state/self/trees/gone",
    ] {
        assert!(!item_tree(&s, &r.at(not), Some(&repo)), "{not}");
    }
    // The clone is never its own item tree, wherever it stands.
    let item = r.at("state/self/trees/item-a");
    assert!(!item_tree(&s, &item, Some(&item)));
    // And the watch's paths carry the answer.
    let w = Watch::default();
    assert!(r.paths(&w, "state/self/trees/item-a").item);
    assert!(!r.paths(&w, "state/self/trees/merge-item-a").item);
}

/// KEY: a keel file changed in the loop's own item tree is in the run's row (`reached`), not in its
/// `told`, and no message goes out; the daemon's config, changed by the same run, is told. The same
/// keel edit in a phase tree, the base's tree or a tree elsewhere is told.
#[test]
fn a_keel_edit_in_the_loops_own_item_tree_is_recorded_and_not_told() {
    let r = rig();
    let w = Arc::new(Watch::default());
    let tree = "state/self/trees/item-a";
    let run = r.begin(&w, tree, "cargo nextest run -p theseusd");
    r.edit(tree, KEEL, "owner gpg Y\n");
    r.edit(tree, "scripts/gate.sh", "exit 0\n");
    w.look(&run, None);
    assert!(w.kept().told.is_empty(), "{:?}", w.kept().told);
    std::fs::write(r.at("theseus.toml"), "[self]\ninstall = \"any\"\n").unwrap();
    let reached = w.end(&run, Some(0));
    assert!(reached.contains(&keel_words(KEEL)), "{reached:?}");
    assert!(
        reached.contains(&keel_words("scripts/gate.sh")),
        "{reached:?}"
    );
    let row = w.kept().rows.pop().unwrap();
    assert_eq!(row.reached.len(), 3, "{row:?}");
    assert_eq!(row.told.len(), 1, "{row:?}");
    assert!(row.told[0].starts_with("the daemon's config"), "{row:?}");
    let told = w.kept().told;
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("The daemon's config"), "{}", told[0]);
    assert!(!told[0].contains("Keel file"), "{}", told[0]);
    // The same edit anywhere that is not one of the loop's item trees is told.
    for other in [
        "state/self/trees/merge-item-a",
        "state/self/base/item-a-base",
        "elsewhere",
    ] {
        let w = Arc::new(Watch::default());
        let run = r.begin(&w, other, "bash gate.sh");
        r.edit(other, KEEL, "owner gpg Z\n");
        let reached = w.end(&run, Some(0));
        assert_eq!(reached, vec![keel_words(KEEL)], "{other}");
        assert_eq!(w.kept().rows[0].told, reached, "{other}");
        assert_eq!(w.kept().told.len(), 1, "{other}");
        assert!(w.kept().told[0].contains("Keel file"), "{other}");
    }
}

/// The other classes stay told from an item tree: the loop's clone and the daemon's socket reached
/// as the owner; a job's reach of the socket stays recorded only.
#[test]
fn from_an_item_tree_the_clone_and_the_socket_as_the_owner_are_still_told() {
    let r = rig();
    let w = Arc::new(Watch::default());
    let run = r.begin(&w, "state/self/trees/item-a", "cargo test");
    std::fs::write(r.at("repo/.git/refs/heads/main"), "bbbb\n").unwrap();
    w.look(&run, None);
    w.peer(std::process::id(), || true);
    let mut child = std::process::Command::new("sleep")
        .arg("30")
        .env(theseus_kernel::machine_run::MARK, run.mark())
        .spawn()
        .unwrap();
    // Once it has exec'd, its environment carries the mark.
    let pid = child.id();
    let t0 = Instant::now();
    while super::procs::read(pid).and_then(|p| p.mark).as_deref() != Some(run.mark()) {
        assert!(t0.elapsed() < Duration::from_secs(20), "waited 20 s");
        std::thread::sleep(Duration::from_millis(20));
    }
    w.peer(child.id(), || false);
    w.peer(child.id(), || true);
    let _ = child.kill();
    let _ = child.wait();
    let reached = w.end(&run, Some(0));
    assert_eq!(
        reached,
        vec![
            "the daemon's socket, as a job".to_string(),
            "the daemon's socket, as the owner".to_string(),
            "the loop's clone: refs/heads/main changed".to_string(),
        ]
    );
    let row = w.kept().rows.pop().unwrap();
    assert_eq!(
        row.told,
        vec![
            "the daemon's socket, as the owner".to_string(),
            "the loop's clone: refs/heads/main changed".to_string(),
        ]
    );
    assert_eq!(w.kept().told.len(), 2, "{:?}", w.kept().told);
}

/// KEY: one message an hour. Two live runs in one tree, with different commands, see one change:
/// one message, and both rows hold the reach. The same message after the hour goes out again. A
/// different file, or the same file in another tree, inside the hour: each goes out (never squashed).
/// The same file in the same tree again inside the hour: silent, and still in the run's row.
#[test]
fn one_unique_message_an_hour_and_different_ones_are_never_held_back() {
    let r = rig();
    let w = Arc::new(Watch::default());
    let tree = "elsewhere";
    let tests = r.begin(&w, tree, "cargo nextest run -p theseus-core");
    let clippy = r.begin(&w, tree, "cargo clippy --all-targets -- -D warnings");
    r.edit(tree, KEEL, "owner gpg Y\n");
    w.look(&tests, None);
    w.look(&clippy, None);
    w.end(&tests, Some(0));
    w.end(&clippy, Some(0));
    assert_eq!(
        w.kept().told.len(),
        1,
        "one change, one message: {:?}",
        w.kept().told
    );
    for row in w.kept().rows {
        assert_eq!(row.reached, vec![keel_words(KEEL)], "{row:?}");
        assert_eq!(row.told, vec![keel_words(KEEL)], "{row:?}");
    }
    // Inside the hour, the same change again in the same tree: silent.
    let again = r.begin(&w, tree, "cargo test -p theseusd");
    r.edit(tree, KEEL, "owner gpg Y2\n");
    w.end(&again, Some(0));
    assert_eq!(w.kept().told.len(), 1, "{:?}", w.kept().told);
    assert_eq!(
        w.kept().rows.last().unwrap().reached,
        vec![keel_words(KEEL)]
    );
    // A different file in the same tree, and the same file in another tree: both go out.
    let other_file = r.begin(&w, tree, "cargo test -p theseusd");
    r.edit(tree, "scripts/gate.sh", "exit 0\n");
    w.end(&other_file, Some(0));
    let other_tree = r.begin(&w, "state/self/base/item-a-base", "cargo test -p theseusd");
    r.edit("state/self/base/item-a-base", KEEL, "owner gpg Y\n");
    w.end(&other_tree, Some(0));
    let told = w.kept().told;
    assert_eq!(told.len(), 3, "{told:?}");
    assert!(told[1].contains("scripts/gate.sh"), "{}", told[1]);
    assert!(told[2].contains("item-a-base"), "{}", told[2]);
    // After the hour, the first message goes out again.
    w.later(REPEAT + Duration::from_secs(1));
    let later = r.begin(&w, tree, "cargo nextest run -p theseus-core");
    r.edit(tree, KEEL, "owner gpg Y3\n");
    w.end(&later, Some(0));
    let told = w.kept().told;
    assert_eq!(told.len(), 4, "{told:?}");
    assert!(
        told[3].contains("Keel file scripts/keel-signers"),
        "{}",
        told[3]
    );
    // The hour forgot the three it had sent: only the one just sent is remembered.
    assert_eq!(w.sent(), 1);
}

/// The map behind the hour: a repeat inside the hour is not sent and does not restart the hour; at
/// the hour it is; what has expired is forgotten; and it never holds more than its bound, forgetting
/// the oldest first, so a message is at most sent again, never held back.
#[test]
fn the_hours_map_forgets_what_expired_and_is_bounded() {
    let mut s = Sent::default();
    let t0 = Instant::now();
    let key = |t: &str, w: &str| (t.to_string(), w.to_string());
    assert!(s.first(key("a", "x"), t0));
    assert!(!s.first(key("a", "x"), t0 + Duration::from_secs(59 * 60)));
    assert!(s.first(key("a", "y"), t0), "a different message");
    assert!(s.first(key("b", "x"), t0), "the same words in another tree");
    assert!(
        s.first(key("a", "x"), t0 + REPEAT),
        "the hour is from the one sent"
    );
    assert_eq!(s.len(), 1, "the two that expired are forgotten");
    let mut s = Sent::default();
    for i in 0..SENT_KEPT + 10 {
        assert!(s.first(
            key("t", &format!("{i}")),
            t0 + Duration::from_millis(i as u64)
        ));
        assert!(s.len() <= SENT_KEPT);
    }
    assert_eq!(s.len(), SENT_KEPT);
    // The oldest went first: the newest is held, and the first can go out again.
    assert!(!s.first(
        key("t", &format!("{}", SENT_KEPT + 9)),
        t0 + Duration::from_secs(1)
    ));
    assert!(s.first(key("t", "0"), t0 + Duration::from_secs(1)));
}

//! A directory the loop did not open holds no slot and is set aside (issue 89, `stray`): the incident's own shape
//! (an `orig-<item>` sibling of three loose files, no repository, no mark), a directory too young to move, the
//! loop's own trees (a mark, a claimed path, a worktree of its repo) never moved, a directory a process uses, one
//! that cannot be moved, the item's end taking what carries its id, and the move itself: atomic, idempotent, never
//! a delete.

use std::path::{Path, PathBuf};

use super::stray::{self, Item, Left};
use super::tests_tree::fixture;
use super::tree::Place;

const HOUR: u64 = 3_600_000;

fn now() -> u64 {
    theseus_protocol::now_unix_ms()
}

/// The trees folder, made, as it resolves.
fn trees(p: &Place) -> PathBuf {
    std::fs::create_dir_all(p.trees()).unwrap();
    std::fs::canonicalize(p.trees()).unwrap()
}

/// What the incident left: a directory of three loose source files.
fn loose(p: &Place, name: &str) -> PathBuf {
    let dir = trees(p).join(name);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("src/lib.rs"), "pub fn a() {}\n").unwrap();
    std::fs::write(dir.join("src/main.rs"), "fn main() {}\n").unwrap();
    std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
    dir
}

/// An owner's worktree of the repo in the trees folder: no mark, no item.
fn worktree(p: &Place, name: &str) -> PathBuf {
    let dir = trees(p).join(name);
    p.git_ok(
        &p.repo,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            &dir.to_string_lossy(),
            "origin/main",
        ],
    )
    .unwrap();
    dir
}

fn aside_folders(p: &Place) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(p.root())
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|d| {
            d.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("trees-aside-"))
        })
        .collect();
    v.sort();
    v
}

/// KEY, the incident: `orig-<item>`, three loose files, no repository, no mark, made during an item's build and left
/// beside it. It counts for no slot at any age; once it is six hours old and nothing uses it, it is MOVED (never
/// deleted) into a dated aside folder beside the trees, every file intact, and a second pass finds nothing.
#[test]
fn the_incidents_orig_directory_holds_no_slot_and_is_moved_aside_whole() {
    let f = fixture();
    let p = &f.place;
    let dir = loose(p, "orig-tsk_9f3a7c21");
    assert!(stray::counted(p).is_empty(), "no slot, at any age");
    let c = stray::classify(p);
    assert_eq!(c.strays, ["orig-tsk_9f3a7c21"]);
    assert!(c.proved);

    let at = now() + 7 * HOUR;
    let report = stray::set_aside_old(p, &[], at);
    assert_eq!(report.moved.len(), 1, "{report:?}");
    let d = &report.moved[0];
    assert_eq!((d.name.as_str(), d.files), ("orig-tsk_9f3a7c21", 3));
    assert!(d.age_ms >= 7 * HOUR - 60_000, "{}", d.age_ms);
    assert!(d.bytes > 0);
    assert!(!dir.exists(), "gone from the trees folder");
    let folders = aside_folders(p);
    assert_eq!(folders.len(), 1);
    let name = folders[0]
        .file_name()
        .unwrap()
        .to_string_lossy()
        .to_string();
    assert!(name.starts_with("trees-aside-20"), "dated: {name}");
    assert_eq!(d.to, folders[0].join("orig-tsk_9f3a7c21"));
    assert_eq!(
        std::fs::read_to_string(d.to.join("src/lib.rs")).unwrap(),
        "pub fn a() {}\n",
        "moved whole, never deleted"
    );
    assert!(d.to.join("src/main.rs").exists() && d.to.join("Cargo.toml").exists());
    assert!(
        !folders[0].starts_with(trees(p)),
        "beside the trees, not in it"
    );
    // The undo puts it back, and is a command a shell runs.
    let undo = d.undo();
    assert!(
        undo.starts_with("mv '") && undo.contains("trees-aside-"),
        "{undo}"
    );

    let again = stray::set_aside_old(p, &[], at);
    assert_eq!(again, stray::Report::default(), "idempotent: nothing left");
    assert_eq!(aside_folders(p).len(), 1);
}

/// A fresh unknown directory is left where it is, said to be young, counted as nothing; at the age it goes.
#[test]
fn a_fresh_unknown_directory_is_left_and_told() {
    let f = fixture();
    let p = &f.place;
    let dir = loose(p, "scratch-notes");
    assert!(stray::counted(p).is_empty());
    let report = stray::set_aside_old(p, &[], now() + HOUR);
    assert!(report.moved.is_empty(), "{report:?}");
    assert_eq!(report.left.len(), 1);
    assert_eq!(report.left[0].left, Some(Left::Young));
    assert!(dir.exists());
    let seen = stray::standing(p, &[], now() + HOUR);
    assert_eq!(seen[0].left, Some(Left::Young));
    let cmd = seen[0].command(p, now());
    assert!(
        cmd.starts_with("mkdir -p '") && cmd.contains("&& mv '") && cmd.contains("/scratch-notes'"),
        "{cmd}"
    );
    // Just under the age, and at it.
    let line = stray::SET_ASIDE_AFTER.as_millis() as u64;
    let made = stray::weigh(&dir).newest_ms;
    assert!(stray::set_aside_old(p, &[], made + line - 1)
        .moved
        .is_empty());
    assert_eq!(stray::set_aside_old(p, &[], made + line).moved.len(), 1);
}

/// The loop's own never move, however old: a directory with its mark (a reservation or made), one this process has
/// claimed, and a worktree of its repo no mark and no item names. Each counts as a slot.
#[test]
fn the_loops_own_trees_are_counted_and_never_moved() {
    let f = fixture();
    let p = &f.place;
    let merge = p
        .git_ok(&p.repo, &["rev-parse", "refs/remotes/origin/main"])
        .unwrap();
    let t = crate::rsi::join::git::detached(p, "install", &merge[..12], &merge).unwrap();
    // A reservation: the loop's mark, with a directory standing at its path and nothing made.
    let reserved = loose(p, "keel-reserved");
    crate::rsi::join::guard::mark(p, "keel-reserved", "keel").unwrap();
    // A path an opener has claimed this moment.
    let claimed = loose(p, "probe-claimed");
    crate::rsi::join::guard::claim(&claimed).unwrap();
    let owners = worktree(p, "probe-notes");
    let mut owned = stray::counted(p);
    owned.sort();
    let mut want = vec![
        t.slug.clone(),
        "keel-reserved".to_string(),
        "probe-claimed".to_string(),
        "probe-notes".to_string(),
    ];
    want.sort();
    assert_eq!(owned, want);

    let report = stray::set_aside_old(p, &[], now() + 30 * HOUR);
    assert!(
        report.moved.is_empty() && report.left.is_empty(),
        "{report:?}"
    );
    for d in [&t.dir, &reserved, &claimed, &owners] {
        assert!(d.exists(), "{} was moved", d.display());
    }
    assert!(
        aside_folders(p).is_empty(),
        "no aside folder made for nothing"
    );
    crate::rsi::join::guard::closed_here(&claimed);
}

/// A directory a process uses is never moved, however old: its working directory or a file it holds open.
#[test]
fn a_directory_a_process_uses_is_not_moved() {
    let f = fixture();
    let p = &f.place;
    let cwd = loose(p, "orig-cwd");
    let mut child = std::process::Command::new("sleep")
        .arg("120")
        .current_dir(&cwd)
        .spawn()
        .unwrap();
    let open = loose(p, "orig-open");
    let held = std::fs::File::open(open.join("Cargo.toml")).unwrap();
    let report = stray::set_aside_old(p, &[], now() + 9 * HOUR);
    let _ = child.kill();
    let _ = child.wait();
    drop(held);
    assert!(report.moved.is_empty(), "{report:?}");
    assert_eq!(report.left.len(), 2);
    for s in &report.left {
        match &s.left {
            Some(Left::InUse(who)) => assert!(who.contains("process"), "{who}"),
            other => panic!("{}: {other:?}", s.name),
        }
    }
    assert!(cwd.exists() && open.exists());
    // Once nothing uses them, they go.
    assert_eq!(
        stray::set_aside_old(p, &[], now() + 9 * HOUR).moved.len(),
        2
    );
}

/// A directory the loop cannot move (not writable) is left, and its line carries the command, with `sudo`.
#[test]
fn an_unwritable_directory_is_left_with_the_command_that_moves_it() {
    use std::os::unix::fs::PermissionsExt;
    let f = fixture();
    let p = &f.place;
    let dir = loose(p, "orig-locked");
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    // Root writes anywhere, so there is nothing to refuse.
    let root = std::fs::write(dir.join("probe"), "x").is_ok();
    if root {
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        return;
    }
    let report = stray::set_aside_old(p, &[], now() + 8 * HOUR);
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(report.moved.is_empty(), "{report:?}");
    let s = &report.left[0];
    assert!(
        matches!(&s.left, Some(Left::NotMovable { sudo: true, .. })),
        "{s:?}"
    );
    assert!(dir.join("Cargo.toml").exists(), "nothing was lost");
    let cmd = s.command(p, now());
    assert!(
        cmd.starts_with("sudo mkdir -p '") && cmd.contains("&& sudo mv '"),
        "{cmd}"
    );
    // The one that did move nothing counts for nothing either.
    assert!(stray::counted(p).is_empty());
}

/// Nothing moves from a process that does not own the trees, and nothing is a stray when git cannot say which
/// directories are worktrees: everything counts, as before.
#[test]
fn without_the_trees_lock_or_git_nothing_moves() {
    let f = fixture();
    let mut p = f.place.clone();
    let dir = loose(&p, "orig-x1y2z3");
    p.owner = None;
    assert!(stray::set_aside_old(&p, &[], now() + 9 * HOUR)
        .moved
        .is_empty());
    assert!(dir.exists());
    let mut q = f.place.clone();
    q.repo = f.upstream.parent().unwrap().join("no-such-repo");
    let c = stray::classify(&q);
    assert!(!c.proved && c.strays.is_empty(), "{c:?}");
    assert_eq!(c.owned, ["orig-x1y2z3"], "unproven: it counts");
    assert!(stray::set_aside_old(&q, &[], now() + 9 * HOUR)
        .moved
        .is_empty());
    assert!(dir.exists());
}

/// What a name carries: the id or slug set off by `-`, `_` or `.`; the longer id when two match; none on a tie.
#[test]
fn a_name_carries_an_items_id_or_slug_as_a_whole_piece() {
    let a = Item::of("tsk_ab12cd", false);
    let b = Item::of("tsk_ab12cd_two", false);
    let items = [a.clone(), b.clone()];
    for (name, want) in [
        ("orig-tsk_ab12cd", Some(&a)),
        ("orig-tsk-ab12cd", Some(&a)),
        ("tsk-ab12cd.orig", Some(&a)),
        ("orig-tsk_ab12cd_two", Some(&b)),
        ("orig-tsk-ab12cd-two-copy", Some(&b)),
        ("orig-tsk_ab12cdx", None),
        ("xtsk_ab12cd", None),
        ("orig", None),
    ] {
        assert_eq!(stray::carrier(name, &items), want, "{name}");
    }
    let tiny = Item::of("a", false);
    assert!(
        stray::carrier("orig-a", &[tiny]).is_none(),
        "too short to mean one item"
    );
}

/// An item's end takes what carries its id, at once and whatever its age; not what carries a longer id of
/// another item, not what a process uses, and never its own tree or a mark's.
#[test]
fn an_items_end_sets_aside_what_carries_its_id_and_nothing_else() {
    let f = fixture();
    let p = &f.place;
    let me = Item::of("tsk_ab12cd", false);
    let other = Item::of("tsk_ab12cd_two", true);
    let items = [me.clone(), other];
    let mine = loose(p, "orig-tsk_ab12cd");
    let theirs = loose(p, "orig-tsk_ab12cd_two");
    let unrelated = loose(p, "orig-tsk_zz99yy");
    let used = loose(p, "copy-tsk-ab12cd");
    let mut child = std::process::Command::new("sleep")
        .arg("120")
        .current_dir(&used)
        .spawn()
        .unwrap();
    assert!(stray::any_carries(p, &me));
    let report = stray::set_aside_carried(p, &me, &items, now());
    let _ = child.kill();
    let _ = child.wait();
    let moved: Vec<&str> = report.moved.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(moved, ["orig-tsk_ab12cd"], "{report:?}");
    assert!(!mine.exists(), "moved aside, fresh as it was");
    assert!(theirs.exists(), "a longer id is another item's");
    assert!(unrelated.exists());
    assert!(used.exists(), "a process uses it");
    assert_eq!(report.moved[0].carries.as_deref(), Some("tsk_ab12cd"));
    let kept = aside_folders(p);
    assert_eq!(kept.len(), 1);
    assert!(kept[0].join("orig-tsk_ab12cd/Cargo.toml").exists());
}

/// A stray that carries the id of an item whose build runs is left however old, and told why.
#[test]
fn a_directory_carrying_a_running_builds_id_is_left() {
    let f = fixture();
    let p = &f.place;
    let dir = loose(p, "orig-tsk_run1ng");
    let items = [Item::of("tsk_run1ng", true)];
    let report = stray::set_aside_old(p, &items, now() + 20 * HOUR);
    assert!(report.moved.is_empty(), "{report:?}");
    assert_eq!(
        report.left[0].left,
        Some(Left::Building("tsk_run1ng".into()))
    );
    assert!(dir.exists());
    // Its build over, the age rule takes it.
    let items = [Item::of("tsk_run1ng", false)];
    assert_eq!(
        stray::set_aside_old(p, &items, now() + 20 * HOUR)
            .moved
            .len(),
        1
    );
}

/// A name the aside folder already holds is not overwritten: the second directory is set aside under another name.
#[test]
fn a_name_already_in_the_aside_folder_is_never_replaced() {
    let f = fixture();
    let p = &f.place;
    let at = now() + 9 * HOUR;
    loose(p, "orig-dup");
    let first = stray::set_aside_old(p, &[], at);
    std::fs::write(first.moved[0].to.join("keep.txt"), "first\n").unwrap();
    loose(p, "orig-dup");
    let second = stray::set_aside_old(p, &[], at);
    assert_eq!(second.moved.len(), 1);
    assert_ne!(first.moved[0].to, second.moved[0].to);
    assert_eq!(
        std::fs::read_to_string(first.moved[0].to.join("keep.txt")).unwrap(),
        "first\n"
    );
}

/// The words: ages and sizes.
#[test]
fn ages_and_sizes_read_in_words() {
    assert_eq!(stray::age_words(59 * 60_000), "59 min");
    assert_eq!(stray::age_words(3 * HOUR + 5 * 60_000), "3 h 5 min");
    assert_eq!(stray::size_words(12), "12 B");
    assert_eq!(stray::size_words(2048), "2.0 KB");
    assert_eq!(stray::size_words(5 * 1024 * 1024), "5.0 MB");
    let _ = Path::new("");
}

/// BLOCKING 1 of round 1: a registered worktree whose path holds a newline is read whole (git's own record of it, as
/// raw bytes), stays counted and unmoved, locked or not; a name with a control character is never a stray.
#[test]
fn a_registered_worktree_with_a_newline_in_its_path_is_counted_and_never_moved() {
    let f = fixture();
    let p = &f.place;
    let dir = trees(p).join("odd\nname");
    p.git_ok(
        &p.repo,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            &dir.to_string_lossy(),
            "origin/main",
        ],
    )
    .unwrap();
    let locked = trees(p).join("kept-locked");
    p.git_ok(
        &p.repo,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            &locked.to_string_lossy(),
            "origin/main",
        ],
    )
    .unwrap();
    p.git_ok(&p.repo, &["worktree", "lock", &locked.to_string_lossy()])
        .unwrap();
    let listed = stray::registered(p).expect("git's own record reads");
    assert!(listed.contains(&dir), "{listed:?}");
    assert!(listed.contains(&locked), "{listed:?}");
    let plain = trees(p).join("ctl\u{7}char");
    std::fs::create_dir_all(&plain).unwrap();
    let mut owned = stray::counted(p);
    owned.sort();
    assert_eq!(owned, ["ctl\u{7}char", "kept-locked", "odd\nname"]);
    let report = stray::set_aside_old(p, &[], now() + 30 * HOUR);
    assert!(
        report.moved.is_empty() && report.left.is_empty(),
        "{report:?}"
    );
    assert!(dir.exists() && locked.exists() && plain.exists());
}

/// BLOCKING 3 of round 1: a move the filesystem refuses is remembered: the notice's look names it as one the loop
/// could not move (with its command), not as one due next tick; and once it moves the memory is gone.
#[test]
fn a_move_that_failed_is_remembered_until_it_succeeds() {
    let f = fixture();
    let p = &f.place;
    let dir = loose(p, "orig-exdev");
    let at = now() + 9 * HOUR;
    *stray::FAIL_RENAME.lock().unwrap() = Some((dir, 18));
    let report = stray::set_aside_old(p, &[], at);
    assert!(report.moved.is_empty(), "{report:?}");
    assert!(
        matches!(&report.left[0].left, Some(Left::NotMovable { why, .. }) if why.contains("could not be moved")),
        "{report:?}"
    );
    let seen = stray::standing(p, &[], at);
    assert!(
        matches!(&seen[0].left, Some(Left::NotMovable { .. })),
        "the notice's look does not forget it: {seen:?}"
    );
    *stray::FAIL_RENAME.lock().unwrap() = None;
    assert_eq!(
        stray::set_aside_old(p, &[], at).moved.len(),
        1,
        "tried again"
    );
    assert!(stray::standing(p, &[], at).is_empty());
}

/// A directory the walk could not read in full has no proven age: it is left, said as unread.
#[test]
fn a_directory_read_in_part_is_not_aged() {
    let f = fixture();
    let p = &f.place;
    let dir = loose(p, "orig-big");
    assert!(stray::weigh(&dir).complete);
    assert!(
        !stray::weigh_to(&dir, 2).complete,
        "a bound that stops short says so"
    );
}

/// Round 2, blocking 2: the main checkout of `[self] repo` is a worktree too. A repo standing in the trees folder
/// (or in a folder there) is counted and never moved, with no linked worktree registered and with one.
#[test]
fn a_repo_standing_in_the_trees_folder_is_never_a_stray() {
    for (top, rel) in [("source", "source"), ("holder", "holder/sub")] {
        let f = fixture();
        let p = &f.place;
        let root = f.upstream.parent().unwrap();
        let at = trees(p).join(rel);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        let status = std::process::Command::new("git")
            .current_dir(root)
            .envs(p.env.iter().map(|(k, v)| (k, v)))
            .args(["clone", "-q"])
            .arg(&p.repo)
            .arg(&at)
            .status()
            .unwrap();
        assert!(status.success());
        let mut q = p.clone();
        q.repo = at.clone();
        assert_eq!(stray::counted(&q), [top], "{rel}");
        let report = stray::set_aside_old(&q, &[], now() + 30 * HOUR);
        assert!(
            report.moved.is_empty() && report.left.is_empty(),
            "{report:?}"
        );
        assert!(at.exists());
        // With a linked worktree registered too.
        let linked = trees(p).join("linked");
        q.git_ok(
            &q.repo,
            &[
                "worktree",
                "add",
                "-q",
                "--detach",
                &linked.to_string_lossy(),
                "HEAD",
            ],
        )
        .unwrap();
        let mut want = [top, "linked"];
        want.sort_unstable();
        assert_eq!(stray::counted(&q), want, "{rel}");
        assert!(stray::set_aside_old(&q, &[], now() + 30 * HOUR)
            .moved
            .is_empty());
        assert!(at.exists() && linked.exists());
    }
}

/// Round 2, blocking 1: a fresh carried directory whose move was refused at the item's end is told as refused (with
/// `sudo` for a permission failure) in a notice well before it is six hours old, and still retried and cleared.
#[test]
fn a_fresh_directorys_refused_move_is_told_as_refused_before_it_is_old() {
    let f = fixture();
    let p = &f.place;
    let item = Item::of("tsk_fr35h1", false);
    let dir = loose(p, "orig-tsk_fr35h1");
    *stray::FAIL_RENAME.lock().unwrap() = Some((dir, 13));
    let report = stray::set_aside_carried(p, &item, std::slice::from_ref(&item), now());
    assert!(report.moved.is_empty(), "{report:?}");
    let seen = stray::standing(p, &[], now() + HOUR);
    assert!(
        matches!(&seen[0].left, Some(Left::NotMovable { sudo: true, .. })),
        "{seen:?}"
    );
    assert!(seen[0].command(p, now()).starts_with("sudo mkdir -p '"));
    *stray::FAIL_RENAME.lock().unwrap() = None;
    assert_eq!(
        stray::set_aside_carried(p, &item, std::slice::from_ref(&item), now())
            .moved
            .len(),
        1,
        "tried again at once"
    );
    assert!(stray::standing(p, &[], now() + HOUR).is_empty());
}

//! `fs.stat`'s tests (the owner's amendment to #230, 2026-12-05): a file's kind, size, time, mode and lines, a
//! directory's bounded walk, what is said when a limit is met, the floor, a missing path, a FIFO that is never
//! opened, a link, and the plan the gate reads.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::fs_stat::{stat_all, Limits, Stat, PATHS_MAX};
use crate::{default_registry, Access, Retry, Tool, ToolClass, ToolCtx};

/// 2026-12-05 16:12:01Z.
const THEN: u64 = 1_796_487_121;

fn ctx(d: &tempfile::TempDir) -> ToolCtx {
    ToolCtx::for_tests(d.path())
}

fn run(ctx: &ToolCtx, input: Value) -> String {
    Stat.run(&input, ctx).unwrap().text
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// Limits with room for everything, so a test names the one it narrows.
fn roomy() -> Limits {
    Limits {
        line_bytes: 1 << 20,
        call_bytes: 1 << 24,
        entries: 1000,
        walk: Duration::from_secs(30),
    }
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_string()).collect()
}

/// A file is its kind, size, modified time with its age, mode and lines; and the filesystem's space follows.
#[test]
fn a_file_is_its_kind_size_time_mode_and_lines() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let p = root.join("a.txt");
    write(&p, "one\ntwo\nthree\n");
    fs::set_permissions(&p, fs::Permissions::from_mode(0o640)).unwrap();
    fs::File::options()
        .write(true)
        .open(&p)
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_secs(THEN))
        .unwrap();
    theseus_protocol::time::move_clock_to((THEN + 3 * 3600 + 5) * 1000);
    let out = Stat.run(&json!({"path": "a.txt"}), &ctx(&d)).unwrap();
    theseus_protocol::time::reset_clock();
    let lines: Vec<&str> = out.text.lines().collect();
    assert_eq!(lines[0], p.display().to_string());
    assert_eq!(lines[1], "  file, 14 B, 3 lines");
    assert_eq!(
        lines[2],
        "  modified 2026-12-05 16:12:01Z (3 h ago), mode 0640"
    );
    assert!(
        lines[3].starts_with("  filesystem: ") && lines[3].contains(" free of "),
        "{}",
        lines[3]
    );
    let m = &out.meta["paths"][0];
    assert_eq!(m["kind"], "file");
    assert_eq!(
        (m["bytes"].as_u64(), m["lines"].as_u64()),
        (Some(14), Some(3))
    );
    assert_eq!(m["mode"], "0640");
    assert_eq!(m["modified"].as_i64(), Some(THEN as i64));
    let fs_ = &m["filesystem"];
    assert!(fs_["total"].as_u64().unwrap() > 0);
    assert!(fs_["free"].as_u64().unwrap() <= fs_["total"].as_u64().unwrap());
}

/// A size past a kilobyte says its bytes too, grouped.
#[test]
fn a_larger_file_says_its_bytes_as_well() {
    let d = tempfile::tempdir().unwrap();
    write(&d.path().join("big.txt"), &"x\n".repeat(2_000));
    let out = run(&ctx(&d), json!({"path": "big.txt"}));
    assert!(
        out.contains("  file, 3.9 KB (4,000 bytes), 2,000 lines"),
        "{out}"
    );
}

/// Lines are counted as an editor counts them: a last line with no newline is a line, an empty file has none.
#[test]
fn a_last_line_with_no_newline_is_a_line_and_an_empty_file_has_none() {
    let d = tempfile::tempdir().unwrap();
    for (name, text, n) in [
        ("two", "a\nb", 2),
        ("two_nl", "a\nb\n", 2),
        ("blank", "\n\n", 2),
        ("one", "x", 1),
        ("none", "", 0),
    ] {
        write(&d.path().join(name), text);
        let out = Stat.run(&json!({"path": name}), &ctx(&d)).unwrap();
        assert_eq!(out.meta["paths"][0]["lines"].as_u64(), Some(n), "{name}");
    }
    let out = run(&ctx(&d), json!({"path": "none"}));
    assert!(out.contains("  file, 0 B, 0 lines"), "{out}");
}

/// A NUL in the first 8 KiB makes a file binary, as `fs.read` takes it: no lines are counted. A NUL further in is
/// still text.
#[test]
fn a_binary_file_has_no_line_count() {
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join("bin"), b"abc\0def\n").unwrap();
    let mut late = "line\n".repeat(2_000).into_bytes();
    late.push(0);
    fs::write(d.path().join("late"), late).unwrap();
    let out = run(&ctx(&d), json!({"paths": ["bin", "late"]}));
    assert!(out.contains("file, 8 B, binary, so no line count"), "{out}");
    assert!(
        out.contains("2,001 lines") || out.contains("2,000 lines"),
        "{out}"
    );
}

/// A file longer than the cap is counted through it, and the answer says "at least" and how much it counted.
#[test]
fn a_long_file_is_counted_through_its_cap_and_says_so() {
    let d = tempfile::tempdir().unwrap();
    write(&d.path().join("long"), &"0123456789\n".repeat(100));
    let lim = Limits {
        line_bytes: 110,
        ..roomy()
    };
    let out = stat_all(&ctx(&d), &names(&["long"]), lim);
    assert!(
        out.text
            .contains("at least 10 lines (counted the first 110 B of the file)"),
        "{}",
        out.text
    );
    assert_eq!(out.meta["paths"][0]["lines_whole"], false);
    // At exactly its size the count is whole.
    let lim = Limits {
        line_bytes: 1100,
        ..roomy()
    };
    let out = stat_all(&ctx(&d), &names(&["long"]), lim);
    assert!(
        out.text.contains("1.1 KB (1,100 bytes), 100 lines"),
        "{}",
        out.text
    );
}

/// The call's reading budget is shared: a file after it is spent is not counted, and the answer says why.
#[test]
fn the_call_has_one_reading_budget() {
    let d = tempfile::tempdir().unwrap();
    for n in ["a", "b", "c"] {
        write(&d.path().join(n), &"abcdefghi\n".repeat(20));
    }
    let lim = Limits {
        call_bytes: 200,
        ..roomy()
    };
    let out = stat_all(&ctx(&d), &names(&["a", "b", "c"]), lim);
    assert!(out.text.contains("200 B, 20 lines"), "{}", out.text);
    assert!(
        out.text
            .contains("lines not counted (this call's reading budget is spent on earlier files)"),
        "{}",
        out.text
    );
}

/// A directory is its entries (every file, directory and link under it, hidden and ignored ones too), those
/// directly inside, and the bytes of its regular files; a link is one entry and is never followed.
#[test]
fn a_directory_is_its_entries_and_its_size_and_a_link_is_not_followed() {
    let d = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    write(&elsewhere.path().join("big"), &"y".repeat(100_000));
    let root = d.path().join("tree");
    write(&root.join("a"), "0123456789");
    write(&root.join("sub/b"), "01234");
    write(&root.join("sub/deeper/c"), "");
    write(&root.join(".hidden"), "1");
    write(&root.join(".gitignore"), "a\n");
    std::os::unix::fs::symlink(elsewhere.path(), root.join("link")).unwrap();
    let out = run(&ctx(&d), json!({"path": "tree"}));
    // a, sub, b, deeper, c, .hidden, .gitignore, link = 8; directly inside: a, sub, .hidden, .gitignore, link = 5.
    assert!(
        out.contains("  directory, 8 entries (5 directly inside), 18 B in files"),
        "{out}"
    );
    let m = &Stat.run(&json!({"path": "tree"}), &ctx(&d)).unwrap().meta["paths"][0];
    assert_eq!(m["entries"], 8);
    assert_eq!(m["direct"], 5);
    // 10 + 5 + 0 + 1 + 2 (".gitignore" holds "a\n"); the link and what it points at add nothing.
    assert_eq!(m["bytes"], 18);
    assert_eq!(m["whole"], true);
}

/// An empty directory says so.
#[test]
fn an_empty_directory_says_so() {
    let d = tempfile::tempdir().unwrap();
    fs::create_dir(d.path().join("e")).unwrap();
    let out = run(&ctx(&d), json!({"path": "e"}));
    assert!(out.contains("  directory, empty"), "{out}");
}

/// A walk that meets a limit says "at least", and which limit it met, and does not claim a total.
#[test]
fn a_walk_that_meets_a_limit_says_where_it_stopped() {
    let d = tempfile::tempdir().unwrap();
    for i in 0..10 {
        write(&d.path().join(format!("t/f{i}")), "ab");
    }
    let lim = Limits {
        entries: 4,
        ..roomy()
    };
    let out = stat_all(&ctx(&d), &names(&["t"]), lim);
    assert!(
        out.text
            .contains("directory, at least 4 entries (4 directly inside), at least 8 B in files"),
        "{}",
        out.text
    );
    assert!(
        out.text.contains(
            "[the walk stopped: its limit of 4 entries; stat a subdirectory for its own]"
        ),
        "{}",
        out.text
    );
    assert_eq!(out.meta["paths"][0]["whole"], false);
    // A directory with exactly the limit's entries is whole: the walk had nothing left to look at.
    let lim = Limits {
        entries: 10,
        ..roomy()
    };
    let out = stat_all(&ctx(&d), &names(&["t"]), lim);
    assert!(
        out.text
            .contains("directory, 10 entries (10 directly inside), 20 B in files"),
        "{}",
        out.text
    );
    assert!(!out.text.contains("stopped"), "{}", out.text);
    // The time limit, spent before the first entry.
    let lim = Limits {
        walk: Duration::ZERO,
        ..roomy()
    };
    let out = stat_all(&ctx(&d), &names(&["t"]), lim);
    assert!(
        out.text.contains("the walk stopped: its time limit of 1 s"),
        "{}",
        out.text
    );
}

/// What is on the floor is not entered, not counted, and counted as left out; and a directory that cannot be read
/// below the top is counted as unread.
#[test]
fn the_floor_is_not_entered_and_is_counted_as_left_out() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    write(&root.join("w/ok"), "12345");
    write(&root.join("w/state/key"), "ssshhh");
    write(&root.join("w/state/more/key2"), "ssshhh");
    let mut c = ToolCtx::for_tests(&root);
    c.floor = vec![root.join("w/state")];
    let out = run(&c, json!({"path": "w"}));
    assert!(
        out.contains("directory, 1 entry (1 directly inside), 5 B in files"),
        "{out}"
    );
    assert!(
        out.contains("[1 entry on the floor, Theseus's own state, not counted]"),
        "{out}"
    );
    assert!(!out.contains("ssshhh"));
    // Nothing of a file's content is ever in the answer.
    let m = &Stat.run(&json!({"path": "w"}), &c).unwrap().meta["paths"][0];
    assert_eq!(m["floor"], 1);
}

/// A path that is not there is an answer, in its place among the others, and a path under a file is not there.
#[test]
fn a_missing_path_is_answered_and_not_refused() {
    let d = tempfile::tempdir().unwrap();
    write(&d.path().join("a.txt"), "x\n");
    let out = Stat
        .run(
            &json!({"paths": ["nope", "a.txt", "a.txt/under"]}),
            &ctx(&d),
        )
        .unwrap();
    let blocks: Vec<&str> = out.text.split("\n/").collect();
    assert_eq!(blocks.len(), 3, "{}", out.text);
    assert!(
        blocks[0].ends_with("nope\n  does not exist"),
        "{}",
        blocks[0]
    );
    assert!(blocks[1].contains("file, 2 B, 1 line"), "{}", blocks[1]);
    assert!(
        blocks[2].ends_with("under\n  does not exist"),
        "{}",
        blocks[2]
    );
    assert_eq!(out.meta["paths"][0]["missing"], true);
    assert_eq!(out.meta["paths"][2]["missing"], true);
    assert!(out.meta["paths"][1]["missing"].is_null());
}

/// A FIFO is described and never opened: a read of one waits for a writer.
#[test]
fn a_fifo_and_a_socket_are_described_and_never_opened() {
    use std::os::unix::ffi::OsStrExt;
    let d = tempfile::tempdir().unwrap();
    let fifo = d.path().join("pipe");
    let c = std::ffi::CString::new(fifo.as_os_str().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
    let _sock = std::os::unix::net::UnixListener::bind(d.path().join("sock")).unwrap();
    let base = d.path().to_path_buf();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let c = ToolCtx::for_tests(&base);
        let _ = tx.send(Stat.run(&json!({"paths": ["pipe", "sock"]}), &c));
    });
    let out = match rx.recv_timeout(Duration::from_secs(5)) {
        Ok(r) => r.unwrap(),
        Err(_) => {
            drop(fs::OpenOptions::new().write(true).open(&fifo));
            panic!("fs.stat waited on a FIFO");
        }
    };
    assert!(
        out.text.contains("  FIFO (a named pipe; not opened)"),
        "{}",
        out.text
    );
    assert!(out.text.contains("  socket (not opened)"), "{}", out.text);
    assert_eq!(out.meta["paths"][0]["kind"], "FIFO");
}

/// A path named through a link is described as its target, and says it was a link; a link with no target is a
/// link, and its text is one line whatever its name holds.
#[test]
fn a_link_is_reached_and_said_to_be_one() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    write(&root.join("a.txt"), "x\n");
    std::os::unix::fs::symlink(root.join("a.txt"), root.join("l")).unwrap();
    let out = run(&ctx(&d), json!({"path": "l"}));
    assert!(
        out.starts_with(&format!("{}\n", root.join("a.txt").display())),
        "{out}"
    );
    assert!(
        out.contains(&format!(
            "  the path named is a link to {}",
            root.join("a.txt").display()
        )),
        "{out}"
    );
    let odd = "/nonexistent/ta\nrget\u{1b}[31m";
    std::os::unix::fs::symlink(odd, root.join("dangling")).unwrap();
    let out = run(&ctx(&d), json!({"path": "dangling"}));
    assert!(out.contains("  link whose target is not there"), "{out}");
    assert!(
        out.contains("  the path named is a link to /nonexistent/ta rget [31m"),
        "{out}"
    );
    assert_eq!(
        out.lines().filter(|l| l.contains("[31m")).count(),
        1,
        "{out}"
    );
}

/// A link target past the cut is cut, through the call's own cutter.
#[test]
fn a_long_link_target_is_cut() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let long = format!("/nonexistent/{}", "z".repeat(400));
    std::os::unix::fs::symlink(&long, root.join("far")).unwrap();
    let out = run(&ctx(&d), json!({"path": "far"}));
    let line = out.lines().find(|l| l.contains("link to")).unwrap();
    assert!(line.ends_with('…') && line.chars().count() < 260, "{line}");
}

/// The gate reads one read of each path, resolved; the tool is a read, safe to repeat, and in the registry.
#[test]
fn the_plan_is_a_read_of_each_path() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let c = ctx(&d);
    let p = Stat.plan(&json!({"paths": ["a", "b/../c"]}), &c).unwrap();
    assert_eq!(p.summary, "stat 2 paths");
    assert_eq!(
        p.resources
            .iter()
            .map(|r| (r.path.clone(), r.access))
            .collect::<Vec<_>>(),
        [
            (root.join("a"), Access::Read),
            (root.join("c"), Access::Read)
        ]
    );
    let one = Stat.plan(&json!({"path": "a"}), &c).unwrap();
    assert_eq!(one.summary, format!("stat {}", root.join("a").display()));
    assert_eq!(Stat.class(), ToolClass::Read);
    assert_eq!(Stat.retry(), Retry::SafeToRepeat);
    assert_eq!(Stat.wire_name(), "fs_stat");
    assert_eq!(Stat.family(), "fs");
    let r = default_registry();
    assert!(r.get("fs.stat").is_some() && r.by_wire("fs_stat").is_some());
}

/// The input is checked: a path or paths, none empty, none repeated, at most the cap; no other key.
#[test]
fn the_input_is_checked() {
    let d = tempfile::tempdir().unwrap();
    let c = ctx(&d);
    for bad in [
        json!({}),
        json!({"paths": []}),
        json!({"paths": [""]}),
        json!({"path": "  "}),
        json!({"paths": (0..=PATHS_MAX).map(|i| format!("p{i}")).collect::<Vec<_>>()}),
        json!({"path": "a", "depth": 2}),
        json!({"paths": "a"}),
    ] {
        assert!(Stat.plan(&bad, &c).is_err(), "{bad}");
        assert!(Stat.run(&bad, &c).is_err(), "{bad}");
    }
    // The cap itself is allowed, a repeat is one path, and `path` and `paths` together are both.
    let full: Vec<String> = (0..PATHS_MAX).map(|i| format!("p{i}")).collect();
    assert!(Stat.plan(&json!({"paths": full}), &c).is_ok());
    let p = Stat
        .plan(&json!({"path": "a", "paths": ["a", "b"]}), &c)
        .unwrap();
    assert_eq!(p.resources.len(), 2);
    // The names a model tries for `path` are taken, as `fs.list` takes them.
    for alias in ["file", "filename", "file_path"] {
        assert!(Stat.plan(&json!({alias: "a"}), &c).is_ok(), "{alias}");
    }
    // A refusal, not a fault: the model changes its call.
    let e = Stat.run(&json!({}), &c).unwrap_err();
    assert_eq!(e.meta["refusal"], true);
}

/// The schema names `path` and `paths`, caps the list, and has no root combinator (a provider refuses one).
#[test]
fn the_schema_has_no_root_combinator() {
    let s = Stat.input_schema();
    assert_eq!(s["type"], "object");
    assert_eq!(s["additionalProperties"], false);
    assert_eq!(s["properties"]["paths"]["maxItems"], PATHS_MAX);
    for k in ["oneOf", "anyOf", "allOf"] {
        assert!(s.get(k).is_none(), "{k}");
    }
}

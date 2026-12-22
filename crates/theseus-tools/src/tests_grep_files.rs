//! `fs.grep`'s bounds on what it holds (issue 150): a file with a line longer than a searcher's buffer is not searched
//! and the result names it, in every mode, alone and on borrowed cores; the walk is streamed, and every count the
//! result states is still the whole walk's.

use std::fs;
use std::sync::Arc;

use serde_json::{json, Value};

use crate::fs::Grep;
use crate::grep_files::{Files, Found, INLINE_FILES, LINE_BYTES, ONE_FILE_LINE_BYTES};
use crate::{Cores, Tool, ToolCtx};

/// A pool that lends a thread for every job it is offered.
#[derive(Debug)]
struct Lends;
impl Cores for Lends {
    fn try_spawn(&self, job: Box<dyn FnOnce() + Send>) -> bool {
        std::thread::spawn(job);
        true
    }
}

fn contexts(d: &tempfile::TempDir) -> [ToolCtx; 2] {
    let alone = ToolCtx::for_tests(d.path());
    let lent = ToolCtx {
        cores: Some(Arc::new(Lends)),
        ..ToolCtx::for_tests(d.path())
    };
    [alone, lent]
}

/// One line of `bytes` bytes, after a line that matches.
fn giant(bytes: usize) -> String {
    format!("needle first\n{}\n", "x".repeat(bytes))
}

/// **A file with a giant line is skipped and said** (issue 150): none of its matches are shown, the files around it are
/// searched as ever, and the last line of the result names it, whether matches were found or none; and named itself as
/// `path`, it has room for a longer line and is searched.
#[test]
fn a_file_with_a_line_longer_than_the_buffer_is_skipped_and_named() {
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join("a.txt"), "needle a\n").unwrap();
    fs::write(d.path().join("big.json"), giant(LINE_BYTES + 1)).unwrap();
    fs::write(d.path().join("c.txt"), "needle c\n").unwrap();
    let big = d.path().join("big.json").display().to_string();
    let said = format!(
        "[of these, 1 file was not searched, for a line longer than 4 MiB: {big}; path={big} searches it with room for \
         a line of 64 MiB]"
    );
    for ctx in contexts(&d) {
        for (mode, found) in [("content", 2), ("files", 2), ("count", 2)] {
            let r = Grep
                .run(&json!({"pattern": "needle", "output_mode": mode}), &ctx)
                .unwrap();
            assert_eq!(
                r.text.lines().last(),
                Some(said.as_str()),
                "{mode}: {}",
                r.text
            );
            assert_eq!(r.meta["files_with_matches"], found, "{mode}");
            assert_eq!(r.meta["files_skipped_long_line"], 1, "{mode}");
            assert!(!r.text.contains("needle first"), "{mode}: {}", r.text);
        }
        let none = Grep.run(&json!({"pattern": "nowhere"}), &ctx).unwrap();
        assert!(
            none.text.starts_with("No matches for /nowhere/"),
            "{}",
            none.text
        );
        assert_eq!(none.text.lines().last(), Some(said.as_str()));
        // Named itself: found, and nothing skipped.
        let one = Grep
            .run(&json!({"pattern": "needle", "path": "big.json"}), &ctx)
            .unwrap();
        assert!(one.text.contains("big.json:1:needle first"), "{}", one.text);
        assert_eq!(one.meta.get("files_skipped_long_line"), None::<&Value>);
    }
}

/// A named file whose line is past even that says it was not searched, and never that it holds no match.
#[test]
fn a_named_file_past_its_own_limit_says_it_was_not_searched() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("vast.json");
    fs::write(&path, giant(ONE_FILE_LINE_BYTES + 1)).unwrap();
    let r = Grep
        .run(
            &json!({"pattern": "needle", "path": "vast.json"}),
            &ToolCtx::for_tests(d.path()),
        )
        .unwrap();
    assert_eq!(
        r.text,
        format!(
            "Not searched: {} has a line longer than 64 MiB. proc_run with grep reads it.",
            path.display()
        )
    );
}

/// A search its default cap stops counts to the end of the walk, and a giant line met only by that count is said too.
/// A search that stops before the giant line of a file shows that file's rows: the line was never reached.
#[test]
fn a_capped_search_names_a_giant_line_its_count_met() {
    let d = tempfile::tempdir().unwrap();
    let many: String = (0..250).map(|i| format!("needle {i}\n")).collect();
    fs::write(d.path().join("a.txt"), &many).unwrap();
    fs::write(d.path().join("b.json"), giant(LINE_BYTES + 1)).unwrap();
    for ctx in contexts(&d) {
        let r = Grep.run(&json!({"pattern": "needle"}), &ctx).unwrap();
        assert_eq!(r.meta["capped"], true, "{}", r.text);
        assert_eq!(r.meta["matching_lines_total"], 250);
        assert_eq!(r.meta["files_total"], 2);
        assert_eq!(r.meta["files_skipped_long_line"], 1);
        assert!(
            r.text.lines().last().unwrap().contains("b.json"),
            "{}",
            r.text
        );
    }
    let d = tempfile::tempdir().unwrap();
    let text = format!("{many}{}\n", "x".repeat(LINE_BYTES + 1));
    fs::write(d.path().join("a.txt"), text).unwrap();
    for ctx in contexts(&d) {
        let input = json!({"pattern": "needle", "max_results": 20});
        let r = Grep.run(&input, &ctx).unwrap();
        assert_eq!(r.text.matches(":needle ").count(), 20, "{}", r.text);
        assert_eq!(r.meta.get("files_skipped_long_line"), None::<&Value>);
    }
}

/// The walk is read as the search goes: past the first files a window at a time, every file once and in order, and what
/// the search leaves is still in `rest`, those searched ahead included.
#[test]
fn the_walk_is_streamed_and_loses_no_file() {
    let d = tempfile::tempdir().unwrap();
    for i in 0..INLINE_FILES + 300 {
        fs::write(d.path().join(format!("f{i:04}.txt")), "needle\n").unwrap();
    }
    let all: Vec<_> = Files::under(d.path(), false, None).rest().collect();
    assert_eq!(all.len(), INLINE_FILES + 300);
    let s = crate::grep_files::Search {
        matcher: grep_regex::RegexMatcher::new("needle").unwrap(),
        content: true,
        context: 0,
        line_bytes: LINE_BYTES,
    };
    let cores: Arc<dyn Cores> = Arc::new(Lends);
    let mut files = Files::under(d.path(), false, None);
    let mut taken = Vec::new();
    for i in 0..INLINE_FILES + 100 {
        let (f, early) = files.next(&s, 1_000_000, Some(&cores)).unwrap();
        assert_eq!(early.is_some(), i >= INLINE_FILES, "{i}");
        assert!(early.is_none_or(|e| matches!(e, Found::Rows(_, 1))), "{i}");
        taken.push(f);
    }
    taken.extend(files.rest());
    assert_eq!(taken, all);
}

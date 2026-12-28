//! `fs.grep`'s bounds on what it holds (issue 150) and that nothing is left out of it (issue 151): a file with a line
//! longer than a searcher's buffer is searched in pieces and its match shown cut, in every mode, alone and on borrowed
//! cores; the walk is streamed, and every count the result states is still the whole walk's; and what a search did not
//! look at whole is said.

use std::fs;
use std::sync::Arc;

use serde_json::json;

use crate::fs::{Glob, Grep, List};
use crate::grep_files::{Files, Found, INLINE_FILES, LINE_BYTES};
use crate::grep_long::{lines, OVERLAP};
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

/// A file of three lines: a match, one line of `bytes` bytes with `needle` at `at`, and a match.
fn giant(bytes: usize, at: usize) -> String {
    let mut line = "x".repeat(bytes);
    line.replace_range(at..at + 6, "needle");
    format!("needle first\n{line}\nneedle last\n")
}

/// **A file with a giant line is searched, never skipped** (the owner: "I want no exceptions to what is searchable"):
/// each of its three matches is found, with its number, wherever the match lies in the long line, on an edge between
/// two pieces too; the long one is shown cut around the match; and the files around it are searched as ever.
#[test]
fn a_giant_lines_match_is_found_and_shown_cut() {
    let edge = LINE_BYTES;
    for at in [
        0,
        10,
        edge - 3,
        edge - OVERLAP + 1,
        edge + 70_000,
        2 * edge + 5,
    ] {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("a.txt"), "needle a\n").unwrap();
        fs::write(d.path().join("big.json"), giant(2 * edge + 100, at)).unwrap();
        fs::write(d.path().join("c.txt"), "needle c\n").unwrap();
        for ctx in contexts(&d) {
            let r = Grep.run(&json!({"pattern": "needle"}), &ctx).unwrap();
            let rows: Vec<&str> = r.text.lines().filter(|l| l.contains("big.json:")).collect();
            assert_eq!(rows.len(), 3, "{at}: {rows:?}");
            assert!(rows[0].ends_with("big.json:1:needle first"), "{at}");
            assert!(rows[2].ends_with("big.json:3:needle last"), "{at}");
            assert!(rows[1].contains("big.json:2:"), "{at}");
            assert!(rows[1].contains("needle") && rows[1].contains('…'), "{at}");
            assert!(rows[1].chars().count() < 2_300, "{at}: cut");
            assert_eq!(r.meta["matching_lines"], 5, "{at}");
            assert_eq!(r.meta["lines_in_pieces"], 1, "{at}");
            let last = r.text.lines().last().unwrap();
            assert!(
                last.contains("; 1 line longer than 4 MiB searched in pieces, so a match longer than 64 KiB there may be missed]"),
                "{last}"
            );
            for (mode, want) in [("files", "big.json"), ("count", "big.json:3")] {
                let r = Grep
                    .run(&json!({"pattern": "needle", "output_mode": mode}), &ctx)
                    .unwrap();
                assert!(
                    r.text.lines().any(|l| l.ends_with(want)),
                    "{at} {mode}: {}",
                    r.text
                );
            }
            // Named itself, the same; and a word that is not there is said not to be, with the same words.
            let one = Grep
                .run(&json!({"pattern": "needle", "path": "big.json"}), &ctx)
                .unwrap();
            assert_eq!(one.meta["matching_lines"], 3, "{at}");
            let none = Grep.run(&json!({"pattern": "nowhere"}), &ctx).unwrap();
            assert!(
                none.text.starts_with("No matches for /nowhere/"),
                "{}",
                none.text
            );
            assert!(
                none.text.contains("1 line longer than 4 MiB"),
                "{}",
                none.text
            );
        }
    }
}

/// The pieces of a long line say what the whole line would, on small ones: `^`, `$` and `\b` at a piece's edge are not
/// the line's, a match across an edge is one match, a line is counted once however many pieces match, numbers and the
/// lines after it hold, a file that ends in the long line ends there, and a NUL byte stops it as it stops a searcher.
#[test]
fn a_line_in_pieces_answers_as_the_whole_line_would() {
    const SIZE: usize = 64;
    let run = |pattern: &str, text: &[u8]| {
        let m = grep_regex::RegexMatcher::new(pattern).unwrap();
        let mut got = vec![];
        let read = lines(text, &m, SIZE, |l| {
            if l.at.is_some() {
                got.push(l.n);
            }
            true
        })
        .unwrap();
        (got, read.pieces, read.binary)
    };
    let whole = |pattern: &str, text: &str| -> Vec<u64> {
        let re = regex::Regex::new(pattern).unwrap();
        let hit = |(i, l): (usize, &str)| re.is_match(l).then_some(i as u64 + 1);
        text.lines().enumerate().filter_map(hit).collect()
    };
    for long in [63usize, 64, 65, 100, 128, 129, 500] {
        for at in (0..long - 4).step_by(3) {
            let mut l = "ab ".repeat(long / 3 + 1);
            l.truncate(long);
            l.replace_range(at..at + 4, "QzQ ");
            for text in [format!("one QzQ\n{l}\n\nQzQ\n"), format!("x\n{l}")] {
                for p in [
                    "QzQ", "^QzQ", r"\bQzQ\b", "^ab", "b $", "QzQ $", "^$", "nope", "^x$",
                ] {
                    assert_eq!(
                        run(p, text.as_bytes()).0,
                        whole(p, &text),
                        "{p} {long} {at}: {text:?}"
                    );
                }
            }
        }
    }
    let (hits, pieces, binary) = run("ab", format!("{}\0ab\nab\n", "x".repeat(200)).as_bytes());
    assert_eq!((hits.len(), pieces, binary), (0, 1, true));
}

/// Context lines around a match in a file with a giant line are the ones a search of a plain file shows, and a cap
/// stops at its matching line.
#[test]
fn context_and_the_cap_hold_in_a_file_with_a_giant_line() {
    let d = tempfile::tempdir().unwrap();
    let tail = "one\ntwo\nneedle x\nfour\nfive\nsix\nseven\neight\nneedle y\n";
    fs::write(d.path().join("plain.txt"), format!("short\n{tail}")).unwrap();
    let long = "z".repeat(LINE_BYTES + 9);
    fs::write(d.path().join("long.txt"), format!("{long}\n{tail}")).unwrap();
    let ctx = ToolCtx::for_tests(d.path());
    for input in [
        json!({"context": 1}),
        json!({"context": 3, "max_results": 1}),
        json!({}),
    ] {
        let rows = |f: &str| -> Vec<String> {
            let mut i = input.clone();
            (i["pattern"], i["path"]) = (json!("needle"), json!(f));
            let r = Grep.run(&i, &ctx).unwrap();
            let own = |l: &&str| *l == "--" || l.contains(f);
            r.text
                .lines()
                .filter(own)
                .map(|l| l.replace(f, "F"))
                .filter(|l| !l.starts_with('['))
                .collect()
        };
        let (plain, long) = (rows("plain.txt"), rows("long.txt"));
        assert!(plain.len() > 1 || input == json!({}), "{plain:?}");
        let short = |v: Vec<String>| -> Vec<String> {
            v.into_iter().filter(|l| !l.contains("-1-")).collect()
        };
        let (long, plain) = (short(long), short(plain));
        // A searcher that stops at its cap has already shown the lines before the match it stopped at.
        match input.get("max_results") {
            None => assert_eq!(long, plain, "{input}"),
            Some(_) => assert_eq!((long.len(), &plain[..6]), (6, &long[..]), "{input}"),
        }
    }
}

/// What a search did not look at whole is said, in all three tools (issue 151): a binary file past its first NUL, a
/// folder that cannot be read, a link; the switch for hidden and ignored files by its name; and `.git`, which the walk
/// passes and its own path reaches.
#[test]
fn nothing_is_left_out_unsaid() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    fs::write(p.join("a.txt"), "needle\n").unwrap();
    fs::write(p.join("b.bin"), b"needle\n\0needle\n").unwrap();
    std::os::unix::fs::symlink(p.join("a.txt"), p.join("link.txt")).unwrap();
    fs::create_dir_all(p.join(".git")).unwrap();
    fs::write(p.join(".git/config"), "needle\n").unwrap();
    fs::create_dir_all(p.join("shut")).unwrap();
    fs::set_permissions(p.join("shut"), fs::Permissions::from_mode(0o000)).unwrap();
    // A root user reads it anyway.
    let shut = fs::read_dir(p.join("shut")).is_err();
    let ctx = ToolCtx::for_tests(p);
    let r = Grep.run(&json!({"pattern": "needle"}), &ctx).unwrap();
    let last = r.text.lines().last().unwrap();
    for want in [
        "not searched: all=true searches them",
        "; 1 binary file searched only to the first NUL byte (grep -a in proc_run reads on)",
        "; 1 link not followed (a link's own path is)",
    ] {
        assert!(last.contains(want), "{want}: {last}");
    }
    assert_eq!(
        (&r.meta["files_binary"], &r.meta["links_not_followed"]),
        (&json!(1), &json!(1))
    );
    assert_eq!(
        last.contains("; 1 path could not be read ("),
        shut,
        "{last}"
    );
    let g = Glob.run(&json!({"pattern": "*"}), &ctx).unwrap();
    assert!(g.text.contains("; 1 link not followed"), "{}", g.text);
    assert_eq!(
        g.text.contains("; 1 path could not be read ("),
        shut,
        "{}",
        g.text
    );
    let l = List.run(&json!({}), &ctx).unwrap();
    assert_eq!(
        l.text.contains("; 1 path could not be read ("),
        shut,
        "{}",
        l.text
    );
    fs::set_permissions(p.join("shut"), fs::Permissions::from_mode(0o700)).unwrap();
    // `.git`: passed by a walk of its parent with `all`, which says how to reach it, and searched by its own path.
    let all = Grep
        .run(&json!({"pattern": "needle", "all": true}), &ctx)
        .unwrap();
    assert!(!all.text.contains(".git/config"), "{}", all.text);
    assert!(
        all.text.contains(".git is searched only as path itself"),
        "{}",
        all.text
    );
    let git = Grep
        .run(&json!({"pattern": "needle", "path": ".git"}), &ctx)
        .unwrap();
    assert!(git.text.contains(".git/config:1:needle"), "{}", git.text);
}

/// A cut that knows one value, `SECRETS_ARE_LONG` over two lines or one, as the daemon's does.
#[derive(Debug)]
struct Knows(&'static str);
impl crate::Cut for Knows {
    fn head<'t>(&self, text: &'t str, max: usize) -> (&'t str, bool) {
        crate::cut::Plain.head(text, max)
    }
    fn first_line<'t>(&self, text: &'t str, max: usize, keep: usize) -> (&'t str, bool) {
        crate::cut::Plain.first_line(text, max, keep)
    }
    fn mask<'t>(&self, text: &'t str) -> crate::Masked<'t> {
        // Each line of the value replaced by a stand-in, its line breaks kept.
        let (mut out, mut parts, mut from) = (String::new(), vec![], 0);
        while let Some(i) = text[from..].find(self.0) {
            let mut at = from + i;
            out.push_str(&text[from..at]);
            for (k, l) in self.0.split('\n').enumerate() {
                if k > 0 {
                    out.push('\n');
                    at += 1;
                }
                let start = out.len();
                out.push_str("[redacted]");
                parts.push([at, at + l.len(), start, out.len()]);
                at += l.len();
            }
            from = at;
        }
        out.push_str(&text[from..]);
        crate::Masked::new(out, parts)
    }
    fn reach(&self) -> usize {
        self.0.len()
    }
}

/// [`Knows`], for a value whose lines may lie apart by any run of blanks, as a folded escape's do.
#[derive(Debug)]
struct Spread(&'static str);
impl crate::Cut for Spread {
    fn head<'t>(&self, text: &'t str, max: usize) -> (&'t str, bool) {
        crate::cut::Plain.head(text, max)
    }
    fn first_line<'t>(&self, text: &'t str, max: usize, keep: usize) -> (&'t str, bool) {
        crate::cut::Plain.first_line(text, max, keep)
    }
    fn mask<'t>(&self, text: &'t str) -> crate::Masked<'t> {
        let parts: Vec<String> = self.0.split('\n').map(regex::escape).collect();
        let re = regex::Regex::new(&parts.join(r"\n[ \t]*")).unwrap();
        let (mut out, mut at, mut from) = (String::new(), vec![], 0);
        for m in re.find_iter(text) {
            let mut p = m.start();
            for l in m.as_str().split_inclusive('\n') {
                let body = l.trim_end_matches('\n');
                out.push_str(&text[from..p]);
                let start = out.len();
                out.push_str("[redacted]");
                at.push([p, p + body.len(), start, out.len()]);
                from = p + body.len();
                p += l.len();
            }
        }
        out.push_str(&text[from..]);
        crate::Masked::new(out, at)
    }
    fn reach(&self) -> usize {
        self.0.len() * 8 + 64
    }
    fn enough(&self, text: &str, shown: usize) -> bool {
        let solid = text.bytes().filter(|b| !b.is_ascii_whitespace()).count();
        solid >= shown + self.reach()
    }
}

/// No part of a value the vault gave is in a row: one that spans lines, which a row's number splits past the exit mask's
/// sight, and one a long line's cut falls through. The rows keep their numbers.
#[test]
fn a_row_never_holds_part_of_a_known_value() {
    const VALUE: &str = "KEYPART-one\nKEYPART-two\nKEYPART-three";
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join("k.txt"), format!("begin\n{VALUE}\nend\n")).unwrap();
    let ctx = ToolCtx {
        cut: crate::Cutter::new(Arc::new(Knows(VALUE))),
        ..ToolCtx::for_tests(d.path())
    };
    let r = Grep
        .run(&json!({"pattern": "KEYPART|end", "context": 1}), &ctx)
        .unwrap();
    assert!(!r.text.contains("KEYPART-"), "{}", r.text);
    for n in 2..=4 {
        assert!(
            r.text.contains(&format!("k.txt:{n}:[redacted]")),
            "{n}: {}",
            r.text
        );
    }
    assert!(r.text.contains("k.txt:5:end"), "{}", r.text);

    const LONG: &str = "LONGVALUE0123456789abcdefghijklmnopqrstuvwxyz";
    let ctx = ToolCtx {
        cut: crate::Cutter::new(Arc::new(Knows(LONG))),
        ..ToolCtx::for_tests(d.path())
    };
    // The value lies where the row's end, or its start, would cut it, in a line of a small file and of a large one.
    for pad in [0, 3 << 20] {
        for before in [1_990usize, 1_960, 4_000] {
            let line = format!(
                "{}{LONG}{}needle{}",
                "a".repeat(before),
                "b".repeat(380),
                "c".repeat(5_000)
            );
            let head = format!(
                "needle{}{LONG}{}",
                "a".repeat(before - 20),
                "b".repeat(3_000)
            );
            let text = format!("{line}\n{head}\n{}\n", "p".repeat(pad));
            fs::write(d.path().join("k.txt"), text).unwrap();
            let r = Grep.run(&json!({"pattern": "needle"}), &ctx).unwrap();
            assert_eq!(r.meta["matching_lines"], 2);
            for part in ["LONGVALUE", "uvwxyz", "0123456789"] {
                assert!(!r.text.contains(part), "{pad} {before} {part}");
            }
        }
    }
}

/// The same where a file is too large to mask whole, and where the search itself held only part of the text (review r1):
/// a value over three lines at the start, the middle and the end of a file past 2 MiB; one that runs on past the end of a
/// long line's 4 MiB piece right after the match; and one beside a row cut out of a long line.
#[test]
fn a_large_file_and_a_pieces_edge_show_no_part_of_a_value() {
    const VALUE: &str = "KEYPART-one\nKEYPART-two\nKEYPART-three";
    let d = tempfile::tempdir().unwrap();
    let ctx = |v: &'static str| ToolCtx {
        cut: crate::Cutter::new(Arc::new(Knows(v))),
        ..ToolCtx::for_tests(d.path())
    };
    let filler = "an ordinary line of the log\n".repeat(120_000);
    assert!(filler.len() > 3 << 20);
    let long = "w".repeat(200_000);
    for text in [
        format!("{VALUE}\n{filler}"),
        format!("{filler}{VALUE}\n{filler}"),
        format!("{filler}{VALUE}"),
        format!("{VALUE}{long}\nplain\n"),
        format!("{long}{VALUE}\nplain\n"),
    ] {
        fs::write(d.path().join("k.txt"), &text).unwrap();
        for context in [0, 2] {
            let input = json!({"pattern": "KEYPART", "context": context});
            let r = Grep.run(&input, &ctx(VALUE)).unwrap();
            assert_eq!(r.meta["matching_lines"], 3);
            assert!(!r.text.contains("KEYPART-"), "{:.600}", r.text);
            assert_eq!(r.text.matches("[redacted]").count(), 3, "{:.600}", r.text);
        }
    }

    const LONG: &str = "LONGVALUE0123456789abcdefghijklmnopqrstuvwxyz";
    for before in [16, 6, 30, 60, 3_000] {
        let line = format!(
            "{}needle{LONG}{}",
            "x".repeat(LINE_BYTES - before),
            "y".repeat(100)
        );
        fs::write(d.path().join("k.txt"), format!("{line}\nneedle after\n")).unwrap();
        let r = Grep.run(&json!({"pattern": "needle"}), &ctx(LONG)).unwrap();
        assert_eq!(r.meta["matching_lines"], 2, "{before}");
        for part in ["LONG", "0123", "wxyz"] {
            assert!(!r.text.contains(part), "{before} {part}");
        }
        assert!(
            r.text.contains("needle[redacted]"),
            "{before}: the row shows the stand-in"
        );
        assert!(r.text.contains("k.txt:2:needle after"), "{before}");
    }
}

/// The margin counts text, not blanks: with a run of blanks after the row longer than any fixed margin, the window reaches
/// the text past them, and past what a window holds the row is withheld, never shown on a guess (review r2). And a row
/// that stand-ins made longer than a row says it was cut.
#[test]
fn a_run_of_blanks_does_not_end_a_rows_margin() {
    const VALUE: &str = "KEYPART-one\nKEYPART-two";
    let d = tempfile::tempdir().unwrap();
    let ctx = |v: &'static str| ToolCtx {
        cut: crate::Cutter::new(Arc::new(Spread(v))),
        ..ToolCtx::for_tests(d.path())
    };
    let filler = "an ordinary line of the log\n".repeat(120_000);
    let input = json!({"pattern": "needle"});
    for (blanks, big, shown) in [
        (70_000, false, true),
        (70_000, true, true),
        (900_000, true, true),
        (9 << 20, true, false),
    ] {
        let tail = if big { filler.as_str() } else { "" };
        let gap = " ".repeat(blanks);
        let text = format!("{tail}needle KEYPART-one\n{gap}KEYPART-two\n{tail}");
        fs::write(d.path().join("k.txt"), text).unwrap();
        let r = Grep.run(&input, &ctx(VALUE)).unwrap();
        assert!(
            !r.text.contains("KEYPART"),
            "{blanks} {big}: {:.400}",
            r.text
        );
        assert_eq!(
            r.text.contains("needle [redacted]"),
            shown,
            "{blanks} {big}: {:.400}",
            r.text
        );
        assert_eq!(r.text.contains("[not shown:"), !shown, "{blanks} {big}");
    }
    let line = format!("needle {}end\n", "ABCDEFGH ".repeat(210));
    fs::write(d.path().join("k.txt"), line).unwrap();
    let r = Grep.run(&input, &ctx("ABCDEFGH")).unwrap();
    let row = r.text.lines().next().unwrap();
    assert!(
        row.ends_with('…') && row.contains("[redacted]") && !row.contains("ABCD"),
        "{row}"
    );
}

/// A file that begins with a byte-order mark, in UTF-8 or UTF-16, is searched and shown by its text, masked as any
/// other, with a giant line in it too; and a file that is not text everywhere keeps its rows.
#[test]
fn a_marked_file_and_one_with_odd_bytes_show_their_text() {
    let d = tempfile::tempdir().unwrap();
    let known = ToolCtx {
        cut: crate::Cutter::new(Arc::new(Knows("KEYPART-one\nKEYPART-two"))),
        ..ToolCtx::for_tests(d.path())
    };
    let plain = ToolCtx::for_tests(d.path());
    let text = "needle \u{e9}t\u{e9}\nKEYPART-one\nKEYPART-two\nneedle last\n";
    let giant = format!("{}\n{text}", "z".repeat(LINE_BYTES + 7));
    for (body, n) in [(text.to_string(), 0u64), (giant, 1)] {
        let utf8 = [&[0xEF, 0xBB, 0xBF][..], body.as_bytes()].concat();
        let utf16: Vec<u8> = [0xFF, 0xFE]
            .into_iter()
            .chain(body.encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        for bytes in [utf8, utf16] {
            fs::write(d.path().join("m.txt"), bytes).unwrap();
            for ctx in [&known, &plain] {
                let r = Grep
                    .run(&json!({"pattern": "needle|KEYPART"}), ctx)
                    .unwrap();
                assert!(
                    r.text
                        .contains(&format!("m.txt:{}:needle \u{e9}t\u{e9}\n", n + 1)),
                    "{:.900}",
                    r.text
                );
                assert!(
                    r.text.contains(&format!("m.txt:{}:needle last\n", n + 4)),
                    "{:.900}",
                    r.text
                );
                assert_eq!(r.meta["matching_lines"], 4);
            }
            let r = Grep.run(&json!({"pattern": "KEYPART"}), &known).unwrap();
            assert!(!r.text.contains("KEYPART-"), "{:.900}", r.text);
        }
    }
    let odd = [
        &b"needle \xff\xfe one\n\xc3"[..],
        &b"needle two \xe2\x82\n"[..],
    ]
    .concat();
    fs::write(d.path().join("m.txt"), odd).unwrap();
    let (a, b) = (
        Grep.run(&json!({"pattern": "needle"}), &known)
            .unwrap()
            .text,
        Grep.run(&json!({"pattern": "needle"}), &plain)
            .unwrap()
            .text,
    );
    assert_eq!(a, b);
    assert!(a.contains("m.txt:1:needle \u{fffd}\u{fffd} one"), "{a}");
}

/// A row whose text is no longer what the search found is withheld, never shown unmasked.
#[test]
fn a_row_that_cannot_be_read_again_is_withheld() {
    use crate::grep_rows::{printed, Lies, Row};
    let d = tempfile::tempdir().unwrap();
    let f = d.path().join("k.txt");
    fs::write(&f, "needle one\n").unwrap();
    let lies = Lies {
        n: 1,
        at: 0,
        more: (false, false),
    };
    let row = [Row::of(lies, b"needle one", Some(0))];
    let cut = Knows("some value");
    assert!(printed(&f, &row, &cut)[0].ends_with("k.txt:1:needle one"));
    fs::write(&f, "other\n").unwrap();
    assert!(printed(&f, &row, &cut)[0].contains("[not shown: its text could not be checked"));
    fs::remove_file(&f).unwrap();
    assert!(printed(&f, &row, &cut)[0].contains("[not shown: its text could not be checked"));
}

/// The walk is read as the search goes: past the first files a window at a time, every file once and in order, and what
/// the search leaves is still in `rest`, those searched ahead included.
#[test]
fn the_walk_is_streamed_and_loses_no_file() {
    let d = tempfile::tempdir().unwrap();
    for i in 0..INLINE_FILES + 300 {
        fs::write(d.path().join(format!("f{i:04}.txt")), "needle\n").unwrap();
    }
    let all: Vec<_> = Files::under(d.path(), false, None, far()).rest().collect();
    assert_eq!(all.len(), INLINE_FILES + 300);
    let s = crate::grep_files::Search {
        until: far(),
        matcher: grep_regex::RegexMatcher::new("needle").unwrap(),
        content: true,
        context: 0,
    };
    let cores: Arc<dyn Cores> = Arc::new(Lends);
    let mut files = Files::under(d.path(), false, None, far());
    let mut taken = Vec::new();
    for i in 0..INLINE_FILES + 100 {
        let (f, early) = files.next(&s, 1_000_000, Some(&cores)).unwrap();
        assert_eq!(early.is_some(), i >= INLINE_FILES, "{i}");
        assert!(
            early.is_none_or(|e| matches!(e, Found::Read(r) if r.hits == 1)),
            "{i}"
        );
        taken.push(f);
    }
    taken.extend(files.rest());
    assert_eq!(taken, all);
}

/// A time limit no test reaches.
fn far() -> std::time::Instant {
    std::time::Instant::now() + std::time::Duration::from_secs(3600)
}

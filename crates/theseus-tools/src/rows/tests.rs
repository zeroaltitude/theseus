//! A numbered reader's rows, masked first when the call's cut knows a value (issue 77, line 5): a
//! value that spans lines, at a window's edges, through a long line's cut, and from a long line's
//! tail into the next line, through `fs.read` whole, its window of a file over the cap, and the
//! rows themselves. The cut here knows one value and masks it as the runtime's does (`Cuts::mask`):
//! verbatim, a stand-in on each of its lines.

use std::sync::Arc;

use serde_json::json;

use crate::cut::{Cut, Masked, Plain};
use crate::{fs::Read, Cutter, Tool, ToolCtx};

/// Knows one value, by name.
struct Knows(&'static str);

const NAME: &str = "k";
const SAID: &str = "[redacted:k]";

impl Cut for Knows {
    fn head<'t>(&self, text: &'t str, max: usize) -> (&'t str, bool) {
        Plain.head(text, max)
    }
    fn first_line<'t>(&self, text: &'t str, max: usize, keep: usize) -> (&'t str, bool) {
        Plain.first_line(text, max, keep)
    }
    fn mask<'t>(&self, text: &'t str) -> Masked<'t> {
        let mut out = String::new();
        let mut parts = Vec::new();
        let mut copied = 0;
        for (a, _) in text.match_indices(self.0) {
            if a < copied {
                continue;
            }
            let b = a + self.0.len();
            out.push_str(&text[copied..a]);
            let at = out.len();
            let pieces: Vec<&str> = text[a..b].split('\n').collect();
            for (i, p) in pieces.iter().enumerate() {
                let last = i + 1 == pieces.len();
                let (body, cr) = match p.strip_suffix('\r') {
                    Some(body) if !last => (body, "\r"),
                    _ => (*p, ""),
                };
                if !body.is_empty() {
                    out.push_str(&format!("[redacted:{NAME}]"));
                }
                out.push_str(cr);
                if !last {
                    out.push('\n');
                }
            }
            parts.push([a, b, at, out.len()]);
            copied = b;
        }
        if parts.is_empty() {
            return Masked::plain(text);
        }
        out.push_str(&text[copied..]);
        Masked::new(out, parts)
    }
    fn reach(&self) -> usize {
        self.0.len() * 8 + 64
    }
}

/// A value over three lines, as a key file holds one.
const KEY: &str = "kqzv-0417-wjxp\n9932-hmfb-ylno\nrt58-ccmd-4410";

/// No four characters in a row of `value`'s lines outside a stand-in: a row holds none of it.
fn none_of(text: &str, value: &str) {
    let rest = text.replace(SAID, "");
    for part in value.split('\n') {
        let chars: Vec<char> = part.chars().collect();
        for w in chars.windows(4) {
            let w: String = w.iter().collect();
            assert!(!rest.contains(&w), "{w:?} of the value is in: {text}");
        }
    }
}

fn read(
    dir: &tempfile::TempDir,
    body: &str,
    input: serde_json::Value,
    cut: Option<&'static str>,
) -> String {
    std::fs::write(dir.path().join("f.txt"), body).unwrap();
    let mut ctx = ToolCtx::for_tests(dir.path());
    if let Some(v) = cut {
        ctx.cut = Cutter::new(Arc::new(Knows(v)));
    }
    let mut input = input;
    input["path"] = json!("f.txt");
    Read.run(&input, &ctx).unwrap().text
}

/// A value over three lines is masked on each of its rows, and every row keeps its number: the line
/// after it is still line 6. Without a cut that knows it, its parts are in the rows, which the exit
/// mask, reading them, cannot find whole.
#[test]
fn a_value_over_lines_is_masked_on_each_row_and_the_rows_keep_their_numbers() {
    let d = tempfile::tempdir().unwrap();
    let body = format!("one\nkey: {KEY} end\nfour\nafter\n");
    let out = read(&d, &body, json!({}), Some(KEY));
    none_of(&out, KEY);
    for row in [
        "     2\tkey: [redacted:k]\n",
        "     3\t[redacted:k]\n",
        "     4\t[redacted:k] end\n",
        "     5\tfour\n",
        "     6\tafter\n",
    ] {
        assert!(out.contains(row), "{row:?} in: {out}");
    }
    let plain = read(&d, &body, json!({}), None);
    assert!(plain.contains("     3\t9932-hmfb-ylno\n"), "{plain}");
}

/// A window whose edges fall inside the value: what it shows of it is masked, from the text it does
/// not show (before the offset and after the limit) read with it.
#[test]
fn a_window_whose_edges_fall_inside_a_value_shows_none_of_it() {
    let d = tempfile::tempdir().unwrap();
    let body = format!("one\nkey: {KEY} end\nfour\n");
    let from_inside = read(&d, &body, json!({"offset": 3, "limit": 1}), Some(KEY));
    none_of(&from_inside, KEY);
    assert!(
        from_inside.starts_with("     3\t[redacted:k]\n"),
        "{from_inside}"
    );
    let ends_inside = read(&d, &body, json!({"offset": 1, "limit": 2}), Some(KEY));
    none_of(&ends_inside, KEY);
    assert!(
        ends_inside.contains("     2\tkey: [redacted:k]\n"),
        "{ends_inside}"
    );
}

/// A line longer than a row shows, cut where a value runs across the cut: no part of the value is
/// shown, as no part of one that runs from a long line's last bytes into the next line is.
#[test]
fn a_long_lines_cut_and_its_tail_show_none_of_a_value() {
    let d = tempfile::tempdir().unwrap();
    let one = "kqzv-0417-wjxp-9932-hmfb";
    let across = format!("{}{one} more\nshort\n", "a".repeat(1_990));
    let out = read(&d, &across, json!({}), Some(one));
    none_of(&out, one);
    assert!(out.contains("… [line truncated]"), "{out}");
    assert!(out.contains("     2\tshort\n"), "{out}");
    // A line of 40,000 characters whose last bytes start the three-line value.
    let tail = format!("{}{KEY} end\nlast\n", "b".repeat(40_000));
    let out = read(&d, &tail, json!({}), Some(KEY));
    none_of(&out, KEY);
    for row in [
        "     2\t[redacted:k]\n",
        "     3\t[redacted:k] end\n",
        "     4\tlast\n",
    ] {
        assert!(out.contains(row), "{row:?} in: {out}");
    }
    let plain = read(&d, &tail, json!({}), None);
    assert!(plain.contains("     2\t9932-hmfb-ylno\n"), "{plain}");
}

/// Lines that end with a carriage return and a line feed, the value's too: masked, numbered alike.
#[test]
fn a_value_over_crlf_lines_is_masked_too() {
    let d = tempfile::tempdir().unwrap();
    let crlf = "kqzv-0417-wjxp\r\n9932-hmfb-ylno";
    let body = format!("one\r\n{crlf}\r\nafter\r\n");
    let out = read(&d, &body, json!({}), Some(crlf));
    none_of(&out, crlf);
    for row in [
        "     2\t[redacted:k]\n",
        "     3\t[redacted:k]\n",
        "     4\tafter\n",
    ] {
        assert!(out.contains(row), "{row:?} in: {out}");
    }
}

/// The window of a file over the cap is masked the same way: a window that starts inside the value
/// and one that ends inside it show none of it, and their rows keep their numbers.
#[test]
fn a_window_of_a_big_file_masks_a_value_over_lines() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("big.log");
    let body = format!(
        "zero\n{}\nkey: {KEY} end\ntail\n",
        "row\n".repeat(50).trim_end()
    );
    std::fs::write(&p, &body).unwrap();
    let know = Knows(KEY);
    let at = |offset: usize, limit: usize| {
        crate::fs_window::read_bounded(&p, offset, limit, 1 << 20, u64::MAX, &know)
            .unwrap()
            .unwrap()
            .text
    };
    let inside = at(53, 2);
    none_of(&inside, KEY);
    assert!(
        inside.starts_with("    53\t[redacted:k]\n    54\t[redacted:k] end\n"),
        "{inside}"
    );
    let ends = at(50, 3);
    none_of(&ends, KEY);
    assert!(ends.contains("    52\tkey: [redacted:k]\n"), "{ends}");
    let plain = crate::fs_window::read_bounded(&p, 53, 2, 1 << 20, u64::MAX, &Plain)
        .unwrap()
        .unwrap()
        .text;
    assert!(plain.contains("    53\t9932-hmfb-ylno\n"), "{plain}");
}

/// The rows' own rule: the masked text is shown only as far as a long line's raw head reaches,
/// carried past a part that holds that point, so a part that runs on into what was left out is never
/// shown; and a line kept whole shows all of its masked text.
#[test]
fn a_long_lines_row_ends_where_its_head_does_past_a_stand_in() {
    let kept = [crate::rows::Kept {
        n: 7,
        head: format!("{}{}", "c".repeat(1_995), "kqzv-0417-wjxp-9932").into(),
        tail: Some("9932-hmfb".into()),
        end: "\n",
        long: true,
    }];
    let mut room = crate::fs_read_cap::Room::new(1 << 20);
    let know = Knows("kqzv-0417-wjxp-9932");
    let (out, last) = crate::rows::rows("", &kept, "", know.reach(), &know, 2_000, &mut room);
    assert_eq!(last, Some(7));
    assert!(
        out.ends_with(&format!("{}{SAID}… [line truncated]\n", "c".repeat(1_995))),
        "{out}"
    );
    assert!(!out.contains("9932") && !out.contains('\0'), "{out}");
}

/// The scan's bound falls right after the first line of a value over three lines: the rest of the
/// value is never read, so what the window read of it cannot be known for a value, and the rows within
/// a margin of the bound are not shown (review round 1's N3); the footer says the scan stopped. Knowing
/// no value, the same window shows that line.
#[test]
fn a_window_withholds_its_rows_near_the_scans_bound() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("big.log");
    let head = "one\nkey: kqzv-0417-wjxp\n";
    std::fs::write(
        &p,
        format!("{head}9932-hmfb-ylno\nrt58-ccmd-4410 end\ntail\n"),
    )
    .unwrap();
    let bound = head.len() as u64;
    let know = Knows(KEY);
    let out = crate::fs_window::read_bounded(&p, 1, 10, 1 << 20, bound, &know)
        .unwrap()
        .unwrap()
        .text;
    none_of(&out, KEY);
    assert!(out.contains("the scan stopped"), "{out}");
    let plain = crate::fs_window::read_bounded(&p, 1, 10, 1 << 20, bound, &Plain)
        .unwrap()
        .unwrap()
        .text;
    assert!(plain.contains("     2\tkey: kqzv-0417-wjxp\n"), "{plain}");
    // A bound inside the line: the same.
    let inside = crate::fs_window::read_bounded(&p, 1, 10, 1 << 20, bound - 4, &know)
        .unwrap()
        .unwrap()
        .text;
    none_of(&inside, KEY);
    assert!(inside.contains("the scan stopped"), "{inside}");
}

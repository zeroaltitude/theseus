//! The diagnostics delta of an edit (build 263, item 3; the audit's §4.4).
//! An edit's block used to show every error in the file, up to twenty
//! lines, on every edit: a file with errors before the edit cost the same
//! lines again each time. Now it shows what the edit changed:
//!
//! - **new** errors in full (at most [`MAX_NEW`], with the count of the
//!   rest), **fixed** and **still present** as counts;
//! - matched by code and message, the line moved by the edit's own line
//!   delta: the file's text then and now share a head and a tail, so an
//!   error above the change keeps its line, one below it moves by the
//!   change's size, and one inside it matches any line of the new text there;
//! - against the file's last block ([`Seen`]: its errors and its text, as the
//!   board last showed them). The first block of a file has nothing to
//!   compare with: it shows its errors as before, labelled a baseline.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use theseus_lsp::types::Diagnostic;

/// The most new errors a block shows of one file.
pub const MAX_NEW: usize = 10;

/// The most files the board remembers a block of.
const KEPT: usize = 256;

/// A file's errors and text as its last block showed them.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub errors: Vec<Diagnostic>,
    pub lines: Vec<String>,
    /// What its last block said of errors that are not the file's (`FileDiagnostics::aside`).
    pub aside: Option<String>,
}

/// A count of puts, and each file's last block with the count it was put at.
type Kept = (u64, HashMap<PathBuf, (u64, Snapshot)>);

/// Each file's last block, newest kept.
#[derive(Default)]
pub struct Seen(Mutex<Kept>);

impl Seen {
    pub fn get(&self, path: &Path) -> Option<Snapshot> {
        let g = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        g.1.get(path).map(|(_, s)| s.clone())
    }

    pub fn put(&self, path: &Path, s: Snapshot) {
        let mut g = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        g.0 += 1;
        let n = g.0;
        g.1.insert(path.to_path_buf(), (n, s));
        if g.1.len() > KEPT {
            if let Some(old) =
                g.1.iter()
                    .min_by_key(|(_, (n, _))| *n)
                    .map(|(p, _)| p.clone())
            {
                g.1.remove(&old);
            }
        }
    }
}

/// What an edit changed in a file's errors.
#[derive(Debug, Default)]
pub struct Delta<'a> {
    pub new: Vec<&'a Diagnostic>,
    pub fixed: usize,
    pub still: usize,
}

/// Where an old line is now: the same above the change, moved by its size
/// below it, `None` inside it (with the new text's changed span).
struct Shift {
    head: usize,
    old_tail: usize,
    new_tail: usize,
    moved: i64,
}

impl Shift {
    fn of(old: &[String], new: &[String]) -> Shift {
        let head = old.iter().zip(new).take_while(|(a, b)| a == b).count();
        let room = old.len().min(new.len()) - head;
        let tail = old
            .iter()
            .rev()
            .zip(new.iter().rev())
            .take(room)
            .take_while(|(a, b)| a == b)
            .count();
        Shift {
            head,
            old_tail: old.len() - tail,
            new_tail: new.len() - tail,
            moved: new.len() as i64 - old.len() as i64,
        }
    }

    /// The old line `l` now, or `None` when the edit changed it.
    fn line(&self, l: usize) -> Option<usize> {
        if l < self.head {
            return Some(l);
        }
        if l >= self.old_tail {
            return usize::try_from(l as i64 + self.moved).ok();
        }
        None
    }

    fn changed(&self, l: usize) -> bool {
        (self.head..self.new_tail.max(self.head + 1)).contains(&l)
    }
}

fn key(d: &Diagnostic) -> (Option<String>, &str) {
    (d.code_text(), d.message.as_str())
}

/// The errors of `now` (the file's text `lines`) against `before`.
pub fn delta<'a>(before: &Snapshot, now: &'a [Diagnostic], lines: &[String]) -> Delta<'a> {
    let shift = Shift::of(&before.lines, lines);
    let errors: Vec<&Diagnostic> = now.iter().filter(|d| d.is_error()).collect();
    let mut taken = vec![false; errors.len()];
    let mut out = Delta::default();
    for old in before.errors.iter().filter(|d| d.is_error()) {
        let at = shift.line(old.range.start.line as usize);
        let found = errors.iter().enumerate().position(|(i, e)| {
            let line = e.range.start.line as usize;
            !taken[i]
                && key(e) == key(old)
                && match at {
                    Some(l) => l == line,
                    None => shift.changed(line),
                }
        });
        match found {
            Some(i) => {
                taken[i] = true;
                out.still += 1;
            }
            None => out.fixed += 1,
        }
    }
    out.new = errors
        .into_iter()
        .zip(taken)
        .filter(|(_, t)| !t)
        .map(|(e, _)| e)
        .collect();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn err(line: u32, code: &str, message: &str) -> Diagnostic {
        serde_json::from_value(json!({
            "range": {"start": {"line": line, "character": 0}, "end": {"line": line, "character": 1}},
            "severity": 1, "code": code, "message": message,
        }))
        .unwrap()
    }

    fn lines(s: &str) -> Vec<String> {
        s.lines().map(String::from).collect()
    }

    /// Two lines inserted at line 2: the error above keeps its line, the one
    /// below moves by two and is still the same; one in the changed lines is
    /// new; one gone is fixed.
    #[test]
    fn errors_are_matched_with_their_lines_moved_by_the_edit() {
        let before = Snapshot {
            errors: vec![
                err(0, "E1", "above"),
                err(3, "E2", "below"),
                err(4, "E3", "gone"),
            ],
            lines: lines("a\nb\nc\nd\ne\n"),
            aside: None,
        };
        let now_text = lines("a\nb\nNEW1\nNEW2\nc\nd\ne\n");
        let now = vec![
            err(0, "E1", "above"),
            err(2, "E9", "made by the edit"),
            err(5, "E2", "below"),
        ];
        let d = delta(&before, &now, &now_text);
        assert_eq!((d.still, d.fixed), (2, 1), "{d:?}");
        assert_eq!(d.new.len(), 1);
        assert_eq!(d.new[0].message, "made by the edit");
        // The same error at a line the edit did not move is not the same.
        let moved = vec![err(4, "E2", "below")];
        let d = delta(&before, &moved, &now_text);
        assert_eq!((d.new.len(), d.fixed, d.still), (1, 3, 0));
        // An error inside the changed lines matches the same error there.
        let inside = Snapshot {
            errors: vec![err(1, "E5", "in the change")],
            lines: lines("a\nb\nc\n"),
            aside: None,
        };
        let now = [err(2, "E5", "in the change")];
        let d = delta(&inside, &now, &lines("a\nx\ny\nc\n"));
        assert_eq!((d.new.len(), d.fixed, d.still), (0, 0, 1));
    }

    #[test]
    fn the_board_keeps_each_files_last_block() {
        let seen = Seen::default();
        for i in 0..(KEPT + 5) {
            seen.put(Path::new(&format!("/w/{i}.rs")), Snapshot::default());
        }
        assert!(seen.get(Path::new("/w/0.rs")).is_none(), "the oldest went");
        assert!(seen
            .get(Path::new(&format!("/w/{}.rs", KEPT + 4)))
            .is_some());
    }
}

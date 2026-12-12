//! The bounds on a fix's commit (issue 36), judged by code on that commit alone, before the gate
//! runs again. Each refusal has its bound's name (the `self.fix.refused` row's `bound`) and its own
//! words:
//!
//! - `size`: more lines (added and removed) or files than `[self_fix] lines` and `files`, the
//!   owner's setting;
//! - `second`: a fix at this point of this branch was tried before ([`super::make`]);
//! - `history`: the tree's git state moved under the fixer ([`State`]): only the code commits, and
//!   signs, what the fixer changed.
//!
//! **What is not a bound any more** (issue 96; the owner, 2026-12-09: an item is "an open world
//! problem with a fix or a feature, that theseus has full power to run itself"): which files the
//! fix touches. The fixer has the whole tree, tests and the gate's scripts included, and the loop's
//! own code with them. The rules that held it to the item's subject test (`tests`), off the keel
//! table's paths and the loop's own judge (`guarded-path`), and off anything main's keel guard
//! flags in the fix alone are gone, and so is the prompt guidance that went with them. What makes
//! a fix trustworthy is unchanged and is not here: the builder's model reads the fix's commit alone
//! and must accept it (`approver`), the gate runs again, the join's independent review reads the
//! whole branch, and the join's keel check (`join::keel`, main's guard over the whole branch) names
//! a weakened test, a raised cap or a keel file on the owner's one card, as it names a builder's
//! (issue 111): his press in the DM is the acknowledgement.

use std::path::Path;

use anyhow::Result;

use crate::rsi::tree::{Place, Tree};

/// A bound that refused a fix: its name and its words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub bound: &'static str,
    pub why: String,
}

impl Refusal {
    fn new(bound: &'static str, why: impl Into<String>) -> Self {
        Self {
            bound,
            why: why.into(),
        }
    }
}

/// One commit's change: each file with its lines added and removed.
#[derive(Debug, Clone, Default)]
pub struct Change {
    pub files: Vec<(String, u64, u64)>,
}

impl Change {
    /// What `head` changed against `before`, read in `dir`.
    pub fn of(p: &Place, dir: &Path, before: &str, head: &str) -> Result<Self> {
        let range = format!("{before}..{head}");
        let stat = p.git_ok(dir, &["diff", "--numstat", "--no-renames", &range])?;
        let files = stat
            .lines()
            .filter_map(|l| {
                let mut f = l.splitn(3, '\t');
                let add = f.next()?.parse::<u64>().unwrap_or(0);
                let del = f.next()?.parse::<u64>().unwrap_or(0);
                Some((f.next()?.to_string(), add, del))
            })
            .collect();
        Ok(Self { files })
    }

    /// Lines added and removed, together.
    pub fn lines(&self) -> u64 {
        self.files.iter().map(|(_, a, d)| a + d).sum()
    }
}

/// (a) The size: at most `lines` changed lines and `files` files.
pub fn size(c: &Change, lines: u64, files: u64) -> Option<Refusal> {
    let (n, f) = (c.lines(), c.files.len() as u64);
    (n > lines || f > files).then(|| {
        Refusal::new(
            "size",
            format!(
                "the fix changed {n} lines in {f} files, and a fix may change at most {lines} \
                 lines in {files} files"
            ),
        )
    })
}

/// The tree's git state the fixer must leave as it found it: its head, its branch and that
/// branch's ref, the stash, and no merge, rebase or pick under way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    head: String,
    branch: String,
    tip: String,
    stash: String,
    busy: Vec<String>,
}

impl State {
    pub fn of(p: &Place, t: &Tree) -> Result<Self> {
        let git = |args: &[&str]| p.git_ok(&t.dir, args).unwrap_or_default();
        let gitdir = git(&["rev-parse", "--absolute-git-dir"]);
        let busy = [
            "MERGE_HEAD",
            "CHERRY_PICK_HEAD",
            "REVERT_HEAD",
            "rebase-merge",
            "rebase-apply",
        ]
        .into_iter()
        .filter(|f| Path::new(&gitdir).join(f).exists())
        .map(str::to_string)
        .collect();
        Ok(Self {
            head: p.git_ok(&t.dir, &["rev-parse", "HEAD"])?,
            branch: git(&["symbolic-ref", "-q", "HEAD"]),
            tip: git(&[
                "rev-parse",
                "-q",
                "--verify",
                &format!("refs/heads/{}", t.branch),
            ]),
            stash: git(&["rev-parse", "-q", "--verify", "refs/stash"]),
            busy,
        })
    }

    /// (e) Why the fixer touched the history, or none.
    pub fn moved(&self, now: &Self) -> Option<Refusal> {
        let what = if self.head != now.head {
            "its head moved"
        } else if self.branch != now.branch {
            "its branch was switched"
        } else if self.tip != now.tip {
            "its branch was moved"
        } else if self.stash != now.stash {
            "the stash changed"
        } else if !now.busy.is_empty() {
            "a merge, rebase or pick was left under way"
        } else {
            return None;
        };
        Some(Refusal::new(
            "history",
            format!(
                "the fixer touched the branch's git state ({what}): only Theseus commits a fix"
            ),
        ))
    }
}

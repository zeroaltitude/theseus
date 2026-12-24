//! Use here (issue 160): what this Theseus runs when its fixes are not on the root's main yet. There is no private
//! main to keep: the line in use is worked out each time, the root's main of now, then each change in use merged in
//! the order it was accepted. A change the root holds by now needs no merge, so it drops out by itself.

use anyhow::Result;

use super::super::git;
use super::book::{Change, PullState};
use crate::rsi::tree::{self, Place, Tree};

/// A line in use, in a tree of its own.
pub struct Line {
    pub t: Tree,
    /// The root's main it stands on.
    pub base: String,
    pub commit: String,
    /// The heads in it, in order.
    pub heads: Vec<String>,
    /// Changes the root's main holds by now.
    pub held: Vec<Change>,
}

/// Why no line was made for the change that was to join it.
pub enum Unmade {
    /// The root's main holds it already.
    Held,
    /// It does not merge onto the line.
    Conflict(String),
    /// One in use already does not fit the root's main of now. Nothing is built without it: the person says whether it
    /// goes.
    Older(Box<Change>, String),
}

/// Whether the root's `main` holds `c` already: its commits, or the commit its pull request was merged as.
fn held(p: &Place, main: &str, c: &Change) -> Result<bool> {
    let mut is = vec![c.head.as_str()];
    if let Some(PullState::Accepted(m)) = c.pull.as_ref().map(|p| &p.state) {
        is.push(m);
    }
    for commit in is.into_iter().filter(|c| !c.is_empty()) {
        let o = p.git(&p.repo, &["merge-base", "--is-ancestor", commit, main])?;
        if o.status.success() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether the root's main of now holds `c`: no build is without it then.
pub fn root_holds(p: &Place, remote: &str, c: &Change) -> Result<bool> {
    git::fetch(p, remote)?;
    held(p, &git::main_of(p, remote)?, c)
}

/// The root's main of now with `used`, then `new` when one is to join them.
pub fn make(
    p: &Place,
    remote: &str,
    used: &[Change],
    new: Option<&Change>,
) -> Result<Result<Line, Unmade>> {
    git::fetch(p, remote)?;
    let base = git::main_of(p, remote)?;
    if let Some(n) = new {
        if held(p, &base, n)? {
            return Ok(Err(Unmade::Held));
        }
    }
    let name = new.or(used.last()).map_or("line", |c| c.branch.as_str());
    let t = git::detached(p, "use", name, &base)?;
    let made = (|| -> Result<Result<Line, Unmade>> {
        let mut line = Line {
            t: t.clone(),
            base: base.clone(),
            commit: base.clone(),
            heads: vec![],
            held: vec![],
        };
        for (c, is_new) in used
            .iter()
            .map(|c| (c, false))
            .chain(new.map(|c| (c, true)))
        {
            if !is_new && held(p, &base, c)? {
                line.held.push(c.clone());
                continue;
            }
            // Asked before it is made, so a merge is never begun that would have to be put back.
            if let Err(why) = git::dry_run(p, &line.commit, &c.head)? {
                return Ok(Err(match is_new {
                    true => Unmade::Conflict(why),
                    false => Unmade::Older(Box::new(c.clone()), why),
                }));
            }
            let message = format!("Use {}: {}", c.branch, c.title);
            line.commit = git::merge(p, &t, &c.head, &message)?;
            line.heads.push(c.head.clone());
        }
        Ok(Ok(line))
    })();
    if !matches!(made, Ok(Ok(_))) {
        let _ = tree::close(p, &t);
    }
    made
}

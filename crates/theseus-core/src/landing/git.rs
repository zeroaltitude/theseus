//! A landing's git: main as the remote has it, the merge in the landing's own tree, and its signature. Each call blocks.

use std::os::unix::process::CommandExt as _;
use std::process::{Command, Output};
use std::sync::mpsc;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use theseus_kernel::children::{self, Kind};

use super::{said, tree_git, Place};

/// The longest one git may take that talks to the remote, or signs.
const WITHIN: Duration = Duration::from_secs(180);

/// `c` to its end, or killed past [`WITHIN`]: a remote that stops answering holds no lock.
pub(crate) fn within(c: Command) -> Result<Output> {
    limited(c, WITHIN)
}

/// `c` to its end, or killed past `limit` with every helper it started.
pub(crate) fn limited(mut c: Command, limit: Duration) -> Result<Output> {
    c.process_group(0);
    let child = children::spawn(Kind::Owned, || c.spawn(), |c| Some(c.id()))
        .context("git could not start")?;
    let pid = child.id() as i32;
    let (done, finished) = mpsc::channel::<()>();
    let watcher = std::thread::spawn(move || {
        if finished.recv_timeout(limit) == Err(mpsc::RecvTimeoutError::Timeout) {
            // SAFETY: a plain signal to the group this child leads; the child is not reaped before `done`.
            unsafe { libc::killpg(pid, libc::SIGKILL) };
        }
    });
    let out = child.wait_with_output();
    drop(done);
    let _ = watcher.join();
    out.context("git did not end")
}

/// Bring `remote`'s main up to date, and no other branch: two fetches of everything once stopped an install.
pub fn fetch(p: &Place, remote: &str) -> Result<()> {
    let spec = format!("+refs/heads/main:refs/remotes/{remote}/main");
    let args = ["fetch", "-q", "--no-tags", remote, &spec];
    said(&args, &within(p.git_command(&p.repo, &args)?)?).map(drop)
}

/// Where `remote`'s main was at the last fetch.
pub fn main_of(p: &Place, remote: &str) -> Result<String> {
    let main = format!("refs/remotes/{remote}/main^{{commit}}");
    p.git_ok(&p.repo, &["rev-parse", "--verify", &main])
}

/// Whether the clone has `commit`.
pub fn has(p: &Place, commit: &str) -> bool {
    let args = ["cat-file", "-e", &format!("{commit}^{{commit}}")];
    p.git(&p.repo, &args).is_ok_and(|o| o.status.success())
}

/// Whether `main` holds `commit`.
pub fn holds(p: &Place, main: &str, commit: &str) -> Result<bool> {
    let args = ["merge-base", "--is-ancestor", commit, main];
    let o = p.git(&p.repo, &args)?;
    match o.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => said(&args, &o).map(|_| false),
    }
}

/// Whether the program built from `running` holds `merge`. One built by hand may be of a commit the clone has yet to fetch; one it
/// cannot find does not hold it.
pub fn runs(p: &Place, remote: &str, running: &str, merge: &str) -> bool {
    let look = || holds(p, running, merge);
    (look().or_else(|_| fetch(p, remote).and_then(|()| look()))).unwrap_or(false)
}

/// The one address the clone pushes `remote` to. None of git's settings may write it anew on the way: main goes where it is read from.
pub fn address(p: &Place, remote: &str) -> Result<String> {
    let of = |more: &[&str]| -> Result<Vec<String>> {
        let args = [&["remote", "get-url"], more, &[remote]].concat();
        let all = p.git_ok(&p.repo, &args)?;
        Ok(all.lines().map(str::to_string).collect())
    };
    match of(&["--push", "--all"])?.as_slice() {
        [one] if of(&["--all"])? == [one.clone()] => Ok(one.clone()),
        _ => {
            bail!("{remote} is not one address for reading and for pushing, so main was not moved")
        }
    }
}

/// A fresh tree at `at`, with an empty place for its build. What an earlier landing left there goes: one lands at a time.
pub fn tree(p: &Place, at: &str) -> Result<()> {
    close(p)?;
    let dir = p.tree();
    std::fs::create_dir_all(dir.parent().context("the tree has no place")?)?;
    std::fs::create_dir_all(p.target())?;
    let to = dir.to_string_lossy();
    p.git_ok(&p.repo, &["worktree", "add", "-q", "--detach", &to, at])?;
    // The gate finds the programs of its benches there.
    std::os::unix::fs::symlink(p.target(), dir.join("target"))?;
    Ok(())
}

/// Remove the landing's tree, whatever state it is in; its build stays.
pub fn close(p: &Place) -> Result<()> {
    if std::fs::symlink_metadata(p.tree()).is_ok() {
        super::remove_all(&p.tree())?;
    }
    p.git_ok(&p.repo, &["worktree", "prune"]).map(drop)
}

/// Merge `commit` into the tree, which stands at main, as `message`; or the paths that conflict.
pub fn merge(p: &Place, commit: &str, message: &str) -> Result<Result<(), String>> {
    let args = [
        "-c",
        "commit.gpgsign=false",
        "merge",
        "-q",
        "--no-ff",
        "--no-verify",
        "-m",
        message,
        commit,
    ];
    let o = p.git(&p.tree(), &args)?;
    if o.status.success() {
        return Ok(Ok(()));
    }
    let open = p.git_ok(&p.tree(), &["diff", "--name-only", "--diff-filter=U"])?;
    if open.is_empty() {
        return said(&args, &o).map(|_| Ok(()));
    }
    Ok(Err(format!(
        "it conflicts with main in {}. Merge main into it, mend that, and land it again",
        open.lines().collect::<Vec<_>>().join(", ")
    )))
}

/// Take what the line count wrote into the merge.
pub fn fold(p: &Place) -> Result<()> {
    let args = [
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-q",
        "--amend",
        "--no-edit",
        "--no-verify",
        "-a",
    ];
    p.git_ok(&p.tree(), &args).map(drop)
}

/// Sign the merge with the clone's key. The commit, which the gate judges and the release build is of.
pub fn sign(p: &Place) -> Result<String> {
    let key = p.signing_key().context(
        "the landing clone has no user.signingkey, and an unsigned merge never reaches main",
    )?;
    let key = format!("user.signingkey={key}");
    let args = [
        "-c",
        &key,
        "commit",
        "-q",
        "--amend",
        "--no-edit",
        "--no-verify",
        "-S",
    ];
    // A key that asks somebody for its passphrase holds the lock no longer than a remote may.
    said(&args, &within(p.git_command(&p.tree(), &args)?)?)?;
    let merge = p.git_ok(&p.tree(), &["rev-parse", "HEAD"])?;
    if !signed(p, &merge)? {
        bail!("the merge {merge} carries no signature after signing");
    }
    Ok(merge)
}

/// Whether commit `c` carries a signature.
pub fn signed(p: &Place, c: &str) -> Result<bool> {
    let raw = p.git_ok(&p.repo, &["cat-file", "commit", c])?;
    Ok(raw.lines().any(|l| l.starts_with("gpgsig")))
}

/// Whether the tree is as `commit` has it: the gate runs the branch's code there, and what it judged is what is pushed.
pub fn untouched(p: &Place, commit: &str) -> Result<bool> {
    let dir = p.tree();
    let here = p.git_ok(&dir, &["rev-parse", "HEAD"])? == commit;
    let clean = p.git_ok(&dir, &["status", "--porcelain", "--untracked-files=no"])?;
    Ok(here && clean.is_empty() && tree_git::nested_repo(&dir).is_none())
}

/// What a push of main found (`owner_proof::door`, the one place main is pushed from).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pushed {
    Done,
    /// Main moved meanwhile: the merge and the gate again.
    Moved(String),
    /// Neither git nor a look at main said whether it arrived.
    Unknown(String),
}

//! The door to main (build 307): the only place in Theseus that moves the project's main, and what it asks first.
//!
//! [`judged`] runs main's own guard, as main has it, over the very merge that is to be pushed. It chooses the range and the
//! guard's variables itself: whatever a gate was told before, and whatever `scripts/gate.sh` became, a merge with an open finding
//! is not pushed, and neither is one on a main without a guard. It reads the guard from git by itself, not by the helpers other
//! code may change. With the owner's press ([`Pressed`]) the guard takes that press for what a press may acknowledge; and every
//! protected file must stand in the merge as it stood in the commit he pressed for. [`push_main`] takes the answer and nothing
//! else.
//!
//! A test here holds that no other file pushes main, sets the guard's variable, or writes a press's receipt. This directory
//! passes main's guard by the owner's signature alone (`scripts/keel-guard.py`, `SIGNATURE_ALONE`).

use std::path::Path;
use std::process::{Command, Output, Stdio};

use anyhow::{bail, Context as _, Result};
use theseus_kernel::children::{self, Kind};

use super::press::Pressed;
use crate::rsi::join::git::{fetch, holds, main_of, not_yours, signed, Pushed, NO_MAIN_KEY};
use crate::rsi::join::{contribute, keel};
use crate::rsi::tree::Place;

/// The variable that hands main's guard the commit the owner pressed yes for (issue 111).
pub const PRESSED_ENV: &str = "THESEUS_KEEL_PRESSED";
/// The one that names another base; never set here.
const BASE_ENV: &str = "THESEUS_KEEL_BASE";
/// The guard, on main.
const GUARD: &str = "scripts/keel-guard.py";

/// What of a commit is asked of the guard.
#[derive(Clone, Copy)]
pub(crate) struct Asked<'a> {
    /// The tree it runs in: the clone, or a tree of its own.
    pub dir: &'a Path,
    /// Whose guard it is.
    pub main: &'a str,
    pub base: &'a str,
    pub head: &'a str,
    pub pressed: Option<&'a Pressed>,
}

/// Git in the clone of `p`, as this directory runs it: reads alone, and nothing the clone's settings could start.
fn reads(p: &Place, args: &[&str]) -> Result<Output> {
    let mut c = Command::new("git");
    c.arg("-C")
        .arg(&p.repo)
        .args(["--no-pager", "--no-replace-objects"])
        .args(["-c", "core.fsmonitor=", "-c", "core.hooksPath=/dev/null"])
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in &p.env {
        c.env(k, v);
    }
    c.env("GIT_TERMINAL_PROMPT", "0");
    let child = children::spawn(Kind::Owned, || c.spawn(), |c| Some(c.id()));
    let o = child.context("git could not start")?.wait_with_output()?;
    if !o.status.success() {
        bail!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&o.stderr).trim()
        );
    }
    Ok(o)
}

/// Main's guard over `a.base..a.head`, as it ended; none where main has no guard, and why where it could not be started.
pub(crate) fn guard(p: &Place, a: Asked<'_>) -> Result<Option<std::io::Result<Output>>> {
    // No guard on main is an answer; a question git did not answer is not.
    let found = reads(p, &["ls-tree", "--full-tree", a.main, "--", GUARD])?;
    let found = String::from_utf8_lossy(&found.stdout).into_owned();
    let Some(blob) = found.split_whitespace().nth(2) else {
        return Ok(None);
    };
    let o = reads(p, &["cat-file", "blob", blob]).context("main's keel guard could not be read")?;
    std::fs::create_dir_all(p.gates())?;
    let script = p.gates().join(format!("keel-guard-{blob}.py"));
    std::fs::write(&script, &o.stdout)?;
    let mut c = Command::new("python3");
    c.arg(&script)
        .arg("--repo")
        .arg(a.dir)
        .args(["--base", a.base, "--head", a.head, "--quiet"])
        .current_dir(a.dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in &p.env {
        c.env(k, v);
    }
    c.env_remove(BASE_ENV).env_remove(PRESSED_ENV);
    if let Some(pressed) = a.pressed {
        c.env(PRESSED_ENV, pressed.commit());
    }
    let run = children::spawn(Kind::Owned, || c.spawn(), |c| Some(c.id()))
        .and_then(std::process::Child::wait_with_output);
    Ok(Some(run))
}

/// A merge that main's guard passed, on the main it was made on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judged {
    base: String,
    merge: String,
}

/// Whether `merge` may be pushed over `base`: main's guard passes it, with the owner's press where it is `pressed`, and what is
/// protected in it is what stands in the commit he pressed for, or in `signed`, the one his signature is on. Why not, in words
/// for him.
pub(crate) fn judged(
    p: &Place,
    base: &str,
    merge: &str,
    pressed: Option<&Pressed>,
    signed: Option<&str>,
) -> Result<Result<Judged, String>> {
    let asked = Asked {
        dir: &p.repo,
        main: base,
        base,
        head: merge,
        pressed,
    };
    match guard(p, asked)? {
        None => {
            return Ok(Err(format!(
                "main has no {GUARD}, which judges what may reach it, so main was not moved"
            )))
        }
        Some(Ok(o)) if o.status.success() => {}
        Some(Ok(o)) => {
            let said = String::from_utf8_lossy(&o.stdout);
            let open: Vec<&str> = said
                .lines()
                .filter_map(|l| l.strip_prefix("  "))
                .filter(|l| !l.starts_with("Keel:"))
                .collect();
            let why = match open.is_empty() {
                true => String::from_utf8_lossy(&o.stderr).trim().to_string(),
                false => open.join("; "),
            };
            return Ok(Err(format!(
                "main's guard does not pass this merge, so main was not moved: {why}"
            )));
        }
        Some(Err(e)) => bail!("main's guard could not run: {e}"),
    }
    if let Some(his) = pressed.map(Pressed::commit).or(signed) {
        let other = keel::held_otherwise(p, base, merge, his)?;
        if !other.is_empty() {
            return Ok(Err(format!(
                "main changed the same guarded files meanwhile, so the merge holds them otherwise than the commit he said \
                 yes to: {}",
                other.join(", ")
            )));
        }
    }
    Ok(Ok(Judged {
        base: base.to_string(),
        merge: merge.to_string(),
    }))
}

/// Push the signed merge `j` to `remote`'s main, which must be where it was judged still. An unsigned commit never goes.
///
/// Never forced: the merge must hold the main it was made on, so main only ever goes forward. The lease adds to that and takes
/// nothing away: GitHub moves main only if it is there at that very moment, so nobody's push meanwhile is built over unseen
/// (issue 172). Main is not looked at first: whoever calls this has just asked how the pull request stands, and nothing
/// that takes time comes between the two.
///
/// `remote` is where main is read, and `to` the address it is pushed to, as the owner's yes named it: a remote that is
/// given another address meanwhile changes nothing of that.
pub(crate) fn push_main(p: &Place, (remote, to): (&str, &str), j: &Judged) -> Result<Pushed> {
    let Judged { base, merge } = j;
    // The clone `theseus self setup` made for contributing says so, and main is never pushed from it (issue 160).
    let told = p.git(&p.repo, &["config", "--get", NO_MAIN_KEY])?;
    if told.stdout.starts_with(b"never") {
        bail!("refused: this clone contributes from a fork, and the root's main is not pushed from it");
    }
    if !signed(p, merge)? {
        bail!("refused: {merge} is not signed, and an unsigned merge never reaches main");
    }
    let spec = format!("{merge}:refs/heads/main");
    // The one ref and nothing beside it, whatever `push.followTags` says.
    if !holds(p, merge, base)? {
        bail!("refused: {merge} does not hold {base}, which main is at");
    }
    let lease = format!("--force-with-lease=refs/heads/main:{base}");
    let args = [
        "push",
        "-q",
        "--no-verify",
        "--no-follow-tags",
        &lease,
        to,
        &spec,
    ];
    // To the address as it was approved, or not at all.
    contribute::road::as_written(p, to)?;
    // With an end to it: a line that went dead would hold the join lock for good. What it writes in the clone is the
    // daemon's, never a watched run's (issue 99).
    let own = crate::rsi::watch::DaemonGit::before(&p.repo, &args);
    // From the clone itself, as the branch goes: a merge's own tree may be given other settings than the clone.
    let o = contribute::push::within(p.git_command(&p.repo, &args)?);
    if let Some(own) = own {
        own.done(o.as_ref().is_ok_and(|o| o.status.success()));
    }
    let o = o?;
    if o.status.success() {
        return Ok(Pushed::Done);
    }
    let said = String::from_utf8_lossy(&o.stderr);
    // A push that lost its answer may have arrived: main says.
    let now = match fetch(p, remote).and_then(|()| main_of(p, remote)) {
        Ok(now) => now,
        Err(_) => {
            return Ok(Pushed::Unknown(format!(
                "whether main took the merge is not known: {}",
                said.trim()
            )))
        }
    };
    if holds(p, &now, merge)? {
        return Ok(Pushed::Done);
    }
    if now != *base {
        return Ok(Pushed::Moved(now));
    }
    if o.status.code().is_none() {
        return Ok(Pushed::Unknown(
            "main did not take the merge in time, and is as it was".into(),
        ));
    }
    bail!(
        "git refused the push of main: {}{}",
        said.trim(),
        not_yours(&said)
    )
}

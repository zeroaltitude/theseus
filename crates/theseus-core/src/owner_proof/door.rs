//! The door to main (build 307): the only place in Theseus that moves the project's main, and what it asks first.
//!
//! [`judged`] runs main's own guard, as main has it, over the very merge that is to be pushed. It chooses the range and the
//! guard's variables itself: whatever a gate was told before, and whatever `scripts/gate.sh` became, a merge with an open finding
//! is not pushed, and neither is one on a main without a guard. It reads the guard from git by itself, not by the helpers other
//! code may change. With the owner's word ([`Pressed`]) the guard takes it for what such a word may acknowledge, where the merge
//! holds the file as the commit had it. [`push_main`] takes the answer and nothing else.
//!
//! A test here holds that no other file pushes main, sets the guard's variable, or writes a press's receipt. This directory
//! passes main's guard by the owner's signature alone (`scripts/keel-guard.py`, `SIGNATURE_ALONE`).

use std::path::Path;
use std::process::{Command, Output, Stdio};

use anyhow::{bail, Context as _, Result};
use theseus_kernel::children::{self, Kind};

use super::press::Pressed;
use crate::landing::git::{fetch, holds, main_of, signed, within, Pushed};
use crate::landing::Place;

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
    c.env_remove(BASE_ENV).env_remove(PRESSED_ENV);
    if let Some(pressed) = a.pressed {
        c.env(PRESSED_ENV, pressed.commit());
    }
    let run = children::spawn(Kind::Owned, || c.spawn(), |c| Some(c.id()))
        .and_then(std::process::Child::wait_with_output);
    Ok(Some(run))
}

/// What main's guard has to say of a commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Guarded {
    /// The guarded files it changes, which the owner's word passes; none, mostly.
    Files(Vec<String>),
    /// Files that his signature alone passes, and that are not signed.
    Signature(Vec<String>),
}

/// What `commit` changes of what is guarded, from where it left `main`.
pub(crate) fn guarded(p: &Place, main: &str, commit: &str) -> Result<Guarded> {
    let base = reads(p, &["merge-base", main, commit])?;
    let base = String::from_utf8_lossy(&base.stdout).trim().to_string();
    let asked = Asked {
        dir: &p.repo,
        main,
        base: &base,
        head: commit,
        pressed: None,
    };
    let o = match guard(p, asked)? {
        Some(ran) => ran.context("main's guard could not run")?,
        None => bail!("main has no {GUARD}, which judges what may reach it"),
    };
    let said = String::from_utf8_lossy(&o.stdout);
    let signature: Vec<String> = (said.lines())
        .filter_map(|l| l.trim().strip_prefix("keel: only a signature: "))
        .map(str::to_string)
        .collect();
    if !signature.is_empty() {
        return Ok(Guarded::Signature(signature));
    }
    // An open finding is `  <path>:<line>: <rule>: …`.
    let mut files: Vec<String> = (said.lines())
        .filter_map(|l| l.strip_prefix("  ").filter(|l| !l.starts_with("Keel:")))
        .filter_map(|l| {
            let (path, line) = l.split_once(": ")?.0.rsplit_once(':')?;
            line.parse::<u64>().is_ok().then(|| path.to_string())
        })
        .collect();
    files.sort();
    files.dedup();
    // A guard that found something and named nothing did not read the commit.
    if files.is_empty() && !o.status.success() {
        bail!(
            "main's guard did not say what it found: {}",
            String::from_utf8_lossy(&o.stderr).trim()
        );
    }
    Ok(Guarded::Files(files))
}

/// A merge that main's guard passed, on the main it was made on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judged {
    base: String,
    merge: String,
}

/// Whether `merge` may be pushed over `base`: main's guard passes it, with the owner's word where it is `pressed`. Why not, in words
/// for him.
pub(crate) fn judged(
    p: &Place,
    base: &str,
    merge: &str,
    pressed: Option<&Pressed>,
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
    Ok(Ok(Judged {
        base: base.to_string(),
        merge: merge.to_string(),
    }))
}

/// Push the signed merge `j` to `remote`'s main, which must be where it was judged still. An unsigned commit never goes.
///
/// Never forced: the merge must hold the main it was made on, so main only ever goes forward. The lease adds to that and takes
/// nothing away: GitHub moves main only if it is there at that very moment, so nobody's push meanwhile is built over unseen
/// (issue 172).
///
/// `remote` is where main is read, and `to` the one address it is pushed to.
pub(crate) fn push_main(p: &Place, (remote, to): (&str, &str), j: &Judged) -> Result<Pushed> {
    let Judged { base, merge } = j;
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
    // With an end to it: a line that went dead would hold the lock on main for good. From the clone itself: a merge's own tree may
    // be given other settings than the clone.
    let o = within(p.git_command(&p.repo, &args)?)?;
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
    bail!("git refused the push of main: {}", said.trim())
}

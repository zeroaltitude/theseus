//! The one push of a contributed change (issue 160): one commit, by its full id, to a new branch of the person's
//! fork. It runs in an empty repository made for it, which borrows the clone's objects and has no config, hook or
//! remote of its own, in an environment that holds nothing but the key's header for that one address. So nothing the
//! clone, the user or the system configured decides where it goes, and nothing else is ever given the key.

use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use anyhow::{Context, Result};
use theseus_kernel::children::{self, Kind};

use super::github::git_env;
use super::sending::Sending;
use crate::rsi::tree::Place;
use crate::rsi::tree_git;
use crate::secrets::Secret;

/// What a push came to: never git's own words, which may quote what it was given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pushed {
    /// The fork's branch holds the commit.
    Done,
    /// A branch of that name holds something else: nothing was written.
    Taken,
    /// The fork refused the key.
    Refused,
    /// No repository of that name, or the key may not see it.
    NotFound,
    /// It did not answer, or failed some other way: worth another try.
    NoAnswer,
}

impl Pushed {
    pub fn words(self) -> &'static str {
        match self {
            Self::Done => "it is on the fork",
            Self::Taken => "the fork has a branch of that name that holds something else",
            Self::Refused => "GitHub refused the key",
            Self::NotFound => "GitHub knows no such fork, or the key may not see it",
            Self::NoAnswer => "GitHub did not answer",
        }
    }
}

/// The push's own repository, gone when it is done.
struct Gone(PathBuf);

impl Drop for Gone {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A bare repository made for one errand, which borrows the clone's objects and has no config of anybody's.
fn errand(p: &Place, env: &[(String, String)]) -> Result<Gone> {
    let objects = tree_git::common_dir(&p.repo)
        .context("the clone has no git directory")?
        .join("objects");
    let dir = Gone(
        p.root()
            .join(format!("send-{}", uuid::Uuid::now_v7().simple())),
    );
    std::fs::create_dir_all(&dir.0).context("the repository made for the errand")?;
    if !run(&dir.0, &["init", "-q", "--bare", "."], env)?.0 {
        anyhow::bail!("git could not make a repository in {}", p.root().display());
    }
    std::fs::write(
        dir.0.join("objects/info/alternates"),
        format!("{}\n", objects.display()),
    )?;
    Ok(dir)
}

/// The root's main of now, from `url` and nowhere else: read in a repository made for it, so that no rewrite, mirror or
/// proxy of a config's stands in for the root, then put in the clone under `to`. None when it could not be read.
pub fn root_main(p: &Place, url: &str, to: &str) -> Result<Option<String>> {
    let dir = errand(p, &[])?;
    let here = "+refs/heads/main:refs/heads/main";
    if !run(&dir.0, &["fetch", "-q", "--no-tags", url, here], &[])?.0 {
        return Ok(None);
    }
    let (ok, at, _) = run(
        &dir.0,
        &["rev-parse", "--verify", "refs/heads/main^{commit}"],
        &[],
    )?;
    let at = at.trim().to_string();
    if !ok || at.is_empty() {
        return Ok(None);
    }
    let from = dir.0.display().to_string();
    let spec = format!("+refs/heads/main:{to}");
    p.git_ok(
        &p.repo,
        &["fetch", "-q", "--no-tags", "--refmap=", &from, &spec],
    )?;
    // What came is what was read, or it is not used.
    let got = p.git_ok(
        &p.repo,
        &["rev-parse", "--verify", &format!("{to}^{{commit}}")],
    )?;
    Ok((got == at).then_some(at))
}

/// Push `s.commit` to `url`'s `s.branch`, which must not be there yet or hold that very commit.
pub fn push(p: &Place, s: &Sending, base: Option<&str>, url: &str, key: &Secret) -> Result<Pushed> {
    let env = git_env(base, key);
    let dir = errand(p, &env)?;
    let git = |args: &[&str]| run(&dir.0, args, &env);
    let name = format!("refs/heads/{}", s.branch);
    let there = || -> Result<Result<Option<String>, Pushed>> {
        let (ok, out, err) = git(&["ls-remote", "--refs", url, &name])?;
        Ok(match ok {
            true => Ok(out.split_whitespace().next().map(str::to_string)),
            false => Err(class_of(&err)),
        })
    };
    match there()? {
        Err(why) => return Ok(why),
        Ok(Some(at)) if at == s.commit => return Ok(Pushed::Done),
        Ok(Some(_)) => return Ok(Pushed::Taken),
        Ok(None) => {}
    }
    // The empty lease: it is made only where there is still none.
    let lease = format!("--force-with-lease={name}:");
    let spec = format!("{}:{name}", s.commit);
    let (ok, _, err) = git(&["push", "-q", "--no-verify", &lease, url, &spec])?;
    if !ok {
        return Ok(class_of(&err));
    }
    // Read back: a pull request takes whatever the branch holds.
    Ok(match there()? {
        Ok(Some(at)) if at == s.commit => Pushed::Done,
        Ok(_) => Pushed::Taken,
        Err(why) => why,
    })
}

/// One git in `dir`: whether it succeeded, what it printed, and its errors (for their kind alone).
fn run(dir: &Path, args: &[&str], env: &[(String, String)]) -> Result<(bool, String, String)> {
    let mut c = Command::new("git");
    c.args(tree_git::HARDENED)
        .args(args)
        .current_dir(dir)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", dir)
        .env("LC_ALL", "C")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .envs(env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let out = within(c)?;
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    Ok((out.status.success(), text(&out.stdout), text(&out.stderr)))
}

/// The longest one git of a push may take: a branch of one commit is seconds.
const LIMIT: Duration = Duration::from_secs(180);

/// `c` to its end, or, past [`LIMIT`], killed with every helper it started: a peer that stops answering holds no pass.
fn within(mut c: Command) -> Result<std::process::Output> {
    c.process_group(0);
    let child = children::spawn(Kind::Owned, || c.spawn(), |c| Some(c.id()))
        .context("git could not start")?;
    let pid = child.id() as i32;
    let (done, finished) = mpsc::channel::<()>();
    let watcher = std::thread::spawn(move || {
        if finished.recv_timeout(LIMIT) == Err(mpsc::RecvTimeoutError::Timeout) {
            // SAFETY: a plain signal to the group this child leads; the child is not reaped before `done`.
            unsafe { libc::killpg(pid, libc::SIGKILL) };
        }
    });
    let out = child.wait_with_output();
    drop(done);
    let _ = watcher.join();
    out.context("git did not end")
}

/// The kind of git's failure.
fn class_of(err: &str) -> Pushed {
    let e = err.to_ascii_lowercase();
    let has = |w: &[&str]| w.iter().any(|w| e.contains(w));
    if has(&["stale info", "[rejected]", "already exists"]) {
        Pushed::Taken
    } else if has(&[
        "403",
        "401",
        "denied",
        "authentication failed",
        "could not read username",
        "[remote rejected]",
    ]) {
        Pushed::Refused
    } else if has(&[
        "not found",
        "404",
        "does not exist",
        "does not appear to be a git repository",
    ]) {
        Pushed::NotFound
    } else {
        Pushed::NoAnswer
    }
}

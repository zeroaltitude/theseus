//! A take (issue 180): the pull request that the maintainer said yes to, merged by the join's road with one thing changed. Main's
//! gate runs on the merge as it does on a join's own, but in the project's public checks, because the change is a stranger's: nothing
//! of it is built or run on this machine.
//!
//! 1. **Fetched**, as objects, and only if it is the commit his card named.
//! 2. **Looked at whole** ([`merged`]): merged with main in a tree of its own, counted by main's counter, and read there once more, by
//!    main's guard, the join's classes and the project's list. What GitHub showed was a page of it; this is what would land. No
//!    link and no other repository may come with it.
//! 3. **Gated**: that merge goes up as a branch `take/…`, whose public gate is main's on that very commit.
//! 4. **Landed** ([`Core::takes_landed`]) once the gate is green: under the join's lock, while main is where it was and the pull request
//!    as he saw it, the same tree on the same parents is signed and main is moved to it, by a lease and never by force.
//!
//! Each step is in the book before it is done, and a take that was cut off goes on where it was.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result};

use super::book::{Book, Merge, Step, Taking, Theirs};
use super::look::{self, Gate, FULL_GATE, WORKFLOW};
use super::rules::{Rules, Touches};
use super::At;
use crate::fact::rsi_contribute::SelfTaken;
use crate::owner_note::Kind as Note;
use crate::owner_proof::door;
use crate::rpc::Core;
use crate::rsi::join::contribute::push::{self, Pushed, To};
use crate::rsi::join::contribute::sending::{self, Sending};
use crate::rsi::join::{
    blocking, dependencies, git, keel, lock, lock_dir, refused, short, stats, Seams, TRIES,
};
use crate::rsi::signers;
use crate::rsi::tree::{self, Place};

/// How long the public gate may take before he is told that it does not come.
const GATE_MS: u64 = 6 * 60 * 60 * 1000;

/// How long a take waits for the join's lock: the next look tries again, and the joins of this pass wait behind it.
const LOCK_WAIT: Duration = Duration::from_secs(60);

/// Why a take came to nothing, in words for him.
type Refused = String;

impl Core {
    /// Bring every take on as far as it goes now.
    pub(super) async fn takes_land(
        self: &Arc<Self>,
        at: &At,
        now_ms: u64,
        seams: &Seams,
    ) -> Result<()> {
        for t in Book::read(&self.store)?.theirs {
            let Step::Take(taking) = &t.step else {
                continue;
            };
            if refused(self).is_some() {
                return Ok(());
            }
            // One that waits for GitHub holds no other back.
            if let Err(e) = self.takes_on(at, &t, taking, now_ms, seams).await {
                tracing::warn!(error = %format!("{e:#}"), number = t.number, "self-takes: a take did not go on");
            }
        }
        Ok(())
    }

    async fn takes_on(
        self: &Arc<Self>,
        at: &At,
        t: &Theirs,
        taking: &Taking,
        now_ms: u64,
        seams: &Seams,
    ) -> Result<()> {
        // Main holds the signed one: a stop, or a lost answer, came after it was moved.
        if let Some(signed) = &taking.signed {
            let (p, r, s) = (at.place.clone(), at.remote.clone(), signed.clone());
            let held = blocking(move || {
                git::fetch(&p, &r)?;
                Ok(git::known(&p, &s)? && git::holds(&p, &git::main_of(&p, &r)?, &s)?)
            });
            if held.await? {
                return self.takes_done(t, signed);
            }
        }
        let Some(_) = self.takes_still(at, t).await? else {
            return Ok(());
        };
        let Some(m) = &taking.merge else {
            return self.takes_made(at, t, taking.tries, now_ms, seams).await;
        };
        let Some(up_ms) = m.up_ms else {
            return self.takes_up(at, t, m, now_ms).await;
        };
        let of = (WORKFLOW, "push", Some(m.branch.as_str()));
        let ran = at.hub.ran(&at.root, of, &m.commit).await?;
        match ran.as_ref().and_then(|r| r.ended.as_deref()) {
            Some(ended) => {
                let jobs = at
                    .hub
                    .jobs(&at.root, ran.as_ref().map(|r| r.id).unwrap_or_default())
                    .await?;
                let held = |(n, c): &(String, String)| n == FULL_GATE && c == "success";
                // The run as a whole, of that very commit, and in it the job that says that each of the others held.
                if ended == "success" && jobs.iter().any(held) {
                    return self.takes_landed(at, t, taking, m, seams).await;
                }
                let red: Vec<String> = (jobs.iter())
                    .filter(|(_, c)| !matches!(c.as_str(), "success" | "skipped"))
                    .map(|(n, _)| n.clone())
                    .collect();
                let why = format!(
                    "the public gate was red on its merge with main ({})",
                    if red.is_empty() {
                        ended.to_string()
                    } else {
                        red.join(", ")
                    }
                );
                self.takes_refused(t, (&why, true))
            }
            None if now_ms.saturating_sub(up_ms) > GATE_MS => {
                let why = "the public gate did not come to an end on its merge with main within six hours";
                self.takes_refused(t, (why, true))
            }
            None => Ok(()),
        }
    }

    /// Make the merge of `t` with main of now, and put it up for its gate.
    async fn takes_made(
        self: &Arc<Self>,
        at: &At,
        t: &Theirs,
        tries: u32,
        now_ms: u64,
        seams: &Seams,
    ) -> Result<()> {
        if tries >= TRIES {
            let why = format!("main moved during each of {TRIES} gates");
            return self.takes_refused(t, (&why, true));
        }
        // Its checks may have run again since his card was asked.
        if look::gate(&at.hub, &at.root, &t.head).await?.0 != Gate::Green {
            let why = "its public checks are not green any more";
            return self.takes_refused(t, (why, true));
        }
        let (p, r, url) = (at.place.clone(), at.remote.clone(), own_url(at)?);
        let (n, head) = (t.number, t.head.clone());
        let (limit, cuts) = (seams.stats_limit, self.tools.scrubber.cuts());
        let made = blocking(move || {
            fetched(&p, &url, n, &head)?;
            git::fetch(&p, &r)?;
            let base = git::main_of(&p, &r)?;
            let message = message(n);
            merged(&p, &base, (n, &head, &message), limit, &cuts)
        });
        let m = match made.await? {
            Ok(m) => m,
            Err(why) => return self.takes_refused(t, (&why, false)),
        };
        // Written first: a stop after this puts this very one up, and no second.
        self.takes_kept(t.key(), |t| {
            t.step = Step::Take(Taking {
                merge: Some(m.clone()),
                tries: tries + 1,
                signed: None,
            });
        })?;
        self.takes_up(at, t, &m, now_ms).await
    }

    /// Put `m` up for its gate. Asked twice it is there once.
    async fn takes_up(self: &Arc<Self>, at: &At, t: &Theirs, m: &Merge, now_ms: u64) -> Result<()> {
        // What was changed or halted while it was made does not go up.
        if self.takes_still(at, t).await?.is_none() || refused(self).is_some() {
            return Ok(());
        }
        match self.takes_branch(at, m, true).await? {
            Pushed::Done => self.takes_kept(t.key(), |t| {
                if let Step::Take(Taking { merge: Some(m), .. }) = &mut t.step {
                    m.up_ms = Some(now_ms);
                }
            }),
            Pushed::Halted => Ok(()),
            // Whether it is there is not known: the next look puts it up again.
            Pushed::NoAnswer => anyhow::bail!("{}", Pushed::NoAnswer.words()),
            why => {
                let why = format!(
                    "the branch for its gate could not be put up: {}",
                    why.words()
                );
                self.takes_refused(t, (&why, true))
            }
        }
    }

    /// The gate was green on `m`: main moves to it, signed.
    async fn takes_landed(
        self: &Arc<Self>,
        at: &At,
        t: &Theirs,
        taking: &Taking,
        m: &Merge,
        seams: &Seams,
    ) -> Result<()> {
        let holder = format!(
            "theseusd self-take #{} (pid {})",
            t.number,
            std::process::id()
        );
        let held = lock::take(
            &lock_dir(&self.cfg),
            &holder,
            seams.lock_wait.min(LOCK_WAIT),
            seams.lock_every,
            || refused(self),
        )
        .await?;
        let held = match held {
            Ok(held) => held,
            Err(why) => anyhow::bail!("the join lock was not taken: {why}"),
        };
        let done = self.takes_moved(at, t, taking, m, seams).await;
        let said = match &done {
            Ok(Some(s)) => format!("took #{} as {s}", t.number),
            Ok(None) => format!("stopped #{}", t.number),
            Err(e) => format!("failed #{}: {e:#}", t.number),
        };
        if let Err(e) = held.release(&said) {
            tracing::warn!(error = %format!("{e:#}"), "self-takes: the join lock was not released");
        }
        match done? {
            Some(signed) => self.takes_done(t, &signed),
            None => Ok(()),
        }
    }

    /// Under the lock: the signed commit that main moved to; none when it goes on otherwise, which is written.
    async fn takes_moved(
        self: &Arc<Self>,
        at: &At,
        t: &Theirs,
        taking: &Taking,
        m: &Merge,
        seams: &Seams,
    ) -> Result<Option<String>> {
        let (p, r, base) = (at.place.clone(), at.remote.clone(), m.base.clone());
        let stands = blocking(move || {
            git::fetch(&p, &r)?;
            Ok((git::main_of(&p, &r)? == base, signers::signs(&p, &base)?))
        });
        let again = |s: &Arc<Self>| {
            s.takes_kept(t.key(), |t| {
                t.step = Step::Take(Taking {
                    tries: taking.tries,
                    ..Taking::default()
                });
            })
        };
        match stands.await? {
            // The gate judged a merge with another main: it is made and judged anew.
            (false, _) => {
                again(self)?;
                return Ok(None);
            }
            (true, Some(true)) => {}
            (true, _) => {
                let why = "the key this clone signs with is not on the project's list of signers any more";
                self.takes_refused(t, (why, true))?;
                return Ok(None);
            }
        }
        let (p, mc, head, n) = (at.place.clone(), m.clone(), t.head.clone(), t.number);
        let signed = blocking(move || signed(&p, &mc, &head, n)).await?;
        self.takes_kept(t.key(), |t| {
            if let Step::Take(taking) = &mut t.step {
                taking.signed = Some(signed.clone());
            }
        })?;
        if let Some(f) = &seams.before_push {
            f(taking.tries);
        }
        let (p, base, s) = (at.place.clone(), m.base.clone(), signed.clone());
        let judged = match blocking(move || door::judged(&p, &base, &s, None, None)).await? {
            Ok(j) => j,
            Err(why) => {
                self.takes_refused(t, (&why, false))?;
                return Ok(None);
            }
        };
        // The last look before main moves: its writer may have changed it, and he may have halted, while the gate ran and it was signed.
        if self.takes_still(at, t).await?.is_none() || refused(self).is_some() {
            return Ok(None);
        }
        let (p, r, url) = (at.place.clone(), at.remote.clone(), own_url(at)?);
        match blocking(move || door::push_main(&p, (&r, &url), &judged)).await? {
            git::Pushed::Done => Ok(Some(signed)),
            git::Pushed::Moved(_) => {
                again(self)?;
                Ok(None)
            }
            git::Pushed::Unknown(why) => anyhow::bail!("{why}"),
        }
    }

    /// Main holds it, as `signed`: written, told, and its branch gone.
    fn takes_done(&self, t: &Theirs, signed: &str) -> Result<()> {
        let fact = SelfTaken {
            number: t.number,
            head: t.head.clone(),
            merge: signed.to_string(),
            url: t.url.clone(),
        };
        let rec = self.rec(None);
        let why = "main holds it, and the project's public gate was green on that merge first";
        let text = format!(
            "As {}. The next build that is installed has it.",
            short(signed)
        );
        self.takes_told(
            t,
            (Note::Fyi, "Taken", why, &text),
            vec![rec.row(&fact)?],
            |t| t.goes_on(Step::Done(signed.to_string())),
        )?;
        rec.announce(&fact);
        Ok(())
    }

    /// It is not taken after all, `why`: he is told, and it comes back on the list with that on its card; with another take on it when
    /// one could come to something (`again`).
    fn takes_refused(&self, t: &Theirs, (why, again): (&str, bool)) -> Result<()> {
        let text = "Main is as it was. It comes back on the list.";
        let note = (Note::Fyi, "Not taken", why, text);
        self.takes_told(t, note, vec![], |t| {
            t.refused = Some((why.to_string(), again));
            t.goes_on(Step::Open);
        })?;
        Book::update(&self.store, |b| b.listed.retain(|k| *k != t.key()))
    }

    /// Take away the branches that are of no use any more: each until it is gone, or somebody else's.
    pub(super) async fn takes_swept(self: &Arc<Self>, at: &At) -> Result<()> {
        for m in Book::read(&self.store)?.over {
            if refused(self).is_some() {
                return Ok(());
            }
            match self.takes_branch(at, &m, false).await {
                Ok(Pushed::Done | Pushed::Taken) => {
                    let (p, kept) = (at.place.clone(), kept_merge(&m.branch));
                    blocking(move || p.git_ok(&p.repo, &["update-ref", "-d", &kept]).map(drop))
                        .await?;
                    Book::update(&self.store, |b| b.over.retain(|o| *o != m))?;
                }
                _ => {
                    tracing::warn!(branch = %m.branch, "self-takes: the branch of a gate is still there")
                }
            }
        }
        Ok(())
    }

    /// The branch of `m` at the root made to hold it (`put`), or made not to be there.
    pub(super) async fn takes_branch(
        self: &Arc<Self>,
        at: &At,
        m: &Merge,
        put: bool,
    ) -> Result<Pushed> {
        let core = self.clone();
        let s = Sending {
            commit: m.commit.clone(),
            branch: m.branch.clone(),
            ..Sending::default()
        };
        let (p, to) = (at.place.clone(), To::Own { url: own_url(at)? });
        blocking(move || match put {
            // Asked once more right before it goes: the look at what is there may have waited minutes.
            true => push::push(&p, &s, &to, &|| refused(&core).is_none()),
            false => push::take_away(&p, &s, &to),
        })
        .await
    }
}

fn own_url(at: &At) -> Result<String> {
    at.road
        .own
        .clone()
        .context("this install merges into no root of its own")
}

/// The ref a pull request's commit is kept under in the clone.
fn kept(n: u64) -> String {
    format!("refs/theseus/theirs/{n}")
}

/// The ref a merge is kept under from when it is made until its `branch` is gone.
fn kept_merge(branch: &str) -> String {
    format!("refs/theseus/{branch}")
}

/// Fetch the commit of pull request `n` from the root at `url`: `head`, or nothing.
fn fetched(p: &Place, url: &str, n: u64, head: &str) -> Result<()> {
    let spec = format!("+refs/pull/{n}/head:{}", kept(n));
    // Its objects are checked as they come, and nothing of the clone's settings adds another ref.
    let args = [
        "-c",
        "fetch.fsckObjects=true",
        "fetch",
        "-q",
        "--no-tags",
        "--no-recurse-submodules",
        "--refmap=",
        url,
        &spec,
    ];
    crate::rsi::join::contribute::road::as_written(p, url)?;
    let o = push::within(p.git_command(&p.repo, &args)?)?;
    anyhow::ensure!(
        o.status.success(),
        "the pull request's commit could not be fetched"
    );
    let got = p.git_ok(
        &p.repo,
        &["rev-parse", "--verify", &format!("{}^{{commit}}", kept(n))],
    )?;
    anyhow::ensure!(
        got == head,
        "the pull request holds another commit than the one that was looked at"
    );
    Ok(())
}

/// The message of the merge: code's own, and no word of the writer's. What stands in a commit of main is read by GitHub, which closes
/// issues by it, and by this loop.
fn message(n: u64) -> String {
    format!(
        "Merge pull request #{n}\n\nOffered to the project from outside. The maintainer said yes to it, if the \
         project's public gate accepts this very merge."
    )
}

/// The merge of `head` with the main `base`, made, counted and looked at; or why it is not to go anywhere.
fn merged(
    p: &Place,
    base: &str,
    (n, head, message): (u64, &str, &str),
    limit: Duration,
    cuts: &crate::scrub::Cuts,
) -> Result<Result<Merge, Refused>> {
    let p = &sending::as_sent(p);
    if git::holds(p, base, head)? {
        return Ok(Err("main holds it already".into()));
    }
    let rules = Rules::at(p, base)?;
    let from = git::merge_base(p, base, head)?;
    if let Err(why) = small(p, base, head)? {
        return Ok(Err(why));
    }
    // Before a file of it stands anywhere: a change of git's own settings could make the checkout run something.
    if let Err(why) = fit(p, &rules, base, &from, head)? {
        return Ok(Err(why));
    }
    if let Err(why) = git::dry_run(p, base, head)? {
        return Ok(Err(why));
    }
    let t = git::detached(p, "take", &format!("take-{n}"), base)?;
    let made = (|| -> Result<String> {
        let made = git::merge(p, &t, head, message)?;
        Ok(stats::count(p, &t, base, &made, limit, cuts, None)?.merge)
    })();
    let _ = tree::close(p, &t);
    let commit = made?;
    // And as it would land: a file that main moved meanwhile is another file.
    if let Err(why) = fit(p, &rules, base, base, &commit)? {
        return Ok(Err(why));
    }
    let tree = p.git_ok(
        &p.repo,
        &["rev-parse", "--verify", &format!("{commit}^{{tree}}")],
    )?;
    // plain cut: a commit's first digits
    let branch = format!("take/{n}-{}", &commit[..8]);
    // Nothing else keeps it once its tree is gone.
    p.git_ok(&p.repo, &["update-ref", &kept_merge(&branch), &commit])?;
    Ok(Ok(Merge {
        commit,
        tree,
        base: base.to_string(),
        branch,
        up_ms: None,
    }))
}

/// The largest file that may come with a pull request, in whatever commit of it.
const LARGEST: &str = "1m";

/// Whether the commits that `head` brings to `base` hold nothing that is large or that nobody can read, also where a later one takes it
/// out again: main keeps all of them for good, and what is looked at is only what is left at the end.
fn small(p: &Place, base: &str, head: &str) -> Result<Result<(), Refused>> {
    let range = format!("{base}..{head}");
    let filter = format!("--filter=blob:limit={LARGEST}");
    let all = p.git_ok(
        &p.repo,
        &[
            "rev-list",
            "--objects",
            &filter,
            "--filter-print-omitted",
            &range,
        ],
    )?;
    if all.lines().any(|l| l.starts_with('~')) {
        return Ok(Err(
            "a file of more than a megabyte is in one of its commits".into(),
        ));
    }
    let each = p.git_ok(
        &p.repo,
        &[
            "log",
            "--format=",
            "--numstat",
            "-z",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
            &range,
        ],
    )?;
    Ok(
        match each
            .split('\0')
            .any(|l| l.trim_start().starts_with("-\t-\t"))
        {
            true => Err("one of its commits holds a file that nobody can read as text".into()),
            false => Ok(()),
        },
    )
}

/// Whether what `from..to` changes may be taken: no link and no other repository, nothing the project's list names, nothing that main's
/// guard finds.
fn fit(p: &Place, rules: &Rules, main: &str, from: &str, to: &str) -> Result<Result<(), Refused>> {
    let raw = p.git_ok(
        &p.repo,
        &[
            "diff",
            "--raw",
            "-z",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
            "--abbrev=40",
            from,
            to,
        ],
    )?;
    let (mut paths, mut odd) = (vec![], vec![]);
    let mut parts = raw.split('\0');
    while let (Some(how), Some(path)) = (parts.next(), parts.next()) {
        let mode = how.split_whitespace().nth(1).unwrap_or_default();
        if !matches!(mode, "100644" | "100755" | "000000") {
            odd.push(super::quoted(path));
        }
        paths.push(path.to_string());
    }
    if paths.is_empty() {
        return Ok(Err("it changes nothing".into()));
    }
    if !odd.is_empty() {
        return Ok(Err(format!(
            "it brings a link or another repository ({})",
            odd.join(", ")
        )));
    }
    let numbers = p.git_ok(
        &p.repo,
        &[
            "diff",
            "--numstat",
            "-z",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
            from,
            to,
        ],
    )?;
    let not_text = (numbers.split('\0'))
        .filter_map(|l| l.strip_prefix("-\t-\t"))
        .map(str::to_string)
        .collect();
    let diff = p.git_ok(
        &p.repo,
        &[
            "diff",
            "--no-color",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
            "-U0",
            from,
            to,
        ],
    )?;
    let mut hits = keel::classify(&paths, &diff);
    hits.extend(dependencies::hits(p, from, to)?);
    hits.extend(keel::keel_guard(p, &p.repo, main, from, to)?);
    let says = rules.say(&Touches {
        paths,
        hits,
        not_text,
    });
    let not: Vec<String> = says.never.into_iter().chain(says.ask_first).collect();
    Ok(match not.is_empty() {
        true => Ok(()),
        false => Err(not.join("; ")),
    })
}

/// The merge `m` as the gate judged it, signed: the same tree on the same parents, or an error.
fn signed(p: &Place, m: &Merge, head: &str, n: u64) -> Result<String> {
    let key = git::signing_key(p).context(
        "the clone names no signing key (user.signingkey), and nothing unsigned reaches main",
    )?;
    let t = git::detached(p, "take", &format!("take-{n}"), &m.commit)?;
    let signed = git::sign(p, &t, &key);
    let _ = tree::close(p, &t);
    let signed = signed?;
    let is = p.git_ok(&p.repo, &["show", "-s", "--format=%T %P", &signed])?;
    let want = format!("{} {} {head}", m.tree, m.base);
    anyhow::ensure!(
        is == want,
        "the signed merge is not the one the gate judged"
    );
    Ok(signed)
}

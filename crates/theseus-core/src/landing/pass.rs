//! What a landing goes through, one at a time, from its commit to the program that runs. The module's doc has the steps.

use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use serde_json::json;
use theseus_kernel::{wake_id, wakes, ExecState, SessionKind};

use super::book::{self, Landing, Step, GUARDED};
use super::gate::{self, Judged};
use super::install::Stage;
use super::public::Found;
use super::tool::STEERED;
use super::{blocking, git, lock, public, remote_of, short, signers, Place, LAND};
use crate::ask;
use crate::exchange::{mark, OWNER};
use crate::node::{Node, Origin};
use crate::outbox::INSTEAD_KEY;
use crate::owner_proof::door::{self, Guarded};
use crate::owner_proof::press::Pressed;
use crate::places::PlaceClass;
use crate::rpc::Core;
use crate::session::SessionRecord;

/// How long the pass rests before it looks again at what it waits for: the lock, Jev, the new daemon's word.
const EVERY: Duration = Duration::from_secs(60);
/// How long an install may take from its restart to a word of it: twice what the restart's own script waits before it goes back.
const UNHEARD: Duration = Duration::from_secs(15 * 60);
/// How long a landing may fail to be looked at before whoever called hears it.
const GIVES_UP: Duration = Duration::from_secs(3600);
/// How often main may move under one landing before it gives way to the next pass.
const TRIES: u32 = 3;

/// What a daemon has of its landings.
#[derive(Debug, Default)]
pub struct Board {
    /// One pass at a time.
    one: tokio::sync::Mutex<()>,
    /// Whether somebody carries on with them.
    on: AtomicBool,
    /// There is more to do, or what one waited for may be over.
    more: Arc<tokio::sync::Notify>,
    /// The release build that goes on beside a gate.
    pub(super) ahead: super::ahead::Slot,
    /// The machine an install is made on.
    pub machine: super::install::Seam,
}

impl Board {
    /// Whether a landing is at work now.
    pub fn runs(&self) -> bool {
        self.one.try_lock().is_err()
    }

    /// Look at once, and not after the rest.
    pub fn look_again(&self) {
        self.more.notify_one();
    }
}

/// How a try to merge ended.
enum Try {
    /// Main holds this merge.
    Merged(String),
    /// Main moved: once more.
    Moved,
    /// Something it waits for: the next pass tries again.
    Later(String),
    Stopped(String),
}

/// What whoever called reads of a stop for guarded files: the question is the daemon's own.
const IS_ASKED: &str = "He is asked in his DM with their names, by itself, a few times a day at most. It lands on his yes after that, and a call before it changes nothing. \
     Where you ask him as well, use `owner_ask`, name the files, and make the first answer \"Land it\"";
/// What the caller reads where the day's questions are used up.
pub(super) const NOT_ASKED: &str = "He was asked about landings as often as he is in one day, and is not asked about this one: tell him yourself, with each \
     guarded file by name. Once he says that it shall land, call again, and he is asked";
/// One question at a time, or two calls that stop at the same moment leave two open.
static ASKS: std::sync::Mutex<()> = std::sync::Mutex::new(());
/// How many questions whether something shall land he is asked in a day. Past them only his own word brings one (`landing_may_ask`).
const ASKS_A_DAY: usize = 5;
/// The answer of his to an `owner_ask` that is a yes to land.
const LAND_IT: &str = "Land it";

/// Why one ended that its caller, or he, took back.
pub(super) const CALLED_OFF: &str = "it was called off";

/// What main has of a landing.
enum There {
    /// The merge that was made for it.
    Ours(String),
    /// Its commit, by another way: main as it is.
    Theirs(String),
    No,
    /// The clone does not know its commit.
    Gone,
}

/// What `f` is in the commit `c`.
fn as_in(at: &Place, c: &str, f: &str) -> Option<String> {
    at.git_ok(&at.repo, &["rev-parse", &format!("{c}:{f}")])
        .ok()
}

impl Core {
    /// Carry on with every landing until none has anything left to do: begun by a call, and by a start.
    pub fn landings_go_on(self: &Arc<Self>) {
        self.landing.look_again();
        if self.landing.on.swap(true, SeqCst) {
            return;
        }
        let (core, more) = (Arc::downgrade(self), self.landing.more.clone());
        tokio::spawn(async move {
            while let Some(c) = core.upgrade() {
                let one = c.landing.one.lock().await;
                let left = c.landing_pass().await;
                drop(one);
                match left {
                    Ok(0) => {
                        c.landing.on.store(false, SeqCst);
                        // One that was called for just now took this for still at work.
                        let more = c.landings_left().is_ok_and(|all| !all.is_empty());
                        if !more || c.landing.on.swap(true, SeqCst) {
                            return;
                        }
                        continue;
                    }
                    Ok(_) => {}
                    Err(e) => {
                        tracing::warn!(error = %format!("{e:#}"), "the landings did not go on; tried again")
                    }
                }
                drop(c);
                let _ = tokio::time::timeout(EVERY, more.notified()).await;
            }
        });
    }

    /// Every landing that is not over, by when it was called for.
    fn landings_left(&self) -> Result<Vec<Landing>> {
        let mut all = book::read(&self.store)?;
        all.retain(Landing::goes_on);
        Ok(all)
    }

    /// Every landing as far as it goes now. How many are left.
    pub(crate) async fn landing_pass(self: &Arc<Self>) -> Result<usize> {
        let all = self.landings_left()?;
        for l in all.iter().filter(|l| l.step == Step::Waits) {
            // One that cannot be looked at holds no other back.
            if let Err(e) = self.landing_merges(l).await {
                self.landing_fails(l, &format!("{e:#}"))?;
            }
        }
        // Then one install for all that main has of them. The newest holds the others, since each was merged onto main.
        let mut merged = self.landings_left()?;
        merged.retain(|l| l.step == Step::Merged);
        merged.sort_by_key(|l| l.merged_ms);
        if !merged.is_empty() {
            let running = crate::build().commit;
            self.landings_go_live(&merged, running.as_deref()).await?;
        }
        Ok(self.landings_left()?.len())
    }

    /// `l` could not be looked at: tried again for an hour, and then over. One that may be on main already is tried until it is known.
    fn landing_fails(&self, l: &Landing, why: &str) -> Result<()> {
        let now = self.kernel.now_ms();
        let Some(since) = l.failing_ms else {
            tracing::warn!(title = %l.title, why, "a landing cannot go on; tried again");
            return book::of(&self.store, &l.call, |l| {
                (l.failing_ms, l.waits) = (Some(now), Some(why.into()));
            });
        };
        match l.merge.is_none() && now.saturating_sub(since) > GIVES_UP.as_millis() as u64 {
            true => {
                let why = format!("it could not go on for an hour: {why}");
                self.landing_ends(l, Step::Stopped(why))
            }
            false => self.landing_waits(l, why),
        }
    }

    /// Keep why `l` stands still, for whoever asks.
    fn landing_waits(&self, l: &Landing, why: &str) -> Result<()> {
        if l.waits.as_deref() == Some(why) {
            return Ok(());
        }
        tracing::info!(title = %l.title, why, "a landing waits");
        book::of(&self.store, &l.call, |l| l.waits = Some(why.into()))
    }

    /// Merge `l` into main, or say why not.
    async fn landing_merges(self: &Arc<Self>, l: &Landing) -> Result<()> {
        let (p, remote) = (self.landing_place()?, remote_of(&self.cfg).to_string());
        let (at, of, r) = (p.clone(), l.clone(), remote.clone());
        let there = blocking(move || {
            git::fetch(&at, &r)?;
            let main = git::main_of(&at, &r)?;
            // A stop came after the push, or its answer was lost.
            if let Some(m) = of.merge.filter(|m| git::has(&at, m)) {
                if git::holds(&at, &main, &m)? {
                    return Ok(There::Ours(m));
                }
            }
            Ok(match git::has(&at, &of.commit) {
                false => There::Gone,
                true if git::holds(&at, &main, &of.commit)? => There::Theirs(main),
                true => There::No,
            })
        });
        match there.await {
            Ok(There::Ours(merge)) => return self.landing_merged(l, &merge),
            Ok(There::Theirs(main)) => {
                return book::of(&self.store, &l.call, |l| {
                    (l.step, l.merge) = (Step::Merged, Some(main));
                    (l.merged_ms, l.waits) = (self.kernel.now_ms(), None);
                })
            }
            Ok(There::Gone) => {
                let why = "the clone that lands does not have its commit any more";
                return self.landing_ends(l, Step::Stopped(why.into()));
            }
            Ok(There::No) if l.failing_ms.is_some() => {
                book::of(&self.store, &l.call, |l| l.failing_ms = None)?;
            }
            Ok(There::No) => {}
            // What was never pushed can be called off, whatever is wrong.
            Err(_) if l.merge.is_none() && self.landing_called_off(l)? => {}
            Err(e) => return Err(e),
        }
        if self.landing_called_off(l)? {
            return self.landing_ends(l, Step::Stopped(CALLED_OFF.into()));
        }
        if self.kernel.held_since().is_some() {
            return self.landing_waits(l, "all work is paused");
        }
        let _held = match lock::take(&lock::dir(&self.cfg), &l.title)? {
            Ok(held) => held,
            Err(who) => {
                return self.landing_waits(l, &format!("the lock on main is held by \"{who}\""))
            }
        };
        for _ in 0..TRIES {
            // What an earlier try made of it is what this one begins with.
            let now = book::read(&self.store)?
                .into_iter()
                .find(|o| o.call == l.call);
            let Some(now) = now else { return Ok(()) };
            let done = self.landing_tries(&now, &p, &remote).await;
            if !matches!(done, Ok(Try::Merged(_))) {
                self.release_ends_unless_on_main().await;
            }
            let at = p.clone();
            if let Err(e) = blocking(move || git::close(&at)).await {
                tracing::warn!(error = %format!("{e:#}"), "a landing's tree was not taken away; the next one does it");
            }
            // What went wrong is the caller's to hear: a pass that tried it again by itself would run a gate for an hour each time.
            match done.unwrap_or_else(|e| Try::Stopped(format!("{e:#}"))) {
                Try::Moved => {}
                Try::Later(why) => return self.landing_waits(&now, &why),
                Try::Stopped(why) => return self.landing_ends(&now, Step::Stopped(why)),
                Try::Merged(merge) => return self.landing_merged(l, &merge),
            }
        }
        book::of(&self.store, &l.call, |l| {
            l.waits = Some("main moved each time it was ready".into());
        })
    }

    /// One try under the lock: main of now, the merge, what may be public, the signature, the gate, the push.
    async fn landing_tries(self: &Arc<Self>, l: &Landing, p: &Place, remote: &str) -> Result<Try> {
        let (at, r, c, t) = (
            p.clone(),
            remote.to_string(),
            l.commit.clone(),
            l.title.clone(),
        );
        let made = blocking(move || {
            git::fetch(&at, &r)?;
            merged(&at, &git::main_of(&at, &r)?, &c, &t)
        });
        let m = match made.await? {
            Ok(m) => m,
            Err(why) => return Ok(Try::Stopped(why)),
        };
        let now = Landing {
            // Main merged into it clears nothing away: what he or Jev let go was the commit's own.
            cleared: l.cleared.as_ref().map(|_| m.commit.clone()),
            commit: m.commit.clone(),
            guarded: m.guarded.clone(),
            ..l.clone()
        };
        if now != *l {
            let (commit, guarded) = (now.commit.clone(), now.guarded.clone());
            book::of(&self.store, &l.call, |l| {
                l.cleared = l.cleared.take().map(|_| commit.clone());
                (l.commit, l.guarded) = (commit, guarded);
            })?;
        }
        match self.landing_public(p, &m.main, &now).await? {
            Found::Goes(unsure) => book::of(&self.store, &l.call, |l| {
                (l.cleared, l.waits, l.unsure) = (Some(m.commit.clone()), None, unsure);
            })?,
            Found::Ask(why) => return Ok(Try::Stopped(why)),
            Found::Later(why) => {
                return Ok(Try::Later(format!(
                    "Jev is to say whether it may be public: {why}"
                )))
            }
        }
        let pressed = match self.landing_word(l, p, &m).await? {
            Ok(word) => word,
            Err(why) => return Ok(Try::Stopped(why)),
        };
        // Signed first, so that what the gate judges and what is built beside it are the very commit that main takes.
        let at = p.clone();
        let merge = blocking(move || git::sign(&at)).await?;
        self.release_begins(p, &merge).await;
        let (at, main, his) = (p.clone(), m.main.clone(), pressed.clone());
        let of = merge.clone();
        let log = p.gates().join(format!("landing-{}.log", short(&l.commit)));
        let judged = blocking(move || {
            let j = gate::judge(&at, &main, his.as_ref(), &log)?;
            Ok(match git::untouched(&at, &of)? {
                true => j,
                false => Judged::Red("what ran in its tree changed the tree, so what was tested is not what would land".into()),
            })
        });
        let green = match judged.await? {
            Judged::Green(g) => g,
            Judged::Red(why) => return Ok(Try::Stopped(why)),
            Judged::Stopped => return Ok(Try::Later("Theseus stopped while its tests ran".into())),
        };
        if self.landing_called_off(l)? {
            return Ok(Try::Stopped(CALLED_OFF.into()));
        }
        // Once more, now that Jev has had an hour for what its work read.
        if !crate::exchange::cause::owners_call(&self.store, &l.session, &l.call)
            && super::tool::steered(&self.store, &self.kernel, &l.execution, true)?
        {
            return Ok(Try::Stopped(STEERED.into()));
        }
        let (at, main, of) = (p.clone(), m.main.clone(), merge.clone());
        let judged = blocking(move || door::judged(&at, &main, &of, pressed.as_ref()));
        let judged = match judged.await? {
            Ok(j) => j,
            Err(why) => return Ok(Try::Stopped(why)),
        };
        // Before the push: a stop right after it finds the merge on main and goes on from there.
        book::of(&self.store, &l.call, |l| {
            (l.merge, l.green) = (Some(merge.clone()), Some(green));
        })?;
        let (at, r) = (p.clone(), remote.to_string());
        let pushed = blocking(move || door::push_main(&at, (&r, &git::address(&at, &r)?), &judged));
        Ok(match pushed.await? {
            git::Pushed::Done => Try::Merged(merge),
            git::Pushed::Moved(_) => {
                // That merge never was on main.
                book::of(&self.store, &l.call, |l| l.merge = None)?;
                Try::Moved
            }
            git::Pushed::Unknown(why) => {
                Try::Later(format!("whether main took it is not known yet: {why}"))
            }
        })
    }

    /// What stands for his word on what is guarded in `m`, or why nothing does. His request does, for as long as the record shows that
    /// it led here. Where he was asked about this work before, his yes is to what he was told: the files named then, as they were.
    async fn landing_word(
        &self,
        l: &Landing,
        p: &Place,
        m: &Merge,
    ) -> Result<Result<Option<Pressed>, String>> {
        if m.guarded.is_empty() {
            return Ok(Ok(None));
        }
        let his = match Pressed::asked(&self.store, &self.kernel, &l.call)? {
            Ok(his) => his,
            Err(why) => {
                let files = m.guarded.join(", ");
                return Ok(Err(format!("{GUARDED} ({files}), and {why}")));
            }
        };
        let mut all = book::read(&self.store)?;
        all.retain(|o| o.call != l.call);
        let (at, m, of, said) = (p.clone(), m.clone(), l.clone(), self.landing_heard_him(l)?);
        let untold = blocking(move || {
            let changed = |c: &str| {
                at.git_ok(
                    &at.repo,
                    &["diff", "--name-only", &format!("{}...{c}", m.main)],
                )
            };
            let own = changed(&m.commit)?;
            // The same work, also where it was written anew: by its title, its commits or a file of it. What cannot be told apart is the
            // same. So is any, once, for a question that had no commit yet.
            let same = |(n, o): &(usize, &Landing)| {
                let of_it = |f: String| f.lines().any(|f| own.lines().any(|o| o == f));
                let spent = |x: &Landing| x.merged_ms > 0 && !x.guarded.is_empty();
                match o.commit.as_str() {
                    _ if !o.asks() => false,
                    "" => !all[n + 1..].iter().any(spent),
                    c if git::holds(&at, &m.main, c).unwrap_or(false) => false,
                    c => {
                        o.title == of.title
                            || git::holds(&at, &m.commit, c).unwrap_or(true)
                            || changed(c).map_or(true, of_it)
                    }
                }
            };
            // Its own question goes before that of another work with a file of it, which says nothing of what he was told here.
            let its =
                |o: &Landing| o.title == of.title || [&of.commit, &m.commit].contains(&&o.commit);
            let newest = |of: &dyn Fn(&Landing) -> bool| {
                let mut all = all.iter().enumerate().rev();
                all.find(|x| of(x.1) && same(x)).map(|(_, o)| o)
            };
            let asked = newest(&|o| its(o) && o.asked_ms > 0).or_else(|| newest(&its));
            let Some(o) = asked.or_else(|| newest(&|_| true)) else {
                return Ok(vec![]);
            };
            // Told by the daemon's own words, unchanged since, and he has answered after that.
            let told = |f: &String| {
                let name = f.rsplit('/').next().unwrap_or(f);
                let yes = |(at, asked): &(u64, Option<String>)| {
                    *at >= o.asked_ms && asked.as_ref().is_none_or(|q| q.contains(name))
                };
                o.asked_ms > 0
                    && o.guarded.contains(f)
                    && as_in(&at, &o.commit, f) == as_in(&at, &m.commit, f)
                    && said.iter().any(yes)
            };
            Ok(m.guarded.iter().filter(|f| !told(f)).cloned().collect())
        });
        let untold: Vec<String> = untold.await?;
        Ok(match untold.is_empty() {
            true => Ok(Some(his)),
            false => Err(format!(
                "{GUARDED} that he was not told of when he said yes: {}",
                untold.join(", ")
            )),
        })
    }

    /// What may be his yes to `l`, and when: the newest message he wrote before it was called for, in its session or one that it works
    /// for, and each question of theirs that he answered with [`LAND_IT`] before that, in its words.
    fn landing_heard_him(&self, l: &Landing) -> Result<Vec<(u64, Option<String>)>> {
        let (mut at, mut said, mut of) = (Some(l.session.clone()), vec![], vec![]);
        while let Some(s) = at {
            for (_, n) in self.store.transcript(&s)?.iter().rev() {
                let his = mark(&self.store, &n.id)?.and_then(|m| m.person());
                if his.as_deref() == Some(OWNER) && n.created_at_ms <= l.at_ms {
                    said.push((n.created_at_ms, None));
                    break;
                }
            }
            let rec = self.store.get_session::<SessionRecord>(&s)?;
            at = rec.and_then(|r| r.task).map(|t| t.parent_session);
            of.push(s);
        }
        for (id, answer) in ask::answers(&self.store)? {
            let asked = self
                .kernel
                .action(&id)?
                .filter(|a| of.contains(&a.session_id));
            let Some(a) = asked.filter(|_| !answer.expired && answer.at_ms <= l.at_ms) else {
                continue;
            };
            let chose =
                ask::chosen(&self.store, &id)?.and_then(|i| ask::choices_in(&a).into_iter().nth(i));
            if let Some(q) = ask::input_of(&a).filter(|_| chose.as_deref() == Some(LAND_IT)) {
                said.push((answer.at_ms, Some(q.question)));
            }
        }
        Ok(said)
    }

    /// Put the question that the stopped landing `call` is to him, in the daemon's own words and by the names of its guarded files:
    /// what he says after that is his answer, whatever a model made of it. One question is open about a piece of work (its title, or its
    /// commit): nothing new is asked while what he was told stands, and what is new takes the older question's place. It stops as
    /// `step` says. Whether he is asked, now or before.
    pub(super) fn landing_asks_him(&self, call: &str, step: &Step) -> Result<bool> {
        let _one = (ASKS.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
        let all = book::read(&self.store)?;
        let Some(l) = all.iter().find(|o| o.call == call) else {
            return Ok(false);
        };
        let steered = *step == Step::Stopped(STEERED.into());
        let e = self.kernel.execution(&l.execution)?;
        // The work on himself asks with what it mended, as its task ends (`improve_ended`).
        if steered
            && e.map_or(Ok(false), |e| {
                crate::improve::is_its(&self.store, &self.kernel, &e)
            })?
        {
            return Ok(true);
        }
        let at = self.landing_place()?;
        // What landed since was the end of its question.
        let same = |o: &&Landing| {
            o.call != l.call
                && (o.commit == l.commit || o.title == l.title)
                && (o.asked_ms > 0 || o.merged_ms > 0)
        };
        let open = (all.iter().rev().find(same)).filter(|o| o.asked_ms > 0);
        let stands = |o: &&Landing| {
            let as_told = |f: &String| as_in(&at, &o.commit, f) == as_in(&at, &l.commit, f);
            (o.step == Step::Stopped(STEERED.into())) == steered
                && o.guarded == l.guarded
                && theseus_store::blocking(|| l.guarded.iter().all(as_told))
        };
        let (asked_ms, question) = match open.filter(stands) {
            Some(o) => (o.asked_ms, o.question.clone()),
            None if !self.landing_may_ask(l, &all, open.map_or(0, |o| o.asked_ms))? => {
                tracing::warn!(title = %l.title, "he was asked about landings often enough today: this one is not put to him");
                return Ok(false);
            }
            None => {
                let why = match steered {
                    true => ", and something read for it may be trying to steer me, or could not be judged",
                    false => "",
                };
                let files = match l.guarded.is_empty() {
                    true => String::new(),
                    false => format!(
                        " It changes guarded files, which your word lets through: {}.",
                        l.guarded.join(", ")
                    ),
                };
                let text = format!(
                    "Shall this land? \u{201c}{}\u{201d} is ready{why}.{files} Say \u{201c}land it\u{201d} here if it shall.",
                    l.title
                );
                let old = open.map(|o| &o.question).filter(|q| !q.is_empty());
                let post = self.outbox.to_operator(
                    Some(&l.session),
                    json!({"kind": "notice", "text": text, INSTEAD_KEY: old}),
                )?;
                (self.kernel.now_ms(), post.correlation_id)
            }
        };
        book::of(&self.store, call, |l| {
            (l.asked_ms, l.question) = (asked_ms, question);
        })?;
        Ok(true)
    }

    /// Whether one more question may go to him for `l`, whose work he was last asked about at `last`: a few a day. Past them, where he
    /// called for it himself and has not been asked about it since he spoke: his yes never leads nowhere for the questions of other
    /// works. Of work that he was never asked about, a few for each word of his.
    fn landing_may_ask(&self, l: &Landing, all: &[Landing], last: u64) -> Result<bool> {
        let since = |ms: u64| {
            let asked = all
                .iter()
                .filter(|o| !o.question.is_empty() && o.asked_ms > ms);
            let all: std::collections::BTreeSet<_> = asked.map(|o| &o.question).collect();
            all.len()
        };
        if since(self.kernel.now_ms().saturating_sub(86_400_000)) < ASKS_A_DAY {
            return Ok(true);
        }
        if !crate::exchange::cause::owners_call(&self.store, &l.session, &l.call) {
            return Ok(false);
        }
        let said = (self.landing_heard_him(l)?.iter()).map(|(at, _)| *at).max();
        Ok(said.is_some_and(|at| at > last && (last > 0 || since(at) < ASKS_A_DAY)))
    }

    /// Main took `merge` of `l`: its step and its row, in one frame, so that no stop leaves one without the other.
    fn landing_merged(&self, l: &Landing, merge: &str) -> Result<()> {
        let rec = self.rec(Some(&l.session));
        let mut row = None;
        book::with(&self.store, &l.call, |l| {
            l.step = Step::Merged;
            (l.merge, l.waits) = (Some(merge.into()), None);
            l.merged_ms = self.kernel.now_ms();
            let green = l.green.clone().unwrap_or_default();
            let fact = crate::fact::landing::Landed {
                head: l.commit.clone(),
                merge: merge.into(),
                title: l.title.clone(),
                review: l.review.clone(),
                gate: green.gate,
                secs: green.secs,
                again: green.again,
            };
            let record = rec.row(&fact)?;
            row = Some(fact);
            Ok(vec![record])
        })?;
        if let Some(fact) = row {
            rec.announce(&fact);
        }
        Ok(())
    }

    /// Main holds each of `all`: told once the program that runs, built from `running`, does too, or that it will not.
    pub(super) async fn landings_go_live(
        self: &Arc<Self>,
        all: &[Landing],
        running: Option<&str>,
    ) -> Result<()> {
        let Ok(p) = self.landing_place() else {
            let why = "there is no [landing] repo in the settings any more";
            let mut each = all.iter();
            return each.try_for_each(|l| self.landing_ends(l, Step::NotLive(why.into())));
        };
        let remote = remote_of(&self.cfg).to_string();
        // A program on trial may yet go back, whatever it holds.
        let on_trial = self.installing().is_some();
        let mut left = vec![];
        for l in all {
            let merge = l.merge.clone().unwrap_or_default();
            let (at, r, m) = (p.clone(), remote.clone(), merge.clone());
            let running = running.map(str::to_string);
            let runs = blocking(move || Ok(running.is_some_and(|c| git::runs(&at, &r, &c, &m))));
            match !on_trial && runs.await? {
                true => self.landing_ends(l, Step::Live)?,
                false => left.push((l, merge)),
            }
        }
        let Some((_, newest)) = left.last() else {
            return Ok(());
        };
        let not_live = |why: &str| -> Result<()> {
            let mut each = left.iter();
            each.try_for_each(|(l, _)| self.landing_ends(l, Step::NotLive(why.into())))
        };
        if !self.cfg.landing.install {
            return not_live("installing is off in the settings");
        }
        match self.root_pending() {
            Some(i) if matches!(i.stage, Stage::Restarting | Stage::Started) => {
                let since = theseus_protocol::now_unix_ms().saturating_sub(i.requested_ms);
                if since <= UNHEARD.as_millis() as u64 {
                    return Ok(());
                }
                let why = "nothing was heard of the restart onto it";
                self.install_unheard(i, why);
                not_live(why)
            }
            // It was tried, and it is not what runs.
            Some(i) if i.merge == *newest => not_live(i.why.as_deref().unwrap_or(
                "the new program did not answer healthy, and the one before serves again",
            )),
            _ => {
                let all = book::read(&self.store)?;
                let (at, r, n) = (p.clone(), remote.clone(), newest.clone());
                let running = running.map(str::to_string);
                // It brings all of main since the program that serves, and not only what was landed here.
                let open = blocking(move || unsigned(&at, &r, running.as_deref(), &n, &all));
                match open.await {
                    Ok(open) if open.is_empty() => {}
                    Ok(open) => return not_live(&format!(
                        "what it would install changes guarded files that nobody signed for ({}). Sign for them on main, or install it by hand",
                        open.join(", ")
                    )),
                    // Waiting would not mend it: he hears it, and the next install by hand ends it.
                    Err(why) => return not_live(&format!(
                        "what it would install could not be checked from the program that serves: {why:#}. Install it by hand"
                    )),
                }
                match self.install(newest, &left[left.len() - 1].0.title).await {
                    Ok(()) => Ok(()),
                    Err(why) => not_live(&format!("{why:#}")),
                }
            }
        }
    }

    /// `l` ends as `step`: written, and told. He hears of what is on main; what was not merged is its caller's to mend.
    fn landing_ends(&self, l: &Landing, step: Step) -> Result<()> {
        // No hash in what he reads: whoever called has it.
        let merge = l.merge.as_deref().map_or("", short);
        let review = l.review.trim_end_matches('.');
        let review = match review.to_lowercase().starts_with("no review") {
            true => review.to_string(),
            false => format!("Review: {review}"),
        };
        let guarded = match l.guarded.is_empty() {
            true => String::new(),
            false => format!(" Guarded: {}.", l.guarded.join(", ")),
        };
        let unsure = public::told(&l.unsure);
        let asks = Landing {
            step: step.clone(),
            ..Landing::default()
        }
        .asks();
        // First, so that whoever called reads whether he is asked.
        let asked = match &step {
            _ if !asks => String::new(),
            _ if !self.landing_asks_him(&l.call, &step)? => format!(" {NOT_ASKED}."),
            Step::Stopped(why) if why.starts_with(GUARDED) => format!(" {IS_ASKED}."),
            _ => String::new(),
        };
        let (line, his) = match &step {
            Step::Live => (format!("✅ Live: {}. {review}.{guarded}{unsure}", l.title), true),
            Step::NotLive(why) => (format!("⚠️ On main, not live: {}. Why: {why}.{guarded}{unsure}", l.title), true),
            Step::Stopped(why) => (
                format!("\"{}\" is not landed, and main is as it was: {why}.{asked} Land it again once that is mended.", l.title),
                false,
            ),
            Step::Waits | Step::Merged => return Ok(()),
        };
        // In his own DM the line and the caller's turn would be the same said twice. Live, the line is enough, and no model is
        // asked; not live, there is more to say than the line, so the turn says it, where there can be one: behind an open card
        // it would wait for his answer, and the line must not.
        let here = his && self.landing_in_his_dm(l);
        let alone = here && step == Step::Live && l.quiet;
        let turn = here && !alone && self.landing_gets_a_turn(l);
        let wake = wake_id(&l.call);
        let words = match (his, turn) {
            (true, false) => format!("{line} Main holds it as {merge}. He has been told."),
            (true, true) => format!("{line} Main holds it as {merge}. He has not been told: your message is the one he reads. Say it in plain words, with what comes next."),
            _ => line.clone(),
        };
        let heard = match alone {
            true => false,
            false => (self.kernel.word_wake(&l.execution, &wake, &words, LAND)).unwrap_or(false),
        };
        // What should run and does not is his to hear, whoever found it: it may hold every landing after it.
        let held = self.cfg.landing.install && matches!(step, Step::NotLive(_));
        let mut told = None;
        book::with(&self.store, &l.call, |l| {
            (l.step, l.waits) = (step, None);
            l.ended_ms = self.kernel.now_ms();
            // A landing that failed after its task had ended is told to him: nobody else is there to hear it.
            if asks || heard && (!his || turn) {
                return Ok(vec![]);
            }
            // Of what he found himself it is told where that task reports.
            let e = self.kernel.execution(&l.execution)?;
            let own = e.map_or(Ok(None), |e| {
                let is = crate::improve::is_its(&self.store, &self.kernel, &e);
                is.map(|is| e.reports_to.filter(|_| is && !held))
            })?;
            let (post, mut records) = match own {
                Some(at) => {
                    let body = json!({"kind": "notice", "text": line});
                    self.outbox.stage(&l.session, &l.execution, &at, body)?
                }
                None => self
                    .outbox
                    .stage_to_operator(Some(&l.session), json!({"kind": "landed", "text": line}))?,
            };
            told = Some(post);
            if alone {
                let text = format!("{line} Main holds it as {merge}. He read this line here.");
                let by = format!("landing:{}", l.call);
                let note = Node::relayed(&l.session, None, Origin::Harness, &by, &text);
                records.push(note.record()?);
            }
            Ok(records)
        })?;
        if let Some(post) = told {
            self.outbox.posted(&post);
        }
        if alone {
            self.kernel.cancel_wake(&l.execution, &wake, LAND)?;
        }
        Ok(())
    }

    /// Whether `l` was called for in the conversation of his own DM, where what he is told is read beside the caller's words.
    pub(super) fn landing_in_his_dm(&self, l: &Landing) -> bool {
        let e = self.kernel.execution(&l.execution).ok().flatten();
        let place = self.outbox.target(&l.session);
        e.is_some_and(|e| e.kind == SessionKind::Conversation)
            && crate::owner_words::owner_alone(PlaceClass::Private, place.as_deref())
            && place.is_some()
    }

    /// Whether whoever called for `l` can take a turn now: at work, or waiting on nothing of his.
    fn landing_gets_a_turn(&self, l: &Landing) -> bool {
        let e = self.kernel.execution(&l.execution).ok().flatten();
        e.is_some_and(|e| {
            matches!(e.state, ExecState::Running | ExecState::Queued) || wakes::free(&e)
        })
    }

    /// Whether `l` was called off: whoever called for it was cancelled or stopped, or goes on without the wake that the call set.
    fn landing_called_off(&self, l: &Landing) -> Result<bool> {
        let e = self.kernel.execution(&l.execution)?;
        Ok(e.is_none_or(|e| {
            let waits = e.wakes.iter().any(|w| w.id == wake_id(&l.call));
            e.state == ExecState::Cancelled
                || !e.state.is_terminal() && (!waits || e.stopped.is_some())
        }))
    }
}

/// The guarded files that an install of `newest` would change from the program that serves, with neither a signature for them nor a
/// landing in `book` that passed them: somebody pushed main by hand. The guard is the one of the program that serves. A program that
/// names no commit is a developer's own, and is not looked at.
pub(super) fn unsigned(
    p: &Place,
    remote: &str,
    running: Option<&str>,
    newest: &str,
    book: &[Landing],
) -> Result<Vec<String>> {
    let Some(running) = running else {
        return Ok(vec![]);
    };
    if !git::has(p, running) {
        git::fetch(p, remote)?;
    }
    let mut files = match door::guarded(p, running, newest)? {
        Guarded::Signature(files) => return Ok(files),
        Guarded::Files(files) => files,
    };
    let at = |c: &str, f: &str| p.git_ok(&p.repo, &["rev-parse", &format!("{c}:{f}")]).ok();
    // His request passed it at the door (`Pressed`), for the file as that landing had it.
    files.retain(|f| {
        !book.iter().any(|l| {
            l.green.is_some()
                && l.merge.is_some()
                && l.guarded.contains(f)
                && at(&l.commit, f) == at(newest, f)
        })
    });
    Ok(files)
}

/// A merge in the landing's tree.
#[derive(Clone)]
struct Merge {
    main: String,
    /// What was merged: the commit, or with main taken into it first.
    commit: String,
    guarded: Vec<String>,
}

/// The merge of `commit` into `main`, counted, in the landing's tree; or why there is none.
fn merged(p: &Place, main: &str, commit: &str, title: &str) -> Result<Result<Merge, String>> {
    let guarded = match door::guarded(p, main, commit)? {
        Guarded::Files(all) => all,
        Guarded::Signature(all) => {
            return Ok(Err(format!(
                "it changes what only the owner's 1Password signature passes, and is not signed for it: {}",
                all.join(", ")
            )))
        }
    };
    if !guarded.is_empty() && signers::signs(p, main)? == Some(false) {
        return Ok(Err(signers::NOT_LISTED.into()));
    }
    let mut commit = commit.to_string();
    // His word on a guarded file is for it as this commit has it. Where main moved, that is with main in it.
    if !guarded.is_empty() && !git::holds(p, &commit, main)? {
        git::tree(p, &commit)?;
        if let Err(why) = git::merge(p, main, &format!("Merge main into: {title}"))? {
            return Ok(Err(why));
        }
        commit = git::sign(p)?;
    }
    git::tree(p, main)?;
    let message = format!(
        "{title}\n\nThe owner asked for this work. The project's gate accepted this merge."
    );
    if let Err(why) = git::merge(p, &commit, &message)? {
        return Ok(Err(why));
    }
    gate::count(p, main).context("the merge's lines")?;
    git::fold(p)?;
    Ok(Ok(Merge {
        main: main.into(),
        commit,
        guarded,
    }))
}

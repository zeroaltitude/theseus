//! The join's phases of one accepted branch (theseus-pw1q.9): the keel
//! check, the lock, then each try's dry run and merge, main's gate on it,
//! the signature and the push; the install after.

use anyhow::Result;
use serde_json::{json, Value};
use theseus_protocol::tasks::{TaskEvidence, TaskState};

use super::contribute::book::Tried;
use super::contribute::ours::Still;
use super::handed::Landing;
use super::install::Started;
use super::{blocking, dependencies, git, keel, lock, lock_dir, moved, refused, stats, Run, TRIES};
use crate::fact::rsi_join::SelfJoinAgain;
use crate::owner_proof::door;
use crate::rsi::base_red;
use crate::rsi::rerun;
use crate::rsi::tree::{self, GateRun, Tree, Verdict};

/// How a try ended.
enum Try {
    Joined(String),
    Moved,
    Stopped,
}

/// A merge made in its tree: the tree, the main it is on, its commit (with the count folded in, issue 45),
/// the commit before the count, and what the count did.
pub(super) struct Merged {
    pub(super) t: Tree,
    pub(super) base: String,
    pub(super) merge: String,
    pub(super) uncounted: String,
    pub(super) stats: String,
    pub(super) lines: Option<String>,
    /// Why the count was skipped, in the code's own words (`stats::Skip`), when it was.
    pub(super) skip: Option<stats::Skip>,
}

impl Run<'_> {
    /// The merge of a change of ours that is on GitHub (`contribute::ours`): under the lock, the tries, then the install.
    /// False when it stopped.
    ///
    /// When its card named protected things, main's gate on the merge takes his press as the keel's acknowledgement, for
    /// the commit that card named alone (issue 111).
    pub(super) async fn landed(&mut self, remote: &str) -> Result<bool> {
        self.keel = match self.put.as_ref().and_then(|p| p.c.pressed()) {
            None => tree::KeelRange::Main,
            Some(commit) => match self.core.contribute_pressed(&self.b.branch, commit)? {
                Ok(pressed) => tree::KeelRange::Pressed(pressed),
                // Asked anew before this (`ours`); a record that went since is no yes.
                Err(why) => {
                    self.stop("keel", why, Value::Null);
                    return Ok(false);
                }
            },
        };
        let Some(merge) = self.locked(remote).await? else {
            return Ok(false);
        };
        self.installs_left(&merge, remote).await?;
        Ok(true)
    }

    /// The tries under the join's lock: the merge that main moved to, or none.
    pub(super) async fn locked(&mut self, remote: &str) -> Result<Option<String>> {
        if !self.phase("lock") {
            return Ok(None);
        }
        let core = self.core.clone();
        let holder = format!(
            "theseusd self-join {} (pid {})",
            self.b.branch,
            std::process::id()
        );
        let held = lock::take(
            &lock_dir(&core.cfg),
            &holder,
            self.seams.lock_wait,
            self.seams.lock_every,
            || refused(&core),
        )
        .await?;
        let held = match held {
            Ok(h) => h,
            Err(why) => {
                self.stop("lock", &why, Value::Null);
                return Ok(None);
            }
        };
        let done = self.joined(remote).await;
        let said = match &done {
            Ok(Some(m)) => format!("joined {} as {m}", self.b.branch),
            Ok(None) => format!("stopped {}", self.b.branch),
            Err(e) => format!("failed {}: {e:#}", self.b.branch),
        };
        if let Err(e) = held.release(&said) {
            tracing::warn!(error = %format!("{e:#}"), "self-join: the join lock was not released");
        }
        done
    }

    /// The remote's main of now.
    pub(super) async fn main_now(&self, remote: &str) -> Result<String> {
        let (p, r) = (self.place.clone(), remote.to_string());
        blocking(move || {
            git::fetch(&p, &r)?;
            git::main_of(&p, &r)
        })
        .await
    }

    /// The install of `merge`, when the setting or the owner's word (`standing`) has it. False when it could not be begun
    /// just now, and is still to come.
    pub(super) async fn installs(&mut self, merge: String, standing: bool) -> Result<bool> {
        // A root-owned layout is the helper's (issue 22): a card for `"ask"`, none for `"auto"`. Any other layout
        // installs only on the owner's standing word, as before.
        let root = self.core.root_install_applies().await;
        if !(root || standing) {
            return Ok(true);
        }
        if !self.phase("install") {
            return Ok(false);
        }
        // Another install under way, or not known yet whether one is (issue 41): this one does not start.
        if let Some(why) = self.core.install_blocked() {
            self.stop("install", &why, Value::Null);
            return Ok(false);
        }
        if root {
            let (core, place) = (self.core.clone(), self.place_to_install());
            let (branch, item) = (self.b.branch.clone(), self.b.item.clone());
            if !core
                .root_install_after_join(&place, &merge, &branch, &item)
                .await
                && standing
            {
                // No helper: the loop's own install, which says the one step (issue 20).
                self.install(merge).await;
            }
        } else {
            self.install(merge).await;
        }
        Ok(true)
    }

    /// Every protected thing `commit` touches (`keel`): its paths' classes, the diff's spend keys,
    /// store format and config defaults, its packages, and main's keel guard over the branch from where
    /// it left main. Nothing is held for any of them (issue 111): they are the card's to name. A guard
    /// that could not run is named too, in its own words.
    pub(super) async fn protected(&mut self, main: &str, commit: &str) -> Result<Vec<keel::Hit>> {
        let (p, main, h, b) = (
            self.place.clone(),
            main.to_string(),
            commit.to_string(),
            self.b.branch.clone(),
        );
        blocking(move || {
            // Every reading here is of what the branch itself changed, from where it left
            // main: the paths and the diff by git's own three dots, the guard by that commit.
            let from = git::merge_base(&p, &main, &h)?;
            let paths: Vec<String> = git::paths(&p, &main, &h)?
                .into_iter()
                .map(|(_, p)| p)
                .collect();
            let diff = git::diff(&p, &main, &h, 0)?;
            let mut hits = keel::classify(&paths, &diff);
            hits.extend(dependencies::hits(&p, &from, &h)?);
            let t = git::detached(&p, "keel", &b, &h)?;
            let guard = keel::keel_guard(&p, &t.dir, &main, &from, &h);
            let _ = tree::close(&p, &t);
            hits.extend(guard?);
            Ok(hits)
        })
        .await
    }

    /// The place an install builds in: it ends in a restart, and its build may wait long for its turn to compile, so his
    /// halt reaches it there.
    pub(super) fn place_to_install(&self) -> tree::Place {
        let core = self.core.clone();
        let mut p = self.place.clone();
        p.stop = Some(tree::Stop::new(move || super::refused(&core)));
        p
    }

    /// Hand the install to its unit, or, where the service runs a build the loop cannot replace,
    /// tell the owner the change is joined and not installed.
    async fn install(&mut self, merge: String) {
        let (p, i, m) = (
            self.place_to_install(),
            self.seams.installer.clone(),
            merge.clone(),
        );
        let started = self.start_install(&merge, move || i.start(&p, &m)).await;
        match started {
            Ok(Started::Unit(unit)) => {
                // Its unit copies the build in and restarts the daemon: still under way until then.
                tracing::info!(%unit, "self-join: the install is handed to its unit");
            }
            Ok(Started::NotInstalled(n)) => {
                let told =
                    self.core
                        .self_install_not_installed(&self.b.branch, &self.b.item, &merge, &n);
                match told {
                    Ok(_) => {
                        tracing::info!(%merge, why = %n.why, "self-join: joined, not installed")
                    }
                    Err(e) => tracing::warn!(error = %format!("{e:#}"),
                        "self-join: the not-installed notice was not written"),
                }
            }
            Err(e) => {
                let why = format!("the install did not start: {e:#}");
                self.stop("install", &why, Value::Null);
            }
        }
    }

    /// The install's start, under way in the pipeline's view from here (issue 41: a quiet loop is not
    /// this) until it ends with no restart to come; once its unit is accepted, the state names it and
    /// follows it (`pipeline::installing`).
    pub(super) async fn start_install(
        &self,
        merge: &str,
        start: impl FnOnce() -> anyhow::Result<Started> + Send + 'static,
    ) -> anyhow::Result<Started> {
        let under_way = crate::rsi::pipeline::Installing {
            item: self.b.item.clone(),
            title: self.b.why.lines().next().unwrap_or("").trim().to_string(),
            branch: self.b.branch.clone(),
            merge: merge.to_string(),
            since_ms: theseus_protocol::now_unix_ms(),
            unit: None,
            root_helper: false,
        };
        self.core.install_started(under_way, start).await
    }

    /// Under the lock: the tries. The merge when it reached main.
    async fn joined(&mut self, remote: &str) -> Result<Option<String>> {
        let own = self.put.as_ref().map(super::contribute::ours::Put::message);
        let Some(message) = own.or(self.handed.as_ref().map(Landing::message)) else {
            return Ok(None);
        };
        for attempt in 1..=TRIES {
            match self.attempt(remote, &message, attempt).await? {
                Try::Joined(m) => return Ok(Some(m)),
                Try::Stopped => return Ok(None),
                Try::Moved => {}
            }
        }
        let why = format!("main moved before each of {TRIES} pushes");
        match self.handed.is_some() {
            // His yes stands: the next pass goes on with it.
            true => self.stop("push", &why, Value::Null),
            false => self.hold("push", &why, Value::Null),
        }
        Ok(None)
    }

    /// One try: the dry run and the merge, the gate, the signature, the push.
    async fn attempt(&mut self, remote: &str, message: &str, attempt: u32) -> Result<Try> {
        if !self.phase("merge") || self.still_agreed().await? == Still::Ended {
            return Ok(Try::Stopped);
        }
        // One main for the guard that names what it touches and for the merge that his press is for.
        let main = self.main_now(remote).await?;
        if !self.still_named(&main).await? {
            return Ok(Try::Stopped);
        }
        let m = match self.merge(remote, &main, message).await? {
            Ok(m) => m,
            Err(()) => return Ok(Try::Stopped),
        };
        let close = |r: &Self| {
            let _ = tree::close(&r.place, &m.t);
        };
        let Some((run, reran, known)) = self.gated(&m.t, &m.base).await else {
            close(self);
            return Ok(Try::Stopped);
        };
        let Some(signed) = self.signed(&m.t).await else {
            close(self);
            return Ok(Try::Stopped);
        };
        // Asked again where main is pushed, whatever led here (issue 160).
        if !self.core.cfg.contribute.joins_the_root() || !self.phase("push") {
            close(self);
            return Ok(Try::Stopped);
        }
        if let Some(f) = &self.seams.before_push {
            f(attempt);
        }
        let Some(judged) = self.at_the_door(&m.base, &signed).await? else {
            close(self);
            return Ok(Try::Stopped);
        };
        // Merged by a hand while the gate ran: the next try finds how, and makes nothing more of it.
        let still = self.still_agreed().await?;
        if still != Still::Open {
            close(self);
            return Ok(match still {
                Still::Merged => Try::Moved,
                _ => Try::Stopped,
            });
        }
        let tried = tried(&m, &signed, (&run, &reran, &known), attempt);
        self.tried(&tried)?;
        let (p, r) = (self.place.clone(), remote.to_string());
        let to = (self.put.as_ref().and_then(|p| p.l.own.clone()))
            .or(self.handed.as_ref().map(|l| l.own.clone()));
        let pushed = blocking(move || {
            let to = to.unwrap_or_else(|| r.clone());
            door::push_main(&p, (&r, &to), &judged)
        });
        let pushed = pushed.await;
        close(self);
        match pushed {
            Ok(git::Pushed::Done) => {
                let pull = self.put.as_ref().and_then(|p| p.c.pull.as_ref());
                let pull = pull.map(|p| p.url.clone());
                Ok(Try::Joined(self.joined_as(&tried, pull)?))
            }
            Ok(git::Pushed::Moved(now)) => {
                tracing::info!(branch = %self.b.branch, main = %now, attempt, "self-join: main moved; the dry run again");
                // Said as it happens (issue 36, round 2): a join that main keeps moving under is
                // seen, and bounded by `TRIES`.
                if attempt < TRIES {
                    self.core.rec(None).record(&SelfJoinAgain {
                        item: self.b.item.clone(),
                        branch: self.b.branch.clone(),
                        head: self.b.head.clone(),
                        runs: attempt,
                    });
                }
                Ok(Try::Moved)
            }
            // Whether main took it is not known: no refusal. The next pass finds it there, or merges anew.
            Ok(git::Pushed::Unknown(why)) => {
                self.stop("push", &why, Value::Null);
                Ok(Try::Stopped)
            }
            Err(e) => {
                self.hold("push", &format!("{e:#}"), Value::Null);
                Ok(Try::Stopped)
            }
        }
    }

    /// What the door says of the signed merge `merge` on `base` (`owner_proof::door`): none when it does not pass, which is held.
    pub(super) async fn at_the_door(
        &mut self,
        base: &str,
        merge: &str,
    ) -> Result<Option<door::Judged>> {
        let (p, b, m, keel) = (
            self.place.clone(),
            base.to_string(),
            merge.to_string(),
            self.keel.clone(),
        );
        // What a builder handed in with his signature on it is held to that commit as well.
        let whole = self.handed.as_ref().map(|l| l.offered.commit.clone());
        let judged = blocking(move || {
            let pressed = match &keel {
                tree::KeelRange::Pressed(pressed) => Some(pressed),
                _ => None,
            };
            door::judged(&p, &b, &m, pressed, whole.as_deref())
        });
        Ok(match judged.await? {
            Ok(j) => Some(j),
            Err(why) => {
                self.hold("keel", &why, Value::Null);
                None
            }
        })
    }

    /// Whether main holds the builder's own head already, which only a hand puts there: closed as joined by hand when his
    /// retry asked (`joined_by_hand`), else held for him.
    pub(super) async fn on_main(&mut self, remote: &str) -> Result<bool> {
        let (p, r, h) = (self.place.clone(), remote.to_string(), self.b.head.clone());
        let held = blocking(move || {
            git::fetch(&p, &r)?;
            git::holds(&p, &git::main_of(&p, &r)?, &h)
        });
        if !held.await? {
            return Ok(false);
        }
        match self.reopened {
            true => self.joined_by_hand()?,
            false => {
                let why = "its head is on main already: there is nothing to join";
                self.hold("merge", why, Value::Null);
            }
        }
        Ok(true)
    }

    /// The dry run on the remote's main, then the merge in its tree with the count folded in
    /// (`stats`, issue 45). An error is no merge to gate: somebody else brought the change in, or it conflicts.
    async fn merge(
        &mut self,
        remote: &str,
        main: &str,
        message: &str,
    ) -> Result<std::result::Result<Merged, ()>> {
        let own = (self.put.as_ref()).map(|p| (p.s.commit.clone(), p.c.by_hand()));
        let theirs = (self.handed.as_ref()).map(|l| (l.offered.commit.clone(), None));
        // Merged on GitHub by a hand: as this commit, which need not hold ours (a squash).
        let Some((commit, by_hand)) = own.or(theirs) else {
            return Ok(Err(()));
        };
        let (p, base, h, b, m, limit, after_fold) = (
            self.place.clone(),
            main.to_string(),
            commit,
            self.b.branch.clone(),
            message.to_string(),
            self.seams.stats_limit,
            self.seams.after_fold.clone(),
        );
        let cuts = self.core.tools.scrubber.cuts();
        let merged = blocking(move || {
            if git::holds(&p, &base, &h)? {
                return Ok(Err(Refused::OnMain));
            }
            if let Some(m) = by_hand {
                if git::known(&p, &m)? && git::holds(&p, &base, &m)? {
                    return Ok(Err(Refused::OnMain));
                }
                anyhow::bail!("GitHub says it was merged as {m}, which main does not hold yet");
            }
            if let Err(why) = super::keel::fits(&p, &base, &h)? {
                return Ok(Err(Refused::Conflict(why)));
            }
            let t = git::detached(&p, "join", &b, &base)?;
            let made = git::merge(&p, &t, &h, &m).and_then(|made| {
                let c = stats::count(&p, &t, &base, &made, limit, &cuts, after_fold.as_deref())?;
                Ok((c, made))
            });
            match made {
                Ok((c, uncounted)) => Ok(Ok(Merged {
                    t,
                    base,
                    merge: c.merge,
                    uncounted,
                    stats: c.said,
                    lines: c.lines,
                    skip: c.skip,
                })),
                Err(e) => {
                    let _ = tree::close(&p, &t);
                    Err(e)
                }
            }
        })
        .await?;
        match merged {
            Ok(m) => Ok(Ok(m)),
            // He said yes to it, and merged it himself: it is done, and nothing is claimed of a gate.
            Err(Refused::OnMain) => {
                self.joined_by_hand()?;
                Ok(Err(()))
            }
            Err(Refused::Conflict(why)) if self.handed.is_some() => {
                self.hold("merge", &why, Value::Null);
                Ok(Err(()))
            }
            Err(Refused::Conflict(why)) => {
                self.conflicted(remote, &why).await?;
                Ok(Err(()))
            }
        }
    }

    /// Main holds the change, which he put there by hand: the item is done,
    /// as a join would have left it, and its cause is not forbidden. Only an item still in
    /// progress is closed; one the owner dropped meanwhile stays as he left it. The stop's row
    /// says `by_hand`, which the queues and the pass read as joined, and is no hold.
    fn joined_by_hand(&mut self) -> Result<()> {
        let identity = format!(
            "joined-by-hand:{}@{}",
            self.b.branch,
            &self.b.head[..self.b.head.len().min(12)]
        );
        let _one = self
            .core
            .rsi
            .backlog
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(mut task) = crate::task_graph::get(&self.core.store, &self.b.item)? {
            if task.state == TaskState::InProgress {
                let now = theseus_protocol::now_unix_ms();
                task.state = TaskState::Done;
                task.version += 1;
                task.updated_at_ms = now;
                task.evidence.push(TaskEvidence {
                    node: None,
                    identity,
                    note: Some("its head is on main: the owner joined it by hand".into()),
                    by: "self-join".into(),
                    at_ms: now,
                });
                self.core
                    .store
                    .append(&[crate::task_graph::record(&task)?])?;
            }
        }
        drop(_one);
        let why = "its head is on main already, joined by hand, so it is closed as done";
        self.stop("merge", why, json!({"by_hand": true}));
        Ok(())
    }

    /// The branch conflicts with main: the item goes back to `proposed`, and
    /// its builder gets the change back with main merged into a working copy
    /// of it, to resolve what clashes (`moved`; the owner's decision of
    /// 2026-11-15, message 1571650848512151645). Where that working copy
    /// cannot be made, the next build cuts a fresh branch from the new main
    /// (theseus-o1h3f.6; it used to wait for the owner and was never tried
    /// again). This head is held so no pass joins it again, but the held row
    /// says `conflict`, so the pipeline does not show it as the owner's. A
    /// third conflict of one item drops it instead, with the command back (the
    /// bound on a loop), and the stop's words say so.
    pub(super) async fn conflicted(&mut self, remote: &str, why: &str) -> Result<()> {
        let item = self.b.item.clone();
        let prior = crate::task_graph::get(&self.core.store, &item)?.map_or(0, |t| {
            t.evidence
                .iter()
                .rev()
                .take_while(|e| e.identity != "retried:owner")
                .filter(|e| e.identity.starts_with(CONFLICT))
                .count()
        });
        let identity = format!(
            "{CONFLICT}{}@{}",
            self.b.branch,
            &self.b.head[..self.b.head.len().min(12)]
        );
        // The owner's own change stays with the session that has it: never dropped, and no tree is made for the loop.
        let owners = self.owners();
        let dropped = !owners && prior + 1 >= MAX_CONFLICTS;
        let brought = if dropped || owners {
            None
        } else {
            self.main_into_tree(remote).await
        };
        let mut text = match (dropped, &brought) {
            _ if owners => {
                crate::rsi::owner_work::back_card(&self.b.branch, &item, "no longer fits main", why)
            }
            (true, _) => conflict_dropped_card(&self.b.branch, &item, why),
            (false, Some(_)) => moved::moved_card(&self.b.branch, &item, why),
            (false, None) => conflict_card(&self.b.branch, &item, why),
        };
        {
            let _one = self
                .core
                .rsi
                .backlog
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(mut task) = crate::task_graph::get(&self.core.store, &item)? {
                let now = theseus_protocol::now_unix_ms();
                if !owners {
                    task.state = if dropped {
                        TaskState::Failed
                    } else {
                        TaskState::Proposed
                    };
                    task.session = None;
                }
                task.version += 1;
                task.updated_at_ms = now;
                task.evidence.push(TaskEvidence {
                    node: None,
                    identity,
                    note: Some(why.to_string()),
                    by: "self-join".into(),
                    at_ms: now,
                });
                task.evidence
                    .extend(brought.as_ref().map(|b| moved::main_merged(b, now)));
                self.core
                    .store
                    .append(&[crate::task_graph::record(&task)?])?;
            }
        }
        let mut numbers = json!({"held": true, "conflict": true, "dropped": dropped,
                                 "main_merged": brought.is_some()});
        if brought.is_none() {
            // The next build must cut a fresh branch from the new main (design
            // item 29): close this tree, so `self_tree_open` opens a new one off
            // origin/main instead of finding this one.
            self.close_stale_tree(&mut text, &mut numbers).await;
        }
        self.card(text);
        let said = match dropped {
            true => format!("{why}; it has conflicted with main {MAX_CONFLICTS} times, so it is failed, not built again"),
            false => why.to_string(),
        };
        self.stop("merge", &said, numbers);
        Ok(())
    }

    /// Main's gate on the merge, with the benches: its run when green, and the tests it passed
    /// only on a second look (none, nearly always).
    ///
    /// A red suite's failures (at most `rerun::MAX_RERUN`) are run again alone (`rerun`, the build
    /// step's own code, in this tree; issue 112). The suite is the last check but two of main's gate,
    /// so a suite that fails stops it before `deny` and the gate's own-copy check. When the merge
    /// changes none of their inputs (`base_red::unreached_inputs`), those checks would read what main's
    /// passed, and a pass alone is green over a recorded flake; when it changes one, main's whole gate
    /// runs once more, and that run is final: green, or red as any red.
    async fn gated(&mut self, t: &Tree, base: &str) -> Option<(GateRun, Vec<String>, Vec<String>)> {
        let mut r = self.gate_ran(t).await?;
        let (mut reran, mut known) = (Vec::new(), Vec::new());
        let mut held = String::new();
        if r.verdict == Verdict::Red && !rerun::too_many(&r) {
            let (pc, tc) = (self.place.clone(), t.clone());
            let gated = blocking(move || tree_state(&pc, &tc)).await.ok();
            let second = rerun::second_look(&self.place, t, &r).await;
            // The run alone ran the branch's own code in the merge's tree, and the signature amends from its index.
            // A tree that is not exactly as main's gate judged it (its HEAD, nothing staged, changed or new) is red
            // (issue 112's review): no rescue, and no second gate, whose own check would start from the moved tree.
            let (pc, tc) = (self.place.clone(), t.clone());
            let moved = blocking(move || moved_since(&pc, &tc, gated.as_ref()))
                .await
                .unwrap_or_else(|e| Some(format!("the merge's tree could not be read: {e:#}")));
            if let Some(moved) = moved {
                held = format!("{moved}: held, and nothing of it is signed");
            } else if let Some(tests) = second {
                reran = tests.iter().map(rerun::Failed::name).collect();
                keep_first_log(&r);
                r = self.passed_alone(t, base, r, &reran).await?;
            } else if let Some(split) = base_red::look(&self.place, t, &r, Some(base)).await {
                (held, known) = self.base_reds(split, &mut r);
            }
        }
        if r.verdict == Verdict::Green {
            return Some((r, reran, known));
        }
        let keel = r.verdict == Verdict::Keel;
        if keel {
            self.card(merge_keel_card(
                &self.b.branch,
                &self.b.item,
                &r.log.display().to_string(),
            ));
        }
        let mut why = red_said(&r, &reran);
        if !held.is_empty() {
            why = format!("{why}; {held}");
        }
        let numbers = json!({"log": r.log, "secs": r.secs, "reran": reran, "base_red": known});
        match (keel, self.handed.is_some()) {
            // His to answer; and what a builder handed in is that builder's.
            (true, _) => self.hold("keel", &why, numbers),
            (_, true) => self.hold("gate", &why, numbers),
            _ => self.red_on_merge(&why, numbers, base).await,
        }
        None
    }

    /// A red suite whose failures all passed alone (issue 112): green over a recorded flake, unless the merge changes
    /// an input of the checks after the suite (`base_red::unreached_inputs`), when main's whole gate runs once more
    /// and is final. None when that gate did not run (its stop is recorded).
    async fn passed_alone(
        &mut self,
        t: &Tree,
        base: &str,
        mut r: GateRun,
        reran: &[String],
    ) -> Option<GateRun> {
        let (pc, tc, bc) = (self.place.clone(), t.clone(), base.to_string());
        let inputs = blocking(move || {
            let changed = crate::rsi::reach::changed_from(&pc, &tc, &bc)?;
            Ok(base_red::unreached_inputs(&changed))
        })
        .await
        .unwrap_or_else(|e| Some(format!("the merge's paths could not be read: {e:#}")));
        let Some(path) = inputs else {
            tracing::info!(branch = %self.b.branch, tests = %reran.join(", "),
                "self-join: they passed alone; green over a recorded flake");
            r.verdict = Verdict::Green;
            r.tail = format!(
                "gate: green over a recorded flake: the suite's only failures passed when run again alone: \
                 {}\n{}",
                reran.join(", "),
                r.tail
            );
            return Some(r);
        };
        tracing::info!(branch = %self.b.branch, tests = %reran.join(", "), %path,
            "self-join: they passed alone; main's whole gate once more");
        if !self.phase("gate") {
            return None;
        }
        self.gate_ran(t).await
    }

    /// Main's red, told from the merge's (issue 80): the failed tests run on the main the merge was made on, in this
    /// view. The gate stopped at its suite, so what follows it (`deny`, the gate's own-copy check) was never run: a
    /// merge that changes their inputs is held, not let through. What the hold says, and the base reds' names; `r`
    /// is green when every failure is a base red.
    fn base_reds(&mut self, split: base_red::Split, r: &mut GateRun) -> (String, Vec<String>) {
        for row in split.rows(&self.b.item, &self.b.branch, "join") {
            self.core.rec(None).record(&row);
        }
        let mut held = split.said();
        match (&split.unreached, split.green_over_known()) {
            (Some(path), true) => {
                held = format!(
                    "{held}; held all the same: the merge changes {path}, an input of the checks after the \
                     suite, which this gate never ran"
                );
            }
            (None, true) => {
                r.verdict = Verdict::Green;
                r.tail = format!("{held}\n{}", r.tail);
            }
            _ => {}
        }
        (held, split.names())
    }

    /// One run of main's gate on the merge. None when it did not run: the stop is recorded.
    async fn gate_ran(&mut self, t: &Tree) -> Option<GateRun> {
        if !self.phase("gate") {
            return None;
        }
        match tree::gate_merge(&self.place, t, &self.keel.clone()).await {
            Ok(tree::Gated::Ran(r)) => Some(r),
            Ok(tree::Gated::Stopped(why)) => {
                let why = format!("stopped while main's gate on the merge waited: {why}");
                self.stop("gate", &why, Value::Null);
                None
            }
            Err(e) => {
                let why = format!("main's gate on the merge did not run: {e:#}");
                self.stop("gate", &why, Value::Null);
                None
            }
        }
    }

    /// The merge signed with `[self] repo`'s key; none (the owner's card)
    /// with no key.
    async fn signed(&mut self, t: &Tree) -> Option<String> {
        if !self.phase("sign") {
            return None;
        }
        let Some(key) = git::signing_key(&self.place) else {
            self.card(unsigned_card(&self.b.branch, &self.b.item, self.unread));
            let why = "no user.signingkey in [self] repo: an unsigned merge never reaches main";
            self.hold("sign", why, Value::Null);
            return None;
        };
        let (p, tt) = (self.place.clone(), t.clone());
        match blocking(move || git::sign(&p, &tt, &key)).await {
            Ok(s) => Some(s),
            Err(e) => {
                let why = format!("the merge could not be signed: {e:#}");
                self.hold("sign", &why, Value::Null);
                None
            }
        }
    }
}

/// The merge `signed` as its row will say it, once main holds it.
fn tried(
    m: &Merged,
    signed: &str,
    (run, reran, known): (&GateRun, &[String], &[String]),
    attempt: u32,
) -> Tried {
    let mut numbers = json!({"tries": attempt, "gate_secs": run.secs, "base": m.base,
                             "unsigned": m.merge, "reran": reran, "stats": m.stats});
    if !known.is_empty() {
        numbers["base_red"] = json!(known);
    }
    // Whether the merge's gate ran the whole suite: what lets a later night close a base red this
    // join did not record (issue 96, `backlog::base_red::cleared`).
    numbers["suite"] = json!(match tree::suite_whole(&run.log) {
        true => "full",
        false => "partial",
    });
    if m.uncounted != m.merge {
        numbers["uncounted"] = json!(m.uncounted);
    }
    if let Some(lines) = &m.lines {
        numbers["lines"] = json!(lines);
    }
    if let Some(skip) = m.skip {
        numbers["stats_skip"] = json!(skip.key());
    }
    Tried {
        commit: signed.to_string(),
        gate: format!("{}{}", gate_said(run, reran), known_said(known)),
        numbers,
    }
}

/// The most failed tests a hold names; the count says the rest.
const NAMED_FAILURES: usize = 5;

/// What the row says of main's gate: its verdict, and the tests it passed only on a second look.
fn gate_said(run: &GateRun, reran: &[String]) -> String {
    match reran.is_empty() {
        true => format!("{} (main's gate, blob {})", run.verdict.name(), run.blob),
        false => format!(
            "{}, green over a recorded flake: passed on a second look, alone (main's gate, blob {}): {}",
            run.verdict.name(),
            run.blob,
            reran.join(", ")
        ),
    }
}

/// What the row adds when the gate was red only on base reds (issue 80): they fail the same way on the main the merge
/// was made on, so none counts against the branch.
fn known_said(known: &[String]) -> String {
    match known.is_empty() {
        true => String::new(),
        false => format!(", green over a known base red: {}", known.join(", ")),
    }
}

/// Why a join is held on a red gate, in plain words: the gate's verdict, which tests failed (at
/// most [`NAMED_FAILURES`], then their count), and, when a second look was given and the gate
/// was then red all the same, which tests had passed it.
pub(super) fn red_said(r: &GateRun, reran: &[String]) -> String {
    let exit = r.exit.map(|c| format!(" (exit {c})")).unwrap_or_default();
    let mut why = format!("main's gate on the merge is {}{exit}", r.verdict.name());
    if let Some(failed) = rerun::failed_in_suite(r) {
        let names: Vec<String> = failed
            .iter()
            .take(NAMED_FAILURES)
            .map(rerun::Failed::name)
            .collect();
        let n = failed.len();
        why.push_str(&match n > NAMED_FAILURES {
            true => format!(
                ": {n} tests failed, the first {NAMED_FAILURES}: {}",
                names.join(", ")
            ),
            false => format!(
                ": {n} test{} failed: {}",
                if n == 1 { "" } else { "s" },
                names.join(", ")
            ),
        });
    }
    if !reran.is_empty() {
        why.push_str(&format!(
            "; {} had failed before and passed alone, so the whole gate was run once more",
            reran.join(", ")
        ));
    }
    why.push_str("; main is untouched");
    why
}

/// The merge's tree as main's gate left it: its HEAD, and `git status` of everything but what is ignored.
fn tree_state(p: &crate::rsi::tree::Place, t: &Tree) -> Result<(String, String)> {
    let head = p.git_ok(&t.dir, &["rev-parse", "HEAD"])?;
    let status = p.git_ok(&t.dir, &["status", "--porcelain", "--untracked-files=all"])?;
    Ok((head, status))
}

/// What moved in the merge's tree since main's gate judged it (`gated`, [`tree_state`]): none when its HEAD and
/// its status are as they were (nothing staged, changed or made since). A state that could not be read is a move.
fn moved_since(
    p: &crate::rsi::tree::Place,
    t: &Tree,
    gated: Option<&(String, String)>,
) -> Result<Option<String>> {
    let now = tree_state(p, t)?;
    Ok(match gated {
        Some(g) if *g == now => None,
        Some((head, _)) if *head != now.0 => Some(format!("the merge's HEAD moved to {}", now.0)),
        Some(_) => Some("the merge's tree changed while its tests ran again".to_string()),
        None => Some("the merge's tree could not be read before its tests ran again".to_string()),
    })
}

/// The first run's log, kept beside the gate's own, which the next run writes over: the failure
/// that was let go is what shows the flaky test its reason.
fn keep_first_log(r: &GateRun) {
    let kept = r.log.with_extension("first.log");
    if let Err(e) = std::fs::copy(&r.log, &kept) {
        tracing::warn!(error = %e, "self-join: the first gate log was not kept");
    }
}

/// The owner's card for a merge the keel guard stopped.
pub(crate) fn merge_keel_card(branch: &str, item: &str, log: &str) -> String {
    let said = crate::owner_note::note(
        crate::owner_note::Kind::Decision,
        &format!("Theseus's change {} needs your yes", crate::owner_note::change_called(branch)),
        "It touches something only you may change (a test, a limit or a safety rule), so it was not joined.",
        "Read what it touches, and give your yes or leave it.",
    );
    crate::owner_note::detailed(
        &said,
        &[
            &format!("the keel guard's words: {log}"),
            &format!("branch {branch}"),
            &format!(
                "to check it again: `{}`",
                theseus_protocol::rsi::retry_command(item)
            ),
        ],
    )
}

/// The owner's card for a join with no signing key.
pub(crate) fn unsigned_card(branch: &str, item: &str, unread: bool) -> String {
    let passed = match unread {
        true => "It had no review. It passed the checks",
        false => "It passed its review and the checks",
    };
    let said = crate::owner_note::note(
        crate::owner_note::Kind::Action,
        &format!("Theseus cannot sign its change {}", crate::owner_note::change_called(branch)),
        &format!("{passed} a change must pass, but the repository has no signing key set, and nothing unsigned is joined."),
        "Set a signing key for the repository, or join the change by hand.",
    );
    crate::owner_note::detailed(
        &said,
        &[
            "`user.signingkey` of the `[self] repo`",
            &format!("branch {branch}"),
            &format!("then: `{}`", theseus_protocol::rsi::retry_command(item)),
        ],
    )
}

/// The evidence identity of a join that conflicted with main.
const CONFLICT: &str = "conflict:";

/// Conflicts one item may have before it is dropped, not rebuilt again.
const MAX_CONFLICTS: usize = 3;

/// Why the merge did not go ahead.
enum Refused {
    /// Main holds the change, by a merge that is not the loop's.
    OnMain,
    /// The head conflicts with main: the item is built again.
    Conflict(String),
}

/// The owner's note for a branch that conflicted with main.
pub(crate) fn conflict_card(branch: &str, item: &str, why: &str) -> String {
    let said = crate::owner_note::note(
        crate::owner_note::Kind::Fyi,
        &format!(
            "Theseus starts its change {} over",
            crate::owner_note::change_called(branch)
        ),
        "Something else changed the same place first. It builds the change again on top of that.",
        "Nothing waits for you.",
    );
    crate::owner_note::detailed(&said, &[why, &format!("branch {branch}, item {item}")])
}

/// The owner's note for an item that conflicted with main too often.
pub(crate) fn conflict_dropped_card(branch: &str, item: &str, why: &str) -> String {
    let cmd = theseus_protocol::rsi::retry_command(item);
    let said = crate::owner_note::note(
        crate::owner_note::Kind::Fyi,
        &format!(
            "Theseus gave up on its change {}",
            crate::owner_note::change_called(branch)
        ),
        &format!(
            "{MAX_CONFLICTS} times something else changed the same place first, so it was dropped."
        ),
        "Nothing waits for you.",
    );
    crate::owner_note::detailed(
        &said,
        &[
            why,
            &format!("branch {branch}"),
            &format!("to try it again: `{cmd}`"),
        ],
    )
}

/// The line a conflict's note adds when its tree could not be closed.
pub(crate) fn tree_not_closed_line(item: &str) -> String {
    format!(
        "The tree of {item} could not be closed, so its next build may reuse that stale tree \
         and cut from an old base, not the new main. Remove the tree if a build starts from \
         old code."
    )
}

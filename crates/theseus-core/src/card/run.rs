//! The job (theseus-slvl.6): read the archive, cluster, ask the cheap model
//! to state each fresh cluster, and write the proposals. Off every turn's
//! path; the owner's `card.propose`, and the nightly tender's.
//!
//! The order of a run: expire what nobody answered; a full queue ends a real
//! run here, as an attempt that records itself and scans nothing (a dry run
//! still counts); scan (a read of the
//! imported records on the blocking pool); cluster and rank; drop the
//! clusters whose episodes were mostly seen already; ask the judge which of
//! those this run reads say nothing lasting about the owner (issue 174: they
//! are done with); then, for the rest, in batches of [`ask::BATCH`], reserve
//! the call's worst case on `[card] day_usd` and the day ceiling, call, parse, drop the statements that repeat a live standing
//! record or another proposal, and write the call's proposals, the episodes
//! it was sent, the spend and the `card.proposed` row in **one frame**. The
//! run stops when `[card] max_open` are waiting, the day's line would be
//! passed, or the clusters run out. A failed call writes its row and is not
//! remembered as sent, so the next run reads those clusters again.
//!
//! Two statements of one call that the model says conflict are not both
//! offered (`settle_conflicts`, theseus-ly75u): the one with more support
//! stays, and the run's result notes the other.

use crate::sweep_notice::SweepId;
use theseus_judge::builders::RerankNote;
use theseus_kernel::micros_to_usd;
use theseus_protocol::{
    card_options, card_question, CardProposal, CardProposeResult, CardSource, ProposalState,
    CARD_MAX_SOURCES,
};

use super::ask;
use super::cluster::{self, Cluster};
use super::evidence::{self, Episode, Scan};
use super::state::{self, State};
use crate::fact::card::CardProposed;
use crate::judge::{keep::TOGETHER, spend};
use crate::rpc::Core;
use crate::standing;

/// The most model calls one run makes.
pub const MAX_CALLS: usize = 8;
pub(super) const DAY_MS: u64 = 86_400_000;

/// One run at a time: the owner's and the nightly tender's.
pub(super) static RUNNING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// What one run holds while it goes: the evidence and its clusters, the
/// model, the day's state, and the words already taken.
pub(super) struct Job<'a> {
    pub(super) run: String,
    pub(super) now: u64,
    pub(super) today: String,
    pub(super) cfg: &'a crate::config::card::CardConfig,
    pub(super) scan: &'a Scan,
    pub(super) clusters: &'a [Cluster],
    pub(super) target: crate::turn::Target,
    pub(super) provider: std::sync::Arc<dyn crate::provider::Provider>,
    pub(super) st: State,
    /// Texts a statement must not repeat: live standing records and every
    /// proposal's words, kept, open or declined.
    pub(super) texts: Vec<String>,
    /// Proposals the queue still has room for.
    pub(super) room: usize,
    /// What this run's earlier calls made: each proposal's words and its
    /// cluster, listed in the later calls so a conflict with one is named.
    pub(super) earlier: Vec<(String, usize)>,
    /// The live pass's: what each cluster asks and the observations the
    /// scan's episodes are (`live.rs`); none for the archive's run.
    pub(super) live: Option<super::live::LiveMeta>,
}

impl Job<'_> {
    fn scrubbed(
        &self,
        core: &Core,
        picked: &[usize],
        earlier: &[String],
    ) -> (Vec<ask::Shown>, crate::provider::ProviderRequest) {
        let shown = ask::shown(picked, self.clusters);
        let scrubber = core.tools.scrubber.clone();
        let how = core.runner.catalog.forcing(&self.target.model);
        let request = ask::request(&self.target.model, how, &shown, earlier, &|t| {
            scrubber.scrub(t).0
        });
        (shown, request)
    }
}

impl Job<'_> {
    /// The words of the proposals this run's earlier calls made.
    fn earlier_texts(&self) -> Vec<String> {
        self.earlier.iter().map(|(t, _)| t.clone()).collect()
    }

    /// The proposals `parsed`'s statements make: one each, until the queue
    /// is full, and none that repeats a live record or any proposal's words
    /// (`dropped` counts those left out).
    fn statements(
        &mut self,
        parsed: &ask::Parsed,
        dropped: &mut u64,
        conflicts: &mut Vec<String>,
    ) -> Vec<CardProposal> {
        // One that conflicts with an entry of an earlier call is not offered:
        // that entry is already written.
        let mut fresh = Vec::new();
        for (i, s) in parsed.statements.iter().enumerate() {
            match parsed.earlier_clash.iter().find(|(k, _)| *k == i) {
                Some(&(_, p)) => conflicts.push(format!(
                    "kept '{}' over '{}': they conflict",
                    self.earlier[p].0, s.text
                )),
                None => fresh.push(s.clone()),
            }
        }
        let (kept, notes) = settle_conflicts(&fresh, self.clusters);
        conflicts.extend(notes);
        let mut made = Vec::new();
        for s in &kept {
            if made.len() >= self.room || self.texts.iter().any(|t| cluster::similar(t, &s.text)) {
                *dropped += 1;
                continue;
            }
            self.texts.push(s.text.clone());
            self.earlier.push((s.text.clone(), s.cluster));
            let mut p = proposal(
                &self.run,
                s,
                &self.clusters[s.cluster],
                self.scan,
                self.now,
                self.cfg.ask_days,
            );
            if let Some(live) = &self.live {
                live.shape(&mut p, s.cluster, &self.clusters[s.cluster], self.scan);
            }
            made.push(p);
        }
        self.room -= made.len();
        made
    }
}

/// An answer read: its model, usage, statements, and why it gave none.
fn read_answer(
    answered: &anyhow::Result<crate::provider::ModelResponse>,
    shown: &[ask::Shown],
    earlier: usize,
    asked: &str,
) -> (
    String,
    Option<theseus_protocol::Usage>,
    ask::Parsed,
    Option<String>,
) {
    match answered {
        // A cut answer's tool input is empty or partial: never a whole one.
        Ok(r) if crate::provider::hit_cap(r.stop_reason.as_deref()) => (
            r.model.clone(),
            Some(r.usage.clone()),
            ask::Parsed::default(),
            Some(crate::provider::cap_phrase(ask::MAX_TOKENS)),
        ),
        Ok(r) => match ask::parse(&r.content, shown, earlier) {
            Some(p) => (r.model.clone(), Some(r.usage.clone()), p, None),
            None => (
                r.model.clone(),
                Some(r.usage.clone()),
                ask::Parsed::default(),
                Some("the answer held no state_cards call".to_string()),
            ),
        },
        Err(e) => (
            asked.to_string(),
            None,
            ask::Parsed::default(),
            Some(format!("{e:#}")),
        ),
    }
}

impl Core {
    /// One run: also the nightly tender's, which is the daemon's own act.
    pub(crate) async fn card_run(&self, dry_run: bool) -> anyhow::Result<CardProposeResult> {
        let Ok(_one) = RUNNING.try_lock() else {
            anyhow::bail!("a card run is already going");
        };
        let cfg = &self.cfg.card;
        let now = theseus_protocol::now_unix_ms();
        let today = spend::local_day(now);
        let mut out = CardProposeResult {
            day_usd: cfg.day_usd,
            ..CardProposeResult::default()
        };
        if !dry_run {
            out.expired = self.card_expire(now).await? as u64;
        }
        let mut st = theseus_store::blocking(|| State::read(&self.store))?;
        out.spent_today_usd = st.spent_on(&today);
        if cfg.day_usd <= 0.0 {
            out.stopped = Some("off: [card] day_usd is 0".into());
            return Ok(out);
        }
        let all = theseus_store::blocking(|| state::proposals(&self.store))?;
        let open = state::in_state(&all, ProposalState::Open).count();
        let full = open >= cfg.max_open as usize;
        if full && !dry_run {
            // A full run is an attempt: it records itself and scans nothing.
            out.stopped = Some(format!("full: {open} proposals are waiting"));
            st.last_run_ms = Some(now);
            self.people_write(&[st.record()?]).await?;
            return Ok(out);
        }
        let seen = theseus_store::blocking(|| state::lines(&self.store, state::SENT_PREFIX))?;
        let scan = theseus_store::blocking(|| {
            evidence::scan(&self.store, &self.runner.memory.labeled(&self.store)?)
        })?;
        let clusters = cluster::cluster(&scan.episodes);
        let fresh: Vec<usize> = (0..clusters.len())
            .filter(|&i| cluster::fresh(&clusters[i], &scan.episodes, &seen))
            .collect();
        out.evidence = scan.episodes.len() as u64;
        out.tags_unread = (scan.tags_unread > 0).then_some(scan.tags_unread);
        out.clusters = clusters.len() as u64;
        out.fresh = fresh.len() as u64;
        if full {
            out.stopped = Some(format!("full: {open} proposals are waiting"));
            return Ok(out);
        }
        let (target, provider) = self
            .card_model(fresh.len() as u32)
            .await
            .map_err(|e| anyhow::anyhow!(e))?;
        let texts = self.known_texts(&all, now)?;
        let mut job = Job {
            run: if dry_run {
                String::new()
            } else {
                crate::new_id("crd")
            },
            now,
            today,
            cfg,
            scan: &scan,
            clusters: &clusters,
            target,
            provider,
            st,
            texts,
            room: cfg.max_open as usize - open,
            earlier: Vec::new(),
            live: None,
        };
        out.run = job.run.clone();
        let now_read = &fresh[..fresh.len().min(MAX_CALLS * ask::BATCH)];
        if dry_run {
            out.at_most_usd = self.dry_worst_case(&job, now_read);
            return Ok(out);
        }
        let stays = self.card_about_him(&job, now_read, &mut out).await?;
        for (n, picked) in stays.chunks(ask::BATCH).enumerate() {
            if job.room == 0 {
                out.stopped = Some(format!("full: {} proposals are waiting", cfg.max_open));
                break;
            }
            if !self.card_call(&mut job, n, picked, &mut out).await? {
                break;
            }
        }
        // A failed call is not a run the interval counts from, as far as the run
        // got: the mark is what the run's own calls left it (`card_call` moves it
        // on each one that succeeds). A run in which none did keeps the stored
        // mark, so its next attempt is the next night's, not the interval's; one
        // that succeeded first counts from its start and waits the interval. A
        // stop of any other kind that gets here (no price, a budget refusal, a
        // full board) is a run, and counts (theseus-kinfs; the tender's own mark
        // keeps a failed run from being due again before then).
        job.st.last_run_ms = run_mark(&out, job.st.last_run_ms, now);
        self.people_write(&[job.st.record()?]).await?;
        Ok(out)
    }

    /// Those of `picked` that are worth a call. The judge is asked which say nothing lasting about the owner (an
    /// assistant's instructions to itself, one task's detail): those are done with, as what was sent is. A cluster with a
    /// partner's episode is not asked about, and stays, as does one the judge let stay before; one whose source was erased
    /// or withdrawn since the scan is left out.
    async fn card_about_him(
        &self,
        job: &Job<'_>,
        picked: &[usize],
        out: &mut CardProposeResult,
    ) -> anyhow::Result<Vec<usize>> {
        let of = |c: usize| ask::cluster_episodes(&job.clusters[c], &job.scan.episodes);
        let kept = theseus_store::blocking(|| state::lines(&self.store, state::KEPT_PREFIX))?;
        let asks = |&&c: &&usize| {
            !of(c).iter().any(|e| e.partners)
                && cluster::fresh(&job.clusters[c], &job.scan.episodes, &kept)
        };
        let mut stays = Vec::new();
        for (n, part) in picked.chunks(TOGETHER).enumerate() {
            let mut part = part.to_vec();
            theseus_store::blocking(|| {
                let withdrawn = self.runner.memory.labeled(&self.store)?;
                let there = |e: &&Episode| evidence::still_there(&self.store, e, &withdrawn);
                part.retain(|&c| of(c).iter().all(there));
                anyhow::Ok(())
            })?;
            let groups = (part.iter())
                .filter(asks)
                .map(|&c| RerankNote {
                    key: c.to_string(),
                    text: ask::where_and_what(&job.clusters[c], &job.scan.episodes),
                })
                .collect();
            let Some(said) = self.runner.judge.judge_not_about_owner(groups).await else {
                stays.extend(part);
                continue;
            };
            let (gone, stay): (Vec<usize>, Vec<usize>) =
                (part.iter()).partition(|c| said.get(&c.to_string()) == Some(&true));
            out.not_about_him += gone.len() as u64;
            // Each answer is kept, so nothing is asked twice.
            let lines = |of: &[usize], prefix| {
                let of = (of.iter())
                    .filter(|c| said.contains_key(&c.to_string()))
                    .map(|&c| &job.clusters[c]);
                state::lines_record(prefix, &format!("{}_judged_{n}", job.run), of)
            };
            let answers = [
                lines(&gone, state::SENT_PREFIX)?,
                lines(&stay, state::KEPT_PREFIX)?,
            ];
            self.people_write(&answers).await?;
            stays.extend(stay);
        }
        Ok(stays)
    }

    /// What a new statement must not repeat: the standing board's live texts,
    /// then every proposal's text and its kept text.
    fn known_texts(&self, all: &[CardProposal], now: u64) -> anyhow::Result<Vec<String>> {
        let board = self.runner.standing.all(&self.store)?;
        let mut texts: Vec<String> = standing::live(&board, None, now)
            .iter()
            .map(|r| r.text.clone())
            .collect();
        texts.extend(all.iter().flat_map(|p| {
            let mut v = vec![p.text.clone()];
            v.extend(p.kept_text.clone());
            v
        }));
        Ok(texts)
    }

    /// The most the batches could cost: each call also lists, at most, a
    /// batch of entries per earlier call, each as long as an entry can be.
    fn dry_worst_case(&self, job: &Job<'_>, picked: &[usize]) -> f64 {
        let mut usd = 0.0;
        for (n, b) in picked.chunks(ask::BATCH).enumerate() {
            let list = vec!["x".repeat(ask::TEXT_CHARS); (n * ask::BATCH).min(job.room)];
            if let Some(m) = self.audit_reserve(&job.scrubbed(self, b, &list).1) {
                usd += micros_to_usd(m);
            }
        }
        usd
    }

    /// One batch of clusters: reserve, call, parse, filter, and write the
    /// call's frame. False when the run should stop (`out.stopped` says why).
    pub(super) async fn card_call(
        &self,
        job: &mut Job<'_>,
        n: usize,
        picked: &[usize],
        out: &mut CardProposeResult,
    ) -> anyhow::Result<bool> {
        let earlier = job.earlier_texts();
        let (shown, request) = job.scrubbed(self, picked, &earlier);
        let Some(need) = self.audit_reserve(&request) else {
            out.stopped = Some(format!("no price for {}", job.target.model));
            return Ok(false);
        };
        let hold = match self.card_reserve(job, need) {
            Ok(h) => h,
            Err(why) => {
                out.stopped = Some(why);
                return Ok(false);
            }
        };
        let started_ms = theseus_protocol::now_unix_ms();
        let mut quiet = |_: crate::provider::Delta<'_>| {};
        let answered = job.provider.stream_message(&request, &mut quiet).await;
        let cost = answered.as_ref().map_or(need, |r| {
            self.runner.priced(r, &job.target.model, need, started_ms)
        });
        hold.settle(cost);
        let cost_usd = micros_to_usd(cost);
        job.st.spend(&job.today, cost_usd);
        out.calls += 1;
        out.spent_usd += cost_usd;
        out.spent_today_usd = job.st.spent_on(&job.today);
        let (model, usage, parsed, failed) =
            read_answer(&answered, &shown, earlier.len(), &job.target.model);
        let mut dropped = u64::from(parsed.dropped);
        let made = job.statements(&parsed, &mut dropped, &mut out.conflicts);
        out.dropped += dropped;
        out.one_task += u64::from(parsed.one_task);
        let ids: Vec<String> = made.iter().map(|p| p.id.clone()).collect();
        if job.live.is_none() && failed.is_none() {
            job.st.last_run_ms = Some(job.now);
        }
        let f = CardProposed {
            run: &job.run,
            profile: &job.target.profile,
            model: &model,
            cost_usd,
            input_tokens: usage.as_ref().map_or(0, |u| u.input_tokens),
            output_tokens: usage.as_ref().map_or(0, |u| u.output_tokens),
            clusters: shown.len() as u32,
            dropped: dropped as u32,
            proposals: &ids,
            failed: failed.as_deref(),
        };
        let mut frame = Vec::new();
        for p in &made {
            frame.push(state::record(p)?);
        }
        if let Some(live) = &job.live {
            // The observations a question rests on are used, in its frame.
            frame.extend(live.used(&made, job.scan)?);
        } else if failed.is_none() {
            // Every line of every cluster sent is seen, shown or not.
            let sent = picked.iter().map(|&c| &job.clusters[c]);
            let call = format!("{}_{n}", job.run);
            frame.push(state::lines_record(state::SENT_PREFIX, &call, sent)?);
        }
        frame.push(job.st.record()?);
        frame.push(crate::fact::row(&f, None, None)?);
        // Under the one card lock, as every proposal write is (theseus-kxb8d).
        // These proposals are new ids, so nothing here reverts another
        // writer's record; it takes the lock so that the rule has no exception
        // to remember.
        self.card_frame(|_| Ok((frame, ()))).await?;
        self.rec(None).announce(&f);
        out.proposed.extend(made);
        if let Some(why) = failed {
            out.stopped = Some(format!("{FAILED_CALL}{why}"));
            return Ok(false);
        }
        Ok(true)
    }

    /// A call's worst case, `need`, held on the card's day line and then on
    /// the day ceiling: the hold, or the words `out.stopped` takes. The owner
    /// is told first that the line is near, and again when it would be passed.
    fn card_reserve(
        &self,
        job: &Job<'_>,
        need: theseus_kernel::Micros,
    ) -> Result<theseus_kernel::Hold, String> {
        let stop = self.runner.day_stop_usd(job.cfg.day_usd);
        let left = (stop - job.st.spent_on(&job.today)).max(0.0);
        self.runner.sweep_heads_up(
            SweepId::Card,
            theseus_kernel::usd_to_micros(job.cfg.day_usd),
            theseus_kernel::usd_to_micros(job.st.spent_on(&job.today)),
            need,
        );
        if micros_to_usd(need) > left {
            self.outbox.notify_rule(
                None,
                crate::rule_notice::Notice {
                    rule: crate::rule_notice::Rule::D16,
                    limit_usd: stop,
                    spent_usd: stop - left,
                    next_usd: micros_to_usd(need),
                    scope: &job.today,
                    ..crate::rule_notice::Notice::default()
                },
            );
            return Err(format!(
                "budget: ${:.2} of [card] day_usd ${:.2} is left, under a call's worst case (${:.2})",
                left,
                stop,
                micros_to_usd(need)
            ));
        }
        self.runner
            .day_hold(need, "card")
            .map_err(|why| format!("budget: {why}"))
    }

    /// The card's model and provider: `[card] profile` when it is set (a
    /// pin), else Jev's choice for a job over `clusters` clusters of the
    /// owner's activity (route.v10, theseus-ej6bj).
    pub(crate) async fn card_model(
        &self,
        clusters: u32,
    ) -> Result<
        (
            crate::turn::Target,
            std::sync::Arc<dyn crate::provider::Provider>,
        ),
        String,
    > {
        self.card_model_for(theseus_judge::builders::JobKind::Card { clusters })
            .await
    }

    /// [`Self::card_model`] for the job `job` (the observation call's is its
    /// own, over lines the owner wrote).
    pub(crate) async fn card_model_for(
        &self,
        job: theseus_judge::builders::JobKind,
    ) -> Result<
        (
            crate::turn::Target,
            std::sync::Arc<dyn crate::provider::Provider>,
        ),
        String,
    > {
        let (live, _) = self.live_profile();
        let site = crate::job_model::Site {
            name: "card",
            pin: self.cfg.card.profile.as_deref(),
            job,
        };
        let (target, _) = self
            .runner
            .job_target(&live, site)
            .await
            .map_err(|e| format!("[card] profile {e}"))?;
        let provider = self
            .runner
            .providers
            .get(&target.provider)
            .cloned()
            .ok_or_else(|| format!("no provider {:?} for {}", target.provider, target.profile))?;
        Ok((target, provider))
    }
}

/// The statements of one call with no conflicting pair: of two that conflict
/// (either names the other's cluster), the one whose cluster has more
/// support stays, a tie to the better ranked; the notes say what was kept
/// over what. Pure.
pub fn settle_conflicts(
    statements: &[ask::Statement],
    clusters: &[Cluster],
) -> (Vec<ask::Statement>, Vec<String>) {
    let mut order: Vec<usize> = (0..statements.len()).collect();
    order.sort_by_key(|&i| {
        let c = statements[i].cluster;
        (std::cmp::Reverse(clusters[c].episodes.len()), c)
    });
    let clash = |a: &ask::Statement, b: &ask::Statement| {
        a.conflicts.contains(&b.cluster) || b.conflicts.contains(&a.cluster)
    };
    let mut keep = vec![false; statements.len()];
    let mut notes = Vec::new();
    for i in order {
        let s = &statements[i];
        match (0..statements.len()).find(|&k| keep[k] && clash(&statements[k], s)) {
            Some(k) => notes.push(format!(
                "kept '{}' over '{}': they conflict",
                statements[k].text, s.text
            )),
            None => keep[i] = true,
        }
    }
    let kept = statements
        .iter()
        .zip(keep)
        .filter(|&(_, k)| k)
        .map(|(s, _)| s.clone())
        .collect();
    (kept, notes)
}

/// A proposal for `s`, resting on all of its cluster's episodes (the newest
/// [`CARD_MAX_SOURCES`]).
pub(super) fn proposal(
    run: &str,
    s: &ask::Statement,
    c: &Cluster,
    scan: &Scan,
    now: u64,
    ask_days: u32,
) -> CardProposal {
    let mut eps: Vec<&Episode> = ask::cluster_episodes(c, &scan.episodes);
    eps.sort_by(|a, b| b.end_ms.cmp(&a.end_ms).then(a.id.cmp(&b.id)));
    let support = eps.len() as u32;
    let sources = eps
        .iter()
        .take(CARD_MAX_SOURCES)
        .map(|e| CardSource {
            episode: e.id.clone(),
            node: e.anchor.clone(),
            kind: e.kind.name().to_string(),
            at_ms: e.end_ms,
        })
        .collect();
    CardProposal {
        id: crate::new_id("cdp"),
        kind: s.kind,
        scope: s.scope.clone(),
        text: s.text.clone(),
        question: card_question(&s.text, &s.scope, support),
        options: card_options(),
        sources,
        support,
        created_ms: now,
        expires_ms: now + u64::from(ask_days) * DAY_MS,
        state: ProposalState::Open,
        run: run.to_string(),
        answered_ms: None,
        answered_by: None,
        kept_text: None,
        standing_id: None,
        ask: Default::default(),
        record: None,
        observations: Vec::new(),
        posted_ms: None,
    }
}

/// What `stopped` begins with when a model call failed.
const FAILED_CALL: &str = "a call failed: ";

/// Whether a run's `stopped` words say a model call failed.
fn is_failed_call(stopped: &str) -> bool {
    stopped.starts_with(FAILED_CALL)
}

/// The stored last run after a run: `now`, unless a call failed, which leaves
/// `was`, the mark as the run's own calls left it: the stored one where none
/// succeeded (theseus-kinfs). Any other stop that gets here counts as a run.
fn run_mark(out: &CardProposeResult, was: Option<u64>, now: u64) -> Option<u64> {
    if out.stopped.as_deref().is_some_and(is_failed_call) {
        was
    } else {
        Some(now)
    }
}

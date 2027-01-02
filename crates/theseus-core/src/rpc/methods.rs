//! The protocol's methods, one named function each (spec §3.18). `server`
//! routes a request to its method by name; each takes its typed params and
//! returns its typed result, and `?` on an internal error is `INTERNAL`.

use std::sync::atomic::Ordering;
use std::sync::Arc;
use theseus_protocol::work::shelf::Shelf;
use theseus_protocol::LedgerKind;

use anyhow::Result;
use serde_json::{json, Value};
use theseus_protocol::{
    error_code, HealthResult, LedgerEntry, LedgerTailParams, LedgerTailResult, Message,
    ProfileChanged, ProfileInfo, ProfileListResult, ProfileUseParams, ProviderErrorData,
    SessionKind, SessionOpenParams, TurnSubmitParams, Usage,
};

use super::server::{Conn, RpcFailure};
use super::{Core, META_LIVE_PROFILE};
use crate::approval::{Answerer, Surface};
use crate::bus::EventSink;
use crate::ledger::LedgerRow;
use crate::narrative::narrate;
use crate::session::SessionRecord;
use crate::turn::{TurnError, TurnRequest, OPERATOR};
use theseus_kernel::Authority;

/// `session.wait`'s timeout: 10 minutes by default, a day at most.
const WAIT_DEFAULT_MS: u64 = 10 * 60 * 1000;
const WAIT_MAX_MS: u64 = 24 * 60 * 60 * 1000;

/// Health's session totals (`Core::session_totals`).
struct SessionTotals {
    /// The owner's own sessions; an import's are `imported`'s (theseus-revl).
    sessions: u64,
    imported: theseus_protocol::import::HealthImported,
    turns: u64,
    usage: Usage,
    cost_usd: f64,
}

impl Core {
    /// Health's word where nobody has said anything of language servers (issue 161): looked for at the first health, kept.
    fn lsp_offer(&self) -> Option<String> {
        let of = || crate::lsp::own::offer(self.cfg.tools.projects_dir.as_deref());
        let said = self.cfg.lsp_unsaid && self.cfg.tools.enabled;
        said.then(|| self.tools.lsp_offer.get_or_init(of).clone())
            .flatten()
    }

    /// Each binding with its outbox.
    fn bindings_health(&self) -> Vec<theseus_protocol::BindingStatus> {
        let mut all = self.bindings.all();
        for b in &mut all {
            b.outbox = Some(self.outbox.status(&b.kind));
            // Work in its places is held until it has named them: who reads why it is down reads that too.
            let held = self.runner.place_rule.held_for_names() as u64;
            if let (Some(why), 1..) = (&mut b.detail, held) {
                let held =
                    crate::narrative::count(held, "task or talk waits", "tasks and talks wait");
                why.push_str(&format!(
                    "; {held} for it in its places, and go on once it connects"
                ));
            }
        }
        all
    }

    pub fn health(&self) -> HealthResult {
        let (profile, _) = self.live_profile();
        let prof = self.cfg.all_profiles().get(&profile).cloned();
        let totals = self.session_totals();
        let judge = self.runner.judge.health();
        let disk = self.tools.disk.status();
        HealthResult {
            name: crate::NAME.into(),
            version: crate::VERSION.into(),
            protocol: theseus_protocol::VERSION.into(),
            build: crate::build(),
            own_file: self.own_file_health(),
            identity: self.identity_health(),
            partners: self.partners_health(),
            held_files: self.held_health(),
            improves: self.improves_health(),
            uptime_secs: self.started.elapsed().as_secs(),
            sessions: totals.sessions,
            imported: self.imported_now(totals.imported),
            turns: totals.turns,
            model: prof.as_ref().map(|p| p.model.clone()).unwrap_or_default(),
            profile,
            provider: prof.map(|p| p.provider).unwrap_or_default(),
            providers: self.runner.providers.keys().cloned().collect(),
            secrets_resolved: self.secrets.ready_names(),
            secrets: self.secrets.status(),
            config: theseus_protocol::ConfigStatus {
                ignored_keys: self
                    .cfg
                    .ignored_keys
                    .iter()
                    .map(|i| i.name.clone())
                    .collect(),
                ..self.config_gate.status()
            },
            startup: self.startup_health(),
            usage_total: totals.usage,
            provider_errors: self.provider_errors.load(Ordering::Relaxed),
            tui_notify: self.cfg.tui.notify.clone(),
            ledger_rows: self.store.ledger_len().unwrap_or(0),
            ledger_head: self.ledger_head_short(),
            ledger_gap: self.ledger_gap(),
            telemetry: self.telemetry_status(),
            kernel: self.kernel_status(),
            children: self.children_status(),
            broker: self.tools.broker.status(),
            harness_only: Some(crate::broker::harness_only(&self.cfg, &self.tools.broker)),
            cost_usd_total: totals.cost_usd,
            beside_turns_usd_total: self.beside.total_usd(),
            catalog_version: self.catalog.version.clone(),
            bindings: self.bindings_health(),
            narrative: self.narrator.on(),
            context: self.context_status(),
            tightenings: self.tools.tightened.all(),
            wakes: self.wakes(None, None).unwrap_or_default(),
            web: self.web_refusals.status(self.cfg.web.dev_origin.as_deref()),
            machine: crate::machine_status::seen(&disk),
            disk,
            binary: crate::binary::status(),
            spool: self.spool_status(),
            push: Some(theseus_protocol::PushStatus {
                connections: self.conns.status(),
                work_watchers: self.bus.work_watchers() as u64,
                interactive: self.bus.interactive_watchers() as u64,
                ..self.push.status(self.bus.all_watchers())
            }),
            // DEFCON (issue 87): the tender's state, read from memory.
            defcon: Some(self.runner.defcon.status()),
            aws: self.tools.aws.as_ref().map(|a| a.status()),
            google: self.tools.google.as_ref().map(|g| g.status()),
            // Asked of the tender by `health_now`, never here: this answers
            // at once.
            index: None,
            mcp: self.mcp.status(),
            extensions: self.extend_health(),
            store: self.store_status(),
            crash: self.crash_status(),
            sandbox: self.tools.enabled().then(|| self.tools.sandbox.health()),
            cancels: self.tools.stops.counts(),
            places: Some(self.runner.place_rule.health(&self.cfg)),
            features: Some(crate::features::of(&self.cfg, Some(&judge.key))),
            judge: Some(judge),
            terminals: self.tools.terms.all().iter().map(|t| t.info()).collect(),
            terminals_left: self.tools.terms.left_info(),
            mcp_server: self.mcp_server.health(self.cfg.mcp_server.enabled),
            lsp: self.tools.lsp.as_ref().map(|b| b.health()),
            lsp_offer: self.lsp_offer(),
            memory: self.runner.memory.on().then(|| self.memory_health()),
            day_spend: Some(super::budgets::day_ceiling(&self.kernel))
                .filter(|d| d.past || d.reached),
            tasks: Some(self.tasks_health()),
            resident: Some(self.resident_health()),
            tools_defer: Some(self.defer_health()),
            warm: Some(self.warmth.health()),
            cache: Some(self.cache_health()),
            hosts: self.tools.hosts.health(theseus_protocol::now_unix_ms()),
            plans: self.plans_status(),
        }
    }

    /// Health's plan block (issue 131, `catalog::plans::status`).
    fn plans_status(&self) -> Vec<theseus_protocol::PlanStatus> {
        let (providers, heard) = (self.cfg.all_providers(), &self.runner.plans_heard);
        crate::catalog::plans::status(&self.catalog, providers, heard)
    }

    fn startup_health(&self) -> Vec<theseus_protocol::StartupPhase> {
        let mut phases = self.startup_log.snapshot();
        if let Some(p) = phases.iter_mut().find(|p| p.name == "day_ceiling") {
            if let Some(line) = self
                .runner
                .day_read_failure
                .lock()
                .unwrap()
                .health(self.kernel.day_ceiling().now())
            {
                p.detail["read_error"] = serde_json::Value::String(line);
            }
        }
        phases
    }

    /// The imported sessions' counts, with the sync's health as of now.
    fn imported_now(
        &self,
        mut i: theseus_protocol::import::HealthImported,
    ) -> theseus_protocol::import::HealthImported {
        i.sync = self.sync_health(theseus_protocol::now_unix_ms());
        i
    }

    /// Health's session totals (theseus-lv2): from the index's projection,
    /// which adds up every session's numbers as it is written, and the
    /// sessions holding external text by their term; so a health answer
    /// reads only those sessions. From one read of every session record
    /// while the projection is not whole (a store an older build wrote last,
    /// until its terms are built after serving).
    fn session_totals(&self) -> SessionTotals {
        use theseus_store::Store as _;
        let inner = self.store.inner();
        let projected = inner.totals(theseus_store::kinds::SESSION).ok().flatten();
        if let Some(t) = projected {
            let n = |i: usize| u64::try_from(t[i]).unwrap_or(u64::MAX);
            // The keys hold every import's sessions, erased ones too; the
            // tags' records (a few, never a session) say how many.
            let (held, erased) = self.imported_counts();
            return SessionTotals {
                sessions: n(0).saturating_sub(held + erased),
                imported: theseus_protocol::import::HealthImported {
                    sessions: held,
                    erased,
                    sync: None,
                },
                turns: n(1),
                usage: Usage {
                    input_tokens: n(2),
                    output_tokens: n(3),
                    cache_read_input_tokens: n(4),
                    cache_creation_input_tokens: n(5),
                    cache_creation_1h_input_tokens: n(6),
                },
                cost_usd: crate::store::cost_usd(t[7]),
            };
        }
        let sessions = self
            .store
            .list_sessions::<SessionRecord>()
            .unwrap_or_default();
        let mut usage = Usage::default();
        for s in &sessions {
            crate::turn::add_usage(&mut usage, &s.usage);
        }
        let erased = sessions
            .iter()
            .filter(|s| s.imported.as_ref().is_some_and(|i| i.erased.is_some()))
            .count() as u64;
        let imported = sessions.iter().filter(|s| s.imported.is_some()).count() as u64;
        SessionTotals {
            sessions: sessions.len() as u64 - imported,
            imported: theseus_protocol::import::HealthImported {
                sessions: imported - erased,
                erased,
                sync: None,
            },
            turns: sessions.iter().map(|s| s.turns).sum(),
            usage,
            cost_usd: sessions.iter().map(|s| s.cost_usd).sum(),
        }
    }

    /// The imported sessions the tags' counts say are held, and those erased
    /// (theseus-revl): one META record a tag, so a health answer reads the
    /// import's few records and never a session of it.
    fn imported_counts(&self) -> (u64, u64) {
        let tags = crate::import::write::list(&self.store)
            .map(|l| l.tags)
            .unwrap_or_default();
        let total: u64 = tags.iter().map(|t| t.sessions).sum();
        let erased: u64 = tags.iter().map(|t| t.erased).sum();
        (total.saturating_sub(erased), erased)
    }

    /// `health`, with the index tender's block (roadmap row 51): a tender
    /// that runs is asked under `tender::HEALTH_DEADLINE`, so health never
    /// waits long on it, and none is asked before one runs, so a start's
    /// first answer waits on none.
    pub async fn health_now(&self) -> HealthResult {
        let mut h = self.health();
        h.index = Some(self.index.health_block().await);
        h
    }

    /// The daemon stops (roadmap row 51): the index tender gets SIGTERM and
    /// is never waited for, unless the daemon is `restarting` in place, whose
    /// next image takes the tender over.
    pub fn stop_index_tender(&self, restarting: bool) {
        self.index.stop(restarting);
    }

    /// The daemon stops: each language server's connection ends, and the
    /// server, a service of the machine's, runs on (issue 143).
    pub fn disconnect_lsp(&self) {
        if let Some(lsp) = &self.tools.lsp {
            lsp.disconnect();
        }
    }

    /// `index.query` (roadmap row 51): forwarded to the tender as it came,
    /// bounded. An error it answers is the client's, with its code.
    pub async fn index_query(
        &self,
        p: theseus_protocol::index::IndexQueryParams,
    ) -> Result<theseus_protocol::index::IndexQueryResult, RpcFailure> {
        self.index
            .query(&p)
            .await
            .map_err(|(code, message)| RpcFailure::new(code, message))
    }

    /// The web UI refused a request that was not from its own page or
    /// address (theseus-70f): counted for health, and ledgered as
    /// `web.refused` at most once a minute per kind. Not narrated.
    pub fn web_refused(&self, why: crate::webui::Why, detail: Value) {
        self.web_refusals.refuse(&self.store, why, detail);
    }

    /// The web UI served a `/ws` upgrade for `[web] dev_origin`
    /// (theseus-zab): counted for health, and ledgered as `web.dev_origin` at
    /// most once a minute. Not narrated.
    pub fn web_dev_origin(&self, detail: Value) {
        self.web_refusals.dev_origin(&self.store, detail);
    }

    /// What the web UI's rows still hold in their span, written now: a
    /// clean stop's (theseus-sqpx), before its last checkpoint.
    pub(crate) fn flush_web_rows(&self) {
        self.web_refusals.flush(&self.store);
    }

    pub(super) fn session_open(
        &self,
        p: SessionOpenParams,
        who: &Answerer,
    ) -> Result<theseus_protocol::SessionInfo, RpcFailure> {
        let started = crate::started::by(who, p.opened_from.is_some());
        let rec = self.open_session_by(p, started)?;
        let mut info = rec.info();
        info.execution_state = Some("waiting".into());
        Ok(info)
    }

    pub(crate) fn open_session(&self, p: SessionOpenParams) -> Result<SessionRecord> {
        self.open_session_by(p, None)
    }

    /// `open_session`, saying who started it when that is known (issue 156), in the frame that opens it.
    pub(crate) fn open_session_by(
        &self,
        p: SessionOpenParams,
        started: Option<theseus_protocol::work::card::Started>,
    ) -> Result<SessionRecord> {
        let operator = Authority {
            principal: OPERATOR.to_string(),
            ..Default::default()
        };
        self.open_session_with(p, (operator, None), &|rec| {
            let said = started
                .as_ref()
                .map(|s| crate::started::record(&rec.session_id, s));
            Ok(said.transpose()?.into_iter().collect())
        })
    }

    /// `open_session` under `authority`, with a spend limit other than the
    /// default: an MCP client's (step 41b, `rpc::mcp`).
    pub(crate) fn open_session_as(
        &self,
        p: SessionOpenParams,
        authority: Authority,
        limit_micros: Option<theseus_kernel::Micros>,
    ) -> Result<SessionRecord> {
        self.open_session_with(p, (authority, limit_micros), &|_| Ok(Vec::new()))
    }

    /// `open_session_as`, with the records `with` makes for the new session
    /// in the same frame: what must exist with it or not at all (a thread's
    /// place binding, issue 44).
    pub(crate) fn open_session_with(
        &self,
        p: SessionOpenParams,
        (authority, limit_micros): (Authority, Option<theseus_kernel::Micros>),
        with: &dyn Fn(&SessionRecord) -> Result<Vec<theseus_store::NewRecord>>,
    ) -> Result<SessionRecord> {
        let persona = self.chosen_persona(p.persona.as_deref())?;
        let mut rec = SessionRecord::new(p.kind.unwrap_or(SessionKind::Conversation), p.label);
        // Its directory rides in the frame that creates it (theseus-aab7).
        rec.dir =
            crate::toolrun::session_dir::checked(p.dir.as_deref()).map_err(anyhow::Error::msg)?;
        // The execution, its row, the session's record, and `session.opened`
        // in one frame (theseus-q5af): a watcher that hears the execution's
        // first view and asks for its session finds the record, its label
        // included.
        let exec = self.kernel.frame(&[], |k| {
            let exec =
                k.open_execution(&rec.session_id, rec.kind, authority, limit_micros, None)?;
            rec.execution_id = Some(exec.id.clone());
            let mut data = json!({"execution_id": rec.execution_id});
            if let Some(from) = &p.opened_from {
                data["opened_from"] = json!(from);
            }
            let opened =
                LedgerRow::new(LedgerKind::SessionOpened, Some(&rec.session_id), None, data);
            let opened =
                theseus_store::NewRecord::json(theseus_store::kinds::LEDGER, None, &opened)?;
            let mut frame = vec![
                theseus_store::NewRecord::json(
                    theseus_store::kinds::SESSION,
                    Some(&rec.session_id),
                    &rec,
                )?,
                opened,
            ];
            frame.extend(with(&rec)?);
            #[cfg(test)]
            if self.store.plain_fault_hit(&frame) {
                anyhow::bail!("an injected fault: this frame was not written");
            }
            k.stage(&frame)?;
            Ok(exec)
        })?;
        if self.narrator.on() {
            self.narrator.first_sight(&rec.session_id);
            narrate!(
                self.narrator,
                Session,
                Some(&rec.session_id),
                None,
                "Session {} opened ({}); its execution {} has {}.",
                crate::narrative::short(&rec.session_id),
                rec.kind.as_str(),
                crate::narrative::short(&exec.id),
                crate::narrative::spend_limit(exec.budget.limit_micros)
            );
        }
        if let Some(name) = &persona {
            self.set_session_persona(&rec.session_id, name)?;
        }
        Ok(rec)
    }

    /// Every live session record, the most recently active first: imported
    /// sessions are the import's to list, and are never read here
    /// (theseus-0lrr.6, theseus-7087).
    pub(super) fn sessions_by_activity(&self) -> Result<Vec<SessionRecord>> {
        let mut recs: Vec<SessionRecord> = self.store.live_sessions()?;
        recs.sort_by(|a, b| {
            b.last_active_ms
                .max(b.created_at_unix_ms)
                .cmp(&a.last_active_ms.max(a.created_at_unix_ms))
        });
        Ok(recs)
    }

    /// `session.list`: every session, or only those `ids` names
    /// (theseus-in3), read by id: a client that meets a new session in
    /// `execution.changed` asks for its title.
    pub(super) fn session_list_of(
        &self,
        p: theseus_protocol::SessionListParams,
    ) -> Result<theseus_protocol::SessionListResult, RpcFailure> {
        let want = p.state;
        let whole = p.ids.is_none() && p.dir.is_none() && p.n.is_none();
        let rule = self.cfg.sessions.rule();
        let only = p.shelves.clone();
        let mut r = match (&only, p.n, &p.ids, &p.dir) {
            (Some(only), Some(n), None, None) => {
                self.session_page_of(only, n.min(1000), p.before)?
            }
            _ => self.session_list_unfiltered(p)?,
        };
        if let Some(only) = &only {
            r.sessions
                .retain(|s| s.shelf.is_some_and(|x| only.contains(&x)));
        }
        if let Some(want) = want {
            r.sessions.retain(|s| s.state == Some(want));
        }
        r.live_window_ms = Some(rule.live_window_ms);
        if whole {
            let talks = r
                .sessions
                .iter()
                .filter(|s| s.kind == SessionKind::Conversation);
            r.shelves = crate::shelves::count(talks.map(|s| s.shelf));
        }
        r.empty_grace_ms = Some(rule.empty_grace_ms);
        Ok(r)
    }

    /// The sessions that need the owner, the longest waiting first: the board's, which holds each of them, or before it is
    /// seeded every session's own answer.
    pub(super) fn sessions_that_need_him(
        &self,
    ) -> Result<Vec<theseus_protocol::SessionInfo>, RpcFailure> {
        let needs = |s: &theseus_protocol::SessionInfo| s.shelf == Some(Shelf::NeedsYou);
        let mut all = match self.push.seeded() {
            true => {
                let (_, views, _) = self.push.snapshot(0);
                let ids = (views.into_iter())
                    .filter(|v| v.attention.level == theseus_protocol::Level::NeedsYou)
                    .map(|v| v.session_id);
                let p = theseus_protocol::SessionListParams {
                    ids: Some(ids.collect()),
                    ..Default::default()
                };
                self.session_list_unfiltered(p)?.sessions
            }
            false => self.session_list()?,
        };
        all.retain(needs);
        all.sort_by_key(|s| s.attention.as_ref().map_or(0, |a| a.since_ms));
        Ok(all)
    }

    /// The newest `n` sessions listed on one of `only`, read a page at a time until they are found. A page stops after
    /// `READ_MOST` sessions, so a store with none of them is not read whole; its cursor goes on from there.
    fn session_page_of(
        &self,
        only: &[Shelf],
        n: usize,
        before: Option<u64>,
    ) -> Result<theseus_protocol::SessionListResult, RpcFailure> {
        const READ_MOST: usize = 2_000;
        let (mut found, mut at, mut read) = (Vec::new(), before, 0);
        // What needs the owner stands first on the first page, however old it is, and beside the page's own.
        let first = before.is_none() && only.contains(&Shelf::NeedsYou);
        let needs = match first {
            true => self.sessions_that_need_him()?,
            false => Vec::new(),
        };
        loop {
            // Never more than are still wanted, so that none past the cursor is left out.
            let mut page = self.session_page((n - found.len()).max(1), at)?;
            read += page.sessions.len();
            let last = page.sessions.is_empty();
            let on = |s: &theseus_protocol::SessionInfo| {
                s.shelf.is_some_and(|x| only.contains(&x))
                    && !needs.iter().any(|n| n.session_id == s.session_id)
            };
            found.extend(page.sessions.drain(..).filter(on));
            at = page.older;
            if at.is_none() || last || found.len() >= n || read >= READ_MOST {
                return Ok(theseus_protocol::SessionListResult {
                    sessions: needs.into_iter().chain(found).collect(),
                    older: at,
                    live_window_ms: None,
                    empty_grace_ms: None,
                    shelves: Default::default(),
                });
            }
        }
    }

    fn session_list_unfiltered(
        &self,
        p: theseus_protocol::SessionListParams,
    ) -> Result<theseus_protocol::SessionListResult, RpcFailure> {
        let Some(ids) = p.ids else {
            if p.dir.is_some() || p.with_text {
                let dir = p.dir.clone();
                return self.session_list_in(p, dir.as_deref());
            }
            if let Some(n) = p.n {
                return self.session_page(n.min(1000), p.before);
            }
            return Ok(theseus_protocol::SessionListResult {
                sessions: self.session_list()?,
                older: None,
                live_window_ms: None,
                empty_grace_ms: None,
                shelves: Default::default(),
            });
        };
        let mut recs = Vec::new();
        for id in &ids {
            if let Some(r) = self.store.get_session::<SessionRecord>(id)? {
                recs.push(r);
            }
        }
        let pending = self.pending_by_execution(
            &self
                .kernel
                .pending_confirms()?
                .into_iter()
                .filter(|a| ids.contains(&a.session_id))
                .collect::<Vec<_>>(),
            None,
        );
        Ok(theseus_protocol::SessionListResult {
            sessions: recs
                .iter()
                .map(|r| self.session_info(r, &pending))
                .collect(),
            older: None,
            live_window_ms: None,
            empty_grace_ms: None,
            shelves: Default::default(),
        })
    }

    /// A page of sessions for `look.theseus`'s `sessions` part: `session.list { n, before }` as the CLI asks it, and
    /// whether the index served it. A cursor is the index's (a position in the log): while the index's shape is built
    /// after a start the page cannot honour one, so it says so rather than answer with the newest sessions again.
    pub(crate) fn sessions_look(
        &self,
        n: usize,
        before: Option<u64>,
    ) -> Result<(theseus_protocol::SessionListResult, bool), RpcFailure> {
        let indexed = self.sessions_paged(1, None)?.is_some();
        if before.is_some() && !indexed {
            return Err(RpcFailure::invalid(anyhow::anyhow!(
                "conversations older than a cursor cannot be listed while the index is being built after a start: ask again in a minute"
            )));
        }
        Ok((self.session_page(n, before)?, indexed))
    }

    /// `session.list { n, before }` (theseus-96w2): the newest `n` sessions
    /// by when each was opened, through the index's births, each with its
    /// execution and questions as `session.list` gives them. While the
    /// index's shape is built after serving, every session is read, the
    /// newest `n` by when each was opened kept, and no cursor is given.
    fn session_page(
        &self,
        n: usize,
        before: Option<u64>,
    ) -> Result<theseus_protocol::SessionListResult, RpcFailure> {
        let (recs, older) = match self.sessions_paged(n, before)? {
            Some(page) => page,
            None => {
                let mut all: Vec<SessionRecord> = self.store.live_sessions()?;
                all.sort_by_key(|r| std::cmp::Reverse(r.created_at_unix_ms));
                all.truncate(n);
                (all, None)
            }
        };
        let ids: Vec<&str> = recs.iter().map(|r| r.session_id.as_str()).collect();
        let pending = self.pending_by_execution(
            &self
                .kernel
                .pending_confirms()?
                .into_iter()
                .filter(|a| ids.contains(&a.session_id.as_str()))
                .collect::<Vec<_>>(),
            None,
        );
        Ok(theseus_protocol::SessionListResult {
            sessions: recs
                .iter()
                .map(|r| self.session_info(r, &pending))
                .collect(),
            older,
            live_window_ms: None,
            empty_grace_ms: None,
            shelves: Default::default(),
        })
    }

    /// `executions.watch` (theseus-in3): seed the board if nothing has yet,
    /// subscribe this connection, then read the board, so no change falls
    /// between the snapshot and the events.
    pub(super) async fn executions_watch(
        self: &std::sync::Arc<Self>,
        p: theseus_protocol::ExecutionsWatchParams,
        conn: Conn<'_>,
    ) -> Result<theseus_protocol::ExecutionsWatchResult, RpcFailure> {
        self.push.ensure(self).await?;
        self.bus.watch_all(conn.client, conn.tx.clone());
        let (position, executions, held) = self.push.snapshot(p.limit.unwrap_or(200) as usize);
        let total = held.max(self.kernel.count_executions().unwrap_or(0));
        Ok(theseus_protocol::ExecutionsWatchResult {
            position,
            executions,
            confirms: self.confirm_list()?,
            total,
        })
    }

    /// The two reads of the board: `executions.watch` and `status.short`.
    pub(super) async fn executions_reads(
        self: &std::sync::Arc<Self>,
        name: &str,
        params: serde_json::Value,
        conn: Conn<'_>,
    ) -> Result<serde_json::Value, RpcFailure> {
        if name == theseus_protocol::method::STATUS_SHORT {
            return super::server::reply(self.status_short().await?);
        }
        // Its limit is optional: no params takes the default.
        let params = super::server::or_empty(params);
        super::server::reply(
            self.executions_watch(super::server::parse(params)?, conn)
                .await?,
        )
    }

    /// `status.short` (theseus-8kn12): the short line's facts from the board's
    /// own fields. No subscription, no views, no questions: what a prompt draw
    /// needs and nothing that grows with the sessions.
    pub(super) async fn status_short(
        self: &std::sync::Arc<Self>,
    ) -> Result<theseus_protocol::StatusShortResult, RpcFailure> {
        self.push.ensure(self).await?;
        let mut r = self.push.status_short();
        r.landings = (self.landings_under_way().into_iter())
            .map(|l| l.title)
            .collect();
        Ok(r)
    }

    /// `session.wait` (theseus-in3, design `stage2` §2.6): until the
    /// session's execution is what `until` names. The board's feed wakes it,
    /// so it costs nothing while parked, and it subscribes before it reads,
    /// so no change falls between. A wait already satisfied answers at once
    /// (`already`). It ends with its connection, and a connection holds at
    /// most `push::MAX_WAITS`.
    pub(super) async fn session_wait(
        self: &std::sync::Arc<Self>,
        p: theseus_protocol::SessionWaitParams,
        conn: Conn<'_>,
    ) -> Result<theseus_protocol::SessionWaitResult, RpcFailure> {
        use theseus_protocol::WaitUntil;
        let rec = self.session(&p.session_id)?;
        if p.until == WaitUntil::Terminal && rec.kind == SessionKind::Conversation {
            return Err(RpcFailure::new(
                error_code::INVALID_PARAMS,
                "a conversation never ends; wait for settled",
            ));
        }
        let timeout = std::time::Duration::from_millis(
            p.timeout_ms.unwrap_or(WAIT_DEFAULT_MS).min(WAIT_MAX_MS),
        );
        let Some(_slot) = self.push.wait_slot(conn.client) else {
            return Err(RpcFailure::new(
                error_code::LIMIT,
                format!(
                    "this connection holds {} waits already: end one, or wait on another \
                     connection",
                    crate::push::MAX_WAITS
                ),
            ));
        };
        self.push.ensure(self).await?;
        let mut feed = self.push.feed();
        let mut closed = conn.closed.clone();
        let deadline = tokio::time::Instant::now() + timeout;
        let mut first = true;
        loop {
            feed.borrow_and_update();
            let view = self.push.view_or_load(self, &p.session_id);
            if let Some(v) = view.as_ref().filter(|v| {
                p.until.reached_by(v) && p.after_position.is_none_or(|a| v.position > a)
            }) {
                return Ok(self.waited(p.until.as_str(), first, Some(v.clone()), &p.session_id));
            }
            first = false;
            tokio::select! {
                changed = feed.changed() => {
                    if changed.is_err() {
                        return Ok(self.waited("timeout", false, view, &p.session_id));
                    }
                }
                _ = tokio::time::sleep_until(deadline) => {
                    return Ok(self.waited("timeout", false, view, &p.session_id));
                }
                _ = closed.changed() => {
                    return Err(RpcFailure::new(error_code::INTERNAL, "the connection closed"));
                }
            }
        }
    }

    /// `session.wait`'s answer: what was reached, and the session's view and
    /// questions as the wait ended.
    fn waited(
        &self,
        reached: &str,
        already: bool,
        execution: Option<theseus_protocol::ExecutionView>,
        session_id: &str,
    ) -> theseus_protocol::SessionWaitResult {
        theseus_protocol::SessionWaitResult {
            reached: reached.to_string(),
            already,
            execution,
            confirms: self.pending_confirms(session_id).unwrap_or_default(),
        }
    }

    /// `executions.unwatch`: the connection's all-session watch ends.
    pub(super) fn executions_unwatch(&self, conn: Conn<'_>) -> Value {
        json!({"watching": false, "was": self.bus.unwatch_all(conn.client)})
    }

    /// Every session, the most recently active first.
    pub fn session_list(&self) -> Result<Vec<theseus_protocol::SessionInfo>> {
        let pending =
            self.pending_by_execution(&self.kernel.pending_confirms().unwrap_or_default(), None);
        Ok(self
            .sessions_by_activity()?
            .iter()
            .map(|r| self.session_info(r, &pending))
            .collect())
    }

    /// A session as `session.list` shows it, with its execution's state and
    /// attention (theseus-in3), and its state (theseus-emqx). `pending` is
    /// `pending_by_execution`'s.
    pub(super) fn session_info(
        &self,
        r: &SessionRecord,
        pending: &std::collections::BTreeMap<String, Vec<theseus_protocol::PendingConfirm>>,
    ) -> theseus_protocol::SessionInfo {
        let mut i = r.info();
        let e = r
            .execution_id
            .as_deref()
            .and_then(|id| self.kernel.execution(id).ok().flatten());
        i.execution_state = e.as_ref().map(|e| e.state.as_str().to_string());
        i.started_on = self.started_on(r);
        i.place = self.outbox.own_place(&r.session_id);
        i.started = (e.as_ref()).and_then(|e| crate::started::of(self, e));
        let asks = r
            .execution_id
            .as_deref()
            .and_then(|exec| pending.get(exec))
            .cloned()
            .unwrap_or_default();
        i.pending_confirms = asks.len() as u32;
        // A task (DD7): its parent, for the tree, and its carved limit.
        if let Some(t) = &r.task {
            i.parent_session_id = Some(t.parent_session.clone());
            i.limit_usd = e
                .as_ref()
                .map(|e| theseus_kernel::micros_to_usd(e.budget.limit_micros));
        }
        let view = (e.as_ref()).map(|e| {
            crate::push::view_asking(
                &self.store,
                e,
                asks,
                i.parent_session_id.clone(),
                (0, e.updated_at_ms),
            )
        });
        i.attention = view.as_ref().map(|v| v.attention.clone());
        // Busy: it runs or is queued, or it waits on the owner, so it reads
        // live whatever its age (theseus-emqx).
        let busy = matches!(i.execution_state.as_deref(), Some("running" | "queued"))
            || i.pending_confirms > 0
            || i.attention
                .as_ref()
                .is_some_and(|a| a.level == theseus_protocol::Level::NeedsYou);
        let now = theseus_protocol::now_unix_ms();
        let (state, retired) = r.state_at(self.cfg.sessions.rule(), now, busy);
        (i.state, i.retired) = (Some(state), retired);
        i.shelf = e.as_ref().zip(view.as_ref()).and_then(|(e, view)| {
            let beside = crate::shelves::Beside {
                agents: i.started.as_ref().is_some_and(|s| s.others),
                paused: e.kind == SessionKind::Task && self.runner.task_paused(&e.session_id),
                waits_ahead: e.wakes.iter().any(|w| w.paused_at_ms.is_none()),
                retired: state == theseus_protocol::SessionState::Retired,
                panel_lives: (e.kind == SessionKind::Task)
                    .then(|| crate::task_panel::part_of(&self.store, &e.session_id))
                    .flatten()
                    .is_some_and(|p| p.ended.is_none()),
                last_ms: r.last_active_ms.max(r.created_at_unix_ms),
            };
            {
                let window = crate::shelves::Window::of(&self.cfg.sessions, now);
                crate::shelves::of_execution(view, beside, window)
            }
        });
        i
    }

    /// Tasks (DD7), the newest first: every one, or only those `session`
    /// started, or only those that report to `target`.
    pub fn tasks(
        &self,
        session: Option<&str>,
        target: Option<&str>,
    ) -> Result<Vec<theseus_protocol::TaskInfo>> {
        Ok(self.tasks_upto(session, target, usize::MAX)?.0)
    }

    /// [`Core::tasks`] with a limit: the newest `limit` tasks that are not
    /// ended, filled up with the newest that are when fewer are open, each read
    /// whole, and how many older ones were left unread. A daemon with thousands
    /// of tasks reads `limit` records, not all of them (`look.work`).
    pub fn tasks_upto(
        &self,
        session: Option<&str>,
        target: Option<&str>,
        limit: usize,
    ) -> Result<(Vec<theseus_protocol::TaskInfo>, usize)> {
        let parent = match session {
            Some(s) => match self.store.get_session::<SessionRecord>(s)? {
                Some(SessionRecord {
                    execution_id: Some(e),
                    ..
                }) => Some(e),
                _ => return Ok((vec![], 0)),
            },
            None => None,
        };
        let pending = self.pending_by_execution(&self.kernel.pending_confirms()?, None);
        let mut all = self.kernel.tasks(parent.as_deref())?;
        all.reverse();
        let total = all.len();
        let chosen: Vec<&theseus_kernel::Execution> = match total > limit {
            false => all.iter().collect(),
            true => {
                let open = all.iter().filter(|e| !e.state.is_terminal());
                let ended = all.iter().filter(|e| e.state.is_terminal());
                let mut keep: Vec<&theseus_kernel::Execution> = open.take(limit).collect();
                keep.extend(ended.take(limit - keep.len()));
                keep.sort_by_key(|e| all.iter().position(|x| x.id == e.id));
                keep
            }
        };
        let mut out = Vec::new();
        for e in &chosen {
            let rec: Option<SessionRecord> = self.store.get_session(&e.session_id)?;
            let asks = pending.get(&e.id).cloned().unwrap_or_default();
            let mut info = crate::task::info(e, rec.as_ref(), asks.len() as u32);
            info.depth = self.kernel.task_depth(&e.id)? as u32;
            if target.is_some_and(|t| info.target.as_deref() != Some(t)) {
                continue;
            }
            info.arrangement = crate::task::arrangement_of(&self.store, rec.as_ref());
            info.panel = crate::task_panel::part_of(&self.store, &e.session_id);
            info.started = crate::started::of(self, e);
            let parent = Some(info.parent_session_id.clone()).filter(|p| !p.is_empty());
            let view = crate::push::view_asking(&self.store, e, asks, parent, (0, e.updated_at_ms));
            info.shelf = crate::shelves::of_execution(
                &view,
                crate::shelves::Beside {
                    agents: info.started.as_ref().is_some_and(|s| s.others),
                    paused: view.asks.is_none() && self.runner.task_paused(&e.session_id),
                    panel_lives: info.panel.as_ref().is_some_and(|p| p.ended.is_none()),
                    ..Default::default()
                },
                crate::shelves::Window::of(&self.cfg.sessions, self.kernel.now_ms()),
            );
            info.card = theseus_store::blocking(|| self.task_card(e));
            info.cleared_at_ms = self.cleared_at(&e.id)?;
            info.attention = Some(view.attention);
            out.push(info);
        }
        Ok((out, total - chosen.len()))
    }

    pub fn task_list(
        &self,
        p: theseus_protocol::TaskListParams,
    ) -> Result<theseus_protocol::TaskListResult, RpcFailure> {
        self.task_list_masked(p, &|s| s.to_string())
    }

    /// [`Core::task_list`] whose `query` is matched on text `mask` has masked (the model's read of the
    /// board: a registered secret in a task's brief must not be found one character at a time by asking
    /// whether a search still matches).
    pub(crate) fn task_list_masked(
        &self,
        p: theseus_protocol::TaskListParams,
        mask: &dyn Fn(&str) -> String,
    ) -> Result<theseus_protocol::TaskListResult, RpcFailure> {
        let mut tasks = self.tasks(p.session_id.as_deref(), p.target.as_deref())?;
        let records = self.task_records(p.session_id.as_deref())?;
        // One that has ended says what its record keeps (366), which has what no turn of it booked too.
        let kept = |r: &crate::task_graph::TaskRecord| Some((r.session.clone()?, r.cost_usd?.0));
        let kept: std::collections::HashMap<String, f64> =
            records.iter().filter_map(kept).collect();
        for t in &mut tasks {
            t.cost_usd = kept.get(&t.task_id).copied().unwrap_or(t.cost_usd);
        }
        if p.narrows() {
            return self.task_history(&p, tasks, records, mask);
        }
        let (shelves, mut stages) = self.record_shelves(&records, &tasks);
        let beside = self.beside(&records, &|id| shelves.contains_key(id))?;
        // What waits for him is said where it is asked for, and of the whole: one session's list, or one place's, is no such
        // list.
        let whole = p.needs && p.session_id.is_none() && p.target.is_none();
        let told = |rows: Vec<crate::needs_rows::NeedsRow>| -> std::collections::BTreeMap<_, _> {
            rows.into_iter().map(|r| (r.id, r.reason)).collect()
        };
        let needs = (whole.then(|| self.needs_rows(&records, &tasks, &shelves, &stages)))
            .transpose()?
            .map(told);
        let listed = whole.then(|| self.not_landed(&tasks, &records));
        let not_landed = listed.flatten().unwrap_or_default();
        if whole && p.bare {
            return Ok(theseus_protocol::TaskListResult {
                needs,
                not_landed,
                ..Default::default()
            });
        }
        let at_work = match whole {
            true => self.at_work(&tasks, &records, &mut stages),
            false => Vec::new(),
        };
        Ok(theseus_protocol::TaskListResult {
            needs,
            at_work,
            not_landed,
            more: beside.more,
            next: beside.next,
            late: beside.late,
            stages,
            start_usd: self.start_usd(),
            tasks,
            records,
            details: Vec::new(),
            shelves,
        })
    }

    /// How each task with no run of its own stands, by id (issue 167).
    pub(crate) fn record_stages(
        &self,
        records: &[crate::task_graph::TaskRecord],
    ) -> std::collections::BTreeMap<String, theseus_protocol::stage::TaskStage> {
        use theseus_protocol::tasks::TaskKind;
        let tree = crate::project::stage::Tree::of(records);
        let by = crate::shelves::by_id(records);
        let own = |t: &crate::task_graph::TaskRecord| {
            t.kind == TaskKind::Item
                && t.session.is_none()
                && crate::task_graph::steps::run_of(t, &by).is_none()
        };
        self.with_reads(|r| {
            (records.iter().filter(|t| own(t)))
                .map(|t| (t.id.clone(), r.view(&tree, t)))
                .collect()
        })
    }

    /// The budget "Have Theseus do it" gives where he says nothing else, in dollars: what the surfaces show and send. A list
    /// makes no Home where there is none, so this is told from the setting.
    fn start_usd(&self) -> Option<f64> {
        let most = crate::project::drive::budget(&self.kernel);
        Some(theseus_kernel::micros_to_usd(most)).filter(|b| *b > 0.0)
    }

    /// Where each planned record is listed, by id (issue 166), and how it stands, for the same (`stages`); `tasks` says where the runs are.
    pub(crate) fn record_shelves(
        &self,
        records: &[crate::task_graph::TaskRecord],
        tasks: &[theseus_protocol::TaskInfo],
    ) -> (
        std::collections::BTreeMap<String, theseus_protocol::work::shelf::Shelf>,
        std::collections::BTreeMap<String, theseus_protocol::stage::TaskStage>,
    ) {
        let mut stages = self.record_stages(records);
        use std::collections::HashMap;
        let runs: HashMap<&str, _> = tasks
            .iter()
            .map(|t| (t.task_id.as_str(), t.shelf))
            .collect();
        let asked = std::cell::RefCell::new(HashMap::<String, bool>::new());
        // Whether the session that made a record is with Agents: asked once for each.
        let agents = |session: &str| {
            *(asked.borrow_mut().entry(session.to_string()))
                .or_insert_with(|| crate::started::with_agents(self.into(), session))
        };
        let all = crate::shelves::Records {
            all: &crate::shelves::by_id(records),
            agents: &agents,
            stages: &stages,
            run: &|session| runs.get(session).copied().flatten(),
        };
        let shelves = all.every();
        // An agent's own is asked about by nobody.
        let his = |id: &String| {
            shelves
                .get(id)
                .is_some_and(|s| *s != theseus_protocol::work::shelf::Shelf::Agents)
        };
        stages.retain(|id, _| his(id));
        (shelves, stages)
    }

    /// The task records (39a), each as it reads now: every one, or the ones
    /// a session's turns see.
    pub fn task_records(
        &self,
        session: Option<&str>,
    ) -> Result<Vec<crate::task_graph::TaskRecord>> {
        let all = crate::task_graph::all_shown(&self.store, &self.kernel)?;
        Ok(match session {
            Some(s) => crate::task_graph::scope(&all, s)
                .into_iter()
                .cloned()
                .collect(),
            None => all,
        })
    }

    /// Stop a task and its jobs, as `execution.cancel` does; the place hears
    /// it once (DD7). A task that has ended already is left as it is.
    pub(super) async fn task_cancel(
        &self,
        p: theseus_protocol::TaskCancelParams,
        conn: Conn<'_>,
    ) -> Result<theseus_protocol::TaskCancelResult, RpcFailure> {
        self.task_cancel_by(&p.task, &conn.actor(p.author.as_deref()))
            .await
            .map_err(|e| match e.downcast::<crate::task::NoSuchTask>() {
                Ok(n) => RpcFailure::new(error_code::NOT_FOUND, n.0),
                Err(e) => RpcFailure::invalid(e),
            })
    }

    /// Pending wakes (DD8), soonest first: every one, or only `session`'s, or
    /// only those whose turns post to `target`.
    pub fn wakes(
        &self,
        session: Option<&str>,
        target: Option<&str>,
    ) -> Result<Vec<theseus_protocol::WakeInfo>> {
        let mut out = Vec::new();
        for (e, w) in self.kernel.pending_wakes()? {
            if session.is_some_and(|s| s != e.session_id) {
                continue;
            }
            let rec: Option<SessionRecord> = self.store.get_session(&e.session_id)?;
            let info = crate::wake::info(&e, &w, rec.and_then(|r| r.title));
            if target.is_some_and(|t| info.target.as_deref() != Some(t)) {
                continue;
            }
            out.push(info);
        }
        Ok(out)
    }

    pub(super) fn wake_list(
        &self,
        p: theseus_protocol::WakeListParams,
    ) -> Result<theseus_protocol::WakeListResult, RpcFailure> {
        Ok(theseus_protocol::WakeListResult {
            wakes: self.wakes(p.session_id.as_deref(), p.target.as_deref())?,
        })
    }

    /// Cancel a pending wake, so nothing fires (DD8).
    pub(super) fn wake_cancel(
        &self,
        p: theseus_protocol::WakeCancelParams,
        conn: Conn<'_>,
    ) -> Result<theseus_protocol::WakeCancelResult, RpcFailure> {
        self.wake_cancel_by(&p.wake, &conn.actor(p.author.as_deref()))
            .map_err(|e| match e.downcast::<crate::wake::NoSuchWake>() {
                Ok(n) => RpcFailure::new(error_code::NOT_FOUND, n.0),
                Err(e) => RpcFailure::invalid(e),
            })
    }

    /// Cancel the pending wake `name` names (its id, or the end of it), for
    /// `by`. A name that also names a task is refused, so a cancel never
    /// stops the wrong thing.
    pub fn wake_cancel_by(
        &self,
        name: &str,
        by: &str,
    ) -> Result<theseus_protocol::WakeCancelResult> {
        let pending = self.kernel.pending_wakes()?;
        let (e, w) = crate::wake::resolve(&pending, name).map_err(crate::wake::NoSuchWake)?;
        let tasks = self.kernel.tasks(None)?;
        if let Ok(t) = crate::task::resolve(&tasks, name) {
            anyhow::bail!(
                "`{name}` names a wake ({}) and a task ({}): give more of its id",
                crate::task::short(&w.id),
                crate::task::short(&t.session_id)
            );
        }
        let rec: Option<SessionRecord> = self.store.get_session(&e.session_id)?;
        let info = crate::wake::info(e, w, rec.and_then(|r| r.title));
        if self.kernel.cancel_wake(&e.id, &w.id, by)?.is_none() {
            return Err(crate::wake::NoSuchWake(format!(
                "wake {} is no longer pending: it ran, or was cancelled, just now",
                info.short
            ))
            .into());
        }
        self.reminder_moved(&w.id, None, by);
        crate::narrative::narrate!(
            self.narrator,
            Session,
            Some(&e.session_id),
            None,
            "Wake {} cancelled by {by}: \"{}\" will not run.",
            info.short,
            crate::session::title_from(&w.note, &crate::scrub::Cuts::live())
        );
        Ok(theseus_protocol::WakeCancelResult { wake: info })
    }

    /// Cancel the task `name` names (its id, or the end of it), for `by`.
    pub async fn task_cancel_by(
        &self,
        name: &str,
        by: &str,
    ) -> Result<theseus_protocol::TaskCancelResult> {
        let tasks = self.kernel.tasks(None)?;
        let id = crate::task::resolve(&tasks, name)
            .map_err(crate::task::NoSuchTask)?
            .id
            .clone();
        let (e, cancelled, verdicts) = self.cancel_execution_judged(&id, by).await?;
        let rec: Option<SessionRecord> = self.store.get_session(&e.session_id)?;
        Ok(theseus_protocol::TaskCancelResult {
            task: theseus_protocol::TaskInfo {
                arrangement: crate::task::arrangement_of(&self.store, rec.as_ref()),
                depth: self.kernel.task_depth(&e.id)? as u32,
                ..crate::task::info(&e, rec.as_ref(), 0)
            },
            cancelled_actions: cancelled,
            verdicts,
        })
    }

    /// Run one turn for a client, streaming its events to that connection.
    /// What the owner named is their choice, never routed (25e); the pane's
    /// carried profile is not. A message runs in the place it was written:
    /// a thread it names (`p.thread`, an address in its words) is ignored,
    /// since threads are gone (2026-11-22).
    #[expect(clippy::too_many_lines, reason = "shape budget: split it")]
    pub(super) async fn turn_submit(
        &self,
        p: TurnSubmitParams,
        conn: Conn<'_>,
    ) -> Result<theseus_protocol::TurnSubmitResult, RpcFailure> {
        crate::turn::clock_step::validate_deadline(conn.arrived, p.deadline_secs)
            .map_err(RpcFailure::invalid)?;
        if p.prompt.is_some() && !(p.input.trim().is_empty() && p.attachments.is_empty()) {
            return Err(RpcFailure::new(
                error_code::INVALID_PARAMS,
                "a prompt is the turn's whole input: send no input or attachments with it",
            ));
        }
        if p.prompt.is_none() && p.input.trim().is_empty() && p.attachments.is_empty() {
            return Err(RpcFailure::new(
                error_code::INVALID_PARAMS,
                "input is empty",
            ));
        }
        // An imported session takes no turn (theseus-0lrr.6).
        if let Some(why) = p.session_id.as_deref().and_then(crate::import::refusal) {
            return Err(RpcFailure::new(error_code::REFUSED, why));
        }
        // An MCP server's prompt (36c): asked first, so a refusal (a shared
        // place, a missing argument, a server that is down) leaves no
        // session and no node behind.
        let prompt = match &p.prompt {
            Some(r) => Some(self.resolve_prompt(r, p.session_id.as_deref()).await?),
            None => None,
        };
        // A turn from a holding session's job holds what that one holds, in
        // the session it opens or the one it names (theseus-b5cl).
        let dir = super::session_dir::check(p.dir.as_deref())?;
        let mut session = match &p.session_id {
            Some(id) => self.session(id)?,
            None => self.open_session_by(
                SessionOpenParams {
                    opened_from: p.opened_from.clone(),
                    dir: dir.clone(),
                    ..SessionOpenParams::default()
                },
                // The first ask of a connection walks `/proc`, so no runtime worker waits on it.
                crate::started::by(
                    &theseus_store::blocking(|| conn.answerer(None, None)),
                    p.opened_from.is_some(),
                ),
            )?,
        };
        let place_home = session.session_id.clone();
        // Where it arrived (issue 44).
        let arrived = crate::exchange::place_of(
            self.outbox
                .try_target(&place_home)
                .ok()
                .flatten()
                .as_deref(),
            session.dir.as_deref(),
        );
        // A directory it names moves the session there: the turn's session
        // write keeps it (theseus-aab7). Outside the roots, the CLI says so.
        let outside = crate::rpc::session_dir::moved(&self.tools, &mut session, dir);
        // The turn's time, when the client gave one (theseus-yct32).
        crate::turn::clock_step::set_deadline(&session.session_id, conn.arrived, p.deadline_secs)
            .map_err(RpcFailure::invalid)?;
        self.note_own_words(&p, conn, &session.session_id);
        let arrival = self.arrival_of(&p, conn, (&place_home, arrived), &session.session_id);
        // A one-run daemon's client follows the session's later turns, so
        // its connection hears them from the start (theseus-mqxk).
        if self.outbox.one_shot.follow_ms().is_some() {
            self.bus
                .watch(&session.session_id, conn.client, conn.tx.clone());
        }
        // A place's profile, unless the turn names one (step 38a).
        let placed = self.place_own_profile(&session.session_id);
        let live = placed.clone().unwrap_or_else(|| self.live_profile().0);
        // `profile use` is the operator's word for a model: a turn is pinned to
        // it when its profile came from it, which is a fact of where the profile came from and no
        // comparison of names. A place's own profile and a session's hold do not come from it. A
        // pane's carried profile and a routed session's base (`only_routed` below) are no choice
        // of the operator's either (`routing::chosen`), so `profile use` outranks them
        // (theseus-h66v4.6 fix pass, F6; theseus-dq3m1).
        let used_live = placed.is_none() && self.live_profile().1 == "runtime";
        // The pane carries the profile the last turn ran on: when that is
        // only where routing moved the session, it stands for the base the
        // move was made from (`Routed.from`, theseus-0j2.17), never a new
        // one, so a `-P` pane's profile runs once routing no longer acts; a
        // record without it names nothing (theseus-9yyr).
        let routed = session.routed.as_ref();
        let moved = routed.and_then(|r| r.profile.as_deref());
        let only_routed =
            p.carried && p.provider.is_none() && p.model.is_none() && p.profile.as_deref() == moved;
        let named = match only_routed {
            // The operator's `profile use` outranks what the pane carried and the base a routed
            // session was moved from.
            _ if used_live && p.carried => None,
            // A base no longer configured names nothing.
            true => routed
                .and_then(|r| r.from.as_deref())
                .filter(|f| self.cfg.all_profiles().contains_key(*f)),
            false => p.profile.as_deref(),
        };
        // The owner's held choice (`session.profile`) beats the last turn's.
        let mut held = None;
        let named = self
            .runner
            .sticky_named(&session.session_id, &p, named, &mut held);
        let mut target = self
            .runner
            .resolve_target(&live, named, p.provider.as_deref(), p.model.as_deref())
            .map_err(RpcFailure::invalid)?;
        // The turn's own choice, then the session's hold, then `profile use`'s pin: each is the
        // owner's word for the model, so routing moves none of them (a hold is a pin since the
        // owner's decision of 2026-12-02), and a hold outranks `profile use`.
        target.chosen = crate::routing::chosen(&p)
            .or_else(|| held.as_deref().map(crate::turn::Target::held_words))
            .or_else(|| self.live_pin(used_live && held.is_none()));
        let (t_profile, t_provider, t_model) = (
            target.profile.clone(),
            target.provider.clone(),
            target.model.clone(),
        );
        let told = p.via.as_deref() == Some(theseus_protocol::OTHERS_TOLD);
        let sink = EventSink::new(
            self.bus.clone(),
            &session.session_id,
            Some((conn.client.to_string(), conn.tx.clone())),
        )
        .from_surface(self.surface_of(conn.surface, p.via.as_deref(), &session.session_id))
        .from_owner(self.owner_input(
            &p,
            &conn.answerer(
                p.author.clone(),
                p.speaking.as_ref().map(|s| s.discord.clone()),
            ),
        ))
        .from_owner_prompt(self.owner_prompt(
            &p,
            &conn.answerer(
                p.author.clone(),
                p.speaking.as_ref().map(|s| s.discord.clone()),
            ),
        ))
        .from_agent(conn.answerer(None, None).agent)
        .with_arrival(arrival)
        // A message id is Discord's own, which only the binding sends.
        .with_messages(match conn.surface {
            Surface::Discord => p.messages.clone(),
            _ => Vec::new(),
        });
        self.note_agent_input(&session.session_id, sink.agent.as_deref());
        // What this message is, for the chat acts (chat-acts-are-tools, S43-1).
        // **Nothing is read out of its WORDS here.** What is staged is who
        // spoke, what they said and whether it is the owner's own typed input;
        // the turn's offer step binds it to the turn it started, and the three
        // tools act on it only when the model chooses to call one. This is what
        // replaced `answer_in_words` and `allow_in_words`, which matched
        // phrases in this exact spot and acted before the turn ran.
        self.hear_for_chat_acts(&p, conn, &session.session_id);
        let _heard = crate::chat_acts::HeardRequest {
            heard: &self.runner.tools.chat_acts.heard,
            session: session.session_id.clone(),
            arrived: conn.arrived,
        };
        let slot = sink.at_once.clone();
        slot.others_told.store(told, Ordering::Relaxed);
        let result = self
            .runner
            .run(TurnRequest {
                session,
                input: Some(prompt.as_ref().map_or(p.input, |pi| pi.text())),
                target,
                sink,
                author: prompt.as_ref().map_or_else(
                    || p.author.clone().unwrap_or_else(|| conn.client.to_string()),
                    |pi| pi.author.clone(),
                ),
                attachments: p.attachments,
                arrived: Some(conn.arrived),
                reply_to: p.reply_to,
                prompt,
                answer_at: None,
            })
            .await;
        match result {
            Ok(mut r) => {
                r.outside_roots = outside;
                let unseen = self.runner.his_words_unseen(&slot).await;
                r.words_unseen = unseen.then_some(true);
                self.telemetry().record_turn(&r);
                self.telemetry()
                    .record_node_cache(&self.store.node_cache().health());
                Ok(r)
            }
            Err(e) => Err(match e.downcast::<TurnError>() {
                Ok(te) => {
                    self.count_failed_turn(&t_profile, &t_provider, &t_model, &te);
                    let data = serde_json::to_value(ProviderErrorData {
                        class: te.class.clone(),
                        transient: te.transient,
                        usage_unknown: te.usage_unknown,
                        turn_id: Some(te.turn_id.clone()),
                        session_id: te.session_id.clone(),
                        elapsed_ms: te.elapsed_ms,
                        trace: te.trace.clone(),
                        usage: te.usage.clone(),
                        cost_usd: te.cost_usd,
                        tool_calls: te.tool_calls,
                    })
                    .unwrap_or(Value::Null);
                    RpcFailure {
                        code: error_code::PROVIDER,
                        message: format!("{:#}", te.source),
                        data,
                    }
                }
                Err(other) => RpcFailure {
                    code: error_code::INTERNAL,
                    message: format!("{other:#}"),
                    data: Value::Null,
                },
            }),
        }
    }

    /// A turn that failed with a classified error, on the target it ran on,
    /// whoever ran it: a client's `turn.submit`, or the driver's continuation
    /// (theseus-yf1: until then a continuation's failure was counted
    /// nowhere). Health's count, and telemetry's turns, provider errors, and
    /// the calls its trace holds.
    pub(crate) fn count_failed_turn(
        &self,
        profile: &str,
        provider: &str,
        model: &str,
        te: &TurnError,
    ) {
        // A call the daemon's stop kept from being sent is no provider's
        // error (theseus-36re): the turn counts as failed, and no more.
        if te.class != crate::provider::STOPPING_CLASS {
            self.provider_errors.fetch_add(1, Ordering::Relaxed);
        }
        // The target the turn ran on is the trace root's: routing moves it
        // there (theseus-490i), and the given one is the request's, before
        // routing. A turn that failed before its trace began has only that
        // one (theseus-udzb).
        let root = |k: &'static str, given| {
            te.trace
                .as_ref()
                .and_then(|t| t.attrs.get(k))
                .and_then(Value::as_str)
                .unwrap_or(given)
        };
        self.telemetry()
            .record_failure(&crate::telemetry::FailedTurn {
                profile: root("profile", profile),
                provider: root("provider", provider),
                model: root("model", model),
                class: &te.class,
                transient: te.transient,
                elapsed_ms: te.elapsed_ms,
                trace: te.trace.as_ref(),
                usage: &te.usage,
                cost_usd: te.cost_usd,
            });
    }

    /// A session's record, or `NOT_FOUND`.
    pub(super) fn session(&self, id: &str) -> Result<SessionRecord, RpcFailure> {
        self.store.get_session::<SessionRecord>(id)?.ok_or_else(|| {
            RpcFailure::new(error_code::NOT_FOUND, format!("nothing has the id {id}"))
        })
    }

    /// `theseus profile use` is the operator's word for a model, as `-P` is
    /// (theseus-h66v4): a turn that names nothing and took the live profile
    /// the operator set (not the config's, and not a place's own profile or a
    /// session's hold: `used_live`, a fact the caller carries, never two equal
    /// names) is pinned to it. The config's `[model] live` is only the default
    /// a turn runs on when Jev gives no answer.
    pub(super) fn live_pin(&self, used_live: bool) -> Option<String> {
        let (name, _) = self.live_profile();
        used_live.then(|| format!("{}{name}", crate::routing::LIVE_PIN))
    }

    pub fn profile_list(&self) -> ProfileListResult {
        let (live, live_source) = self.live_profile();
        let profiles = self
            .cfg
            .all_profiles()
            .iter()
            .map(|(name, p)| ProfileInfo {
                live: *name == live,
                name: name.clone(),
                max_output_tokens: p.effective_max_tokens(&self.catalog),
                has_system: p.system.is_some(),
                provider: p.provider.clone(),
                model: p.model.clone(),
                origin: Some(
                    crate::catalog::origin_word(self.cfg.profile_origin(name, &self.catalog))
                        .into(),
                ),
                // For a cockpit page open since before the upgrade, whose floor greys a
                // profile it is not told is cleared (`ProfileInfo.cleared`): every one is.
                cleared: Some(true),
                effort: p
                    .effort
                    .and_then(|e| serde_json::to_value(e).ok())
                    .and_then(|v| v.as_str().map(str::to_owned)),
            })
            .collect();
        ProfileListResult {
            live,
            live_source,
            profiles,
        }
    }

    /// Switch the live profile; persisted so it survives restart. This client
    /// is told; others learn on their next `health` or `profile.list`.
    pub(super) fn profile_use(
        &self,
        p: ProfileUseParams,
        conn: Conn<'_>,
    ) -> Result<ProfileChanged, RpcFailure> {
        let name = p.name.as_str();
        self.cfg.profile(name).map_err(RpcFailure::invalid)?;
        let changed = self
            .switch_profile(name, &conn.actor(None))
            .map_err(RpcFailure::invalid)?;
        let m = Message::from(theseus_protocol::Event::ProfileChanged(changed.clone()));
        conn.tx.notify(&crate::outbound::Note::new(&m), "policy");
        Ok(changed)
    }

    /// Release the runtime live profile (theseus-ervz9): the pin `profile.use`
    /// set ends and the live profile is the config's `[model] live` again,
    /// source `config`. Persisted so it survives restart, as `use` is. The
    /// answer says whether a pin was cleared (`released`): `previous == live`
    /// cannot, since the pin and the config's profile are often one name.
    /// With nothing to release (the live profile is the config's already) it
    /// answers the live profile as both `previous` and `live` with `released`
    /// false, and writes and tells nothing.
    pub(super) fn profile_release(
        &self,
        conn: Conn<'_>,
    ) -> Result<theseus_protocol::ProfileReleaseResult, RpcFailure> {
        let answer = |c: &ProfileChanged, released: bool| theseus_protocol::ProfileReleaseResult {
            released,
            previous: c.previous.clone(),
            live: c.live.clone(),
            by: c.by.clone(),
        };
        let (live, source) = self.live_profile();
        if source != "runtime" {
            return Ok(answer(
                &ProfileChanged {
                    previous: live.clone(),
                    live,
                    by: conn.actor(None),
                },
                false,
            ));
        }
        let name = self.cfg.model.live.clone();
        let changed = self
            .set_live(&name, "config", "", &conn.actor(None))
            .map_err(RpcFailure::invalid)?;
        let m = Message::from(theseus_protocol::Event::ProfileChanged(changed.clone()));
        conn.tx.notify(&crate::outbound::Note::new(&m), "policy");
        Ok(answer(&changed, true))
    }

    fn switch_profile(&self, name: &str, by: &str) -> Result<ProfileChanged> {
        self.set_live(name, "runtime", name, by)
    }

    /// The live profile set to `name` from `source` (`runtime` for a switch,
    /// `config` for a release), `stored` the persisted word: the profile's
    /// name, or empty for a release. The switch and when it was, in one
    /// frame: a session routing moved before it runs on the new live profile
    /// at its next message (theseus-9yyr).
    fn set_live(&self, name: &str, source: &str, stored: &str, by: &str) -> Result<ProfileChanged> {
        let at = theseus_protocol::now_unix_ms();
        let meta = theseus_store::kinds::META;
        self.store.append(&[
            theseus_store::NewRecord::json(meta, Some(META_LIVE_PROFILE), &stored.to_string())?,
            theseus_store::NewRecord::json(meta, Some(crate::turn::SWITCHED), &at)?,
        ])?;
        self.runner.live_switched.moved(at);
        let previous = {
            let mut g = self.live.write().unwrap();
            let prev = g.0.clone();
            *g = (name.to_string(), source.into());
            prev
        };
        let changed = ProfileChanged {
            previous,
            live: name.to_string(),
            by: by.to_string(),
        };
        self.store.append_ledger(&LedgerRow::new(
            LedgerKind::ProfileChanged,
            None,
            None,
            serde_json::to_value(&changed)?,
        ))?;
        Ok(changed)
    }

    /// `session.history`: the same words for every surface (2026-11-22).
    pub(crate) fn session_history(
        &self,
        p: theseus_protocol::SessionHistoryParams,
    ) -> Result<theseus_protocol::SessionHistoryResult, RpcFailure> {
        let rec = self.session(&p.session_id)?;
        let pending = self.kernel.pending_confirms()?;
        let mine: Vec<theseus_kernel::Action> = pending
            .iter()
            .filter(|a| a.session_id == p.session_id)
            .cloned()
            .collect();
        // A page, through the session's tag (theseus-96w2, theseus-xo0m).
        // A question waiting in it reads its card's gate record on its
        // call's node, wherever that is: the whole session when that is
        // what was asked for, else its tool calls back to the call's.
        let page = self.history_page(&p.session_id, p.n, p.after, p.before)?;
        let whole = p.n.is_none() && p.after.is_none() && p.before.is_none();
        let newest = p.after.is_none() && p.before.is_none();
        let cards = if whole || mine.is_empty() {
            None
        } else {
            Some(self.card_nodes(&p.session_id, &mine)?)
        };
        // An imported node by its newest record, once (soul-import, theseus-0lrr.6): the
        // page's cursors were taken from the page as read (history-pages, theseus-xo0m).
        let mut page = page;
        page.nodes = crate::import::shown(&self.store, std::mem::take(&mut page.nodes))?;
        // What he was answered beside a turn that has not written it yet (build 314).
        if newest {
            for (at, a) in crate::answered::of(&self.store, &p.session_id)? {
                page.nodes.extend([(at, a.message), (at, a.answer)]);
            }
        }
        let known = cards.as_deref().unwrap_or(&page.nodes);
        let asks = self.pending_by_execution(&mine, Some((&p.session_id, known)));
        let cites = self.page_cites(&p.session_id, &page.nodes)?;
        let planning = self.page_planning(&page.nodes)?;
        let info = self.session_info(&rec, &asks);
        Ok(theseus_protocol::SessionHistoryResult {
            turn_running: Some(
                rec.execution_id
                    .as_deref()
                    .is_some_and(|id| self.kernel.is_held(id)),
            ),
            session: info,
            pending_confirms: self.confirms_of(&pending, &rec, known),
            nodes: page
                .nodes
                .iter()
                .map(|(pos, n)| (*pos, crate::quoted::shown(&self.store, n)))
                .map(|(pos, n)| {
                    self.marked_answer(self.marked_moved(self.with_cost(Self::node_info(pos, &n))))
                })
                .collect(),
            next: page.next,
            older: page.older,
            cites,
            planning,
        })
    }

    /// A node a split moved, marked in its detail with the thread (`moved_to`) and the split's id
    /// (theseus-q9b85): still in the store and in `history`, left out of its session's compile.
    fn marked_moved(&self, mut info: theseus_protocol::NodeInfo) -> theseus_protocol::NodeInfo {
        let to: Option<Option<crate::moved::MovedTo>> = self
            .store
            .get_meta(&crate::moved::moved_of_key(&info.node_id))
            .ok()
            .flatten();
        if let Some(Some(m)) = to {
            let mut d = match std::mem::take(&mut info.detail) {
                Value::Object(o) => o,
                _ => serde_json::Map::new(),
            };
            // A claim (theseus-98bz.6) keys a home turn's node to its thread: nothing moved.
            let (thread, id) = match m.is_claim() {
                true => ("claimed_by", "claim"),
                false => ("moved_to", "split"),
            };
            d.insert(thread.into(), Value::String(m.thread));
            d.insert(id.into(), Value::String(m.split));
            info.detail = Value::Object(d);
        }
        info
    }

    /// `session.watch`: subscribe this connection to a session's events.
    /// A session's watchers get its `execution.changed` as well as the
    /// turn's events, so the first watch of any kind seeds the push, as
    /// `executions.watch` and `session.wait` do (theseus-tq04): before, a
    /// daemon nothing else watched sent a session's watcher no push at all.
    /// Seeded first, so a failed seed leaves no subscription behind. The
    /// Discord binding alone does not wait for it: it watches each place's
    /// session before it connects, a turn's events need no board, and what
    /// does (`work.watch`) waits for the seed, and asks again if it failed.
    pub(super) async fn session_watch(
        self: &std::sync::Arc<Self>,
        p: theseus_protocol::sessions::SessionWatchParams,
        conn: Conn<'_>,
    ) -> Result<Value, RpcFailure> {
        match conn.surface == Surface::Discord && !self.push.seeded() {
            true => drop(self.push.ensure_behind(self)?),
            false => self.push.ensure(self).await?,
        }
        self.bus.watch(&p.session_id, conn.client, conn.tx.clone());
        // A person's terminal or page that has it open puts it with Humans (issue 165): judged by the process behind the
        // connection, whose first ask walks `/proc`.
        if p.open
            && matches!(conn.surface, Surface::Cli | Surface::Web)
            && theseus_store::blocking(|| conn.answerer(None, None))
                .agent
                .is_none()
            && self.bus.open(&p.session_id, conn.client)
        {
            self.tell_again(&p.session_id);
        }
        Ok(json!({"watching": p.session_id, "watchers": self.bus.watchers(&p.session_id)}))
    }

    /// `client` has `session` open no more.
    pub(super) fn shut(&self, session: &str, client: &str) {
        if self.bus.shut(session, client) {
            self.tell_again(session);
        }
    }

    /// Whose the session is may have changed, and no frame says so: its record is written again, so that every board places it
    /// anew and tells those who watch, at a position of its own.
    fn tell_again(&self, session: &str) {
        if let Err(e) = crate::started::placed_again(&self.store, session, Vec::new()) {
            tracing::warn!(error = %format!("{e:#}"), session, "who has a conversation open was not told");
        }
    }

    pub(super) fn session_unwatch(&self, p: theseus_protocol::SessionRef, conn: Conn<'_>) -> Value {
        self.bus.unwatch(&p.session_id, conn.client);
        self.shut(&p.session_id, conn.client);
        json!({"watching": Value::Null})
    }

    /// Every model, as the code has it with the config's tables over it,
    /// and each table beside the code's own row (theseus-vwar).
    pub(super) fn catalog_list(&self) -> theseus_protocol::CatalogListResult {
        let profiles = self.cfg.all_profiles();
        let code = crate::catalog::Catalog::builtin();
        let models = self
            .catalog
            .entries
            .iter()
            .map(|(m, e)| {
                let config = self.cfg.catalog.get(m);
                theseus_protocol::CatalogModel {
                    model: m.clone(),
                    entry: serde_json::to_value(e).unwrap_or(Value::Null),
                    profiles: profiles
                        .iter()
                        .filter(|(_, p)| &p.model == m)
                        .map(|(n, _)| n.clone())
                        .collect(),
                    config: config.map(|r| serde_json::to_value(r).unwrap_or(Value::Null)),
                    code: config
                        .and(code.get(m))
                        .map(|c| serde_json::to_value(c).unwrap_or(Value::Null)),
                }
            })
            .collect();
        theseus_protocol::CatalogListResult {
            version: self.catalog.version.clone(),
            models,
        }
    }

    pub(super) fn compilation_list(
        &self,
        p: theseus_protocol::CompilationListParams,
    ) -> Result<theseus_protocol::CompilationListResult, RpcFailure> {
        let n = p.n.unwrap_or(50).min(500);
        let list = match &p.session_id {
            Some(sid) => self.store.session_compilations(sid)?,
            None => self.store.recent_compilations(n)?,
        };
        // A session's current compilation is one its own turn made, so one
        // session's list reads that session's record alone (theseus-26jo);
        // the whole list reads every live one's, and an imported session
        // has none (theseus-7087).
        let sessions: Vec<SessionRecord> = match &p.session_id {
            Some(sid) => self.store.get_session(sid)?.into_iter().collect(),
            None => self.store.live_sessions()?,
        };
        let current: std::collections::HashSet<String> = sessions
            .into_iter()
            .filter_map(|s| s.compilation_id)
            .collect();
        let mut out: Vec<theseus_protocol::CompilationInfo> = list
            .iter()
            .map(|c| theseus_protocol::CompilationInfo {
                compilation_id: c.id.clone(),
                session_id: c.session_id.clone(),
                created_at_ms: c.created_at_ms,
                trigger: c.trigger.clone(),
                strategy: c.strategy.clone(),
                as_of: c.as_of,
                includes: c.includes.len() as u32,
                derived_from: c.derived_from.clone(),
                manifest: serde_json::to_value(&c.manifest).unwrap_or(Value::Null),
                current: current.contains(&c.id),
            })
            .collect();
        out.reverse();
        out.truncate(n);
        Ok(theseus_protocol::CompilationListResult { compilations: out })
    }

    /// A result node that holds another profile's answer says how the turn that asked ended when
    /// it did not end well (`detail.subagent_ended`, `stopped` or `failed`): the history and the
    /// cockpit draw the answer from the node, so they can say what the other surfaces do.
    pub(crate) fn marked_answer(
        &self,
        mut info: theseus_protocol::NodeInfo,
    ) -> theseus_protocol::NodeInfo {
        let call = info
            .detail
            .pointer("/meta/subagent/call")
            .and_then(serde_json::Value::as_str);
        if let Some(call) = call {
            let ended: Option<String> = self
                .store
                .get_meta(&crate::profile_tool::ended_key(call))
                .ok()
                .flatten();
            if let (Some(ended), Some(d)) = (ended, info.detail.as_object_mut()) {
                d.insert("subagent_ended".into(), serde_json::json!(ended));
            }
        }
        info
    }

    /// `node.list`: the same words for every surface (2026-11-22).
    pub(super) fn node_list(
        &self,
        p: theseus_protocol::NodeListParams,
    ) -> Result<theseus_protocol::NodeListResult, RpcFailure> {
        let n = p.n.unwrap_or(100).min(2000);
        // A kind or a session reads its tag's newest `n` (theseus-96w2);
        // while the index's shape is built, as before: the session's every
        // node, or ten times `n` of every session's, filtered here.
        let filtered = p.kind.is_some() || p.session_id.is_some();
        let paged = if filtered {
            self.nodes_paged(p.kind.as_deref(), p.session_id.as_deref(), n)?
        } else {
            None
        };
        let nodes: Vec<(u64, crate::node::Node)> = match paged {
            Some(newest_first) => newest_first,
            None => {
                let mut nodes = match &p.session_id {
                    Some(sid) => self.store.session_nodes(sid)?,
                    None => self
                        .store
                        .recent_nodes(if p.kind.is_some() { n * 10 } else { n })?,
                };
                if let Some(k) = &p.kind {
                    nodes.retain(|(_, node)| node.kind_str() == k);
                }
                let skip = nodes.len().saturating_sub(n);
                nodes.drain(..skip);
                nodes.reverse();
                nodes
            }
        };
        let nodes = crate::import::shown(&self.store, nodes)?;
        Ok(theseus_protocol::NodeListResult {
            nodes: nodes
                .iter()
                .map(|(pos, node)| (*pos, crate::quoted::shown(&self.store, node)))
                .map(|(pos, node)| self.marked_answer(self.with_cost(Self::node_info(pos, &node))))
                .map(|mut info| {
                    if let Some(n) = p.clip {
                        super::brief::clip(&mut info.text, n);
                        super::brief::clip(&mut info.thinking, n);
                        super::brief::clip_all(&mut info.detail, n);
                    }
                    info
                })
                .collect(),
            total: self.store.node_count()?,
        })
    }

    /// `node.reach` (theseus-n4m, step 12a): see `reach.rs`. A node is named
    /// by its whole id, or by its id's end when one node's ends so
    /// (theseus-glyw, `reach::resolve`).
    pub(super) fn node_reach(
        &self,
        p: theseus_protocol::NodeReachParams,
    ) -> Result<theseus_protocol::NodeReachResult, RpcFailure> {
        use crate::reach::Named;
        let mut r = match crate::reach::reach(&self.store, &p.node_id, p.max_generations)? {
            Some(r) => r,
            None => {
                let id = match crate::reach::resolve(&self.store, &p.node_id)? {
                    Named::One(id) => id,
                    Named::Unknown(why) => return Err(RpcFailure::new(error_code::NOT_FOUND, why)),
                    Named::Refused(why) => {
                        return Err(RpcFailure::new(error_code::INVALID_PARAMS, why))
                    }
                };
                crate::reach::reach(&self.store, &id, p.max_generations)?.ok_or_else(|| {
                    RpcFailure::new(error_code::NOT_FOUND, format!("no node {id:?}"))
                })?
            }
        };
        // What Jev says about the node itself, beside where it went (issue 44).
        r.labels = Some(self.item_labels(&r.node_id)?);
        Ok(r)
    }

    /// What Jev says about `node`, with its exchange's topics (`item_labels::of_node`).
    pub(crate) fn item_labels(
        &self,
        node: &str,
    ) -> anyhow::Result<theseus_protocol::ItemLabelsView> {
        let o = self.runner.ontology.snapshot(&self.store).ok();
        crate::item_labels::of_node(&self.store, o.as_deref(), node)
    }

    pub(super) fn action_confirm(
        &self,
        p: theseus_protocol::ActionConfirmParams,
        conn: Conn<'_>,
    ) -> Result<theseus_protocol::ActionConfirmResult, RpcFailure> {
        if p.watch {
            // Subscribe before the answer wakes the execution: the
            // continuation turn is then seen from its first event.
            if let Some(a) = self.kernel.action(&p.correlation_id)? {
                self.bus.watch(&a.session_id, conn.client, conn.tx.clone());
            }
        }
        let who = conn.answerer(p.author, p.discord);
        match &p.grant {
            // A grant goes with an approval (theseus-drjs).
            Some(_) if !p.approve => Err(anyhow::anyhow!(
                "a grant goes with an approval: approve {} to take it",
                p.correlation_id
            )),
            Some(g) => self.confirm_granting(&p.correlation_id, p.note.as_deref(), who, g),
            None => self.confirm_action_with(
                &p.correlation_id,
                p.approve,
                p.note.as_deref(),
                who,
                super::confirms::Rides {
                    code: p.code.as_ref(),
                    ..Default::default()
                },
            ),
        }
        .map_err(super::confirms::answer_failure)
    }

    pub(crate) fn tool_list(&self) -> theseus_protocol::ToolListResult {
        let calls = self.tools.calls.lock().unwrap().clone();
        let invalid = self.tools.fit_notes.invalid_json();
        let total: u64 = calls.values().sum();
        let proc_calls = calls.get("proc.run").copied().unwrap_or(0);
        // The built-ins, then the MCP servers' tools (M7 36b).
        let mut all: Vec<Arc<dyn theseus_tools::Tool>> =
            self.tools.registry.all().cloned().collect();
        all.extend(
            self.tools
                .mcp
                .all()
                .iter()
                .map(|t| t.clone() as Arc<dyn theseus_tools::Tool>),
        );
        let tools = all
            .iter()
            .map(|t| {
                let now = self.tools.posture_now(t.name());
                theseus_protocol::ToolInfo {
                    name: t.name().into(),
                    wire_name: t.wire_name(),
                    family: t.family().into(),
                    description: t.description().into(),
                    class: t.class().as_str().into(),
                    backend: t.backend().as_str().into(),
                    policy: now.posture.as_str().into(),
                    setting: now.setting,
                    config_posture: now.config.as_str().into(),
                    config_setting: now.config_setting,
                    tightened: self.tools.tightened.get(t.name()),
                    input_schema: t.input_schema(),
                    calls: calls.get(t.name()).copied().unwrap_or(0),
                    invalid_json: invalid.get(t.name()).copied().unwrap_or(0),
                }
            })
            .collect();
        theseus_protocol::ToolListResult {
            tools,
            roots: self
                .tools
                .ctx
                .roots
                .iter()
                .map(|r| r.display().to_string())
                .collect(),
            shell_fallback_ratio: if total == 0 {
                0.0
            } else {
                proc_calls as f64 / total as f64
            },
            calls_total: total,
        }
    }

    pub(super) fn action_list(
        &self,
        p: theseus_protocol::ActionListParams,
    ) -> Result<theseus_protocol::ActionListResult, RpcFailure> {
        let by_default = if p.unsettled { 2000 } else { 200 };
        let n = p.n.unwrap_or(by_default).min(2000);
        // Every action not settled, however old (theseus-hnof.3); else the
        // newest `n` through the index's births, or an execution's through its
        // tag (theseus-96w2); while the index's shape is built, every action,
        // as before.
        let page = if p.unsettled {
            Some(self.actions_unsettled(p.execution_id.as_deref(), n)?)
        } else {
            self.actions_paged(p.execution_id.as_deref(), n)?
        };
        let (actions, total) = match page {
            Some(page) => page,
            None => {
                let mut actions = self.kernel.actions()?;
                let total = actions.len() as u64;
                if let Some(x) = &p.execution_id {
                    actions.retain(|a| &a.execution_id == x);
                }
                actions.sort_by_key(|a| std::cmp::Reverse(a.planned_at_ms));
                actions.truncate(n);
                (actions, total)
            }
        };
        use theseus_store::Store as _;
        let info = |a: &theseus_kernel::Action| theseus_protocol::ActionInfo {
            // A job's egress, from its completion (18c).
            egress: (a.tool == crate::sandbox::PROC_RUN)
                .then(|| {
                    self.store
                        .inner()
                        .as_ref()
                        .latest_by_key(theseus_store::kinds::COMPLETION, &a.correlation_id)
                })
                .and_then(|r| r.ok().flatten())
                .and_then(|r| r.decode::<theseus_kernel::Completion>().ok())
                .and_then(|c| c.detail?.get("egress").cloned()),
            ..Self::action_info(a)
        };
        Ok(theseus_protocol::ActionListResult {
            actions: actions.iter().map(info).collect(),
            total,
        })
    }

    pub(super) async fn execution_cancel(
        &self,
        p: theseus_protocol::ExecutionCancelParams,
        conn: Conn<'_>,
    ) -> Result<theseus_protocol::ExecutionCancelResult, RpcFailure> {
        if self.kernel.execution(&p.execution_id)?.is_none() {
            return Err(RpcFailure::new(
                error_code::NOT_FOUND,
                format!("no execution {}", p.execution_id),
            ));
        }
        let (e, cancelled, verdicts) = self
            .cancel_execution_judged(&p.execution_id, &conn.actor(p.author.as_deref()))
            .await?;
        Ok(theseus_protocol::ExecutionCancelResult {
            execution: self.execution_info(&e),
            cancelled_actions: cancelled,
            verdicts,
        })
    }

    /// `execution.stop` (W1): `/stop`, which halts the work and keeps the
    /// conversation. A task is refused: `task.cancel` stops it.
    pub(super) async fn execution_stop(
        &self,
        p: theseus_protocol::ExecutionStopParams,
        conn: Conn<'_>,
    ) -> Result<theseus_protocol::ExecutionStopResult, RpcFailure> {
        if self.kernel.execution(&p.execution_id)?.is_none() {
            return Err(RpcFailure::new(
                error_code::NOT_FOUND,
                format!("no execution {}", p.execution_id),
            ));
        }
        let by = conn.actor(p.author.as_deref());
        // With `tasks` it is an owner's act (theseus-cdcwr): a shared place may stop a conversation, not its tasks.
        if p.tasks {
            let what = format!("the stop of {} and its tasks", p.execution_id);
            self.judge_act(
                &conn.answerer(p.author.clone(), p.discord.clone()),
                super::confirms::Act::Session {
                    method: theseus_protocol::method::EXECUTION_STOP,
                    what: &what,
                },
            )
            .map_err(|e| match e.downcast::<crate::approval::Refusal>() {
                Ok(r) => RpcFailure {
                    code: error_code::REFUSED,
                    message: format!(
                        "stopping a conversation's tasks from {} does not count: {}. Nothing was stopped.",
                        r.who, r.why
                    ),
                    data: json!({"who": r.who, "via": r.via, "why": r.why}),
                },
                Err(e) => RpcFailure::invalid(e),
            })?;
        }
        let stopped = if p.tasks {
            self.stop_execution_all(&p.execution_id, &by).await
        } else {
            self.stop_execution_with(&p.execution_id, &by, p.keep_jobs)
                .await
        };
        match stopped {
            Ok(r) => Ok(r),
            Err(e) => match e.downcast_ref::<theseus_kernel::KernelError>() {
                Some(theseus_kernel::KernelError::StopTask { .. }) => {
                    Err(RpcFailure::new(error_code::REFUSED, e.to_string()))
                }
                _ => Err(e.into()),
            },
        }
    }

    /// The newest `n` rows, or with `after` the first `n` after it (theseus-xo0m).
    /// A filter scans up to 50 rows for each one asked: the newest that many,
    /// or the next that many after `after`, whose last position is `next`.
    /// `ledger.tail`: one page through the store's index (theseus-vm3n.5):
    /// a kind or session filter reads its tag's postings, a window its time
    /// index, and a cursor its bound, so the read costs about its answer,
    /// never the history before it. The page and `total` are one snapshot
    /// (theseus-tphr).
    pub(super) fn ledger_tail(&self, p: LedgerTailParams) -> Result<LedgerTailResult, RpcFailure> {
        let n = p.n.unwrap_or(20).min(1000);
        let page = theseus_store::Page {
            kind: theseus_store::kinds::LEDGER,
            tags: p
                .kinds
                .iter()
                .chain(&p.kind)
                .flat_map(|k| ledger_tags(Some(k), p.session_id.as_deref()))
                .chain(match (&p.kind, p.kinds.is_empty()) {
                    (None, true) => ledger_tags(None, p.session_id.as_deref()),
                    _ => Vec::new(),
                })
                .collect(),
            after: p.after,
            before: p.before,
            since_ms: p.since_ms,
            until_ms: p.until_ms,
            limit: n,
        };
        let Some(out) = self.store.ledger_page(&page)? else {
            return self.ledger_tail_scanned(&p, n);
        };
        let rows = out
            .records
            .iter()
            .map(|r| {
                let mut row: crate::ledger::LedgerRow = r.decode()?;
                if p.brief.iter().any(|k| row.is_kind(k)) {
                    super::brief::large_fields_out(&mut row.data);
                }
                Ok(LedgerEntry {
                    position: r.position,
                    at_unix_ms: row.at_unix_ms,
                    kind: row.kind,
                    session_id: row.session_id,
                    turn_id: row.turn_id,
                    data: row.data,
                })
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        Ok(LedgerTailResult {
            rows,
            total: out.count,
            next: p.after.and(out.more.then_some(out.last).flatten()),
            older: p.before.and(out.more.then_some(out.first).flatten()),
        })
    }

    /// `ledger.tail` while the index's shape is built after serving (an
    /// older build wrote the index last, theseus-vm3n.5): today's read, a
    /// window of `n × 50` rows filtered here, with `before` and the times
    /// applied to it too. Its `total` is a second read.
    fn ledger_tail_scanned(
        &self,
        p: &LedgerTailParams,
        n: usize,
    ) -> Result<LedgerTailResult, RpcFailure> {
        let filtered = p.kind.is_some()
            || !p.kinds.is_empty()
            || p.session_id.is_some()
            || p.since_ms.is_some()
            || p.until_ms.is_some();
        let scan = if filtered { n * 50 } else { n };
        let read: Vec<(u64, crate::ledger::LedgerRow)> = match p.after {
            Some(after) => self.store.ledger_after(after, scan)?,
            None => self.store.ledger_tail(scan)?,
        };
        let last_read = read.last().map(|(position, _)| *position);
        let window_full = read.len() == scan;
        let rows: Vec<LedgerEntry> = read
            .into_iter()
            .filter(|(_, r)| {
                (p.kind.is_none() && p.kinds.is_empty())
                    || p.kinds.iter().chain(&p.kind).any(|k| r.is_kind(k))
            })
            .filter(|(_, r)| {
                p.session_id
                    .as_deref()
                    .is_none_or(|s| r.session_id.as_deref() == Some(s))
            })
            .filter(|(position, r)| {
                p.before.is_none_or(|b| *position < b)
                    && p.since_ms.is_none_or(|t| r.at_unix_ms >= t)
                    && p.until_ms.is_none_or(|t| r.at_unix_ms <= t)
            })
            .map(|(position, r)| LedgerEntry {
                position,
                at_unix_ms: r.at_unix_ms,
                kind: r.kind,
                session_id: r.session_id,
                turn_id: r.turn_id,
                data: r.data,
            })
            .collect();
        let (rows, next) = match p.after {
            Some(_) if rows.len() >= n && n > 0 => {
                let rows = rows[..n].to_vec();
                let next = rows.last().map(|r| r.position);
                (rows, next)
            }
            Some(_) => (rows, if window_full { last_read } else { None }),
            None => (rows[rows.len().saturating_sub(n)..].to_vec(), None),
        };
        Ok(LedgerTailResult {
            rows,
            total: self.store.ledger_len()?,
            next,
            older: None,
        })
    }

    /// `bench.history`: the gates' bench CSV, read off the serving workers.
    /// Its param is optional: no params reads the newest 500 runs.
    pub(super) async fn bench_history(
        &self,
        params: Value,
    ) -> Result<theseus_protocol::bench::BenchHistoryResult, RpcFailure> {
        let params = if params.is_null() { json!({}) } else { params };
        let p: theseus_protocol::bench::BenchHistoryParams = serde_json::from_value(params)
            .map_err(|e| RpcFailure::new(error_code::INVALID_PARAMS, e.to_string()))?;
        tokio::task::spawn_blocking(move || {
            crate::bench::read(crate::bench::path().as_deref(), p.last)
        })
        .await
        .map_err(|e| RpcFailure::new(error_code::INTERNAL, e.to_string()))
    }

    /// `sandbox.usage`: the L1 jobs running now. A daemon whose tools are
    /// off runs none.
    pub(super) fn sandbox_usage(&self) -> theseus_protocol::sandbox::SandboxUsage {
        self.tools
            .sandbox
            .prune(|id| crate::sandbox::still_dispatched(self.kernel.action(id)));
        self.tools.sandbox.usage()
    }

    pub(super) fn narrative_watch(
        &self,
        p: theseus_protocol::narrative_watch::NarrativeWatchParams,
        conn: Conn<'_>,
    ) -> theseus_protocol::NarrativeWatchResult {
        let lines = self
            .narrator
            .watch_sessions(conn.client, conn.tx.clone(), &p.session_ids)
            .unwrap_or_default();
        theseus_protocol::NarrativeWatchResult {
            lines,
            capacity: self.narrator.capacity() as u32,
        }
    }

    pub(super) fn narrative_unwatch(&self, conn: Conn<'_>) -> Value {
        self.narrator.unwatch(conn.client);
        json!({"watching": false})
    }

    /// `shutdown`'s work before its answer: the row and the checkpoint. The
    /// connection that asked wakes the serving loops after it has written
    /// the answer (`serve_connection`), since the runtime's end could cancel
    /// that connection's writer first, and the client would see the
    /// connection close unanswered though the daemon stopped (theseus-ur0).
    /// A restart in place stops so too (`stop_to_restart`). `theseusd` flushes
    /// telemetry once its serving loop ends, bounded.
    pub(super) fn stopping(&self) -> Value {
        self.stop_record(Value::Null);
        json!({"ok": true})
    }

    /// A stop no client asked for (theseus-bv5): SIGINT, or SIGTERM, which is
    /// systemd's stop and `kill`'s default. The same work as a client's
    /// `shutdown` before its answer, the row naming the signal, so the next
    /// start replays nothing.
    pub fn stopping_on(&self, signal: &str) {
        self.stop_record(json!({ "signal": signal }));
        // Wake what parks on `shutdown`, as a client's `shutdown` does
        // (theseus-tk57c): the web UI's server, the daemon's own MCP server
        // and the harness loops. The signal arms only broke the accept loop,
        // so these slept on until the runtime's end took them.
        self.shutdown.notify_waiters();
    }

    /// A `--stdio` daemon's one client went away (issue 51): the same stop
    /// as a signal's, the row saying its client left.
    pub fn stopping_as_the_client_left(&self) {
        self.stop_record(json!({ "client_left": true }));
        self.shutdown.notify_waiters();
    }

    /// The stop's row, then the checkpoint. From here no post is dispatched,
    /// and the posts already sent have until the stop's grace ends to settle
    /// (`Core::finish_stop`, theseus-pfv). The checkpoint is durable by
    /// itself (theseus-8ub95), so a kill after it, or a handle that keeps
    /// redb from closing, costs the next start no replay.
    fn stop_record(&self, data: Value) {
        crate::startup::stop_began();
        self.outbox.stop_sending();
        // The MCP servers get SIGTERM, never waited for (M7 36b).
        self.mcp.stop();
        let _ = self.store.append_ledger(&LedgerRow::new(
            LedgerKind::ServerStopping,
            None,
            None,
            data,
        ));
        let _ = self.store.inner().checkpoint_for_close();
        crate::startup::stop_phase("row and checkpoint");
    }
}

/// The ledger's tags a `ledger.tail` filter reads (`theseus_store::pages`):
/// its kind under each of its names (a renamed kind reads the rows stored
/// under its old one too), in its session when it names one; the session's
/// alone without a kind; none without either.
pub(crate) fn ledger_tags(kind: Option<&str>, session: Option<&str>) -> Vec<String> {
    use theseus_store::pages::{ledger_kind, ledger_kind_session, ledger_session};
    let Some(kind) = kind else {
        return session.map(ledger_session).into_iter().collect();
    };
    let mut names = vec![kind.to_string()];
    for &(now, before) in theseus_protocol::LedgerKind::RENAMED {
        if kind == now.as_str() {
            names.push(before.to_string());
        } else if kind == before {
            names.push(now.as_str().to_string());
        }
    }
    names
        .iter()
        .map(|k| match session {
            Some(s) => ledger_kind_session(k, s),
            None => ledger_kind(k),
        })
        .collect()
}

//! Pending confirms (theseus-0g4): what waits for the operator, derived one
//! way (`Kernel::pending_confirms`) for every reader, and the answers.

use std::collections::BTreeMap;

use anyhow::Result;
use serde_json::json;
use theseus_protocol::work::QuestionKind;
use theseus_protocol::{ConfirmRequest, GateDecision, PendingConfirm};

use super::Core;
use crate::approval::{Answerer, Refusal};
use crate::fact;
use crate::node::{Body, Node, ResultStatus};
use crate::outbox::Closed;
use crate::session::SessionRecord;
use crate::turn::OPERATOR;
use theseus_kernel::{Action, LimitFollowed, BUDGET_TOOL};
use theseus_store::Store as _;

/// Who declines a question nobody answered in time (theseus-830), as its
/// `action.declined` row and its resolution name it.
pub(crate) const EXPIRY: &str = "expiry";

/// Whether a question is a tool call's, with a `ToolCall` node that holds its input and the gate's record. The rest
/// are asked by the daemon itself and carry all they show: a budget's, an extension's, a promotion's, a change of
/// settings, an install and a publish.
pub(super) fn has_call(a: &Action) -> bool {
    ![
        BUDGET_TOOL,
        crate::extend::ACK,
        super::packs::PROMOTE,
        crate::config_change::ACK,
        crate::rsi::join::root_install::ACK,
    ]
    .contains(&a.tool.as_str())
        && !crate::rsi::join::contribute::card::is(&a.tool)
}

/// The resolution an expiry writes, before its reason (`Kernel::
/// decline_action`'s `declined by <who>: <reason>`).
const EXPIRED: &str = "declined by expiry: ";

/// What the call of a question nobody answered in time tells the model
/// (theseus-830): an expiry is no one's decline. None for any other call.
pub(crate) fn expired_answer(a: &Action) -> Option<(ResultStatus, String)> {
    let why = a.resolution.as_deref()?.strip_prefix(EXPIRED)?;
    Some((
        ResultStatus::Declined,
        format!("Not run: {why}, so the request expired."),
    ))
}

/// What rides in an answer's frame besides the answer: a grant's row
/// (`extra`, theseus-drjs) and an `owner_ask`'s choice (`ask`: the option's id
/// and the META record the call reads back, theseus-j7cje). One parameter, so
/// `confirm_action_with` stays within clippy's argument count.
#[derive(Default)]
pub struct Rides<'a> {
    pub extra: &'a [theseus_store::NewRecord],
    pub ask: Option<(&'a str, theseus_store::NewRecord)>,
    /// The owner's second proof, a code from their authenticator app, for a
    /// question that asks for one (issue 22). Checked by `proof_gate`; never
    /// stored or echoed.
    pub code: Option<&'a theseus_protocol::owner_proof::ProofCode>,
    /// The answer was typed or spoken as words: it can carry no proof and is
    /// covered by no window (`proof_gate`).
    pub typed: bool,
    /// And the words are a person's reply to the question's own card in Discord,
    /// never the model's answer tool (`judge_typed_settings`).
    pub on_card: bool,
    /// The offer taken, on a card of a change to contribute (issue 160): checked against what the card offered.
    pub grant: Option<&'a theseus_protocol::grants::GrantAnswer>,
}

/// Why a question that no answer can help any more goes by itself (`wake::moot_at`).
const MOOT: &str = "the time it asked for has passed";

impl Core {
    /// A waiting action as the question the operator sees: the one place a
    /// pending confirm becomes a `ConfirmRequest` (theseus-0g4). A tool call
    /// shows its node's input and the policy's reason; None if its node is not
    /// in `nodes`.
    pub(crate) fn confirm_request(
        &self,
        a: &Action,
        session: &SessionRecord,
        nodes: &[(u64, Node)],
    ) -> Option<ConfirmRequest> {
        self.confirm_request_plain(a, session, nodes)
            .map(|r| self.with_proof_marks(r))
    }

    /// `confirm_request` before the owner's second proof's marks are read
    /// onto it (issue 22).
    fn confirm_request_plain(
        &self,
        a: &Action,
        session: &SessionRecord,
        nodes: &[(u64, Node)],
    ) -> Option<ConfirmRequest> {
        if a.tool == BUDGET_TOOL {
            return self.budget_confirm(a, session);
        }
        if a.tool == crate::extend::ACK {
            let ttl = self.kernel.config().confirm_ttl_ms;
            return Some(crate::extend::confirm_request(a, session, ttl));
        }
        if a.tool == super::packs::PROMOTE {
            let ttl = self.kernel.config().confirm_ttl_ms;
            return Some(super::packs::promotion_request(a, session, ttl));
        }
        if a.tool == crate::config_change::ACK {
            let ttl = self.kernel.config().confirm_ttl_ms;
            return Some(crate::config_change::confirm_request(a, session, ttl));
        }
        if a.tool == crate::rsi::join::root_install::ACK {
            let ttl = self.kernel.config().confirm_ttl_ms;
            return Some(crate::rsi::join::root_install::confirm_request(
                a, session, ttl,
            ));
        }
        if crate::rsi::join::contribute::card::is(&a.tool) {
            let ttl = self.kernel.config().confirm_ttl_ms;
            return Some(crate::rsi::join::contribute::card::confirm_request(
                a, session, ttl,
            ));
        }
        let (tool, input, gate, turn_id) = nodes.iter().find_map(|(_, n)| match &n.body {
            Body::ToolCall {
                tool,
                input,
                correlation_id: Some(c),
                gate,
                ..
            } if *c == a.correlation_id => Some((tool, input, gate, n.turn_id.clone())),
            _ => None,
        })?;
        let decision = gate
            .as_ref()
            .and_then(|g| g.decision.clone())
            .unwrap_or_default();
        let mut req = super::answer::offer(ConfirmRequest {
            needs_proof: false,
            needs_fresh_proof: false,
            proof: None,
            correlation_id: a.correlation_id.clone(),
            session_id: session.session_id.clone(),
            execution_id: a.execution_id.clone(),
            turn_id,
            tool: tool.clone(),
            input: input.clone(),
            resource: a.resource.clone(),
            reason: decision.reason,
            by: OPERATOR.into(),
            requested_at_ms: a.planned_at_ms,
            expires_at_ms: crate::ask::expiry_of(
                a,
                self.ask_ttl_ms(&session.session_id, session.task.is_some()),
            ),
            floor: decision.floor,
            budget: None,
            task: crate::task::task_ref(session),
            change: crate::task_graph::tools::change_of(&self.store, tool, input),
            options: Vec::new(),
            may_answer: None,
            preview: self.tools.preview(
                session.dir.as_deref(),
                tool,
                input,
                (&a.correlation_id, a.planned_at_ms),
            ),
            grant_offer: self.grant_offer_of(session, tool, input, gate.as_deref()),
            plain: None,
        });
        let display = self.display_question(&req);
        req.plain = self.plain_of(&display, nodes);
        Some(req)
    }

    /// An open budget question, as the confirm it is (theseus-0sg): its
    /// execution reached the spend limit and waits for the operator. The
    /// figures are the execution's now.
    fn budget_confirm(&self, q: &Action, session: &SessionRecord) -> Option<ConfirmRequest> {
        use theseus_kernel::micros_to_usd as usd;
        let e = self.kernel.execution(&q.execution_id).ok()??;
        let b = &e.budget;
        let needed = usd(b.question_needs_micros);
        // What the limit counts: a conversation's spend in its window (issue 75).
        let spent = self.kernel.limit_spent(&e);
        let call = (q.proposal.as_ref())
            .map(|p| p.args["call"].clone())
            .unwrap_or_default();
        let raise = crate::named_sum::Raise::of_call(&call);
        let mut input = json!({"spent_usd": usd(spent), "limit_usd": usd(b.limit_micros), "needed_usd": needed});
        if let Some(r) = &raise {
            input["call"] = json!({"raise": r});
        }
        Some(super::answer::offer(ConfirmRequest {
            needs_proof: false,
            needs_fresh_proof: false,
            proof: None,
            correlation_id: q.correlation_id.clone(),
            session_id: session.session_id.clone(),
            execution_id: e.id.clone(),
            turn_id: budget_turn(q),
            tool: BUDGET_TOOL.into(),
            input,
            resource: None,
            reason: crate::turn::budget_question(
                &crate::turn::asker(session, raise.is_some()),
                spent,
                b.limit_micros,
                b.question_needs_micros,
                crate::turn::Kept {
                    reserved: b.reserved_micros,
                    unknown: b.held_unknown_micros,
                },
                &call,
            ),
            by: OPERATOR.into(),
            requested_at_ms: q.planned_at_ms,
            expires_at_ms: 0,
            floor: false,
            budget: Some(theseus_protocol::BudgetAsk {
                spent_usd: usd(spent),
                limit_usd: usd(b.limit_micros),
                needed_usd: needed,
                lifetime_usd: session.cost_usd,
                go_on_usd: raise.map(|r| usd(r.to_micros)),
            }),
            task: crate::task::task_ref(session),
            change: None,
            options: Vec::new(),
            may_answer: None,
            preview: None,
            grant_offer: None,
            plain: None,
        }))
    }

    /// A card's question as the operator sees it, from its action and, for a
    /// tool call, the `ToolCall` node its card names (theseus-q4v): one read
    /// by key, not a transcript.
    pub fn question_request(
        &self,
        q: &Action,
        node_id: Option<&str>,
    ) -> Result<Option<ConfirmRequest>> {
        let Some(rec) = self.store.get_session::<SessionRecord>(&q.session_id)? else {
            return Ok(None);
        };
        if q.tool == BUDGET_TOOL {
            return Ok(self.budget_confirm(q, &rec));
        }
        if !has_call(q) {
            return Ok(self.confirm_request(q, &rec, &[]));
        }
        let Some(id) = node_id else {
            return Ok(None);
        };
        let node = self
            .store
            .inner()
            .latest_by_key(theseus_store::kinds::NODE, id)?
            .map(|r| r.decode::<Node>())
            .transpose()?;
        Ok(node.and_then(|n| self.confirm_request(q, &rec, &[(0, n)])))
    }

    /// A session's questions for the operator: its budget question, then its
    /// tool calls waiting for approval.
    pub fn pending_confirms(&self, session_id: &str) -> Result<Vec<ConfirmRequest>> {
        let Some(rec) = self.store.get_session::<SessionRecord>(session_id)? else {
            return Ok(vec![]);
        };
        let pending = self.kernel.pending_confirms()?;
        let nodes = self.asking_nodes(
            session_id,
            pending.iter().filter(|a| a.session_id == session_id),
        )?;
        Ok(self.confirms_of(&pending, &rec, &nodes))
    }

    /// The questions in `pending` (`Kernel::pending_confirms`) that one
    /// session asks. `nodes` holds their calls and those calls' messages
    /// (`asking_nodes`).
    pub(super) fn confirms_of(
        &self,
        pending: &[Action],
        session: &SessionRecord,
        nodes: &[(u64, Node)],
    ) -> Vec<ConfirmRequest> {
        pending
            .iter()
            .filter(|a| a.session_id == session.session_id)
            .filter_map(|a| self.confirm_request(a, session, nodes))
            .collect()
    }

    /// Each execution's questions in brief (theseus-in3), from `pending`
    /// (`Kernel::pending_confirms`, a budget question first). A tool call's
    /// reason and floor are the gate's, on its node, so each session with one
    /// waiting has those calls read once, from its newest tool calls and never
    /// the whole conversation (`card_nodes`, issue 150); `known` is a read
    /// already made.
    pub(crate) fn pending_by_execution(
        &self,
        pending: &[Action],
        known: Option<(&str, &[(u64, Node)])>,
    ) -> BTreeMap<String, Vec<PendingConfirm>> {
        let ttl = self.kernel.config().confirm_ttl_ms;
        let mut read: BTreeMap<String, Vec<(u64, Node)>> = BTreeMap::new();
        let mut out: BTreeMap<String, Vec<PendingConfirm>> = BTreeMap::new();
        for a in pending {
            let (decision, turn) = match (a.tool == BUDGET_TOOL, known) {
                (true, _) => (None, None),
                (false, Some((sid, nodes))) if sid == a.session_id => {
                    call_of(nodes, &a.correlation_id)
                }
                (false, _) => {
                    let nodes = read.entry(a.session_id.clone()).or_insert_with(|| {
                        let asks = pending.iter().filter(|x| x.session_id == a.session_id);
                        self.card_nodes(&a.session_id, asks).unwrap_or_default()
                    });
                    call_of(nodes, &a.correlation_id)
                }
            };
            out.entry(a.execution_id.clone())
                .or_default()
                .push(crate::push::pending_of(a, decision.as_ref(), turn, ttl));
        }
        out
    }

    /// Everything waiting for the operator (`confirm.list`, what `theseus
    /// confirm` with no id lists): every session's open questions, from
    /// their plan on, the most recently active session first. One scan of the open
    /// actions; a session with a tool call waiting has that call and its message
    /// read (`asking_nodes`), never its whole conversation (issue 150).
    pub fn confirm_list(&self) -> Result<Vec<ConfirmRequest>> {
        self.confirms_listed(false)
    }

    /// `confirm_list`, which says no deadline for a call's question: it is
    /// held past its life, never expired (theseus-v2dnc), as a budget
    /// question's says none. `first_notice` keeps the time of its first notice
    /// there instead, for the list a Discord presser reads: its Details press
    /// prints that time, and the DM flow is the owner's, changed only on his
    /// word (theseus-lrc3m). The card's footer reads `confirm_request`'s own,
    /// which no list touches.
    pub(super) fn confirms_listed(&self, first_notice: bool) -> Result<Vec<ConfirmRequest>> {
        let pending = self.kernel.pending_confirms()?;
        let mut out = Vec::new();
        if pending.is_empty() {
            return Ok(out);
        }
        for rec in self.sessions_asking(&pending)? {
            let asks: Vec<&Action> = pending
                .iter()
                .filter(|a| a.session_id == rec.session_id)
                .collect();
            // Listed from its plan on, as the board shows it, though its
            // turn may still run (theseus-q5af).
            if asks.is_empty() {
                continue;
            }
            let nodes = self.asking_nodes(&rec.session_id, asks.iter().copied())?;
            out.extend(asks.into_iter().filter_map(|a| {
                let mut req = self.confirm_request(a, &rec, &nodes)?;
                if !first_notice && super::question_waits::held_past_life(a) {
                    req.expires_at_ms = 0;
                }
                Some(req)
            }));
        }
        Ok(out)
    }

    /// The sessions that have a question in `pending`, the most recently active first: the records of
    /// those sessions alone, read by id (a session with no record, or an imported one, is left out, as
    /// the walk of every live session left it). The same sessions in the same order as walking
    /// `sessions_by_activity` and keeping those with a question, without reading the rest.
    fn sessions_asking(&self, pending: &[Action]) -> Result<Vec<SessionRecord>> {
        let ids: std::collections::BTreeSet<&str> =
            pending.iter().map(|a| a.session_id.as_str()).collect();
        let mut recs = Vec::new();
        for id in ids.into_iter().filter(|id| !crate::import::is_imported(id)) {
            if let Some(r) = self.store.get_session::<SessionRecord>(id)? {
                recs.push(r);
            }
        }
        recs.sort_by(|a, b| {
            b.last_active_ms
                .max(b.created_at_unix_ms)
                .cmp(&a.last_active_ms.max(a.created_at_unix_ms))
        });
        Ok(recs)
    }

    /// Answer a confirm: bind it (approve) or decline the action, then wake the
    /// execution so the driver resumes the turn exactly where it parked.
    ///
    /// This is the one place an answer becomes a decision, for a tool call and
    /// a budget question alike, so the place rule is judged here
    /// (theseus-zmgb): an answer that does not count is refused with the
    /// reason, ledgered as `approval.refused`, and narrated, and the question
    /// keeps waiting. `by`
    /// is who answered and through what; a bare label is no known surface.
    pub fn confirm_action(
        &self,
        correlation_id: &str,
        approve: bool,
        note: Option<&str>,
        by: impl Into<Answerer>,
    ) -> Result<theseus_protocol::ActionConfirmResult> {
        self.confirm_action_with(correlation_id, approve, note, by, Rides::default())
    }

    /// `confirm_action`, with `rides`: `extra`, records for a tool call's
    /// answer's frame, a grant's row (theseus-drjs).
    ///
    /// For an `owner_ask`, `ask` is the answer that rides in the same frame
    /// (theseus-j7cje): the option's id and the META record holding the
    /// choice, which the call reads back as its result.
    #[expect(clippy::too_many_lines, reason = "shape budget: split it")]
    pub fn confirm_action_with(
        &self,
        correlation_id: &str,
        approve: bool,
        note: Option<&str>,
        by: impl Into<Answerer>,
        rides: Rides<'_>,
    ) -> Result<theseus_protocol::ActionConfirmResult> {
        let Rides {
            extra,
            ask,
            code,
            typed,
            on_card,
            grant,
        } = rides;
        let who = by.into();
        let a = self
            .kernel
            .action(correlation_id)?
            .ok_or_else(|| anyhow::anyhow!("no action {correlation_id}"))?;
        self.judge_act(
            &who,
            Act::Answer {
                action: &a,
                approve,
            },
        )?;
        // An MCP server's card is the owner's in person (issue 22).
        self.judge_mcp_card(&who, &a, approve)?;
        // So is a command run as root (lane D).
        self.judge_sudo_card(&who, &a, approve)?;
        self.judge_github_card(&who, &a, approve)?;
        // A running task's budget is money, the owner's own (issue 90).
        self.judge_budget_card(&who, &a, approve)?;
        // DEFCON's acknowledgement is the owner's own press (issue 102).
        self.judge_defcon_card(&who, &a, approve)?;
        // So is a run that sends recorded history to Jev (issue 125).
        self.judge_history_card(&who, &a, approve)?;
        // And a write of agent notes into memory (issue 127).
        self.judge_notes_card(&who, &a, approve)?;
        // And his acts by a card (`owner_acts`).
        self.judge_owner_act_card(&who, &a, approve)?;
        // And typing into a Rex pane (issue 83).
        self.judge_rex_card(&who, &a, approve)?;
        // And a change to main, before its code is looked at (build 307): a wrong place or hand spends none.
        if crate::rsi::join::contribute::card::is(&a.tool) {
            self.judge_contribute(&a, &who, approve, typed)?;
        }
        // An answer to a question whose self build ended is late: recorded, and nothing else.
        if let Some(r) = crate::rsi::pipeline::parked::late(&a, &who) {
            self.refused(
                Act::Answer {
                    action: &a,
                    approve,
                },
                &who,
                &r,
            )?;
            return Err(r.into());
        }
        let by = who.label.as_str();
        if a.state != theseus_kernel::ActionState::Planned {
            anyhow::bail!(
                "action {correlation_id} is {}, not waiting for confirmation",
                a.state.as_str()
            );
        }
        // A secret to keep takes a value, which a yes does not carry: refused
        // before the proof gate, so a code is not spent on it (issue 26).
        if approve && crate::config_change::vault_keep::is_keep(&a) {
            let r = Refusal {
                who: who.who(),
                via: who.via(),
                why: crate::config_change::vault_keep::NO_VALUE.to_string(),
            };
            self.refused(
                Act::Answer {
                    action: &a,
                    approve,
                },
                &who,
                &r,
            )?;
            return Err(r.into());
        }
        // The owner's second proof (issue 22): a question the asker marked
        // is approved on a good code or an open window of this place, and on
        // no other footing. A decline tightens and is never gated.
        if approve {
            self.proof_gate(&a, &who, code, typed)?;
        }
        // A settings question or a floor hold is not answered by words, in the
        // owner's name (after the proof gate, which says its own words first
        // for a question that needs a code).
        self.judge_typed_settings(&who, &a, approve, (typed, on_card))?;
        let via = who.via();
        if a.tool == BUDGET_TOOL {
            return self.answer_budget(&a, approve, note, by, &via);
        }
        // A question with options is answered with one of them (theseus-j7cje):
        // a plain yes chooses nothing.
        if approve && ask.is_none() && self.kind_of_action(&a) == QuestionKind::Ask {
            let other = match a.tool == theseus_protocol::work::ask::OWN_CARD {
                true => "",
                false => " (or `other --note <words>`)",
            };
            anyhow::bail!(
                "{correlation_id} is a question with options: answer it with `theseus answer \
                 {correlation_id} <number>`{other}"
            );
        }
        let kind = self.kind_of_action(&a);
        // A proposed extension's ack (M7 43a): nothing loads, and nothing
        // wakes.
        if a.tool == crate::extend::ACK {
            let answer = match approve {
                true => crate::extend::answer::Answer::Ack,
                false => crate::extend::answer::Answer::Decline(note),
            };
            let done = self.answer_extension(&a, answer, by, &via, None)?;
            self.admission.notify_waiters();
            return Ok(done);
        }
        // A security pack's promotion (M5 26a): the mode, or a declined row;
        // nothing wakes.
        if a.tool == super::packs::PROMOTE {
            return self.answer_promotion(&a, approve, note, by, &via);
        }
        // A proposed change to Theseus's settings (issue 22): the daemon
        // writes the file, or nothing; nothing wakes.
        if a.tool == crate::config_change::ACK {
            // An agent's process on the CLI or the web socket is not the owner at
            // a card: only the owner's own hand changes Theseus's settings.
            if approve && who.agent.is_some() {
                let r = Refusal {
                    who: who.who(),
                    via: who.via(),
                    why: "this changes Theseus's own settings, so only the owner answers it: \
                          press it in the DM, or answer from your own terminal"
                        .to_string(),
                };
                self.refused(
                    Act::Answer {
                        action: &a,
                        approve,
                    },
                    &who,
                    &r,
                )?;
                return Err(r.into());
            }
            let answer = match approve {
                true => crate::config_change::answer::Answer::Yes,
                false => crate::config_change::answer::Answer::No(note),
            };
            let done = self.answer_config_change(&a, answer, by, &via)?;
            self.admission.notify_waiters();
            return Ok(done);
        }
        // A joined change the owner is asked to install (issue 22): the helper
        // and the restart run off this path; nothing wakes.
        if a.tool == crate::rsi::join::root_install::ACK {
            // An agent's process on the CLI or the web socket is not the owner at this card: only the owner's own
            // hand installs a change into what Theseus runs.
            if approve && who.agent.is_some() {
                let r = Refusal {
                    who: who.who(),
                    via: who.via(),
                    why: crate::rsi::join::root_install::AGENT_REFUSAL.to_string(),
                };
                self.refused(
                    Act::Answer {
                        action: &a,
                        approve,
                    },
                    &who,
                    &r,
                )?;
                return Err(r.into());
            }
            let done = self.answer_root_install(&a, approve, note, by, &via)?;
            self.admission.notify_waiters();
            return Ok(done);
        }
        // A change of Theseus's own to send and merge, to use here, or a fault to report (issues 53, 160, 172): the answer
        // is kept, and the loop's next pass reads it; nothing is sent from here.
        if crate::rsi::join::contribute::card::is(&a.tool) {
            let chosen = ask.map(|(_, record)| record);
            let done = self.answer_contribute(&a, approve, note, (by, &via), grant, chosen)?;
            self.admission.notify_waiters();
            return Ok(done);
        }
        // The answer is one frame, a kernel transaction (theseus-jj9f): the
        // bind or the decline, the answer's row, and the wake. So no surface
        // sees the execution waiting on a question it no longer has.
        let fact = fact::answer::CallAnswered {
            action: &a,
            approve,
            note,
            by,
            via: &via,
            option: Some(match &ask {
                Some((option, _)) => option,
                None => super::answer::option_id(kind, approve),
            }),
        };
        let answered = fact::row(&fact, Some(&a.session_id), None)?;
        let proposal = match approve {
            true => Some(crate::toolrun::confirm_proposal(&self.store, &a, None)?),
            false => None,
        };
        // A declined layer-1 task change clears its proposal in the answer's
        // frame, under the task's lock (39a): the session, the task, then the
        // execution.
        let task_lock = (!approve)
            .then(|| crate::task_graph::tools::lock_for_answer(&self.store, &a))
            .flatten();
        let task_rec = self.session_rec(&a.session_id);
        let mut declined = None;
        // A hold's yes is the owner's word for that one hold (issue 28): kept for the call
        // before the wake can start the continuation that runs it. The guard drops it unless the
        // confirm is bound below: an error, a panic unwinding through the frame, or an early
        // return all let go of it.
        // DEFCON's acknowledgement keeps its yes the same way (issue 102): the row names who pressed.
        let keeps_yes = a.tool == crate::profile_tool::HOLD
            || a.tool == crate::defcon::ack_tool::TOOL
            || a.tool == crate::learning::backfill_tool::TOOL
            || a.tool == crate::import::notes_tool::TOOL
            || crate::owner_acts::of(&a.tool).is_some();
        let board = &self.tools.profile;
        let mut held_yes = None;
        let mut went_on = false;
        let woke = self.kernel.frame(&[&a.execution_id], |k| {
            if task_lock.is_some() {
                if let Some((records, c)) =
                    crate::task_graph::tools::declined(&self.store, &task_rec, &a)?
                {
                    k.stage(&records)?;
                    declined = Some(c);
                }
            }
            match &proposal {
                Some(p) => {
                    // A second press leaves the first as it is while the first's confirm holds: read under the lock, by
                    // the clock the call will be held to.
                    let first = k.action(correlation_id)?.and_then(|a| a.confirm);
                    let holds = first.is_some_and(|c| !c.expired(k.now_ms()));
                    if keeps_yes && holds && board.has_yes(correlation_id) {
                        anyhow::bail!("{correlation_id} is already approved, and about to run");
                    }
                    let until = k.bind_confirm(correlation_id, OPERATOR, p)?.confirm;
                    if keeps_yes {
                        held_yes = Some(board.keep_yes_until_bound(
                            correlation_id,
                            &a.session_id,
                            &a.execution_id,
                            &who,
                            until.map_or(0, |c| c.expires_at_ms),
                        ));
                    }
                }
                None => {
                    k.decline_action(
                        correlation_id,
                        OPERATOR,
                        note.unwrap_or("the operator declined"),
                    )?;
                    // An asker who went on hears that too (`ask::goes_on`).
                    let wake = theseus_kernel::wake_id(correlation_id);
                    let said = format!(
                        "he answers your question with no: {}",
                        note.unwrap_or("nothing more")
                    );
                    k.word_wake(&a.execution_id, &wake, &said, by)?;
                }
            }
            k.stage(std::slice::from_ref(&answered))?;
            k.stage(extra)?;
            if let Some((_, record)) = &ask {
                k.stage(std::slice::from_ref(record))?;
                if crate::ask::reaches(k, &a, record)? {
                    went_on = true;
                    return Ok(true);
                }
            }
            // The wake is its own part: one that cannot happen (the
            // execution ended) takes back nothing else.
            let why = if approve { "confirmed" } else { "declined" };
            let woke = k
                .frame(&[&a.execution_id], |k| k.wake(&a.execution_id, why))
                .is_ok();
            Ok(woke)
        });
        let woke = woke?;
        if let (true, Some(p)) = (went_on, &proposal) {
            crate::ask::settled(&self.kernel, &a, p);
        }
        // The confirm is bound: the yes stays for the call.
        held_yes
            .into_iter()
            .for_each(crate::profile_tool::KeptYes::bind);
        drop(task_lock);
        if let Some(c) = &declined {
            crate::fact::task_graph::announce(&task_rec, "change_declined", c);
        }
        // Its row rode in the answer's frame; the rest is said now.
        let rec = self.session_rec(&a.session_id);
        rec.announce(&fact);
        if woke {
            rec.record(&fact::answer::WokenByAnswer { approve });
        }
        self.card_closed(
            correlation_id,
            Closed {
                note: ask
                    .as_ref()
                    .map(|(option, _)| crate::ask::answered_line(&a, option, note)),
                ..Closed::new(
                    match (approve, ask.is_some()) {
                        (_, true) => "answered",
                        (true, _) => "approved",
                        _ => "declined",
                    },
                    Some(by),
                )
            },
        );
        self.admission.notify_waiters();
        Ok(theseus_protocol::ActionConfirmResult {
            correlation_id: correlation_id.into(),
            approved: approve,
            session_id: a.session_id,
            execution_id: a.execution_id,
            resumes: true,
        })
    }

    /// A question closed: its card's settle goes to the outbox (theseus-q4v).
    pub(crate) fn card_closed(&self, question: &str, mut how: Closed) {
        // An approval that rested on the owner's second proof says which footing
        // it went through (issue 22): a fresh code, or the proof given earlier.
        if how.how == "approved" && how.note.is_none() {
            how.note = self.proofs.footing_kept(question).map(|f| f.note());
        }
        if let Err(e) = self.outbox.closed(question, how) {
            tracing::warn!(error = %format!("{e:#}"), question, "the card's settle was not written");
        }
        self.wait_over(question);
    }

    /// The driver's tick (theseus-830): the questions are read once after
    /// the start, and then only once the earliest may have expired
    /// (`question_due`), never by the executions the tick reads. Returns
    /// how many expired.
    pub fn expire_questions_if_due(&self) -> usize {
        // The same tick pings the owner's DM for a question that waited, and
        // reminds of one at half its life (theseus-j7cje).
        self.tick_questions();
        let now = self.kernel.now_ms();
        let due = self
            .tools
            .question_due
            .load(std::sync::atomic::Ordering::SeqCst);
        if now < due {
            return 0;
        }
        self.expire_questions(now)
    }

    /// Expire each call's question nobody answered by `now` (theseus-830):
    /// the time its card and `confirm.list` give, its plan's time and
    /// `[kernel] confirm_ttl_secs`. A budget question holds until it is
    /// answered. Then the earliest one still waiting is when the driver
    /// reads them again. Returns how many expired.
    pub fn expire_questions(&self, now: u64) -> usize {
        use std::sync::atomic::Ordering::SeqCst;
        // Raised first: a question asked while these are read lowers it
        // again, so none is missed.
        self.tools.question_due.store(u64::MAX, SeqCst);
        // A hold's yes nobody took goes an hour after its confirm (issue 28).
        self.tools.profile.prune_yes(now);
        let pending = match self.kernel.pending_confirms() {
            Ok(p) => p,
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "the questions could not be read for their expiry");
                self.tools.question_due.fetch_min(now + 60_000, SeqCst);
                return 0;
            }
        };
        self.forget_noticed(&pending);
        let mut next = u64::MAX;
        let mut expired = 0;
        // A budget question holds until it is answered; so does a self change waiting to be
        // published (issue 53), and one to contribute (issue 160): nothing answers it by time.
        let holds = |t: &str| t == BUDGET_TOOL || crate::rsi::join::contribute::card::is(t);
        // The time he held everything is no question's time: one from before has an hour more.
        let held = self.work_held().until_ms;
        for a in pending.iter().filter(|a| !holds(&a.tool)) {
            // A routine's run waits its run deadline, not the confirm lifetime
            // (theseus-52tut).
            let ttl = self.ask_ttl_ms(&a.session_id, self.is_task_session(&a.session_id));
            let mut due = crate::ask::expiry_of(a, ttl);
            if a.planned_at_ms < held {
                due = due.max(held + 3_600_000);
            }
            if due > now {
                next = next.min(due);
                continue;
            }
            // Past a routine run's deadline the call is dropped with a notice
            // and the run goes on, or returns to its schedule (`routines_tick`).
            if self.queue_if_routine(a) {
                continue;
            }
            // A call's question is told about and held, never declined
            // (theseus-v2dnc): the next notice is a life later.
            // The one exception is a session that was retired
            // (theseus-x29x3): no one is left to answer its question, so it
            // ends here instead of being noticed at every further life, by
            // the decline that also releases any reservation it holds.
            // Nor for a wake whose own time has passed (build 325): a question about a full disk stood there for a day after the
            // disk had room.
            let moot = crate::wake::moot_at(a);
            next = next.min(moot.filter(|t| *t > now).unwrap_or(u64::MAX));
            let ended = if moot.is_some_and(|t| t <= now) {
                self.decline_expired(a, ttl, MOOT)
            } else if super::question_waits::held_past_life(a) {
                if !self.session_retired(&a.session_id) {
                    next = next.min(self.question_waits_or_soon(a, ttl, now));
                    continue;
                }
                self.decline_expired(a, ttl, "its session was retired")
            } else {
                self.expire_question(a, ttl)
            };
            match ended {
                Ok(()) => expired += 1,
                Err(e) => {
                    tracing::warn!(error = %format!("{e:#}"), correlation_id = %a.correlation_id, "a question nobody answered could not end");
                    next = next.min(now + 60_000);
                }
            }
        }
        self.tools.question_due.fetch_min(next, SeqCst);
        expired
    }

    /// One question's expiry: the decline, its row, and the wake in one
    /// frame, as an answer's are (theseus-jj9f); then its clients hear it,
    /// and its card settles `expired`.
    fn expire_question(&self, a: &Action, ttl_ms: u64) -> Result<()> {
        // A question with options applies its default, or says no one answered.
        if a.tool == crate::ask::OWNER_ASK {
            return self.expire_ask(a);
        }
        // A proposed extension's ack: declined by expiry, waking nothing.
        if a.tool == crate::extend::ACK {
            let why = format!("nobody answered within {}", fact::answer::within(ttl_ms));
            let answer = crate::extend::answer::Answer::Expired(&why);
            self.answer_extension(a, answer, EXPIRY, EXPIRY, None)?;
            return Ok(());
        }
        if a.tool == super::packs::PROMOTE {
            let why = format!("nobody answered within {}", fact::answer::within(ttl_ms));
            self.answer_promotion(a, false, Some(&why), EXPIRY, EXPIRY)?;
            return Ok(());
        }
        if a.tool == crate::config_change::ACK {
            let why = format!("nobody answered within {}", fact::answer::within(ttl_ms));
            let answer = crate::config_change::answer::Answer::Expired(&why);
            self.answer_config_change(a, answer, EXPIRY, EXPIRY)?;
            return Ok(());
        }
        if a.tool == crate::rsi::join::root_install::ACK {
            let why = format!("nobody answered within {}", fact::answer::within(ttl_ms));
            self.answer_root_install(a, false, Some(&why), EXPIRY, EXPIRY)?;
            return Ok(());
        }
        let why = format!("nobody answered within {}", fact::answer::within(ttl_ms));
        self.decline_expired(a, ttl_ms, &why)
    }

    /// A call declined by expiry with `why` (the model reads `Not run: <why>,
    /// so the request expired`): the frame, the wake, the announce and the
    /// card's settle. A routine's run uses it to drop a call outside its grant.
    pub(super) fn decline_expired(&self, a: &Action, ttl_ms: u64, why: &str) -> Result<()> {
        let fact = fact::answer::QuestionExpired {
            action: a,
            waited_ms: ttl_ms,
        };
        let row = fact::row(&fact, Some(&a.session_id), None)?;
        // An expired layer-1 change clears its proposal in this frame, as a
        // decline does, under the task's lock (theseus-ext.10).
        let task_lock = crate::task_graph::tools::lock_for_answer(&self.store, a);
        let task_rec = self.session_rec(&a.session_id);
        let mut cleared = None;
        self.kernel.frame(&[&a.execution_id], |k| {
            if task_lock.is_some() {
                cleared = crate::task_graph::tools::expired(&self.store, &task_rec, a)?;
            }
            if let Some((records, _)) = &cleared {
                k.stage(records)?;
            }
            k.decline_action(&a.correlation_id, EXPIRY, why)?;
            k.stage(std::slice::from_ref(&row))?;
            // The wake is its own part, as an answer's: one that cannot
            // happen (the execution ended) takes back nothing else.
            let _ = k.frame(&[&a.execution_id], |k| k.wake(&a.execution_id, "expired"));
            Ok(())
        })?;
        drop(task_lock);
        if let Some((_, c)) = &cleared {
            crate::fact::task_graph::announce(&task_rec, "change_expired", c);
        }
        self.session_rec(&a.session_id).announce(&fact);
        let (how, note) = match why {
            MOOT => ("withdrawn", MOOT.to_string()),
            _ => ("expired", fact::answer::within(ttl_ms)),
        };
        self.card_closed(
            &a.correlation_id,
            Closed {
                note: Some(note),
                ..Closed::new(how, None)
            },
        );
        self.admission.notify_waiters();
        Ok(())
    }

    /// An `owner_ask` nobody answered in its life (theseus-j7cje): the confirm
    /// is bound by the clock, in one frame with the expiry's row, the META
    /// record that says so, and the wake. The call then reads the record
    /// back: the default applied, or no one answered.
    fn expire_ask(&self, a: &Action) -> Result<()> {
        let life = crate::ask::life_of(a).unwrap_or(self.kernel.config().confirm_ttl_ms);
        let fact = fact::answer::QuestionExpired {
            action: a,
            waited_ms: life,
        };
        let row = fact::row(&fact, Some(&a.session_id), None)?;
        let record = crate::ask::AskAnswer {
            option: String::new(),
            note: None,
            by: EXPIRY.into(),
            at_ms: self.kernel.now_ms(),
            expired: true,
        }
        .record(&a.correlation_id)?;
        let proposal = crate::toolrun::confirm_proposal(&self.store, a, None)?;
        let mut went_on = false;
        self.kernel.frame(&[&a.execution_id], |k| {
            k.bind_confirm(&a.correlation_id, OPERATOR, &proposal)?;
            went_on = crate::ask::reaches(k, a, &record)?;
            k.stage(&[row, record])?;
            if !went_on {
                let _ = k.frame(&[&a.execution_id], |k| k.wake(&a.execution_id, "expired"));
            }
            Ok(())
        })?;
        if went_on {
            crate::ask::settled(&self.kernel, a, &proposal);
        }
        self.session_rec(&a.session_id).announce(&fact);
        self.card_closed(
            &a.correlation_id,
            Closed {
                note: Some(fact::answer::within(life)),
                ..Closed::new("asked_expired", None)
            },
        );
        self.admission.notify_waiters();
        Ok(())
    }

    /// The one judgment of every approval-like act (theseus-sgh): an answer
    /// to a waiting call (the spend reset among them), a "should have asked"
    /// press, its undo, a trust, and a publish.
    ///
    /// Each but the press takes the place rule: the owner, from a private
    /// place (`places::owner_in_private`, theseus-zmgb). A press only makes
    /// calls ask, so any known surface may make one. Who asks is not traced
    /// (theseus-zmgb): the CLI refuses these acts inside a Theseus job, a
    /// speed bump, and L1, whose view has no route to the daemon, is the
    /// boundary.
    ///
    /// A refusal is ledgered as `approval.refused` (who, through what, and
    /// why) and narrated, and it is the error, a `Refusal`. Nothing else
    /// changes.
    pub(crate) fn judge_act(&self, who: &Answerer, act: Act<'_>) -> Result<()> {
        let verdict = match act {
            Act::Tighten { .. } => {
                who.unknown().map_or(Ok(()), Err)
            }
            Act::SelfResume {
                from_job: Some(job),
            } => Err(format!(
                "it came from a Theseus job's shell (THESEUS_SESSION={job}), and only the owner \
                 resumes self-improvement, from their own shell, the web UI, or their own account \
                 on a bound transport"
            )),
            // Only the owner, from any place (theseus-pw1q.2, the owner's call
            // of 2026-10-10): a halt is anyone's, anywhere; a resume the owner's.
            Act::SelfResume { from_job: None } => {
                crate::places::owner_anywhere(who, &self.runner.place_rule, &self.cfg).map(|_| ())
            }
            // The backlog's drop and move (theseus-pw1q.7): the owner's word, as the resume is.
            Act::SelfBacklog {
                from_job: Some(job),
                ..
            } => Err(format!(
                "it came from a Theseus job's shell (THESEUS_SESSION={job}), and only the owner \
                 reorders, drops, retries or unpauses the self backlog, from their own shell, the web UI, or their \
                 own account on a bound transport"
            )),
            Act::SelfBacklog { from_job: None, .. } => {
                crate::places::owner_anywhere(who, &self.runner.place_rule, &self.cfg).map(|_| ())
            }
            // A narrower policy for the hands (theseus-pw1q.15): an IAM change,
            // the owner's from a private place, as an answer is.
            Act::SelfNarrow {
                from_job: Some(job),
                ..
            } => Err(format!(
                "it came from a Theseus job's shell (THESEUS_SESSION={job}), and only the owner \
                 changes a hand role's policy, from their own shell, the web UI, or their own \
                 account in a private place"
            )),
            // The owner's veto of a self-join (theseus-pw1q.10): the resume's rule.
            Act::SelfRevert {
                from_job: Some(job),
                ..
            } => Err(format!(
                "it came from a Theseus job's shell (THESEUS_SESSION={job}), and only the owner \
                 vetoes a self-join, from their own shell, the web UI, or their own account on a \
                 bound transport"
            )),
            Act::SelfRevert { from_job: None, .. } => {
                crate::places::owner_anywhere(who, &self.runner.place_rule, &self.cfg).map(|_| ())
            }
            // A repository's instruction files (theseus-me9fc): this act
            // widens who can widen reach, so it takes the narrower rule —
            // the owner in person, with no agent's process behind the
            // connection, and on a transport a DM alone.
            // A repository's trust and a held call's override are the two
            // acts that widen what may happen on someone's word, so both
            // take the narrower rule (theseus-p5kln's keel class: the
            // override must be the owner's and nobody else's).
            Act::Trust { .. } => {
                crate::places::owner_in_person(who, &self.runner.place_rule, &self.cfg)
            }
            Act::UndoAllow { .. } => crate::places::owner_in_person_of(
                who,
                &self.runner.place_rule,
                &self.cfg,
                "a held call is let past its hold by the owner alone: the hold is there because \
                 the call would lose something that nothing holds a copy of",
                "a held call's override is given",
            ),
            // A job's stop: the owner from any channel, a shared place's too.
            Act::Stop { .. } => {
                crate::places::owner_anywhere(who, &self.runner.place_rule, &self.cfg).map(|_| ())
            }
            // Money and AWS are the owner's own (theseus-5rvss): an agent's
            // answer on the CLI to a question that spends or changes either
            // is refused, and the question keeps waiting.
            Act::Answer { action, .. }
                if who.agent.is_some() && crate::approval::owners_alone(&action.tool) =>
            {
                Err(
                    "this spends money or changes AWS, so only the owner answers it: press it in \
                     the DM, or answer from your own terminal"
                        .to_string(),
                )
            }
            _ => crate::places::owner_in_private(who, &self.runner.place_rule, &self.cfg),
        };
        let Err(why) = verdict else {
            // The owner's own press, in person (issue 87, D-A): a settings card of the host list,
            // AWS or a budget line, and a floor hold. Called from here, the keel's own function, so
            // no branch disconnects it without the owner (`rpc/press_card.rs`).
            if let Act::Answer { action, approve } = act {
                return self.judge_press_card(who, action, approve);
            }
            return Ok(());
        };
        let r = Refusal {
            who: who.who(),
            via: who.via(),
            why,
        };
        self.refused(act, who, &r)?;
        Err(r.into())
    }

    /// An act that does not count: ledgered with who, where, and why, and
    /// narrated. A refused answer leaves the action and its execution
    /// waiting; a refused undo leaves the tool asking.
    pub(crate) fn refused(&self, act: Act<'_>, who: &Answerer, r: &Refusal) -> Result<()> {
        let fact = fact::answer::ActRefused {
            act,
            refusal: r,
            by: &who.label,
        };
        let session = fact.session();
        self.store.append(&[fact::row(&fact, session, None)?])?;
        let rec = fact::Rec {
            narrator: &self.narrator,
            session,
            turn: None,
            to: fact::To::Everyone(&self.bus),
            store: &self.store,
        };
        rec.announce(&fact);
        Ok(())
    }

    /// Answer a budget question (theseus-0sg). Approve: the execution's spend
    /// goes back to $0 and the driver makes the waiting call; the session's
    /// lifetime cost is untouched. Decline: the question closes and the
    /// session keeps waiting on its budget, which is not a hard no; its next
    /// message asks again, or the operator cancels it or starts `/new`.
    fn answer_budget(
        &self,
        q: &theseus_kernel::Action,
        approve: bool,
        note: Option<&str>,
        by: &str,
        via: &str,
    ) -> Result<theseus_protocol::ActionConfirmResult> {
        let correlation_id = q.correlation_id.as_str();
        let raise = crate::named_sum::Raise::of_question(q);
        if let Some(r) = raise.as_ref().filter(|_| approve) {
            return self.answer_raise(q, r, note, by, via);
        }
        let stops = raise.as_ref().is_some_and(|r| r.task);
        // At twice a task's budget the question is that task's, whoever of it asked.
        let of = raise.filter(|r| r.twice).map(|r| r.of);
        let ends = of.as_ref().unwrap_or(&q.execution_id);
        // The answer and its row in one frame, a kernel transaction, as a
        // tool call's answer is (theseus-jj9f).
        let fact = fact::answer::BudgetAnswered {
            question: q,
            approve,
            note,
            by,
            via,
            option: Some(super::answer::budget_option(q, approve)),
        };
        let answered = fact::row(&fact, Some(&q.session_id), None)?;
        let reset = self.kernel.frame(&[&q.execution_id], |k| {
            let reset = match approve {
                true => Some(k.reset_budget(correlation_id, by)?),
                false => {
                    k.decline_action(
                        correlation_id,
                        by,
                        note.unwrap_or(match stops {
                            true => "the operator stopped the task",
                            false => "the operator declined the reset",
                        }),
                    )?;
                    None
                }
            };
            k.stage(std::slice::from_ref(&answered))?;
            if stops {
                // His word outlives this process: a start ends the task if this one does not come to it.
                k.stage(&[stop_intent(ends, by)?])?;
            }
            Ok(reset)
        })?;
        let rec = self.session_rec(&q.session_id);
        match reset {
            Some((e, before)) => rec.record(&fact::answer::SpendReset {
                by,
                before,
                limit: e.budget.limit_micros,
                resumed: q
                    .proposal
                    .as_ref()
                    .is_some_and(|p| !p.args["call"]["brake"].is_null()),
            }),
            None if stops => self.stop_asker(ends, by),
            None => rec.record(&fact::answer::ResetDeclined { by }),
        }
        // Its row rode in the answer's frame.
        rec.announce(&fact);
        self.card_closed(
            correlation_id,
            Closed::new(
                match (approve, stops) {
                    (true, _) => "approved",
                    (false, true) => "stopped",
                    (false, false) => "declined",
                },
                Some(by),
            ),
        );
        self.admission.notify_waiters();
        Ok(theseus_protocol::ActionConfirmResult {
            correlation_id: correlation_id.into(),
            approved: approve,
            session_id: q.session_id.clone(),
            execution_id: q.execution_id.clone(),
            resumes: approve,
        })
    }

    /// His yes to a raise (build 306): the figure he read, in one frame with his answer and, for a sum of his, the record that
    /// says so, under that task's lock as each of its writers holds it.
    fn answer_raise(
        &self,
        q: &theseus_kernel::Action,
        r: &crate::named_sum::Raise,
        note: Option<&str>,
        by: &str,
        via: &str,
    ) -> Result<theseus_protocol::ActionConfirmResult> {
        let correlation_id = q.correlation_id.as_str();
        // The sum he said with his yes is the one he gives; the suggested one is for a yes with none.
        let to = crate::named_sum::said(note, r.spent_micros)?.unwrap_or(r.to_micros);
        let fact = fact::answer::BudgetAnswered {
            question: q,
            approve: true,
            note,
            by,
            via,
            option: Some(super::answer::budget_option(q, true)),
        };
        let mut more = vec![fact::row(&fact, Some(&q.session_id), None)?];
        let _lock = self.store.lock_task(&crate::task_graph::id_from(&r.of));
        let of = self
            .kernel
            .execution(&r.of)?
            .ok_or_else(|| anyhow::anyhow!("{} is not there any more", r.of))?;
        // A pursuit's own budget follows its task's limit whoever asked, and one that waits for the same money goes on too.
        let p = crate::pursuit::read(&self.store, &of.session_id)?.filter(|p| p.is_open());
        let pursued = p.is_some();
        let waits = p.is_some_and(|p| p.asked_for.as_deref() == Some("budget"));
        if r.his || pursued {
            more.extend(crate::named_sum::set(&self.store, &of.session_id, to)?);
        }
        self.kernel
            .raise_for(correlation_id, (&r.of, to), by, more)?;
        if waits {
            self.kernel
                .frame(&[&r.of], |k| self.hold_in_frame(k, &r.of, false, by))?;
        }
        self.holds_changed();
        let rec = self.session_rec(&q.session_id);
        rec.record(&fact::answer::SpendRaised {
            by,
            to,
            above: r.above.as_deref(),
        });
        rec.announce(&fact);
        self.card_closed(correlation_id, Closed::new("approved", Some(by)));
        self.admission.notify_waiters();
        Ok(theseus_protocol::ActionConfirmResult {
            correlation_id: correlation_id.into(),
            approved: true,
            session_id: q.session_id.clone(),
            execution_id: q.execution_id.clone(),
            resumes: true,
        })
    }

    /// His no to a task's raise ends the task, off this path: a cancel waits for what it stops.
    fn stop_asker(&self, execution_id: &str, by: &str) {
        let Some(core) = self.tools.jobs.core() else {
            return;
        };
        let (id, by) = (execution_id.to_string(), by.to_string());
        tokio::spawn(async move { core.stopped_by_him(&id, &by).await });
    }
}

impl Core {
    /// End the task he stopped at its budget's card. The intent, written with his answer, goes once the task has ended.
    async fn stopped_by_him(self: &std::sync::Arc<Self>, id: &str, by: &str) {
        let open =
            (self.kernel.execution(id).ok().flatten()).is_some_and(|e| !e.state.is_terminal());
        if open {
            let below = self.cancel_tasks_under(id, by, &mut Vec::new()).await;
            if let Err(e) = below.and(self.cancel_execution(id, by).await) {
                tracing::warn!(error = %format!("{e:#}"), execution_id = %id, "a task its owner stopped was not ended");
                return;
            }
        }
        if let Err(e) = self.store.delete_meta(&format!("{STOP_PREFIX}{id}")) {
            tracing::warn!(error = %format!("{e:#}"), execution_id = %id, "a stop's intent was not cleared");
        }
    }

    /// What the driver sees to at a start before its first continuation: the tasks he had stopped end first (build 306).
    pub(crate) async fn before_any_step(self: &std::sync::Arc<Self>) {
        self.stops_left().await;
        self.plans_settled().await;
    }

    /// The tasks he stopped at their budget's card that an earlier process did not come to end. The driver ends them before it
    /// lets any continuation go, so none of them takes another step.
    pub(crate) async fn stops_left(self: &std::sync::Arc<Self>) {
        let left = theseus_store::blocking(|| {
            theseus_store::Store::latest_with_prefix(
                self.store.inner().as_ref(),
                theseus_store::kinds::META,
                STOP_PREFIX,
            )
        });
        let left = match left {
            Ok(records) => records,
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "the tasks he stopped were not read");
                return;
            }
        };
        for r in left {
            let id = (r.key.as_deref()).and_then(|k| k.strip_prefix(STOP_PREFIX));
            if let (Some(id), Ok(by)) = (id, r.decode::<String>()) {
                self.stopped_by_him(id, &by).await;
            }
        }
    }
}

impl Core {
    /// Say what following the spend limit did (theseus-3pj, the kernel's
    /// startup step 2): one log line, a narrative
    /// line per session, and `confirm.resolved` to the clients of each
    /// session whose question a raise withdrew.
    pub(crate) fn said_limits_followed(&self, followed: &[LimitFollowed]) {
        self.said_limits_followed_for(followed, None);
    }

    /// The same, for the limit `place`'s ceiling chose (step 38a), or the
    /// config's with none.
    pub(crate) fn said_limits_followed_for(&self, followed: &[LimitFollowed], place: Option<&str>) {
        let Some(first) = followed.first() else {
            return;
        };
        let proceed = followed.iter().filter(|f| f.proceeds).count();
        tracing::info!(
            limit_usd = theseus_kernel::micros_to_usd(first.to_micros),
            sessions = followed.len(),
            raised = followed
                .iter()
                .filter(|f| f.to_micros > f.from_micros)
                .count(),
            proceed,
            place,
            "open sessions follow the spend limit"
        );
        for f in followed {
            let rec = self.session_rec(&f.session_id);
            rec.record(&fact::answer::LimitChanged { followed: f, place });
            if let Some(q) = &f.withdrew {
                rec.record(&fact::answer::QuestionWithdrawn {
                    session_id: &f.session_id,
                    question: q,
                });
                // S1's stale card (theseus-3pj): the raise closed it, and the
                // card says so, whenever its binding is back.
                self.card_closed(
                    q,
                    Closed {
                        how: "withdrawn".into(),
                        by: None,
                        note: Some(format!(
                            "the spend limit was raised from {} to {}",
                            crate::narrative::dollars(f.from_micros),
                            crate::narrative::dollars(f.to_micros)
                        )),
                    },
                );
            }
        }
        if proceed > 0 {
            self.admission.notify_waiters();
        }
    }
}

/// An approval-like act, as `Core::judge_act` judges it (theseus-sgh).
#[derive(Clone, Copy)]
pub(crate) enum Act<'a> {
    /// An answer to a waiting call or a budget question.
    Answer { action: &'a Action, approve: bool },
    /// "Should have asked": the tool asks first from now on.
    Tighten { tool: &'a str },
    /// The undo of a tightening, which returns the tool to the config.
    Untighten { tool: &'a str },
    /// The owner's publish into a place (the place rule): it puts the owner's
    /// material where others read it.
    Publish { place: &'a str },
    /// An ontology write (theseus-8kk.1): guidance steers every session in
    /// its category, so a job's process that wrote it would be an injection
    /// path. `what` names the write: `guidance of topic:theseus`.
    Ontology { method: &'static str, what: &'a str },
    /// A label on a recalled node (M6 30b, `memory.label`): `wrong` keeps
    /// it out of every session's recall, so a job's process that wrote it
    /// would grade its own memory. `what` names it: `wrong on msg_…`.
    Label { what: &'a str },
    /// A label on a judgment (M5 25c, `judge.label`): the learning ledger
    /// grades Jev by it, so a job's process that wrote it would grade the
    /// judge watching it. `what` names it: `wrong on jdg_…`.
    JudgeLabel { what: &'a str },
    /// The owner's correction of a turn's routing (theseus-q31l,
    /// `route.correct`): it labels the route judgment and moves the session,
    /// so a job's process that made it would choose its own model. `what`
    /// names it: `route.v2 on turn_… (to fable)`.
    RouteCorrect { what: &'a str },
    /// A loaded extension's revoke (M7 43b, `extension.revoke`): it stops a
    /// server the owner acked, so a job's process that made it would undo
    /// the owner's word.
    Revoke { name: &'a str },
    /// One of the owner's runs over the learning ledger (M5 25d): a replay,
    /// an audit, or a backfill. Each spends money, and a backfill sends his
    /// history to Jev. `what` names it: `replay of loop.v3`.
    JudgeRun { method: &'static str, what: &'a str },
    /// A move on the ladder (M5 26a, `pack.promote`, `pack.rollback`): a
    /// job's process that could roll a pack back could silence security's
    /// notices, and one that could promote could make Jev act. `what` names
    /// it: `loop.v1 to canary 0.2`.
    Ladder { method: &'static str, what: &'a str },
    /// The import (theseus-0lrr.6, `import.episodes`, `import.erase`): a job's
    /// process that could import could plant memories, and one that could
    /// erase could take the owner's away. `what` names it: `the erase of
    /// <tag>`.
    Import { method: &'static str, what: &'a str },
    /// A session's retirement or its reopening (theseus-emqx,
    /// `session.retire`, `session.reopen`): a job's process that could retire
    /// sessions could hide the owner's conversations from the default view.
    /// `what` names it: `the retirement of ses_…`.
    Session { method: &'static str, what: &'a str },
    /// The owner clearing a label of one item (theseus-9ymz0, `content.clear`): it lets the item be recalled again and
    /// says the check was wrong, so a job's process that could would clear its own. The refusal is the row of the
    /// session the item came into. `what` names it: `Clearing injection from …`.
    Unlabel { session: &'a str, what: &'a str },
    /// An act of the owner's own from a private place, with no rule beside that one: the owner card's (a kept answer
    /// writes a line every conversation carries), and "not this" on a task. `what` names it: `not this, of the task …`.
    Owners { method: &'static str, what: &'a str },
    /// A repository's instruction files granted or revoked (theseus-me9fc,
    /// `project.trust`, `project.untrust`): a grant lets that repository's
    /// own `AGENTS.md` and `CLAUDE.md` into the system block with an
    /// instruction's authority, so it widens *who can widen reach* and takes
    /// the narrower rule, `places::owner_in_person`: the owner in person, no
    /// agent's process behind the connection, and on a transport a DM alone.
    /// `what` names it: `the trust of r:1a2b3c4d`.
    Trust { method: &'static str, what: &'a str },
    /// A routine's making, edit, pause, resume, run or deletion (theseus-pvm5c): it
    /// spends money on a schedule, so only the owner, from a private place.
    /// `what` names it: `the routine a41d04`.
    Routine { method: &'static str, what: &'a str },
    /// A watch's making (theseus-f2r2b, `watch.create`): it runs a command, reads a
    /// file or fetches a URL by itself on a timer, so a job's process that
    /// made one would schedule its own work. Only the owner, from a private
    /// place. `what` names it: `the watch "PR 123 merged?"`.
    Watch { method: &'static str, what: &'a str },
    /// The release of self-improvement's kill switch (theseus-pw1q.2,
    /// `self.resume`): only the owner turns it back on (the CLI, the web UI,
    /// or an author holding an owner handle, in any bound place:
    /// `places::owner_anywhere`), so a job's shell (`from_job`, the
    /// `THESEUS_SESSION` the CLI sends) never counts.
    SelfResume { from_job: Option<&'a str> },
    /// The self backlog's drop, move or retry (theseus-pw1q.7, `self.drop`,
    /// `self.move`, `self.retry`): the owner's word from any place, never a job's shell.
    /// `what` names the item the owner typed.
    SelfBacklog {
        method: &'static str,
        what: &'a str,
        from_job: Option<&'a str>,
    },
    /// A hand role's narrower policy (theseus-pw1q.15, `self.narrow`): an
    /// IAM change, the owner's alone from a private place, never a job's
    /// shell. `what` names the proposal or the role the owner typed.
    SelfNarrow {
        method: &'static str,
        what: &'a str,
        from_job: Option<&'a str>,
    },
    /// The owner's veto of a self-join (theseus-pw1q.10, `self.revert`): it
    /// reverts a change on main, so only the owner, from any place, and never
    /// a job's shell. `what` names the merge the owner typed.
    SelfRevert {
        what: &'a str,
        from_job: Option<&'a str>,
    },
    /// The owner's start of a task with no model turn (theseus-7oq0w,
    /// `task.start`): it spends money and runs a session, so a job's process
    /// or a shared place that started one would spend the owner's budget.
    /// `what` names it: `starting a task (Survey the north quay)`.
    Task { what: &'a str },
    /// A job's stop (`job.stop`, theseus-bglzl): from any channel Theseus
    /// trusts as the owner's, whatever place it speaks in (`owner_anywhere`).
    Stop { job: &'a str },
    /// The owner's override of a held call (theseus-p5kln, `undo.allow`): it
    /// lets a call `undo.v1` held for losing something run as it was first
    /// proposed. A route PAST a safety mechanism, so it takes the same
    /// narrower rule a repository's trust does (`places::owner_in_person`):
    /// no agent's process, and on a transport a DM with an owner alone.
    /// `what` names it: `Letting the held call hld_… run as it was first
    /// proposed`.
    UndoAllow { what: &'a str },
    /// The owner's read of the history of changes to Theseus's own settings
    /// (issue 22, `config.history`): the kept copies hold every setting and
    /// the name of every secret among them, so only the owner, from a private
    /// place, reads it. `what` names it.
    Settings { what: &'a str },
    /// A node marked wrong (theseus-2ced, `fact.retract`): it labels the node out of
    /// every recall, writes notes into sessions, and posts a card, so a job's process
    /// that made it would grade its own memory. `what` names it: `the retraction of msg_…`.
    Retract { what: &'a str },
    /// The Undo of a note that told the owner of an act done unasked (issue
    /// 57, `told.undo`): one act whatever the undo calls, judged by the
    /// general rule, the owner from a private place. `what` names it: `the
    /// undo of note out_…`.
    Told { what: &'a str },
    /// The owner's press on DEFCON's card (issue 87): an acknowledgement, or his Lock (`lock`). It clears or sets
    /// the display, and locks nothing. `what` names it.
    Defcon { what: &'a str, lock: bool },
}

impl Act<'_> {
    /// The method that makes the act, as a refusal row names it.
    pub(crate) fn method(self) -> &'static str {
        match self {
            Act::Answer { .. } => theseus_protocol::method::ACTION_CONFIRM,
            Act::Tighten { .. } => theseus_protocol::method::POLICY_TIGHTEN,
            Act::Untighten { .. } => theseus_protocol::method::POLICY_UNTIGHTEN,
            Act::Publish { .. } => theseus_protocol::method::PLACE_PUBLISH,
            Act::Ontology { method, .. } => method,
            Act::Label { .. } => theseus_protocol::method::MEMORY_LABEL,
            Act::JudgeLabel { .. } => theseus_protocol::method::JUDGE_LABEL,
            Act::RouteCorrect { .. } => theseus_protocol::method::ROUTE_CORRECT,
            Act::Revoke { .. } => theseus_protocol::method::EXTENSION_REVOKE,
            Act::JudgeRun { method, .. } => method,
            Act::Ladder { method, .. } => method,
            Act::Import { method, .. } => method,
            Act::Session { method, .. } => method,
            Act::Unlabel { .. } => theseus_protocol::method::CONTENT_CLEAR,
            Act::Owners { method, .. } | Act::Trust { method, .. } => method,
            Act::Routine { method, .. } => method,
            Act::Watch { method, .. } => method,
            Act::SelfResume { .. } => theseus_protocol::method::SELF_RESUME,
            Act::SelfBacklog { method, .. } => method,
            Act::SelfNarrow { method, .. } => method,
            Act::SelfRevert { .. } => theseus_protocol::method::SELF_REVERT,
            Act::Retract { .. } => theseus_protocol::method::FACT_RETRACT,
            Act::Task { .. } => theseus_protocol::method::TASK_START,
            Act::Stop { .. } => theseus_protocol::method::JOB_STOP,
            Act::UndoAllow { .. } => theseus_protocol::method::UNDO_ALLOW,
            Act::Settings { .. } => theseus_protocol::method::CONFIG_HISTORY,
            Act::Told { .. } => theseus_protocol::method::TOLD_UNDO,
            Act::Defcon { lock: false, .. } => theseus_protocol::method::DEFCON_ACK,
            Act::Defcon { lock: true, .. } => theseus_protocol::method::DEFCON_LOCK,
        }
    }
}

/// The gate's decision on the tool call `correlation_id` names, and the turn
/// that made it, from its node in `nodes`, a session's transcript.
pub(super) fn call_of(
    nodes: &[(u64, Node)],
    correlation_id: &str,
) -> (Option<GateDecision>, Option<String>) {
    nodes
        .iter()
        .rev()
        .find_map(|(_, n)| match &n.body {
            Body::ToolCall {
                correlation_id: Some(c),
                gate,
                ..
            } if c == correlation_id => Some((
                gate.as_ref().and_then(|g| g.decision.clone()),
                n.turn_id.clone(),
            )),
            _ => None,
        })
        .unwrap_or_default()
}

/// The turn whose model call a budget question waits on, when its proposal
/// names it (`Turn::budget_call`).
pub(crate) fn budget_turn(q: &Action) -> Option<String> {
    let turn = q.proposal.as_ref()?.args["call"]["turn_id"].as_str();
    turn.map(String::from)
}

/// The META family of his Stop at a budget's card, by the task's execution, until the task has ended.
const STOP_PREFIX: &str = "task.stop.";

fn stop_intent(execution_id: &str, by: &str) -> Result<theseus_store::NewRecord> {
    theseus_store::NewRecord::json(
        theseus_store::kinds::META,
        Some(&format!("{STOP_PREFIX}{execution_id}")),
        &by,
    )
}

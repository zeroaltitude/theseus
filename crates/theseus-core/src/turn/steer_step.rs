//! The steer (theseus-qu1lc): a person's message sent while a turn runs is
//! heard by that turn at once, and joins it at its next loop boundary
//! instead of waiting for the turn to end and running as a turn of its own.
//! The queue and the signal are `toolrun/waits/steer.rs`; this file is the
//! two ends of it in the turn.
//!
//! - The message's own turn, queued behind the running one (`steered`):
//!   before it waits in the admission queue it offers its input to the
//!   running turn. If the turn takes it, this request is answered with that
//!   turn's result, its input written once, by the turn, and never run
//!   again; if the turn ends without it, the message queues as it always
//!   did, and is offered again to a turn that another message begins before
//!   its own (`joined_or_admitted`, build 314).
//! - The running turn (`steer_in`), after a loop's tool results are written
//!   and before the next model call: it takes the messages offered, in
//!   arrival order, and writes each as the node its own turn would have
//!   written, in one frame with the `turn.steered` row. The judge's inbound
//!   point runs for each. The turn's route stays the running one: a verdict
//!   or a correction in the words applies from the next turn, as a message
//!   that arrived after the turn's route was settled always did. A message
//!   that comes during a model call waits for that call's boundary (the
//!   call is never cut), and one that comes during the turn's last call
//!   (no tool calls) runs as the next turn, as before.
//! - Meanwhile the owner's message is answered beside the turn (build 314, `beside_step.rs`): the turn writes the answer
//!   after it, and the line that says so.
//!
//! Only a person's typed input is offered: a wake, a continuation and a job's
//! completion queue as they did, and so does a task's turn, unless its input is
//! the owner's (`EventSink::owner`): the owner joins a running task through
//! the same offer (theseus-slmj1; `join_step.rs`). Nothing is matched in the
//! words: "cancel it" reaches the model, which calls `job_stop`.
//!
//! A task's inbox (issue 148, `task_message.rs`) joins at the same boundary, and at its turn's first loop:
//! another task's message, written as outside text (`inbox_in`).

use super::admission::Class;
use super::*;
use crate::at_once::Outcome;
use crate::toolrun::waits::steer::{Settled, Steered};

/// How a request that had to wait begins.
pub(crate) enum Began {
    /// It joined a running turn: that turn's result.
    Joined(Box<Result<TurnSubmitResult>>),
    /// It holds its session's turn.
    Held(TurnGuard, super::admission::Slot),
}

impl TurnRunner {
    /// A request that found no turn free: it joins the turn that runs, or waits for its own. Where another message's turn
    /// begins before its own does, it is offered to that one too, so no message waits a whole turn unheard.
    pub(crate) async fn joined_or_admitted(
        &self,
        req: &TurnRequest,
        (exec_id, wait): (&str, bool),
        class: Class,
        arrived: Instant,
        frames: &mut u64,
    ) -> Result<Began> {
        let steers = &self.tools.job_waits.steers;
        loop {
            if let Some(joined) = self.steered(req, class, arrived).await {
                return Ok(Began::Joined(Box::new(joined)));
            }
            let another = async {
                match Self::joins(req, class) {
                    true => steers.runs(&req.session.session_id).await,
                    false => std::future::pending().await,
                }
            };
            let owner = wait && req.sink.owner;
            tokio::select! {
                biased;
                held = self.admit(exec_id, arrived, wait, class, owner, frames) => {
                    let (guard, slot) = held?.ok_or_else(|| {
                        anyhow::anyhow!("execution {exec_id} is not ready for a continuation turn")
                    })?;
                    return Ok(Began::Held(guard, slot));
                }
                () = another => {}
            }
        }
    }

    /// Whether `req` is a person's typed input, or the owner's into a task (theseus-slmj1): anyone else's queues as it did.
    fn joins(req: &TurnRequest, class: Class) -> bool {
        class.is_typed(req.sink.owner) && req.prompt.is_none() && req.input.is_some()
    }

    /// A person's input that found its session's turn held: offered to that
    /// turn. `Some` is the request's answer (the running turn's result, or
    /// why it has none); `None`, it queues as before.
    pub(crate) async fn steered(
        &self,
        req: &TurnRequest,
        class: Class,
        arrived: Instant,
    ) -> Option<Result<TurnSubmitResult>> {
        let text = (req.input.as_ref()).filter(|_| Self::joins(req, class))?;
        let sid = &req.session.session_id;
        let steers = &self.tools.job_waits.steers;
        // Marked before the turn can see it: it waits for an answer that is on its way.
        let beside = (steers.get(sid))
            .filter(|_| self.answers_beside(req))
            .filter(|_| req.sink.at_once.begin());
        let offer = steers.offer(
            sid,
            Steered {
                text: text.clone(),
                attachments: req.attachments.clone(),
                author: req.author.clone(),
                owner: req.sink.owner,
                surface: req.sink.surface.clone(),
                reply_to: req.reply_to.clone(),
                arrived,
                arrival: req.sink.arrival.clone(),
                messages: req.sink.messages.clone(),
                at_once: req.sink.at_once.clone(),
            },
        )?;
        let joined = async {
            let Settled::Taken(answer) = offer.settle().await else {
                return None;
            };
            // Stored: the next request on its client's lane may run (theseus-klo2).
            crate::rpc::ordered::applied();
            Some(answer.answer().await.map_err(|why| {
                turn_error(
                    "steered",
                    sid,
                    "",
                    arrived.elapsed().as_millis() as u64,
                    anyhow::anyhow!(why),
                )
            }))
        };
        // Answered beside the turn, while it waits for it (build 314). A turn that ends without it leaves the call to
        // come to its end: his own turn may think for long.
        let answered = async {
            if let Some(steer) = &beside {
                self.answer_beside(req, steer, arrived).await;
            }
        };
        tokio::pin!(joined, answered);
        let mut settled = false;
        let r = loop {
            tokio::select! {
                biased;
                r = &mut joined => break r,
                () = &mut answered, if !settled => settled = true,
            }
        };
        if r.is_none() && !settled {
            let _ = tokio::time::timeout(super::beside_step::LIMIT, answered).await;
        }
        r
    }

    /// The loop boundary: the messages offered to this turn become its
    /// context. Nothing offered anywhere is one atomic load.
    pub(super) fn steer_in(&self, t: &mut Turn<'_>) -> Result<()> {
        let steers = &self.tools.job_waits.steers;
        if !steers.any() {
            return Ok(());
        }
        let Some(steer) = steers.get(t.tc.session_id) else {
            return Ok(());
        };
        let taken = steer.take();
        if taken.is_empty() {
            return Ok(());
        }
        let (sid, turn_id) = (t.tc.session_id, t.tc.turn_id);
        let mut records = Vec::new();
        let mut nodes = Vec::new();
        let mut waited_ms = 0;
        let mut brought = Vec::new();
        let mut owing = super::midturn_step::Owing::default();
        let mut read = Vec::new();
        let mut shown = Vec::new();
        for m in taken.messages() {
            let files = self.accept_files(t, m.attachments.clone());
            let names = files.iter().map(|a| a.name.clone()).collect();
            let who = (m.arrival.as_deref(), &*m.at_once);
            if let Some((a, his)) = self.his_words(sid, who, &m.text, names)? {
                records.extend(his);
                shown.push((m.at_once.clone(), a));
            }
            let mut node = Node::user_with(sid, Some(turn_id), &m.author, &m.text, files);
            node.surface.clone_from(&m.surface);
            records.push(node.record()?);
            records.extend(Self::mark_with(&node, m.arrival.as_deref(), sid));
            records.extend(Self::person_with(t, m.arrival.as_deref()));
            records.extend(crate::taken::records(&m.messages, &node.id));
            if let Some(id) = &m.reply_to {
                records.extend(crate::recall::cite::origin_record(&node.id, "discord", id));
                t.reply_to = Some(id.clone());
            }
            waited_ms = waited_ms.max(m.arrived.elapsed().as_millis() as u64);
            match m.at_once.take() {
                // What he has read, right after what he wrote.
                Outcome::Said { node: said, more } => {
                    let said = Node {
                        turn_id: Some(turn_id.into()),
                        ..*said
                    };
                    records.push(said.record()?);
                    records.push(crate::answered::end(sid, &said.id));
                    owing.answered += 1;
                    read.push(said.id.clone());
                    owing.more.extend(more.then_some(m.text.as_str()));
                }
                Outcome::Brought { parts, rest } => {
                    for p in &parts {
                        records.extend(p.written(sid, turn_id)?);
                    }
                    brought.push((parts, rest && m.owner, &m.text));
                }
                Outcome::Nothing => {}
                // The owner's message is owed an answer now, not at the turn's end (issue 84).
                Outcome::Unanswered if m.owner => {
                    owing.open.push(&m.text);
                }
                Outcome::Unanswered => {}
            }
            nodes.push((node, m.author.clone(), m.owner, m.arrival.clone()));
        }
        for (parts, rest, text) in &brought {
            for p in parts {
                owing.brought(p, *rest || parts.len() > 1);
            }
            owing.open.extend(rest.then_some(text.as_str()));
        }
        steer.wrote(read);
        let note = owing
            .text(t, false)
            .map(|text| super::midturn_step::note(t, &text));
        let ids: Vec<String> = nodes.iter().map(|(n, ..)| n.id.clone()).collect();
        if let Some(n) = &note {
            records.push(n.record()?);
        }
        // The row and the nodes are one frame: written together or not at
        // all, so a crash leaves each message delivered once or not yet.
        let fact = fact::steer::TurnSteered {
            nodes: &ids,
            loop_index: t.loops,
            waited_ms,
        };
        records.push(t.tc.rec().row(&fact)?);
        t.tc.store.append(&records)?;
        for (slot, a) in &shown {
            self.his_words_posted(slot, Some(a));
        }
        t.announce_fact(&fact);
        t.heard.owes(&owing);
        taken.written(&steer);
        if let Some(n) = &note {
            t.tc.node_written(n);
        }
        if t.tc.task.is_some() {
            steers.join(sid, u32::try_from(nodes.len()).unwrap_or(u32::MAX));
        }
        for (node, author, owner, arrival) in &nodes {
            if !*owner {
                // Another person's words in the turn: what the owner's message
                // that started it may do in chat ends here (issue 76).
                self.tools.chat_acts.others_joined(sid, turn_id);
            }
            t.tc.node_written(node);
            Self::exchange_heard(t, node, arrival.as_deref(), true);
            self.inbound_point(t, node, author, true);
            let kind = self.message_kind(sid, *owner);
            self.content_message(sid, node, kind, "operator steer");
        }
        Ok(())
    }

    /// Whether a task's inbox holds a message it has not read: its turn has a loop to make for it.
    pub(super) fn inbox_waits(t: &Turn<'_>) -> anyhow::Result<bool> {
        if t.tc.task.is_none() {
            return Ok(false);
        }
        Ok(!crate::task_message::pending(t.tc.store, t.tc.session_id)?.is_empty())
    }

    /// A task's loop boundary (and its turn's first loop): the messages in its inbox become nodes of its
    /// session, each with its read mark, in one frame with the `task.message_read` row. Nothing pending is one
    /// scope read; a session that is no task reads nothing.
    pub(super) fn inbox_in(&self, t: &mut Turn<'_>) -> anyhow::Result<()> {
        if t.tc.task.is_none() {
            return Ok(());
        }
        let (sid, turn_id) = (t.tc.session_id, t.tc.turn_id);
        let waiting = crate::task_message::pending(t.tc.store, sid)?;
        if waiting.is_empty() {
            return Ok(());
        }
        let mut records = Vec::new();
        let mut nodes = Vec::new();
        for m in &waiting {
            let (node, r) = crate::task_message::delivered(sid, turn_id, m)?;
            records.extend(r);
            records.push(crate::exchange::cause::of_message(t.tc.store, &node.id, m)?);
            nodes.push(node);
        }
        let ids: Vec<String> = waiting.iter().map(|m| m.id.clone()).collect();
        let fact = crate::fact::task_message::TaskMessageRead {
            messages: &ids,
            loop_index: t.loops,
        };
        records.push(t.tc.rec().row(&fact)?);
        t.tc.store.append(&records)?;
        t.announce_fact(&fact);
        // Another party's words in the turn: what the owner's message that started it may do in chat ends here
        // (issue 76), as for a steer from someone else.
        self.tools.chat_acts.others_joined(sid, turn_id);
        for node in &nodes {
            t.tc.node_written(node);
        }
        // A model's words entering this session: judged as a report is, injection included.
        self.content_nodes(
            sid,
            &nodes,
            crate::content::ItemKind::TaskReport,
            "task message",
        );
        Ok(())
    }
}

//! The turn's reply as an outbox post (theseus-q4v), apart from `turn.rs` for
//! the shape budget's file ceiling: each loop's text and its footer, to where
//! the turn was answered (`answer_at`, a thread's turn spoken in the owner's
//! DM, theseus-sjzm), else its session's place, else where a wake was set.

use theseus_protocol::planning::{of_steps, Planned, Step};

use super::*;

impl TurnRunner {
    /// The turn's reply as an outbox post, when its session posts somewhere
    /// (theseus-q4v): each loop's text, by node, and what its footer says.
    /// It rides in the frame that ends the turn, so a turn that ended has its
    /// reply written, whether or not a binding is connected.
    pub(super) fn stage_reply(&self, t: &Turn<'_>, result: &TurnSubmitResult) -> Result<()> {
        // What the reply answers: the wakes and reports this turn took. The
        // retry of a turn that failed before its reply took none, since the
        // first took them, and their nodes are still unanswered in the
        // session: it frames its reply from those, and finds the target the
        // take kept (theseus-4lx).
        let (mut wakes, mut reports) = (t.wakes.clone(), t.woke_by.clone());
        let mut retried = false;
        if wakes.is_empty() && reports.is_empty() {
            (wakes, reports) = Self::unread_relays(t)?;
            retried = !wakes.is_empty() || !reports.is_empty();
        }
        // A wake's turn in a session its place has moved on from (`/new`)
        // still answers where the wake was set (DD8).
        let Some(target) = t
            .answer_at
            .clone()
            .or_else(|| self.outbox.target(t.tc.session_id))
            .or_else(|| t.wake_target.clone())
            .or_else(|| {
                retried
                    .then(|| self.outbox.wake_target(t.tc.session_id))
                    .flatten()
            })
        else {
            return Ok(());
        };
        // Where Jev filed the session, when its judgment had landed by now
        // (theseus-xzxqv); else it comes as a notice when it does.
        let filed = self.judge.take_filed(crate::judge::offer::Waiting {
            turn: t.tc.turn_id,
            session: t.tc.session_id,
            execution: t.tc.execution_id,
            target: &target,
        });
        let footer = TurnSubmitResult {
            output: String::new(),
            trace: None,
            later: None,
            filed,
            planned: None,
            ..result.clone()
        };
        let mut body = json!({
            "kind": "reply",
            "turn_id": result.turn_id,
            "loops": Self::posted_loops(t),
            "result": footer,
            "reply_to": t.reply_to,
        });
        // Which of its loops are planning (issue 153): decided here, once, so a place that folds it, now or
        // after a restart, folds what every other surface does.
        if let Some(p) = &result.planned {
            body["planning"] = json!(p.loops);
        }
        if !wakes.is_empty() {
            body["wakes"] = json!(wakes);
        }
        if !reports.is_empty() {
            body["reports"] = json!(reports);
        }
        // A message the re-ask check withdrew after it streamed: the place's copy reads that it was (issue 73).
        if let Some(held) = t.reask.withdrawn() {
            body["withdrawn"] = json!([held]);
        }
        if let Some(brief) = self.offer_for(t, &target) {
            body["offer"] = json!({"brief": brief});
        }
        let (post, records) =
            self.outbox
                .stage(t.tc.session_id, t.tc.execution_id, &target, body)?;
        for r in records {
            t.tc.store.defer(r)?;
        }
        t.tc.posts.lock().unwrap().push(post);
        Ok(())
    }

    /// The loops of the turn whose words the place gets (theseus-emqbm).
    ///
    /// A loop that answered a harness nudge answered the harness, not the
    /// person: he did not ask, so he gets no answer, and the words stay in
    /// the session's nodes for the history and the inspector. **The floor:
    /// the turn's last words always go out**, whatever prompted them. A turn
    /// nudged at its close and ended by the answer to that nudge is reachable
    /// (`close_out_step`'s doubt and `nudge_step`'s stop nudge both fire on a
    /// loop that made no tool calls, and the loop they buy can end the turn),
    /// and silence there is the other half of this release's complaint. What
    /// keeps those last words from reading as a reply to the harness is the
    /// nudge's own last sentence (`content::NOT_FOR_THE_PERSON`).
    fn posted_loops(t: &Turn<'_>) -> Vec<(u32, String)> {
        let last = t.said.last().map(|(i, _)| *i);
        t.said
            .iter()
            .filter(|(i, _)| Some(*i) == last || !t.nudge_answers.contains(i))
            .cloned()
            .collect()
    }

    /// Whether loop `i`'s answer is planning, once the turn writes anything after it (issue 153): the rule's own word,
    /// over the turn so far, this answer, and words to come. Told with the answer, before its tools run.
    pub(super) fn plans(t: &Turn<'_>, resp: &ModelResponse, i: u32) -> bool {
        let uses = resp.tool_uses();
        if uses.is_empty() || resp.text.trim().is_empty() {
            return false;
        }
        let Ok(nodes) = t.tc.store.transcript(t.tc.session_id) else {
            return false;
        };
        let so_far = nodes
            .iter()
            .map(|(_, n)| n)
            .filter(|n| n.turn_id.as_deref() == Some(t.tc.turn_id))
            .filter_map(|n| crate::planning::step_of(n));
        let answer = |loop_index| Step::Answer {
            loop_index,
            text: true,
        };
        let calls = uses.iter().map(|u| Step::Call {
            loop_index: i,
            tool: &u.name,
        });
        let steps = so_far.chain([answer(i)]).chain(calls);
        of_steps(steps.chain([answer(u32::MAX)])).contains(&i)
    }

    /// The turn's planning, kept by its id in its last frame, for a conversation read back.
    pub(super) fn keep_planning(t: &Turn<'_>, result: &TurnSubmitResult) {
        let Some(p) = &result.planned else {
            return;
        };
        let kept =
            crate::planning::record(t.tc.turn_id, &p.loops).and_then(|r| t.tc.store.defer(r));
        if let Err(e) = kept {
            tracing::warn!(error = %format!("{e:#}"), turn = t.tc.turn_id, "a turn's planning was not kept; its words show whole when read back");
        }
    }

    /// The turn's planning (issue 153): what its loops wrote before they called their tools, by the rule every
    /// surface shares (`theseus_protocol::planning`), of the words the place gets alone. None when it wrote none, or
    /// when its nodes could not be read: then nothing is folded, as nothing is of a turn a stop or a failure ended,
    /// which has no reply to fold it under.
    pub(super) fn planned(t: &Turn<'_>) -> Option<Planned> {
        let posted = Self::posted_loops(t);
        let last = posted.last().map(|(i, _)| *i)?;
        if t.tool_calls == 0 || posted.len() < 2 {
            return None;
        }
        let nodes = match t.tc.store.transcript(t.tc.session_id) {
            Ok(nodes) => nodes,
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), turn = t.tc.turn_id, "a turn's planning was not read; its reply shows whole");
                return None;
            }
        };
        let of_turn = nodes
            .iter()
            .map(|(_, n)| n)
            .filter(|n| n.turn_id.as_deref() == Some(t.tc.turn_id));
        let mut loops = of_steps(of_turn.clone().filter_map(|n| crate::planning::step_of(n)));
        // The post's own words decide what the last are: a loop the turn took back is in neither.
        loops.retain(|i| *i < last && posted.iter().any(|(l, _)| l == i));
        if loops.is_empty() {
            return None;
        }
        let reply: Vec<String> = posted
            .iter()
            .filter(|(i, _)| !loops.contains(i))
            .filter_map(|(_, id)| {
                of_turn
                    .clone()
                    .find(|n| n.id == *id)
                    .and_then(|n| crate::planning::text_of(n))
            })
            .collect();
        Some(Planned {
            loops,
            reply: reply.join("\n\n"),
        })
    }

    /// The brief of the task this reply offers (theseus-bh3t.5): `classify.v3`
    /// found the owner's message to be work for later, at the act bar, and
    /// the batch had landed by now. Not on a task's turn, a message not alone
    /// with the owner, or a turn that made a task itself.
    ///
    /// The seventh reader of the old class names (theseus-h66v4.9, taken in the
    /// theseus-h66v4.6 fix pass), retired under route.v10 on purpose: there the
    /// verdict's `mode` is the model Jev picked, and no pack says "short" (`work.v1`'s
    /// `conversation` labels substantive talk too, so exempting it would lose the offers a
    /// "we should ... later" message earns). What guards a "thanks" after a long exchange is
    /// `classify.v3`'s act bar. The class match went with the class walk (row 6); the test is
    /// `tests_offer::under_route_v10_a_turn_is_never_exempt_by_a_class_name`.
    fn offer_for(&self, t: &Turn<'_>, target: &str) -> Option<String> {
        if t.tc.task.is_some() || !crate::owner_words::owner_alone(t.tc.class, Some(target)) {
            return None;
        }
        let brief = self.judge.take_offer(crate::judge::offer::Waiting {
            turn: t.tc.turn_id,
            session: t.tc.session_id,
            execution: t.tc.execution_id,
            target,
        })?;
        (crate::judge::offer::made_a_task(t.tc.store, t.tc.session_id, t.tc.turn_id) == Some(false))
            .then_some(brief)
    }

    /// The wakes and reports an earlier attempt took, which this turn answers
    /// (theseus-4lx): the harness's wake and task-report nodes written by a
    /// turn other than this one, after the last answer the session gave. Each
    /// is the line the reply's header names: the node's own text for a wake,
    /// and `task:<short>`'s report line, as the turn that took it would have
    /// said.
    fn unread_relays(t: &Turn<'_>) -> Result<(Vec<Value>, Vec<Value>)> {
        let nodes = t.tc.store.transcript(t.tc.session_id)?;
        let (mut wakes, mut reports) = (Vec::new(), Vec::new());
        for (_, n) in nodes.iter().rev() {
            if n.turn_id.as_deref() == Some(t.tc.turn_id) {
                continue;
            }
            match &n.body {
                // An answer: what comes before it was read.
                Body::AssistantMessage { blocks, .. }
                    if crate::provider::tool_uses_in(blocks).is_empty() =>
                {
                    break
                }
                Body::UserMessage { text, .. }
                    if matches!(n.origin, crate::node::Origin::Harness) =>
                {
                    let author = n.author.as_deref().unwrap_or_default();
                    if let Some(short) = author.strip_prefix("wake:") {
                        wakes.push(match crate::landing::book::woke(t.tc.store, short) {
                            true => json!({}),
                            false => json!({"text": text}),
                        });
                    } else if let Some(short) = author.strip_prefix("task:") {
                        reports
                            .push(json!({"short": short, "text": crate::task::woke_line(short)}));
                    }
                }
                _ => {}
            }
        }
        wakes.reverse();
        reports.reverse();
        Ok((wakes, reports))
    }
}

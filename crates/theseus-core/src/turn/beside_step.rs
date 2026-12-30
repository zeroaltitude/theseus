//! An answer at once (build 314; `docs/design/an-answer-at-once.md`): the owner writes while a turn of his conversation
//! works, and reads words that answer him in seconds, whatever the turn does. The turn itself hears him at its next
//! boundary (`steer_step.rs`), which a long think puts off, and the note that asks it to answer him was a request it
//! could pass over, or meet with words about something else, such as a report that came in beside his message.
//!
//! So his message is answered by a call of its own, made by the message's own request while it waits for the turn:
//!
//! - **On the turn's latest request**, word for word, with his message after it: the provider reads the whole of it from
//!   its cache, so a call on a long conversation costs cents. It begins once that request's own answer has, which is when
//!   the cache holds it.
//! - **For his words alone** ([`RULES`]), at a low level where the model takes one for a single message, and with no call
//!   run. Its first line says whether the work still owes him something ([`read`]).
//! - **One at a time**, in the order they came: a second message is answered knowing the first answer.
//! - **Once.** The words are posted and the message's slot filled in one step (`crate::at_once`). The turn waits for a call
//!   that is on its way ([`TurnRunner::answers_settled`]), then writes his message, the answer as its own words, and a line
//!   that says so. A turn that ends without having taken the message leaves both to the message's own turn.
//!
//! It is one provider call in the kernel's books (`owed_call.rs`), so the spend limit, the day's ceiling and a `/stop` are
//! asked first. No call, or one that fails or is late, and the turn answers as it did, asked by a note that quotes him.

use std::time::Duration;

use tokio::time::Instant as At;

use super::*;
use crate::at_once::Outcome;
use crate::owed_call::Owed;
use crate::provider::ProviderRequest;
use crate::toolrun::waits::steer::{Prefix, Steer};

/// What the call is called in the books: the action's `purpose` and the call's `op`.
const PURPOSE: &str = "answer_beside";
/// The longest the call may take; the most a message waits for a request to go on from, and for the ones before it.
pub(super) const LIMIT: Duration = Duration::from_secs(20);
const WHOLE: Duration = Duration::from_secs(45);
/// The most it may write, in tokens, thinking included; and the most of its words that are posted, in characters.
const MAX_TOKENS: u32 = 2_000;
const MAX_CHARS: usize = 1_500;
/// The most that is said of what the turn is doing, a call's input and its last words, in characters.
const DOING_CHARS: usize = 240;

/// What a stand-in model knows such a call by.
pub const MARK: &str = "This one reply is for that message alone.";
/// What the model is told, before his message.
const RULES: &str = "[The harness: The person you work for has just written to you while you work. This one reply is for \
that message alone. It goes out at once, beside your work, and your work goes on by itself: it reads the message too, at \
its next step.\n\
What you are doing now: {doing}\n\
Write one word on the first line, alone:\n\
DONE when what you write below it answers the message whole;\n\
MORE when the work must still do, look up or tell something for it;\n\
NONE when it is only thanks, an \"ok\" or a remark that asks for nothing: then write nothing else.\n\
Below it answer the message in one to three plain sentences, from what you know. Call no tool: a call made here is not \
run. Never say that something is done, looked up or changed when it is not. Where the message wants something done, \
changed, stopped or looked up, say in one sentence what will happen; the work does it. A report or a result that came in \
beside the message is not what was asked.]";

/// The word for "no words are wanted", here and from a turn that has nothing to add to an answer (`midturn_step`).
pub(super) const NONE: &str = "NONE";

/// What an answer says.
#[derive(Debug, PartialEq)]
enum Read {
    /// Its words, and whether the work still owes the message something.
    Words(String, bool),
    /// The message wants no words back.
    Nothing,
    /// No words came: the turn answers.
    Empty,
}

/// `word`, alone but for marks around it.
fn alone(word: &str) -> &str {
    word.trim().trim_matches(|c: char| !c.is_alphanumeric())
}

/// Whether `text` is [`NONE`] and nothing else.
pub(super) fn is_none(text: &str) -> bool {
    alone(text) == NONE
}

/// Words with no first line of the three are taken as they are, the work still owing.
fn read(text: &str) -> Read {
    let text = text.trim();
    let (first, rest) = text.split_once('\n').unwrap_or((text, ""));
    let rest = rest.trim();
    match alone(first) {
        NONE => Read::Nothing,
        "DONE" | "MORE" | "" if rest.is_empty() => Read::Empty,
        word @ ("DONE" | "MORE") => Read::Words(rest.into(), word == "MORE"),
        _ => Read::Words(text.into(), true),
    }
}

/// The request: the turn's own, then what was said beside it since, then his message.
fn request(
    prefix: &Prefix,
    told: &[(String, String)],
    (doing, message): (&str, &str),
    (entry, refused): (Option<&crate::catalog::CatalogEntry>, bool),
) -> ProviderRequest {
    let mut q = prefix.request.clone();
    q.max_tokens = q.max_tokens.min(MAX_TOKENS);
    let before = q.messages.len();
    crate::compiler::effort::low_from_here(&mut q, entry, refused);
    let mut blocks = Vec::new();
    for (theirs, ours) in told {
        blocks.push(json!({"type": "text", "text": format!("[The person wrote:]\n{theirs}\n[You answered at once:]\n{ours}")}));
    }
    blocks.push(json!({"type": "text", "text": RULES.replace("{doing}", doing)}));
    blocks.push(json!({"type": "text", "text": message}));
    // A level set for one message goes before a message of its own; with none, the words join the last one.
    let joins = before == q.messages.len();
    let last = q.messages.last_mut().filter(|m| m["role"] == "user");
    match last.and_then(|m| m["content"].as_array_mut()) {
        Some(content) if joins => content.extend(blocks),
        _ => q.messages.push(json!({"role": "user", "content": blocks})),
    }
    q
}

impl TurnRunner {
    /// Whether `req`, sent into a running turn, is answered beside it: words the owner typed in a place of his own. What
    /// he says in a call is answered by voice, and nobody else is answered in his name.
    pub(super) fn answers_beside(&self, req: &TurnRequest) -> bool {
        let sid = &req.session.session_id;
        req.sink.owner
            && req.input.as_ref().is_some_and(|t| !t.trim().is_empty())
            && req.sink.surface.as_deref() != Some(crate::surface::VOICE)
            && self.view_of(sid).class != crate::places::PlaceClass::Shared
    }

    /// Answer `req`'s message beside the turn that `steer` is of, and fill its slot, whatever comes of it.
    pub(super) async fn answer_beside(&self, req: &TurnRequest, steer: &Steer, arrived: Instant) {
        let slot = &req.sink.at_once;
        let made = tokio::time::timeout(WHOLE, self.beside(req, steer, arrived)).await;
        let sid = &req.session.session_id;
        match made {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                tracing::info!(session_id = %sid, error = %format!("{e:#}"), "a message was not answered beside its turn: the turn answers it");
            }
            Err(_) => {
                tracing::info!(session_id = %sid, "a message was not answered beside its turn in time: the turn answers it");
            }
        }
        slot.end(Outcome::Unanswered);
    }

    async fn beside(&self, req: &TurnRequest, steer: &Steer, arrived: Instant) -> Result<()> {
        let sid = req.session.session_id.as_str();
        let _line = steer.line.lock().await;
        let (prefix, told) = (steer.prefix().await)
            .ok_or_else(|| anyhow::anyhow!("the turn ended before its first request"))?;
        let made = self.ask_beside(req, &prefix, &told).await?;
        let (words, empty) = match read(&made.resp.text) {
            Read::Words(w, more) => {
                let cuts = self.tools.scrubber.cuts();
                let (kept, _) = crate::scrub::safe::head_with(&cuts, &w, MAX_CHARS);
                (Some((kept.to_string(), more)), false)
            }
            Read::Nothing => (None, false),
            Read::Empty => (None, true),
        };
        let node = (words.as_ref()).map(|(w, _)| self.words_node(sid, &prefix, &made, w));
        let fact = fact::steer::AnsweredBeside {
            node: node.as_ref().map(|n| n.id.as_str()),
            model: &made.resp.model,
            more: words.as_ref().is_some_and(|(_, more)| *more),
            waited_ms: arrived.elapsed().as_millis() as u64,
            call_ms: made.call_ms,
            usage: &made.resp.usage,
            cost_usd: micros_to_usd(made.cost),
        };
        let rec = self.session_rec(sid, To::Sink(&req.sink));
        let row = rec.row(&fact)?;
        let (Some(node), Some((text, more))) = (&node, words) else {
            made.settle(None, vec![row])?;
            rec.announce(&fact);
            anyhow::ensure!(!empty, "the answer had no words");
            req.sink.at_once.end(Outcome::Nothing);
            return Ok(());
        };
        // Posted, booked and handed to the turn in one step, or not posted at all.
        let mut post = None;
        let held = req.sink.at_once.say(|| {
            let mut records = vec![row];
            if let Some(target) = self.outbox.target(sid) {
                let body = json!({"kind": "answer", "text": text, "turn_id": prefix.turn_id, "node": node.id,
                    "reply_to": req.reply_to});
                let (a, staged) = self
                    .outbox
                    .stage(sid, &made.execution, &target, body)?;
                records.extend(staged);
                post = Some(a);
            }
            made.settle(Some(&node.id), records)?;
            steer.told(&node.id, req.input.as_deref().unwrap_or_default(), &text);
            anyhow::Ok(Outcome::Said {
                node: Box::new(node.clone()),
                more,
            })
        })?;
        if !held {
            // The turn took the message while this was written: it answers, and the call is only paid for.
            return made.settle(None, Vec::new());
        }
        if let Some(a) = &post {
            self.outbox.posted(a);
        }
        rec.announce(&fact);
        // The surfaces that show nodes have it now; the turn writes it with his message.
        rec.announce(&fact::turn::NodeWritten {
            session_id: sid,
            node,
        });
        Ok(())
    }

    /// The call, booked as the kernel's own and made: its answer, which its reader settles.
    async fn ask_beside(
        &self,
        req: &TurnRequest,
        prefix: &Prefix,
        told: &[(String, String)],
    ) -> Result<Made> {
        let sid = req.session.session_id.as_str();
        let execution = (self.store.get_session::<SessionRecord>(sid)?)
            .and_then(|r| r.execution_id)
            .ok_or_else(|| anyhow::anyhow!("the session has no execution"))?;
        let model = prefix.request.model.clone();
        let provider = (self.providers.get(&prefix.provider).cloned())
            .ok_or_else(|| anyhow::anyhow!("no provider {:?}", prefix.provider))?;
        let entry = self.catalog.get(&model);
        let price = entry.ok_or_else(|| anyhow::anyhow!("{model} has no price"))?;
        let refused = self.effort_refused().contains(&model) || provider.name() != "anthropic";
        let mut said = req.input.clone().unwrap_or_default();
        if !req.attachments.is_empty() {
            said.push_str("\n[Files came with it; this reply cannot see them, the work can.]");
        }
        let doing = self.doing(sid, &prefix.turn_id)?;
        let q = request(prefix, told, (&doing, &said), (entry, refused));
        let est = crate::compiler::estimate(&q, price.bytes_per_token, None);
        let reserve = price.reserve_micros(q.max_tokens, est.upper);
        let proposal = Proposal {
            tool: PROVIDER_TOOL.into(),
            args: json!({"provider": prefix.provider, "model": model, "max_tokens": q.max_tokens,
                "turn_id": prefix.turn_id, "purpose": PURPOSE, "digest": q.digest()}),
            resource: Some(prefix.provider.clone()),
            policy_context: json!({"profile": prefix.profile}),
        };
        let action = self.kernel.plan_and_dispatch(
            &self.kernel.beside(&execution),
            &proposal,
            RetryClass::SafeToRepeat,
            Some(LIMIT.as_millis() as u64 * 2),
            reserve,
            |_| Ok(Vec::new()),
        )?;
        let owed = Owed::new(
            self.kernel.clone(),
            &action,
            format!("provider:{}", prefix.provider),
            json!({"purpose": PURPOSE}),
        );
        let started_ms = theseus_protocol::now_unix_ms();
        let t0 = At::now();
        let call = crate::exits::Call {
            op: Some(PURPOSE),
            session: Some(sid.to_string()),
            turn: Some(prefix.turn_id.clone()),
            loop_index: None,
            correlation_id: Some(action.correlation_id.clone()),
        };
        let mut quiet = |_: Delta<'_>| {};
        owed.sending();
        let made = crate::exits::for_call(call, || provider.stream_message(&q, &mut quiet));
        let resp = match tokio::time::timeout(LIMIT, made).await {
            Ok(Ok(resp)) => resp,
            Ok(Err(e)) => {
                let pe = e.downcast_ref::<ProviderError>();
                let unknown = pe.is_none_or(ProviderError::usage_unknown);
                let class = pe.map_or("unknown", ProviderError::class);
                let c = completion(
                    &action,
                    started_ms,
                    None,
                    json!({"purpose": PURPOSE, "class": class}),
                );
                owed.settle(
                    &Completion {
                        outcome: if unknown {
                            ActionOutcome::Unknown
                        } else {
                            ActionOutcome::Failed
                        },
                        cost_micros: (!unknown).then_some(0),
                        ..c
                    },
                    Vec::new(),
                )?;
                return Err(e);
            }
            // Dropped, the owner of the call settles it as unknown.
            Err(_) => anyhow::bail!("no answer within {} s", LIMIT.as_secs()),
        };
        let cost = self.priced(&resp, &model, reserve, started_ms);
        Ok(Made {
            call_ms: t0.elapsed().as_millis() as u64,
            resp,
            cost,
            action,
            owed,
            execution,
            started_ms,
        })
    }

    /// The answer as the turn's own words: an assistant's message with no call, which no loop of the turn's wrote.
    fn words_node(&self, sid: &str, prefix: &Prefix, made: &Made, words: &str) -> Node {
        let resp = &made.resp;
        let mut node = Node::assistant(
            sid,
            &prefix.turn_id,
            0,
            Body::AssistantMessage {
                blocks: vec![json!({"type": "text", "text": words})],
                model: resp.model.clone(),
                provider: prefix.provider.clone(),
                stop_reason: Some("end_turn".into()),
                usage: resp.usage.clone(),
                cost_usd: Some(micros_to_usd(made.cost)),
                catalog_version: Some(self.catalog.version.clone()),
                request_id: resp.request_id.clone(),
                correlation_id: Some(made.action.correlation_id.clone()),
                compilation_id: None,
                request_digest: None,
                effort: None,
            },
        );
        node.loop_index = None;
        node
    }

    /// What the turn is doing now, for the call beside it: its last words and the calls it made since, each with whether
    /// it has ended.
    fn doing(&self, sid: &str, turn: &str) -> Result<String> {
        let nodes = self.store.transcript(sid)?;
        let cuts = self.tools.scrubber.cuts();
        let short = |s: &str| {
            let one = s.split_whitespace().collect::<Vec<_>>().join(" ");
            crate::scrub::safe::head_marked_with(&cuts, &one, DOING_CHARS)
        };
        let from = nodes.iter().rposition(|(_, n)| {
            n.kind == crate::stub::Kind::AssistantMessage && n.turn_id.as_deref() == Some(turn)
        });
        let Some(from) = from else {
            return Ok("you have just begun, and are reading what you were asked.".into());
        };
        let mut out = Vec::new();
        if let Body::AssistantMessage { blocks, .. } = &nodes[from].1.body {
            let text = crate::provider::text_of(blocks);
            if !text.trim().is_empty() {
                out.push(format!("you last wrote: \"{}\"", short(&text)));
            }
        }
        let (mut calls, mut ended) = (Vec::new(), std::collections::HashSet::new());
        for (_, n) in &nodes[from..] {
            match &n.body {
                Body::ToolCall {
                    tool_use_id,
                    wire_name,
                    input,
                    ..
                } => calls.push((
                    tool_use_id.clone(),
                    wire_name.clone(),
                    short(&input.to_string()),
                )),
                Body::ToolResult { tool_use_id, .. } => {
                    ended.insert(tool_use_id.clone());
                }
                _ => {}
            }
        }
        for (id, name, input) in &calls {
            let state = match ended.contains(id) {
                true => "has answered",
                false => "still runs",
            };
            out.push(format!("you called {name} {input}, which {state}"));
        }
        if calls.iter().all(|(id, ..)| ended.contains(id)) {
            out.push("you are thinking about your next step".into());
        }
        Ok(format!("{}.", out.join("; ")))
    }

    /// What a message that opens a turn carries with it, in the frame of its node: the answer it has had beside the turn
    /// before this one, which ended without having taken it, and the line that says so; or, where reports or results came
    /// in with it, the line that keeps the two apart.
    pub(super) fn opened_beside(
        t: &mut Turn<'_>,
        text: &str,
    ) -> Result<(Vec<theseus_store::NewRecord>, Option<Node>)> {
        let mut records = Vec::new();
        let said = match t.tc.sink.at_once.take() {
            Outcome::Said { node, more } => {
                let node = Node {
                    turn_id: Some(t.tc.turn_id.into()),
                    ..*node
                };
                records.push(node.record()?);
                t.heard.may_be_silent = true;
                super::midturn_step::Owing {
                    answered: 1,
                    more: if more { vec![text] } else { vec![] },
                    open: vec![],
                }
                .text(t, true)
            }
            _ if t.heard.came_with_others && t.tc.sink.owner => {
                Some(super::midturn_step::beside_text(t, text))
            }
            _ => None,
        };
        let note = said.map(|s| super::midturn_step::note(t, &s));
        if let Some(n) = &note {
            records.push(n.record()?);
        }
        Ok((records, note))
    }

    /// The request of a loop, for the calls beside its turn: only where the owner may write into it.
    pub(super) fn to_put_up(
        &self,
        t: &Turn<'_>,
        compiled: &Compiled,
    ) -> Option<(Arc<Steer>, Arc<Prefix>)> {
        if t.tc.class == crate::places::PlaceClass::Shared {
            return None;
        }
        let steer = self.tools.job_waits.steers.get(t.tc.session_id)?;
        let prefix = Prefix {
            request: compiled.request.clone(),
            provider: t.target.provider.clone(),
            profile: t.target.profile.clone(),
            turn_id: t.tc.turn_id.into(),
        };
        Some((steer, Arc::new(prefix)))
    }

    /// The turn stops, and has written the owner nothing since it was told that it owes him something: asked once more.
    pub(super) fn owes_him(t: &mut Turn<'_>) -> Result<bool> {
        let Some(what) = t.heard.unpaid(&t.said) else {
            return Ok(false);
        };
        let owing = super::midturn_step::Owing {
            open: vec![&what],
            ..Default::default()
        };
        let Some(text) = owing.text(t, false) else {
            return Ok(false);
        };
        let note = super::midturn_step::note(t, &text);
        t.tc.store.append(&[note.record()?])?;
        t.tc.node_written(&note);
        Ok(true)
    }

    /// The loop boundary, before the messages that wait are written: a call that answers one of them is waited for, so
    /// that the turn goes on knowing what he has read.
    pub(super) async fn answers_settled(&self, t: &Turn<'_>) {
        let steers = &self.tools.job_waits.steers;
        if !steers.any() {
            return;
        }
        let Some(steer) = steers.get(t.tc.session_id) else {
            return;
        };
        let until = At::now() + LIMIT;
        for slot in steer.slots() {
            slot.settled(until).await;
        }
    }
}

/// A call beside a turn that was answered: what it said, and what its settlement takes.
struct Made {
    resp: ModelResponse,
    cost: Micros,
    action: Action,
    owed: Owed,
    execution: String,
    started_ms: u64,
    call_ms: u64,
}

impl Made {
    /// Settle it at its price, once (`Owed`), with `records` in its frame; `node`: its words, where they were posted.
    fn settle(&self, node: Option<&str>, records: Vec<theseus_store::NewRecord>) -> Result<()> {
        let detail = json!({"purpose": PURPOSE, "served_model": self.resp.model, "message_id": self.resp.message_id});
        let done = completion(
            &self.action,
            self.started_ms,
            node.map(str::to_string),
            detail,
        );
        let done = Completion {
            external_op_id: self.resp.request_id.clone(),
            cost_micros: Some(self.cost),
            ..done
        };
        self.owed.settle(&done, records)?;
        Ok(())
    }
}

fn completion(a: &Action, started_ms: u64, result: Option<String>, detail: Value) -> Completion {
    Completion {
        correlation_id: a.correlation_id.clone(),
        outcome: ActionOutcome::Succeeded,
        result_ref: result,
        external_op_id: None,
        started_at_ms: started_ms,
        finished_at_ms: theseus_protocol::now_unix_ms(),
        producer: format!("provider:{}", a.resource.as_deref().unwrap_or_default()),
        signature: None,
        cost_micros: None,
        detail: Some(detail),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_line_says_whether_the_work_still_owes_him_something() {
        let words = |w: &str, more| Read::Words(w.into(), more);
        assert_eq!(read("DONE\nPier four."), words("Pier four.", false));
        assert_eq!(
            read("**MORE**\n\nI will look."),
            words("I will look.", true)
        );
        assert_eq!(read("NONE"), Read::Nothing);
        assert_eq!(read("NONE.\nYou are welcome."), Read::Nothing);
        for empty in ["", "  ", "DONE", "MORE\n"] {
            assert_eq!(read(empty), Read::Empty, "{empty:?}");
        }
        // Without the word they stand as they are, and the work is still asked.
        let plain = "Pier four.\nIt is the last.";
        assert_eq!(read(plain), words(plain, true));
    }

    fn prefix(last: Value) -> Prefix {
        Prefix {
            request: ProviderRequest {
                model: "claude-opus-5-6".into(),
                max_tokens: 64_000,
                messages: vec![
                    json!({"role": "user", "content": [{"type": "text", "text": "Go."}]}),
                    last,
                ],
                tools: vec![json!({"name": "proc_run"})],
                ..Default::default()
            },
            provider: "anthropic".into(),
            profile: "opus".into(),
            turn_id: "turn_a".into(),
        }
    }

    /// The turn's own bytes stand first and unchanged, so the provider reads them from its cache: the level, the earlier
    /// answers and his message come after them.
    #[test]
    fn the_request_goes_on_from_the_turns_own_word_for_word() {
        let catalog = crate::catalog::Catalog::builtin();
        let entry = catalog.get("claude-opus-5-6");
        let results = json!({"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t1", "content": "ok"}]});
        let p = prefix(results);
        let told = [("first".to_string(), "one".to_string())];
        let q = request(&p, &told, ("you think.", "Which pier?"), (entry, false));
        assert_eq!(q.messages[..2], p.request.messages[..]);
        assert_eq!(
            (&q.tools, &q.system, &q.thinking),
            (&p.request.tools, &p.request.system, &p.request.thinking)
        );
        assert_eq!(q.messages[2]["output_config"]["effort"], "low");
        let words = q.messages[3]["content"].as_array().unwrap();
        assert_eq!(words.len(), 3);
        assert!(words[0]["text"].as_str().unwrap().contains("first"));
        assert!(words[1]["text"]
            .as_str()
            .unwrap()
            .contains("What you are doing now: you think."));
        assert_eq!(words[2]["text"], "Which pier?");
        assert_eq!(q.max_tokens, MAX_TOKENS);
        // A model that takes no level for one message keeps its own, and the words join the last message.
        let q = request(&p, &[], ("you think.", "Which pier?"), (entry, true));
        assert_eq!(q.messages.len(), 2);
        assert_eq!(
            q.messages[1]["content"][0],
            p.request.messages[1]["content"][0]
        );
        assert_eq!(q.messages[1]["content"][2]["text"], "Which pier?");
    }
}

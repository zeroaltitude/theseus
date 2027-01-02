//! The partners (374, `crate::partners`) by method, and a partner's question by turn.
//!
//! - **Every method here is the owner's own**: him in person, at his terminal, in the web UI or in a DM. No agent's process, no MCP
//!   client and no partner pairs, asks by hand, or ends anything.
//! - **A partner's question** ([`Core::partner_served`]) opens a talk of its own, whose principal and place are `partner:<id>`, with the
//!   money it may cost as its limit, and runs one turn in it. No method of the protocol leads there: a partner reaches what is here
//!   and nothing else.

use std::sync::Arc;
use std::time::{Duration, Instant};

use reqwest::header::HeaderMap;
use serde_json::{json, Value};
use theseus_kernel::{micros_to_usd, Authority, Micros};
use theseus_mcp::stateless;
use theseus_mcp::types::Implementation;
use theseus_protocol::partners::{
    PartnerAddressParams, PartnerAnswerParams, PartnerAnswerResult, PartnerAskParams,
    PartnerAskResult, PartnerAsked, PartnerConnectParams, PartnerEndParams, PartnerInfo,
    PartnerListResult, PartnerMessage, PartnerSaid, PartnerWaitParams,
};
use theseus_protocol::{error_code, method, now_unix_ms, SessionOpenParams, TurnSubmitParams};

use super::server::{parse, reply, Conn, Link, RpcFailure};
use super::Core;
use crate::approval::{Client, Surface};
use crate::fact::partners::PartnerCall;
use crate::mcp_server::FLOOR_CEILING;
use crate::outbox::{KEPT_KEY, PRIVATE_KEY};
use crate::partner_tools::{THEIRS_ASK, THEIRS_TELL};
use crate::partners::{line, said_by, target, Record, Step, PREFIX};

/// The methods routed here.
const OWN: [&str; 7] = [
    method::PARTNER_LIST,
    method::PARTNER_CONNECT,
    method::PARTNER_WAIT,
    method::PARTNER_ANSWER,
    method::PARTNER_ASK,
    method::PARTNER_ADDRESS,
    method::PARTNER_END,
];

/// Whether `m` comes here: with the methods of `index_rebuild.rs` on one line of the dispatch, which has room for no more.
pub(super) fn has(m: &str) -> bool {
    OWN.contains(&m) || super::index_rebuild::OWN.contains(&m)
}

/// The longest one question may take, here and at a partner.
const A_QUESTION: Duration = Duration::from_secs(600);

fn no(why: impl Into<String>) -> RpcFailure {
    RpcFailure::new(error_code::REFUSED, why)
}

impl Conn<'_> {
    /// The partner whose question this is: the daemon alone makes such a connection (`partner_turn`).
    pub(super) fn partner(&self) -> Option<&str> {
        let of = self.client.strip_prefix(PREFIX);
        of.filter(|_| self.surface == Surface::Mcp)
    }
}

impl Core {
    pub(super) async fn rpc_partners_or_index(
        self: &Arc<Self>,
        m: &str,
        params: Value,
        conn: Conn<'_>,
    ) -> Result<Value, RpcFailure> {
        match OWN.contains(&m) {
            true => self.rpc_partners(m, params, conn).await,
            false => self.rpc_index(m, params, conn).await,
        }
    }

    async fn rpc_partners(
        self: &Arc<Self>,
        m: &str,
        params: Value,
        conn: Conn<'_>,
    ) -> Result<Value, RpcFailure> {
        let who = theseus_store::blocking(|| conn.answerer(None, None));
        let (rule, cfg) = (&self.runner.place_rule, &self.cfg);
        let why = "who this server is paired with is its owner's to say";
        crate::places::owner_in_person_of(&who, rule, cfg, why, "another server is paired")
            .map_err(no)?;
        match m {
            method::PARTNER_CONNECT => {
                let p: PartnerConnectParams = parse(params)?;
                let at = address(&p.address).map_err(no)?;
                reply(line::connect(self, &at).await.map_err(no)?)
            }
            method::PARTNER_WAIT => {
                let p: PartnerWaitParams = parse(params)?;
                let mut closed = conn.closed.clone();
                tokio::select! {
                    r = self.partner_wait(p.ask) => reply(r.map_err(no)?),
                    _ = closed.changed() => Err(no("the one who waited has gone")),
                }
            }
            method::PARTNER_ANSWER => reply(self.partner_answer(parse(params)?).await.map_err(no)?),
            method::PARTNER_ASK => {
                let p: PartnerAskParams = parse(params)?;
                reply(self.partner_ask(&p.partner, &p.text).await.map_err(no)?)
            }
            method::PARTNER_ADDRESS => {
                let p: PartnerAddressParams = parse(params)?;
                let r = self.partner_called(&p.partner).map_err(no)?;
                let at = p.address.as_deref().map(address).transpose().map_err(no)?;
                let r = self.partner_moved(&r.id, at).map_err(RpcFailure::invalid)?;
                reply(r.map(|r| self.partner_info(&r)).unwrap_or_default())
            }
            method::PARTNER_END => {
                let p: PartnerEndParams = parse(params)?;
                let r = self.partner_called(&p.partner).map_err(no)?;
                let info: PartnerInfo = self.partner_info(&r);
                self.partner_ended(&r, "its owner ended it")
                    .map_err(RpcFailure::invalid)?;
                reply(info)
            }
            _ => reply(self.partner_list().map_err(RpcFailure::invalid)?),
        }
    }

    fn partner_list(&self) -> anyhow::Result<PartnerListResult> {
        let (listens, deaf) = match self.partners_listen() {
            Some(Ok(at)) => (Some(at), None),
            Some(Err(why)) => (None, Some(format!("it does not listen: {why}"))),
            None => (None, None),
        };
        Ok(PartnerListResult {
            partners: self
                .partners()?
                .iter()
                .map(|r| self.partner_info(r))
                .collect(),
            asked: self.partners.asked(),
            listens,
            lacks: self.partners_lack().or(deaf),
        })
    }

    /// Until a server asks here; or, for the request `ask`, until the other owner has said yes.
    async fn partner_wait(&self, ask: Option<String>) -> Result<PartnerAsked, String> {
        if let Some(why) = self.partners_lack() {
            return Err(format!("This server cannot be paired: {why}."));
        }
        let Some(ask) = ask else {
            if !matches!(self.partners_listen(), Some(Ok(_))) {
                return Err("This server does not listen for others, so none can ask: `[server] listen`. It can ask one itself: \
                            `theseus partner connect ADDRESS`.".into());
            }
            let mut news = self.partners.changes();
            loop {
                news.borrow_and_update();
                if let Some(a) = self.partners.asked().filter(|a| a.came) {
                    return Ok(a);
                }
                news.changed()
                    .await
                    .map_err(|_| "This server is stopping.")?;
            }
        };
        let (mut step, _) = self.partners.open(&ask).ok_or(GONE)?;
        let step = step
            .wait_for(|s| *s != Step::Asked)
            .await
            .map_err(|_| GONE)?
            .clone();
        match step {
            Step::Done(Err(why)) => Err(why),
            _ => self.partners.asked().ok_or_else(|| GONE.into()),
        }
    }

    /// This owner's word. A yes waits until the two are paired, or are not.
    async fn partner_answer(&self, p: PartnerAnswerParams) -> Result<PartnerAnswerResult, String> {
        let (mut step, word) = self.partners.open(&p.ask).ok_or(GONE)?;
        word.send(p.yes).await.map_err(|_| GONE)?;
        let done = step
            .wait_for(|s| matches!(s, Step::Done(_)))
            .await
            .map_err(|_| GONE)?
            .clone();
        match done {
            Step::Done(Ok(r)) => Ok(PartnerAnswerResult {
                partner: Some(self.partner_info(&r)),
            }),
            Step::Done(Err(why)) if p.yes => Err(why),
            _ => Ok(PartnerAnswerResult::default()),
        }
    }

    /// The owner asks a partner himself, over the line that stands.
    async fn partner_ask(&self, name: &str, text: &str) -> Result<PartnerAskResult, String> {
        let (r, link, text) = self.partner_line(name, text)?;
        let m = PartnerMessage {
            at_ms: now_unix_ms(),
            what: PartnerSaid::Asked,
            text: with_rest(quoted(&text, A_NOTICE)),
        };
        if let Err(e) = self.partner_said(&r.id, m, vec![]) {
            tracing::warn!(error = %format!("{e:#}"), "what a partner was asked was not written down");
        }
        says(&r.name, &link, THEIRS_ASK, &text).await
    }

    /// Theseus himself says `text` to a partner: its name, and what it said, be that a refusal. The owner is shown it before it goes,
    /// and what cannot be written down for him does not go.
    pub(crate) async fn partner_says(
        &self,
        name: &str,
        tool: &str,
        text: &str,
    ) -> Result<(String, String), String> {
        if crate::scrub::shape::holds_a_key(text) {
            return Err("That holds what looks like a key or a token, and none goes to another server. It was not sent: leave it out.".into());
        }
        let (r, link, text) = self.partner_line(name, text)?;
        let (what, head, kept) = match tool {
            THEIRS_ASK => (
                PartnerSaid::Asked,
                format!("Theseus asks **{}**, a partner of this server:", r.name),
                format!("Theseus asked the partner {}. `theseus partner` shows what.", r.name),
            ),
            _ => (
                PartnerSaid::Told,
                format!("Theseus leaves a message for the owner of **{}**:", r.name),
                format!("Theseus left a message for the owner of the partner {}. `theseus partner` shows it.", r.name),
            ),
        };
        let words = with_rest(quoted(&text, room(&head)));
        self.partner_shown(&r.id, what, (&head, &kept), words).map_err(|e| {
            tracing::error!(error = %format!("{e:#}"), "what was to go to a partner was not written down");
            "It could not be written down for the owner, so it was not sent.".to_string()
        })?;
        let said = says(&r.name, &link, tool, &text).await;
        Ok((r.name, said.map_or_else(|why| why, |a| a.reply)))
    }

    /// The line to the partner called `name`, and `text` as it may leave: masked as everywhere.
    fn partner_line(
        &self,
        name: &str,
        text: &str,
    ) -> Result<(Record, Arc<theseus_mcp::link::Link>, String), String> {
        let r = self.partner_called(name)?;
        let Some(link) = self.partners.link_of(&r.id) else {
            let seen = self.partner_info(&r);
            let why = match (&seen.address, seen.failed) {
                (_, Some(why)) => format!("the last try failed: {why}"),
                (None, _) => "there is no address to try".into(),
                _ => "it is being tried".into(),
            };
            return Err(format!("{} is not connected: {why}.", r.name));
        };
        // What is sent is what can be seen: a sign that nobody sees would go out unshown.
        let text = clean(text);
        if text.trim().is_empty() || text.len() > theseus_mcp::link::ASK_MAX {
            return Err(NO_WORDS.into());
        }
        // The vault's values are taken out whatever the setting for other exits says: this is another owner's server.
        Ok((r, link, self.tools.scrubber.scrub(&text).0))
    }

    /// Words that went between the two are shown to the owner under `head`, and kept as the last of them, in one frame. Where he is told
    /// in a conversation, only `kept` stands there.
    fn partner_shown(
        &self,
        id: &str,
        what: PartnerSaid,
        (head, kept): (&str, &str),
        words: String,
    ) -> anyhow::Result<()> {
        // A message for him comes where messages for him come. What Theseus said elsewhere is news, and goes beside them.
        let beside = what != PartnerSaid::Left;
        let shown = format!("{head}\n{words}");
        let (post, frame) = self.outbox.stage_to_operator(
            None,
            json!({"kind": "notice", "announce": beside, "text": shown, KEPT_KEY: kept, PRIVATE_KEY: true}),
        )?;
        let m = PartnerMessage {
            at_ms: now_unix_ms(),
            what,
            text: words,
        };
        self.partner_said(id, m, frame)?;
        self.outbox.posted(&post);
        Ok(())
    }

    /// One message of partner `id`, on its own line: the revision's questions, and the one tool there is.
    pub(crate) async fn partner_served(
        self: &Arc<Self>,
        id: &str,
        headers: &HeaderMap,
        message: Value,
    ) -> (u16, Value) {
        let (id_of, m, params) = (
            &message["id"],
            message["method"].as_str().unwrap_or_default(),
            &message["params"],
        );
        let name = self.cfg.server.name.as_deref().unwrap_or("theseus");
        let server = Implementation::new(name, env!("CARGO_PKG_VERSION"));
        let door = stateless::Door {
            server: &server,
            instructions: None,
            speaks: &[theseus_mcp::LATEST_PROTOCOL_VERSION],
            tools: &tools,
        };
        if let Some(said) = stateless::answer(&door, headers, id_of, m, params) {
            return said;
        }
        let text = params["arguments"]["text"].as_str().unwrap_or_default();
        let said = match params["name"].as_str() {
            Some(THEIRS_ASK) => self.partner_asked(id, text).await,
            Some(THEIRS_TELL) => self.partner_told(id, text),
            _ => Err("There is no such tool here.".into()),
        };
        let (failed, text) = (said.is_err(), said.unwrap_or_else(|e| e));
        let result = json!({"content": [{"type": "text", "text": text}], "isError": failed});
        let mut body = json!({"jsonrpc": "2.0", "id": id_of, "result": result});
        stateless::finish(&mut body, &server);
        (200, body)
    }

    /// A partner's question, answered by a turn in a talk of its own. What goes wrong here is said to it in general words alone.
    async fn partner_asked(self: &Arc<Self>, id: &str, text: &str) -> Result<String, String> {
        let Some(r) = self.partner(id) else {
            return Err("The two servers are not paired any more.".into());
        };
        if text.trim().is_empty() || text.len() > theseus_mcp::link::ASK_MAX {
            return Err(NO_WORDS.into());
        }
        let now = now_unix_ms();
        // "Pause everything" is everything.
        if self.kernel.held_since().is_some() {
            return Err(RESTS.into());
        }
        let (day, ..) = self.kernel.day_ceiling().day_of(now);
        let hold = (self.partners).may_run(|| self.partner(id), &day, now)?;
        let began = Instant::now();
        // A task of its own: the turn is counted to its end, though the one who asked has gone.
        let (core, asked, of) = (self.clone(), text.to_string(), r.clone());
        let ran = tokio::spawn(async move {
            let (said, cost) = core.partner_turn(&of, asked, hold).await;
            let ms = began.elapsed().as_millis() as u64;
            core.partner_spent(&of.id, THEIRS_ASK, cost, ms, said.is_ok());
            core.partners.ran(&of.id, hold);
            said
        });
        ran.await.unwrap_or_else(|_| Err(STOPPED.into()))
    }

    /// A partner's message for this server's owner: shown to him as the partner's, a few a day, and no model reads it. One that cannot be
    /// shown whole is not taken, since nobody here has the rest; and one past the day's number writes nothing at all.
    fn partner_told(&self, id: &str, text: &str) -> Result<String, String> {
        let Some(r) = self.partner(id) else {
            return Err("The two servers are not paired any more.".into());
        };
        let head = format!(
            "**{}**, a partner of this server, leaves you a message. These are its words, and Theseus has not read them:",
            r.name
        );
        let (words, rest) = quoted(text, room(&head));
        if text.trim().is_empty() || rest > 0 {
            return Err("A message has words, and no more of them than one note shows: about 1,700 characters, and fewer in many short lines.".into());
        }
        let (day, ..) = self.kernel.day_ceiling().day_of(now_unix_ms());
        let mut may = false;
        let count = |r: &mut Record| {
            let before = if r.told.0 == day { r.told.1 } else { 0 };
            may = before < MESSAGES_A_DAY;
            r.told = (day.clone(), before + 1);
            may
        };
        let failed = |e: anyhow::Error| {
            tracing::error!(error = %format!("{e:#}"), "a partner's message was not kept");
            String::from("It could not be kept here.")
        };
        (self.partner_changed_if::<PartnerCall<'_>>(id, None, count)).map_err(failed)?;
        if !may {
            return Err(format!(
                "Its owner has {MESSAGES_A_DAY} messages of yours today. It was not left."
            ));
        }
        let kept = format!(
            "The partner {} left the owner a message. Theseus has not read it: `theseus partner` shows it to the owner.",
            r.name
        );
        self.partner_shown(id, PartnerSaid::Left, (&head, &kept), words)
            .map_err(failed)?;
        self.partner_spent(id, THEIRS_TELL, 0, 0, true);
        Ok("It was left for the owner.".into())
    }

    /// The turn, and what it cost.
    async fn partner_turn(
        self: &Arc<Self>,
        r: &Record,
        text: String,
        hold: Micros,
    ) -> (Result<String, String>, Micros) {
        let authority = Authority {
            principal: target(&r.id),
            delegated_by: None,
            ceilings: [(FLOOR_CEILING.to_string(), "approve".to_string())].into(),
        };
        let open = SessionOpenParams {
            label: Some(said_by(&r.name)),
            ..Default::default()
        };
        let opened = self.open_session_with(open, (authority, Some(hold)), &|s| {
            Ok(vec![self.partner_place(&s.session_id, &r.id)?])
        });
        let (sid, exec) = match opened {
            Ok(s) => (s.session_id.clone(), s.execution_id.unwrap_or_default()),
            Err(e) => {
                tracing::error!(error = %format!("{e:#}"), "a partner's talk was not opened");
                return (Err(STOPPED.into()), 0);
            }
        };
        self.outbox.task_bound(&sid, &target(&r.id));
        let p = TurnSubmitParams {
            session_id: Some(sid.clone()),
            input: text,
            author: Some(said_by(&r.name)),
            deadline_secs: Some(A_QUESTION.as_secs()),
            ..Default::default()
        };
        // Without its place the talk would be the owner's own, with everything open: then it has no turn.
        let placed = self.outbox.target(&sid).as_deref() == Some(target(&r.id).as_str());
        let said = match placed {
            true => self.turn_of(r, &exec, p).await,
            false => Err(STOPPED.into()),
        };
        let cost = self.kernel.execution(&exec).ok().flatten();
        (said, cost.map_or(0, |e| e.budget.spent_micros))
    }

    /// Run the turn on a connection that is the partner's, and stop it when the pairing ends.
    async fn turn_of(&self, r: &Record, exec: &str, p: TurnSubmitParams) -> Result<String, String> {
        let link = Link::new(Client::new(target(&r.id), Surface::Mcp), &[]);
        let (tx, _) = crate::outbound::channel(self.push.lost.clone());
        let (_open, closed) = tokio::sync::watch::channel(());
        let turn = self.turn_submit(p, link.conn(&tx, &closed, Instant::now()));
        let ended = async {
            let mut news = self.partners.changes();
            let mut look = tokio::time::interval(Duration::from_secs(1));
            while self.partner(&r.id).is_some() && self.kernel.held_since().is_none() {
                tokio::select! {
                    _ = news.changed() => {}
                    _ = look.tick() => {}
                }
            }
            let why = match self.kernel.held_since() {
                Some(_) => "the pause of everything",
                None => "the end of the pairing",
            };
            let _ = self.stop_execution(exec, why).await;
        };
        let (done, ended) = (std::pin::pin!(turn), std::pin::pin!(ended));
        let done = match futures_util::future::select(done, ended).await {
            futures_util::future::Either::Left((done, _)) => done,
            // It comes to its end by the stop.
            futures_util::future::Either::Right(((), turn)) => turn.await,
        };
        match done {
            Ok(t) if !t.output.trim().is_empty() => Ok(self.tools.scrubber.scrub(&t.output).0),
            Ok(t) if t.stop_reason == "budget" => Err(
                "The answer would cost more than one question may here. Ask something smaller."
                    .into(),
            ),
            Ok(t) => {
                tracing::info!(stop = %t.stop_reason, "a partner's question ended without an answer");
                Err(STOPPED.into())
            }
            Err(e) => {
                tracing::warn!(error = %e.message, "a partner's question was not answered");
                Err(STOPPED.into())
            }
        }
    }

    /// A question's row, and its cost on the partner's day.
    fn partner_spent(&self, id: &str, tool: &str, cost: Micros, ms: u64, ok: bool) {
        // The day it ends in pays for it: the day it began in is over, and what this one has cost so far stands.
        let (day, ..) = self.kernel.day_ceiling().day_of(now_unix_ms());
        let row = PartnerCall {
            id,
            tool,
            ms,
            usd: micros_to_usd(cost),
            ok,
        };
        let more = |r: &mut Record| {
            let (of, before) = &r.spent;
            r.spent = match *of < day {
                true => (day.clone(), cost),
                false => (of.clone(), before + cost),
            };
        };
        if let Err(e) = self.partner_changed(id, Some(&row), more) {
            tracing::warn!(error = %format!("{e:#}"), "a partner's question was not written down");
        }
    }
}

/// How many messages for the owner a partner has a day.
const MESSAGES_A_DAY: u32 = 10;
/// The most of one notice, head and all, as Discord counts (UTF-16): past 2,000 it takes none of it.
const A_NOTICE: usize = 1_900;
/// For "(64000 characters more)".
const THE_REST: usize = 32;
const NO_WORDS: &str = "A question has words, and at most 64 KB of them.";

/// `text` to the tool `tool` of partner `name`, at the other end of `link`: what it answers, or why there is no answer.
async fn says(
    name: &str,
    link: &theseus_mcp::link::Link,
    tool: &str,
    text: &str,
) -> Result<PartnerAskResult, String> {
    let ask = json!({"name": tool, "arguments": {"text": text}});
    let v = tokio::time::timeout(
        A_QUESTION + Duration::from_secs(30),
        link.ask("tools/call", &ask),
    )
    .await;
    let v = v.map_err(|_| format!("{name} did not answer in time."))?;
    let v = v.map_err(|e| clean(&format!("{name} did not answer: {e}.")))?;
    heard(name, &v)
}

/// What a notice has left for words under `head`.
fn room(head: &str) -> usize {
    A_NOTICE.saturating_sub(head.encode_utf16().count() + 1 + THE_REST)
}

/// `text` as somebody's words: each line behind the sign of a quotation, with nothing in it that is not seen, and no link that says another
/// address than it has. At most `room`, as Discord counts; and how many characters did not fit.
fn quoted(text: &str, room: usize) -> (String, usize) {
    let lines: Vec<String> = (clean(text).lines())
        .map(|l| l.replace("](", "] (").replace('\t', " "))
        .collect();
    let (mut out, mut used, mut shown) = (String::new(), 0, 0);
    'all: for l in &lines {
        let begins = if out.is_empty() { "> " } else { "\n> " };
        if used + begins.len() > room {
            break;
        }
        out += begins;
        used += begins.len();
        for c in l.chars() {
            used += c.len_utf16();
            if used > room {
                break 'all;
            }
            out.push(c);
            shown += 1;
        }
    }
    let all: usize = lines.iter().map(|l| l.chars().count()).sum();
    (out, all - shown)
}

fn with_rest((words, rest): (String, usize)) -> String {
    match rest {
        0 => words,
        n => format!("{words}\n({n} characters more)"),
    }
}

/// Another server's words with every sign that is seen, its lines and its tabs, and no other: nothing that moves a cursor, or writes from
/// right to left.
fn clean(said: &str) -> String {
    let seen = |c: &char| matches!(c, '\n' | '\t') || !crate::view::text::literal::hidden(*c);
    said.chars().filter(seen).collect()
}

/// What partner `name` answered. Both ways out are clean: which of them it takes is the other server's to say.
fn heard(name: &str, v: &Value) -> Result<PartnerAskResult, String> {
    let said = clean(v["content"][0]["text"].as_str().unwrap_or_default());
    match v["isError"].as_bool() {
        Some(true) => {
            // plain cut: another server's words, which hold no key of this one's, for the owner who asked.
            let why: String = said.chars().take(AN_ERROR).collect();
            Err(format!("{name}: {why}"))
        }
        _ => Ok(PartnerAskResult { reply: said }),
    }
}

/// The most of a refusal that is shown, in characters.
const AN_ERROR: usize = 500;
const RESTS: &str = "It rests just now, by its owner's word. Ask again later.";
const GONE: &str = "There is no such request any more.";
const STOPPED: &str = "It stopped here before it had an answer. Its owner can see why.";

/// What a partner may do here: two things.
fn tools() -> Value {
    json!([{
        "name": "ask",
        "title": "Ask this server",
        "description": "Ask the Theseus here something, in words. It answers in a talk of its own: it reads the web and knows what you say, and \
                        nothing of its owner's. The answer comes when it is done, which may take minutes.",
        "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}, "required": ["text"]},
        "annotations": {"readOnlyHint": true, "openWorldHint": true},
    }, {
        "name": THEIRS_TELL,
        "title": "Leave its owner a message",
        "description": "Leave a message for the owner of the server here. It is shown to that person as yours. No answer comes back.",
        "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}, "required": ["text"]},
        "annotations": {"readOnlyHint": false, "openWorldHint": true},
    }])
}

/// `host:port`, as it is tried later.
fn address(said: &str) -> Result<String, String> {
    let at = said.trim();
    let port = at
        .rsplit_once(':')
        .filter(|(h, _)| !h.is_empty())
        .map(|(_, p)| p.parse::<u16>());
    match port {
        Some(Ok(p)) if p > 0 && at.len() <= 260 && !at.contains(char::is_whitespace) => {
            Ok(at.into())
        }
        _ => Err(format!(
            "{at:?} is no address: it is a host or an IP and a port, as `halcyon.example:7443`"
        )),
    }
}

#[cfg(test)]
mod tests;

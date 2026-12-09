//! `mcp.restart` (issue 70): a failed MCP server started again from chat, by the owner alone.
//!
//! Through the whole core, with a stand-in that answers each connection as a test says (a fake server
//! in this process, a refusal in words of its own, or never):
//!
//! - **the road is the CLI's**: a failed server is started again by a turn of the owner's own
//!   conversation, comes up, and the result says what it was and what it is now; the refusals of an
//!   unknown and a disabled server are the CLI's own words;
//! - **what it says**: a server that ends again is said to with its status and a standard code and
//!   never a word of its own; one that needs a sign-in is said to; a restart of a ready server is
//!   not mistaken for the connection it replaced; a wait has a bound;
//! - **who**: the owner's own turn in a private place (a guild channel he trusts included): a shared
//!   place is not offered the tool, and a call made there, by a task, the self loop, a client, an
//!   agent's process, a job or another participant's turn is refused, and nothing is started;
//! - **no card**: it asks nothing, and at the shipped `notify` enforcement the gate tells the owner it
//!   ran (`tool.notified`).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::BoxFuture;
use serde_json::json;
use theseus_mcp::fake::{self, Fake, Mode};
use theseus_mcp::{Client, Transport};
use theseus_protocol::{SessionKind, TurnSubmitResult};

use super::{answers_a_call, ledgered, offered, result_of, rpc, server_cfg, session, until, Model};
use crate::bus::EventSink;
use crate::config::McpServerConfig;
use crate::mcp::restart::{ended_how, Refused, Restarted};
use crate::mcp::{Connect, Connected, Key, McpBoard, McpCatalog, State};
use crate::node::ResultStatus;
use crate::policy::Posture;
use crate::provider::{ProviderRequest, Scripted};
use crate::session::SessionRecord;
use crate::store::Store;
use crate::turn::TurnRequest;
use crate::{Config, Core};

/// The owner's Discord id, as `[places] owner` names it.
const OWNER: u64 = 900_000_000_000_000_001;

/// How a server answers its next connection.
#[derive(Clone)]
enum Door {
    /// A fake server in this process, which lists five tools.
    Up,
    /// Not at all, in these words (a server's own, as a refusal's body is).
    Down(String),
    /// Never: a start that hangs.
    Never,
}

/// The stand-in for the board's connections: each server's door, and how many were made.
struct Doors {
    fake: Arc<Fake>,
    doors: Mutex<BTreeMap<String, Door>>,
    connects: AtomicU64,
}

impl Doors {
    fn new(doors: &[(&str, Door)]) -> Arc<Self> {
        Arc::new(Self {
            fake: Fake::new(fake::Config {
                mode: Mode::Ok,
                name: "docs".into(),
                ..Default::default()
            }),
            doors: Mutex::new(
                doors
                    .iter()
                    .map(|(n, d)| (n.to_string(), d.clone()))
                    .collect(),
            ),
            connects: AtomicU64::new(0),
        })
    }

    fn set(&self, server: &str, door: Door) {
        self.doors.lock().unwrap().insert(server.into(), door);
    }

    fn connects(&self) -> u64 {
        self.connects.load(Ordering::SeqCst)
    }
}

impl Connect for Doors {
    fn connect(
        &self,
        server: &str,
        _cfg: &McpServerConfig,
        _env: Vec<(String, String)>,
        _key: Key,
        _serve: Option<theseus_mcp::client::Served>,
    ) -> BoxFuture<'static, Result<Connected, String>> {
        self.connects.fetch_add(1, Ordering::SeqCst);
        let door = self
            .doors
            .lock()
            .unwrap()
            .get(server)
            .cloned()
            .unwrap_or(Door::Up);
        let fake = self.fake.clone();
        Box::pin(async move {
            match door {
                Door::Down(why) => Err(why),
                Door::Never => std::future::pending().await,
                Door::Up => {
                    let (ours, theirs) = tokio::io::duplex(1 << 16);
                    let (r, w) = tokio::io::split(theirs);
                    tokio::spawn(fake.serve_pipes(r, w));
                    let (r, w) = tokio::io::split(ours);
                    let (client, events) =
                        Client::connect(Transport::pipes(r, w), Default::default())
                            .await
                            .map_err(|e| e.to_string())?;
                    Ok(Connected { client, events })
                }
            }
        })
    }
}

fn disabled() -> McpServerConfig {
    McpServerConfig {
        enabled: false,
        ..server_cfg(&[])
    }
}

/// A board alone (no core), reaching its servers through `doors`.
fn board(servers: &[(&str, McpServerConfig)], doors: Arc<Doors>) -> Arc<McpBoard> {
    let cfg = crate::config::McpConfig {
        servers: servers
            .iter()
            .map(|(n, c)| (n.to_string(), c.clone()))
            .collect(),
    };
    McpBoard::new(
        &cfg,
        Arc::new(McpCatalog::default()),
        Arc::new(crate::broker::Broker::empty()),
        crate::secrets::SecretBoard::empty(),
        doors,
        |_| None,
    )
}

/// Let the board's tasks run, on tokio's clock, paused or not.
async fn settle() {
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
}

struct Rig {
    core: Arc<Core>,
    doors: Arc<Doors>,
    model: Arc<Model>,
    /// The server the scripted model asks to restart.
    ask: Arc<Mutex<String>>,
    _dir: tempfile::TempDir,
}

/// A daemon with these servers, at `notify` enforcement, whose model asks `mcp_restart` for the
/// server `Rig::ask` names, once a turn, and then says it is done.
fn rig(servers: &[(&str, McpServerConfig)], doors: Arc<Doors>) -> Rig {
    rig_with(servers, doors, |_| {})
}

/// [`rig`], with `tweak` run on the settings before the core is built.
fn rig_with(
    servers: &[(&str, McpServerConfig)],
    doors: Arc<Doors>,
    tweak: impl FnOnce(&mut Config),
) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("work");
    std::fs::create_dir_all(&root).unwrap();
    let mut cfg = Config::example();
    cfg.server.state_dir = dir.path().to_string_lossy().into_owned();
    cfg.tools.projects_dir = Some(root.canonicalize().unwrap().to_string_lossy().into_owned());
    cfg.tools.roots = vec![];
    cfg.policy.enforcement = Posture::Notify;
    cfg.places.owner = Some(vec![format!("discord:{OWNER}")]);
    for (name, server) in servers {
        cfg.mcp.servers.insert(name.to_string(), server.clone());
    }
    tweak(&mut cfg);
    let ask = Arc::new(Mutex::new("docs".to_string()));
    let asked = ask.clone();
    let model = Arc::new(Model {
        script: Box::new(move |req: &ProviderRequest| match answers_a_call(req) {
            true => Scripted::text("Done."),
            false => Scripted::tools(
                "",
                &[(
                    "r1",
                    "mcp_restart",
                    json!({"name": asked.lock().unwrap().clone()}),
                )],
            ),
        }),
        requests: Mutex::default(),
    });
    let store = Store::open(&dir.path().join("store")).unwrap();
    let core = Core::build(crate::rpc::Parts::for_tests(cfg, model.clone(), store)).unwrap();
    core.mcp.set_connect(doors.clone());
    Rig {
        core,
        doors,
        model,
        ask,
        _dir: dir,
    }
}

impl Rig {
    fn state(&self, name: &str) -> State {
        self.core.mcp.server(name).unwrap().state()
    }

    /// Start the board, and let `name` crash its way to `failed` on a paused clock (1 s, then 5 s).
    async fn fail(&self, name: &str) {
        self.core.mcp.start();
        tokio::time::pause();
        until("a failed server", || self.state(name) == State::Failed).await;
        tokio::time::resume();
    }

    /// A turn's request in `sid` as the owner's own, its input judged as `sink` says.
    fn request(&self, sid: &str, sink: impl FnOnce(EventSink) -> EventSink) -> TurnRequest {
        let rec: SessionRecord = self.core.store.get_session(sid).unwrap().unwrap();
        let (live, _) = self.core.live_profile();
        let target = self
            .core
            .runner
            .resolve_target(&live, None, None, None)
            .unwrap();
        TurnRequest {
            prompt: None,
            surface: None,
            session: rec,
            input: Some("start it again".into()),
            target,
            sink: sink(EventSink::new(self.core.bus.clone(), sid, None)),
            author: "test".into(),
            attachments: vec![],
            arrived: None,
            reply_to: None,
            answer_at: None,
        }
    }

    /// A turn of `sid` as the owner's own, its input judged as `sink` says.
    async fn turn_with(
        &self,
        sid: &str,
        sink: impl FnOnce(EventSink) -> EventSink,
    ) -> TurnSubmitResult {
        self.core.runner.run(self.request(sid, sink)).await.unwrap()
    }

    /// The call's result in `sid`.
    fn result(&self, sid: &str) -> (ResultStatus, String) {
        let (status, text, _) = result_of(&self.core, sid, "r1");
        (status, text)
    }
}

/// The issue's case: a server parked `failed` is started again by a turn of the owner's own
/// conversation. It asks nothing (no card), the gate tells the owner it ran, the board starts the
/// server on its one road (one connection, the crashes forgotten), and the result says what the
/// server was and what it is: ready, with its five tools, in the daemon's own words.
#[tokio::test]
async fn a_failed_server_is_started_again_from_the_owners_chat_and_said_to_be_ready() {
    let doors = Doors::new(&[("docs", Door::Down("the server exited with status 3".into()))]);
    let r = rig(&[("docs", server_cfg(&[]))], doors.clone());
    r.fail("docs").await;
    assert_eq!(r.state("docs"), State::Failed);
    assert_eq!(r.core.mcp.server("docs").unwrap().status().crashes, 3);
    let before = doors.connects();
    // The cause was fixed on the other side; nothing woke the parked server.
    doors.set("docs", Door::Up);
    settle().await;
    assert_eq!(r.state("docs"), State::Failed, "nothing wakes it by itself");

    let sid = session(&r.core, None);
    let res = r.turn_with(&sid, |s| s).await;
    assert!(res.awaiting_confirm.is_none(), "it asks nothing: {res:?}");
    let (status, text) = r.result(&sid);
    assert_eq!(status, ResultStatus::Ok, "{text}");
    assert!(
        text.starts_with(
            "MCP server docs was failed; it was started again and is ready now, with 5 tools"
        ),
        "{text}"
    );
    let (_, _, outside) = result_of(&r.core, &sid, "r1");
    assert!(!outside, "the daemon's own words, not a server's");
    assert_eq!(r.state("docs"), State::Ready);
    let st = r.core.mcp.server("docs").unwrap().status();
    assert_eq!((st.crashes, st.tools), (0, 5), "its crashes forgotten");
    assert_eq!(
        doors.connects(),
        before + 1,
        "one connection, on the one road"
    );
    // Told, not asked: the gate's notice, and nothing waits for a yes.
    let told = ledgered(&r.core, "tool.notified");
    assert!(
        told.iter().any(|n| n["tool"] == "mcp.restart"),
        "the owner is told it ran: {told:?}"
    );
    assert!(r.core.confirm_list().unwrap().is_empty());
    r.core.mcp.stop();
}

/// A server that is still broken ends again, and the result says how in the daemon's words: the
/// HTTP status and a standard code, never what the server wrote (it is outside text). A start that
/// ended some other way is only said not to have come up. The board then tries again by itself.
#[tokio::test]
async fn a_server_that_ends_again_is_said_to_with_its_status_and_never_its_words() {
    let words = "words of the server's own, here to be found";
    let refused =
        format!(r#"HTTP 403: {{"error":"insufficient_scope","error_description":"{words}"}}"#);
    for (why, says) in [
        (
            refused.as_str(),
            "it refused the connection with HTTP 403 (insufficient_scope)",
        ),
        (
            "the server exited with status 3",
            "its connection did not come up",
        ),
    ] {
        let doors = Doors::new(&[("docs", Door::Down(why.into()))]);
        let r = rig(&[("docs", server_cfg(&[]))], doors.clone());
        r.fail("docs").await;
        let sid = session(&r.core, None);
        r.turn_with(&sid, |s| s).await;
        let (status, text) = r.result(&sid);
        assert_eq!(status, ResultStatus::Ok, "the call worked: {text}");
        assert!(
            text.contains("was failed; it was started again and ended again"),
            "{text}"
        );
        assert!(text.contains(says), "{text}");
        assert!(!text.contains(words), "a server's own words: {text}");
        assert!(!text.contains("status 3"), "a server's own words: {text}");
        assert!(text.contains("keeps trying by itself"), "{text}");
        assert!(
            matches!(r.state("docs"), State::Restarting | State::Failed),
            "{:?}",
            r.state("docs")
        );
        r.core.mcp.stop();
    }
}

/// The CLI's refusals, from the tool: a server that is not configured and one that is disabled are
/// refused in the words `theseus mcp restart` says them in (the one road's), the call is an error the
/// model reads, and nothing is started.
#[tokio::test]
async fn an_unknown_and_a_disabled_server_are_refused_in_the_clis_words() {
    let doors = Doors::new(&[]);
    let r = rig(
        &[("docs", server_cfg(&[])), ("off", disabled())],
        doors.clone(),
    );
    r.core.mcp.start();
    settle().await;
    for name in ["nobody", "off"] {
        *r.ask.lock().unwrap() = name.to_string();
        let sid = session(&r.core, None);
        r.turn_with(&sid, |s| s).await;
        let (status, text) = r.result(&sid);
        assert_eq!(status, ResultStatus::Error, "{name}: {text}");
        // The CLI's words, through the method it calls.
        let cli = rpc(&r.core, "mcp.restart", json!({"name": name})).await;
        assert_eq!(text, cli["error"]["message"].as_str().unwrap(), "{name}");
    }
    let (_, text) = {
        *r.ask.lock().unwrap() = "nobody".into();
        let sid = session(&r.core, None);
        r.turn_with(&sid, |s| s).await;
        r.result(&sid)
    };
    assert_eq!(
        text,
        r#"no MCP server "nobody" is configured (the servers: docs, off)"#
    );
    let (_, off) = {
        *r.ask.lock().unwrap() = "off".into();
        let sid = session(&r.core, None);
        r.turn_with(&sid, |s| s).await;
        r.result(&sid)
    };
    assert_eq!(
        off,
        "MCP server off is disabled (enabled = false in its [mcp.servers] table)"
    );
    assert_eq!(r.state("off"), State::Disabled);
    assert_eq!(
        doors.connects(),
        1,
        "only docs' own start: no refusal started anything"
    );
    r.core.mcp.stop();
}

/// A daemon whose `docs` server is parked `failed`, its cause fixed since (its door is up), so that a
/// restart that is wrongly allowed would show: the connections made before any call.
async fn parked() -> (Rig, u64) {
    let doors = Doors::new(&[("docs", Door::Down("the server exited with status 3".into()))]);
    // The self loop's execution is one of the callers the wall refuses, and a turn of it needs the loop on.
    let r = rig_with(&[("docs", server_cfg(&[]))], doors.clone(), |c| {
        c.self_improve.mode = theseus_protocol::rsi::SelfMode::Act;
    });
    r.core.bind_places(vec![crate::places::BoundPlace {
        target: "discord:channel:900000000000000078".into(),
        name: "#lab".into(),
        private: true,
        ..Default::default()
    }]);
    r.fail("docs").await;
    let before = doors.connects();
    doors.set("docs", Door::Up);
    (r, before)
}

/// The call in `sid` was refused with `status` and `says`, and **nothing was started**: the server is
/// still failed and no connection was made.
fn refused_by(r: &Rig, sid: &str, (status, says): (ResultStatus, &str), who: &str, before: u64) {
    let (got, text) = r.result(sid);
    assert_eq!(got, status, "{who}: {text}");
    assert!(text.contains(says), "{who}: {text}");
    assert_eq!(r.state("docs"), State::Failed, "{who}: it was started");
    assert_eq!(r.doors.connects(), before, "{who}: a connection was made");
}

/// Who, the place: a shared place is not offered the tool at all and a call made there is declined by
/// the place rule; a private guild channel with another person's turn in it is refused by the wall; the
/// owner's own DM restarts it. Each refusal says why, in words the model reads, and nothing is started.
#[tokio::test]
async fn a_shared_place_and_a_guild_channel_are_refused_and_the_owners_own_dm_restarts_it() {
    let (r, before) = parked().await;
    let shared = session(&r.core, Some("channel:900000000000000077"));
    r.turn_with(&shared, |s| s).await;
    refused_by(
        &r,
        &shared,
        (ResultStatus::Declined, "not offered in a shared place"),
        "a shared channel",
        before,
    );
    let trusted = session(&r.core, Some("channel:900000000000000078"));
    let guest = crate::config_change::tests_wall::mark_of(OWNER + 404, false);
    r.turn_with(&trusted, |s| s.with_arrival(Some(guest))).await;
    refused_by(
        &r,
        &trusted,
        (ResultStatus::Error, crate::config_change::wall::OTHERS_TAIL),
        "a guest in a trusted channel",
        before,
    );
    // The owner's own DM restarts it.
    let sid = session(&r.core, Some(&format!("dm:{OWNER}")));
    r.turn_with(&sid, |s| s).await;
    let (status, text) = r.result(&sid);
    assert_eq!(status, ResultStatus::Ok, "{text}");
    assert!(text.contains("is ready now"), "{text}");
    assert_eq!(r.state("docs"), State::Ready);
    assert_eq!(
        r.doors.connects(),
        before + 1,
        "one start, by the owner's own turn"
    );
    r.core.mcp.stop();
}

/// Who, the owner's own turn (issue 91): in the guild channel he trusts, as in his DM and at his
/// terminal, it restarts the server.
#[tokio::test]
async fn the_wall_is_the_owners_own_turn_in_a_private_place() {
    for place in [
        Some("channel:900000000000000078".to_string()),
        Some(format!("dm:{OWNER}")),
        None,
    ] {
        let (r, before) = parked().await;
        let sid = session(&r.core, place.as_deref());
        let own = crate::config_change::tests_wall::mark_of(OWNER, true);
        r.turn_with(&sid, |s| s.with_arrival(Some(own))).await;
        let (status, text) = r.result(&sid);
        assert_eq!(status, ResultStatus::Ok, "{place:?}: {text}");
        assert!(text.contains("is ready now"), "{place:?}: {text}");
        assert_eq!(r.state("docs"), State::Ready, "{place:?}");
        assert_eq!(
            r.doors.connects(),
            before + 1,
            "{place:?}: one start, by the owner's own turn"
        );
        r.core.mcp.stop();
    }
}

/// Who, the session: a task's session (a routine's run is one) and the self loop's execution are not
/// the owner's own conversation; each is refused before anything starts. An MCP client's acting calls
/// wait at its floor (step 41b), as `mcp.attach`'s do, so its call is parked for the owner's yes before
/// the tool's wall is reached: nothing starts either way (the wall's own principal clause is the self
/// loop's case here and `config_change::wall`'s tests).
#[tokio::test]
async fn a_task_the_self_loop_and_a_client_are_refused_or_parked_and_nothing_starts() {
    let (r, before) = parked().await;
    let parent = session(&r.core, None);
    let mut rec = SessionRecord::new(SessionKind::Task, None);
    rec.task = Some(crate::session::TaskOf {
        parent_session: parent,
        parent_execution: "exe_none".into(),
        by: "call_none".into(),
        target: None,
        arrangement: None,
        check: None,
        notify_done: false,
    });
    r.core.store.put_session(&rec.session_id, &rec).unwrap();
    r.turn_with(&rec.session_id, |s| s).await;
    let want = (ResultStatus::Error, "not for a task's session");
    refused_by(&r, &rec.session_id, want, "a task", before);
    for principal in [crate::rsi::backlog::PRINCIPAL, crate::mcp_server::PRINCIPAL] {
        let sid = session(&r.core, None);
        let rec: SessionRecord = r.core.store.get_session(&sid).unwrap().unwrap();
        let e = r
            .core
            .kernel
            .open_execution(
                &sid,
                rec.kind,
                theseus_kernel::Authority {
                    principal: principal.into(),
                    ..Default::default()
                },
                None,
                None,
            )
            .unwrap();
        r.core
            .store
            .update_session(&sid, |rec: &mut SessionRecord| {
                rec.execution_id = Some(e.id.clone());
                Ok(vec![])
            })
            .unwrap();
        let res = r.turn_with(&sid, |s| s).await;
        match principal == crate::mcp_server::PRINCIPAL {
            true => {
                assert_eq!(res.stop_reason, "awaiting_confirm", "{principal}: {res:?}");
                assert_eq!(
                    r.state("docs"),
                    State::Failed,
                    "{principal}: it was started"
                );
                assert_eq!(
                    r.doors.connects(),
                    before,
                    "{principal}: a connection was made"
                );
            }
            false => {
                let want = (ResultStatus::Error, "only for the owner's own conversation");
                refused_by(&r, &sid, want, principal, before);
            }
        }
    }
    r.core.mcp.stop();
}

/// Who, the hand: a message that came through an agent's process or a job's, and another participant's
/// turn (a bot's, issue 76), are not the owner's own word; each is refused before anything starts.
#[tokio::test]
async fn an_agents_process_a_job_and_another_participants_turn_are_refused() {
    let (r, before) = parked().await;
    for agent in ["agent:claude", crate::peer_proc::JOB] {
        let sid = session(&r.core, None);
        r.turn_with(&sid, |s| s.from_agent(Some(agent.into())))
            .await;
        refused_by(
            &r,
            &sid,
            (ResultStatus::Error, "an agent's process"),
            agent,
            before,
        );
    }
    let sid = session(&r.core, None);
    let bot = crate::exchange::OwnerMark {
        node: String::new(),
        in_person: false,
        owner_handle: Some(false),
        peer: crate::exchange::Peer::Transport,
        agent: None,
        surface: "discord".into(),
        place: "discord:channel:900000000000000010".into(),
        arrived_session: sid.clone(),
        ran_session: sid.clone(),
        author: Some("discord:900000000000000404".into()),
        at_ms: 0,
    };
    r.turn_with(&sid, |s| s.with_arrival(Some(bot))).await;
    refused_by(
        &r,
        &sid,
        (ResultStatus::Error, "another participant's"),
        "a bot",
        before,
    );
    r.core.mcp.stop();
}

/// The place rule: a private place's turn is offered the tool, and a shared place's is not.
#[tokio::test]
async fn a_shared_place_is_not_offered_the_tool_and_a_private_one_is() {
    let r = rig(&[("docs", server_cfg(&[]))], Doors::new(&[]));
    r.core.mcp.start();
    settle().await;
    let private = session(&r.core, None);
    let shared = session(&r.core, Some("channel:4242"));
    r.turn_with(&shared, |s| s).await;
    r.turn_with(&private, |s| s).await;
    let reqs = r.model.requests.lock().unwrap().clone();
    let first = offered(&reqs[0]);
    assert!(
        !first.contains(&"mcp_restart".to_string()),
        "a shared place is offered no restart: {first:?}"
    );
    let later = offered(reqs.last().unwrap());
    assert!(
        later.contains(&"mcp_restart".to_string()),
        "a private place is: {later:?}"
    );
    r.core.mcp.stop();
}

/// A restart of a server that is ready is a real restart, and the result reads the NEW connection:
/// the old one still reads `ready` for a moment after the ask, and that is not an answer. One more
/// connection was made, and the server is the one the restart started.
#[tokio::test(start_paused = true)]
async fn a_ready_server_is_started_again_and_the_old_connection_is_not_mistaken_for_it() {
    let doors = Doors::new(&[]);
    let b = board(&[("docs", server_cfg(&[]))], doors.clone());
    b.start();
    let s = b.server("docs").unwrap().clone();
    until("a ready server", || s.state() == State::Ready).await;
    let before = doors.connects();
    let done = b.restart_and_settle("docs").await.unwrap();
    assert_eq!(
        (done.was, done.now, done.settled),
        (State::Ready, State::Ready, true)
    );
    assert_eq!(done.tools, 5);
    assert_eq!(doors.connects(), before + 1, "a new connection was made");
    assert!(
        done.words().starts_with(
            "MCP server docs was ready; it was started again and is ready now, with 5 tools"
        ),
        "{}",
        done.words()
    );
    b.stop();
}

/// A server that signs in and has none is not helped by a restart, and the result says so and what
/// helps: it is not a crash, so nothing is counted and nothing is tried.
#[tokio::test(start_paused = true)]
async fn a_server_that_needs_a_sign_in_is_said_to_and_a_restart_is_not_a_crash() {
    let doors = Doors::new(&[]);
    let signing = McpServerConfig {
        command: vec![],
        url: Some("https://docs.example.invalid/mcp".into()),
        oauth: Some(crate::config::mcp::McpOauth::default()),
        ..server_cfg(&[])
    };
    let b = board(&[("docs", signing)], doors.clone());
    b.start();
    let s = b.server("docs").unwrap().clone();
    until("a server that needs a sign-in", || {
        s.state() == State::NeedsSignIn
    })
    .await;
    let done = b.restart_and_settle("docs").await.unwrap();
    assert_eq!(
        (done.was, done.now, done.settled),
        (State::NeedsSignIn, State::NeedsSignIn, true)
    );
    let words = done.words();
    assert!(
        words.starts_with("MCP server docs was waiting for a sign-in; it was started again,"),
        "{words}"
    );
    assert!(words.contains("it needs a sign-in"), "{words}");
    assert!(words.contains("mcp_sign_in_offer"), "{words}");
    assert!(words.contains("theseus mcp login docs"), "{words}");
    assert_eq!(s.status().crashes, 0, "not a crash");
    assert_eq!(doors.connects(), 0, "nothing was tried");
    b.stop();
}

/// The wait has a bound: a server whose own start timeout is long is waited for 60 s at most, and a
/// start that has not come to anything by then is said to be still going, not to have failed.
#[tokio::test(start_paused = true)]
async fn the_wait_is_bounded_and_says_a_start_still_going_is_still_going() {
    let doors = Doors::new(&[("docs", Door::Never)]);
    let hung = McpServerConfig {
        start_timeout_secs: 300,
        ..server_cfg(&[])
    };
    let b = board(&[("docs", hung)], doors.clone());
    b.start();
    let s = b.server("docs").unwrap().clone();
    until("a start in flight", || s.state() == State::Starting).await;
    let t0 = tokio::time::Instant::now();
    let done = b.restart_and_settle("docs").await.unwrap();
    assert!(!done.settled, "{done:?}");
    assert_eq!((done.was, done.now), (State::Starting, State::Starting));
    let waited = t0.elapsed();
    assert!(
        waited >= crate::mcp::restart::MAX_WAIT
            && waited < crate::mcp::restart::MAX_WAIT + Duration::from_secs(1),
        "{waited:?}"
    );
    let words = done.words();
    assert!(
        words.contains("had not finished starting after 60 s"),
        "{words}"
    );
    assert!(words.contains("it is starting now"), "{words}");
    b.stop();
}

/// A server's own start timeout and a little slack is the bound when it is shorter: the board's
/// attempt ends by then, so the answer is the attempt's end and never the bound's.
#[tokio::test(start_paused = true)]
async fn a_hung_start_ends_at_its_own_timeout_and_is_said_to_have_ended() {
    let doors = Doors::new(&[("docs", Door::Never)]);
    let short = McpServerConfig {
        start_timeout_secs: 2,
        ..server_cfg(&[])
    };
    let b = board(&[("docs", short)], doors.clone());
    b.start();
    let s = b.server("docs").unwrap().clone();
    until("a start in flight", || s.state() == State::Starting).await;
    let done = b.restart_and_settle("docs").await.unwrap();
    assert!(done.settled, "{done:?}");
    assert_eq!(done.was, State::Starting);
    // The permit the ask left is taken as the attempt ends, so the board may already be starting it
    // again: the counter, not the state, says the attempt ended.
    assert!(
        matches!(
            done.now,
            State::Restarting | State::Starting | State::Failed
        ),
        "{:?}",
        done.now
    );
    assert!(
        done.words().contains("its connection did not come up"),
        "{}",
        done.words()
    );
    assert!(!done.words().contains("is ready now"), "{}", done.words());
    b.stop();
}

/// The words of a refusal and of a result are fixed text, the same from both doors, and the
/// daemon's alone.
#[test]
fn the_words_are_the_daemons_own() {
    assert_eq!(
        Refused::Disabled.words("docs"),
        "MCP server docs is disabled (enabled = false in its [mcp.servers] table)"
    );
    let none = Refused::Unknown { known: vec![] };
    assert_eq!(
        none.words("x"),
        r#"no MCP server "x" is configured (the servers: none)"#
    );
    assert_eq!(ended_how(None), "its connection did not come up");
    assert_eq!(
        ended_how(Some(
            r#"the server answered error -32603: words of its own"#
        )),
        "it refused the connection with JSON-RPC error -32603"
    );
    let r = Restarted {
        name: "docs".into(),
        was: State::Failed,
        now: State::Starting,
        settled: false,
        tools: 0,
        how: None,
        sign_in: None,
        waited_ms: 60_000,
        bound_secs: 60,
    };
    assert_eq!(
        r.words(),
        "MCP server docs was failed; it was started again and had not finished starting after 60 s \
         (the wait's bound); it is starting now and Theseus keeps going. `theseus mcp` shows where it is."
    );
    assert_eq!(r.meta()["now"], "starting");
    assert_eq!(r.meta()["settled"], false);
    let up = Restarted {
        now: State::Ready,
        settled: true,
        tools: 1,
        waited_ms: 1_400,
        ..r
    };
    assert_eq!(
        up.words(),
        "MCP server docs was failed; it was started again and is ready now, with 1 tool (up in 1.4 s)."
    );
}

/// The tool's own description and schema keep to what the model needs and say who may call it.
#[test]
fn the_tool_says_who_it_is_for() {
    use theseus_tools::{Backend, Retry, Tool, ToolClass};
    let t = crate::mcp::restart::Restart;
    assert_eq!(t.name(), "mcp.restart");
    assert_eq!(t.wire_name(), "mcp_restart");
    assert!(t
        .description()
        .ends_with("Offered only to the owner, in a private place."));
    assert_eq!(
        (t.class(), t.backend(), t.retry()),
        (ToolClass::Run, Backend::Harness, Retry::NonRepeatable)
    );
    let schema = t.input_schema();
    assert_eq!(schema["required"], json!(["name"]));
    assert_eq!(schema["additionalProperties"], json!(false));
    let ctx = theseus_tools::ToolCtx::for_tests(std::path::Path::new("/tmp"));
    assert_eq!(
        t.plan(&json!({"name": "docs"}), &ctx).unwrap().summary,
        "start the MCP server docs again"
    );
    assert!(t.plan(&json!({"name": "docs", "all": true}), &ctx).is_err());
    assert!(t.plan(&json!({}), &ctx).is_err());
}

/// A stop ends the wait at once: the call is a task a cancel reaches, so the owner's `/stop` is not held
/// for a minute behind a server that will not come up. The restart it asked for stands.
#[tokio::test]
async fn a_stop_ends_the_wait_at_once() {
    let doors = Doors::new(&[("docs", Door::Never)]);
    let hung = McpServerConfig {
        start_timeout_secs: 300,
        ..server_cfg(&[])
    };
    let r = rig(&[("docs", hung)], doors.clone());
    r.core.mcp.start();
    until("a start in flight", || r.state("docs") == State::Starting).await;
    let sid = session(&r.core, None);
    // The turn ends in an error when its execution is cancelled, as a stopped turn does.
    let running = {
        let (core, req) = (r.core.clone(), r.request(&sid, |s| s));
        tokio::spawn(async move {
            let _ = core.runner.run(req).await;
        })
    };
    let mut call = None;
    until("the restart in flight", || {
        call = r.core.kernel.actions().unwrap().into_iter().find(|a| {
            a.tool == "mcp.restart" && a.state == theseus_kernel::ActionState::Dispatched
        });
        call.is_some()
    })
    .await;
    let call = call.unwrap();
    // Its task reachable by the cancel: one that lands before is `unsupported` and settles nothing.
    until("the wait's task is tracked", || {
        r.core.tools.stops.tracks(&call.correlation_id)
    })
    .await;
    let t0 = std::time::Instant::now();
    let (_, _, verdicts) = r
        .core
        .cancel_execution_judged(&call.execution_id, "test")
        .await
        .unwrap();
    assert_eq!(verdicts[0].state.as_str(), "termination_verified");
    tokio::time::timeout(Duration::from_secs(30), running)
        .await
        .expect("the turn ended")
        .unwrap();
    assert!(
        t0.elapsed() < Duration::from_secs(30),
        "the stop was held for the wait: {:?}",
        t0.elapsed()
    );
    let e = r
        .core
        .kernel
        .execution(&call.execution_id)
        .unwrap()
        .unwrap();
    assert_eq!(e.state.as_str(), "cancelled");
    r.core.mcp.stop();
}

/// A call run again after a restart is not run twice: it answers that its outcome is not known, in
/// the daemon's words, as a request that was out does. And no routine's grant names the tool: a
/// routine's run is a task's session, which the wall refuses, so the grant is refused at creation.
#[test]
fn a_re_run_is_unknown_and_never_run_twice_and_no_routine_may_name_it() {
    let (text, meta) = crate::mcp::restart::again().unwrap();
    assert!(
        text.contains("whether the server was started again is not known"),
        "{text}"
    );
    assert!(text.contains("it was not asked again"), "{text}");
    assert_eq!(meta, json!({"outcome_unknown": true}));
    assert!(crate::routine::grant::NEVER.contains(&crate::mcp::restart::RESTART));
}

/// Issue 81, through the core: a parked server is retried on its own, the failure is told once (one
/// `mcp.failed` row, and a retry that fails again adds nothing), and the retry that comes up is
/// ready, with a start and a ready of its own in the ledger and no second failure.
#[tokio::test(start_paused = true)]
async fn a_failed_server_is_retried_on_its_own_and_the_failure_is_told_once() {
    let doors = Doors::new(&[("docs", Door::Down("the server exited with status 3".into()))]);
    let r = rig(&[("docs", server_cfg(&[]))], doors.clone());
    r.core.mcp.start();
    until("a failed server", || r.state("docs") == State::Failed).await;
    until("one failure row", || {
        ledgered(&r.core, "mcp.failed").len() == 1
    })
    .await;
    let failed_at = doors.connects();
    // The first retry, still broken: one start, `failed` again, and nothing new said.
    let first = crate::mcp::retry::retry_delay("docs", 0);
    tokio::time::sleep(first + Duration::from_secs(30)).await;
    settle().await;
    assert_eq!(doors.connects(), failed_at + 1, "one start");
    assert_eq!(r.state("docs"), State::Failed);
    // The cause is fixed on the other side; the next retry brings it up.
    doors.set("docs", Door::Up);
    let second = crate::mcp::retry::retry_delay("docs", 1);
    tokio::time::sleep(second).await;
    until("ready on its own", || r.state("docs") == State::Ready).await;
    assert_eq!(doors.connects(), failed_at + 2);
    until("its ready row", || {
        !ledgered(&r.core, "mcp.ready").is_empty()
    })
    .await;
    assert_eq!(
        ledgered(&r.core, "mcp.failed").len(),
        1,
        "told once: the retry that failed again said nothing, and the one that came up is no failure"
    );
    r.core.mcp.stop();
}

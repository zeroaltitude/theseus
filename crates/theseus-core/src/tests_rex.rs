//! The Rex tools through the whole core (issue 83): every act asks whatever would loosen another
//! call, and its card shows the exact text, the pane and the server; one press runs one call; only
//! the owner's own press answers it; reads run at their posture and their screen is cut and marked
//! outside text; a shared place, a task and an agent's message are refused before any card.
//!
//! No Rex runs here: a stand-in `rex` program (a shell script) keeps each call's arguments, one line
//! a call, and answers a listing, a capture and an open with canned text.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{json, Value};
use theseus_protocol::{SessionKind, TurnSubmitResult};

use crate::bus::EventSink;
use crate::node::{Body, ResultStatus};
use crate::policy::Posture;
use crate::provider::{FakeProvider, Scripted};
use crate::session::SessionRecord;
use crate::store::Store;
use crate::turn::TurnRequest;
use crate::{Config, Core};

/// The owner's Discord id, as `[places] owner` names it.
const OWNER: u64 = 900_000_000_000_000_001;
/// The pane every act names.
const PANE: &str = "block:01a28c7b-ac23-7bc3-9932-f3c7fac18f6d";

struct Rig {
    core: Arc<Core>,
    dir: tempfile::TempDir,
    sock: PathBuf,
}

/// The stand-in `rex`: each call's arguments to `calls`, one line a call (the words joined by `|`, a
/// line break in a word written `~`), and canned answers by the subcommand (its ninth word, after the options every call carries).
fn stand_in(dir: &Path) -> PathBuf {
    let calls = dir.join("calls");
    let script = format!(
        r#"#!/bin/sh
printf '%s|' "$@" | tr '\n' '~' >> '{calls}'
echo >> '{calls}'
case "$8" in
  do) printf '%s' '{{"sessions":[{{"session_id":"session:1","label":"tide","panes":[{{"block_id":"{PANE}","label":"agent","status":{{"records":[{{"state":"blocked","kind":"question","app":"fakeagent","msg":"Proceed?","updated_at":"t1"}}]}}}}]}}]}}' ;;
  capture) i=1; while [ $i -le 100 ]; do echo "screen-line-$i"; i=$((i+1)); done ;;
  run|new) echo '{{"block_ids":["block:0000aaaa-1111"]}}' ;;
esac
"#,
        calls = calls.display()
    );
    let p = dir.join("rex");
    std::fs::write(&p, script).unwrap();
    std::fs::set_permissions(&p, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    p
}

/// A configured daemon that names one Rex server (the stand-in's), at `notify`; `tweak` says the rest.
fn rig(script: Vec<Scripted>, tweak: impl FnOnce(&mut Config)) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("work");
    std::fs::create_dir_all(&root).unwrap();
    let mut cfg = Config::example();
    cfg.server.state_dir = dir.path().join("state").to_string_lossy().into_owned();
    cfg.tools.projects_dir = Some(root.canonicalize().unwrap().to_string_lossy().into_owned());
    cfg.tools.roots = vec![];
    cfg.policy.enforcement = Posture::Notify;
    cfg.places.owner = Some(vec![format!("discord:{OWNER}")]);
    cfg.config_file = Some(dir.path().join("theseus.toml"));
    cfg.index.enabled = false;
    let sock = dir.path().join("rex.sock");
    cfg.rex.program = Some(stand_in(dir.path()).to_string_lossy().into_owned());
    cfg.rex.servers.insert(
        "lab".into(),
        crate::config::rex::RexServer {
            server: sock.to_string_lossy().into_owned(),
            watch: false,
        },
    );
    tweak(&mut cfg);
    let store = Store::open(&dir.path().join("store")).unwrap();
    let fake = Arc::new(FakeProvider::scripted(script));
    let core = Core::build(crate::rpc::Parts::for_tests(cfg, fake, store)).unwrap();
    Rig { core, dir, sock }
}

fn call(tool: &str, input: Value) -> Scripted {
    Scripted::tools("The agent asks a question.", &[("t1", tool, input)])
}

impl Rig {
    fn session(&self, place: Option<&str>) -> String {
        let r = SessionRecord::new(SessionKind::Conversation, None);
        self.core.store.put_session(&r.session_id, &r).unwrap();
        if let Some(p) = place {
            self.core.outbox.bind_place(p, &r.session_id).unwrap();
        }
        r.session_id
    }

    async fn turn_with(
        &self,
        sid: &str,
        sink: impl FnOnce(EventSink) -> EventSink,
    ) -> TurnSubmitResult {
        let rec: SessionRecord = self.core.store.get_session(sid).unwrap().unwrap();
        let (live, _) = self.core.live_profile();
        let target = self
            .core
            .runner
            .resolve_target(&live, None, None, None)
            .unwrap();
        let sink = sink(EventSink::new(self.core.bus.clone(), sid, None));
        self.core
            .runner
            .run(TurnRequest {
                prompt: None,
                surface: None,
                session: rec,
                input: Some("answer the agent".into()),
                target,
                sink,
                author: "test".into(),
                attachments: vec![],
                arrived: None,
                reply_to: None,
                answer_at: None,
            })
            .await
            .unwrap()
    }

    async fn owners_turn(&self, sid: &str) -> TurnSubmitResult {
        let mark = crate::view_gate::test_mark(&self.core.runner, sid, true);
        self.turn_with(sid, |s| s.with_arrival(Some(mark)).from_owner(true))
            .await
    }

    /// Each call the stand-in was given, as its words.
    fn calls(&self) -> Vec<Vec<String>> {
        std::fs::read_to_string(self.dir.path().join("calls"))
            .unwrap_or_default()
            .lines()
            .map(|l| {
                l.trim_end_matches('|')
                    .split('|')
                    .map(str::to_string)
                    .collect()
            })
            .collect()
    }

    /// The calls past the options every call carries: the subcommand and its words.
    fn acts(&self) -> Vec<Vec<String>> {
        self.calls().into_iter().map(|c| c[7..].to_vec()).collect()
    }

    fn results(&self, sid: &str) -> Vec<(ResultStatus, String)> {
        self.core
            .store
            .session_nodes(sid)
            .unwrap()
            .into_iter()
            .filter_map(|(_, n)| match &n.body {
                Body::ToolResult {
                    status, content, ..
                } => Some((*status, content.clone())),
                _ => None,
            })
            .collect()
    }
}

/// Every setting that would let a call run unasked is set (an `open` enforcement, auto mode, an
/// `open` line for the read), and each act still asks on its own card, which shows the exact text
/// with its line break written out, the pane and the server's address; nothing is typed before its
/// own press, and one press types once. Every call carries `--autostart=false` and exactly the
/// server the settings name.
#[tokio::test]
async fn every_act_asks_and_one_press_types_exactly_what_the_card_shows() {
    let script = vec![
        Scripted::tools(
            "The agent asks whether to proceed.",
            &[
                (
                    "t1",
                    "rex_type",
                    json!({"pane": PANE, "text": "yes\nand more", "enter": true}),
                ),
                ("t2", "rex_key", json!({"pane": PANE, "keys": ["ctrl+c"]})),
            ],
        ),
        Scripted::text("Answered."),
    ];
    let r = rig(script, |c| c.policy.enforcement = Posture::Open);
    let sid = r.session(Some(&format!("dm:{OWNER}")));
    r.core
        .tools
        .modes
        .set(&sid, theseus_protocol::modes::SessionMode::Auto);
    let res = r.owners_turn(&sid).await;
    let exec = res.execution_id.clone().unwrap();
    let mut stop = res.stop_reason.clone();
    let mut seen = Vec::new();
    while stop == "awaiting_confirm" {
        let cards = r.core.pending_confirms(&sid).unwrap();
        assert_eq!(cards.len(), 1, "one card at a time: {cards:?}");
        let q = &cards[0];
        assert!(crate::rex::is_act(&q.tool), "{}", q.tool);
        assert!(q.grant_offer.is_none(), "no second yes is offered");
        let body = q.preview.as_ref().expect("the card's preview").body.clone();
        assert!(body.contains(PANE), "{body}");
        assert!(
            body.contains(&format!("Rex server lab ({})", r.sock.display())),
            "{body}"
        );
        let sent = r.acts().iter().filter(|a| a[0] != "do").count();
        assert_eq!(
            sent,
            [0, 2][seen.len()],
            "nothing is sent before its own press"
        );
        seen.push(body);
        r.core
            .confirm_action(&q.correlation_id, true, None, "test")
            .unwrap();
        stop = r
            .core
            .continue_execution(&exec)
            .await
            .unwrap()
            .unwrap()
            .stop_reason;
    }
    assert_eq!(seen.len(), 2, "each act asked: {seen:?}");
    assert!(
        seen[0].ends_with(", then press Enter, exactly:\nyes\\nand more"),
        "{}",
        seen[0]
    );
    assert!(
        seen[1].starts_with("press these keys in the pane") && seen[1].ends_with(":\nctrl+c"),
        "{}",
        seen[1]
    );
    // The words as the stand-in got them, the line break included (its log writes it `~`).
    let log = std::fs::read_to_string(r.dir.path().join("calls")).unwrap();
    assert_eq!(log.matches("|send|--block|").count(), 1, "{log}");
    assert!(
        log.contains(&format!("|send|--block|{PANE}|--|yes~and more|")),
        "{log}"
    );
    assert_eq!(
        log.matches("|send-key|--block|").count(),
        2,
        "Enter, then ctrl+c: {log}"
    );
    assert!(
        log.contains(&format!("|send-key|--block|{PANE}|enter|")),
        "{log}"
    );
    assert!(
        log.contains(&format!("|send-key|--block|{PANE}|ctrl+c|")),
        "{log}"
    );
    for c in r.calls() {
        assert_eq!(c[0], "--autostart=false", "{c:?}");
        assert_eq!(
            c[5..7],
            ["--server".to_string(), r.sock.display().to_string()],
            "{c:?}"
        );
    }
    // Each act's gate record says it asks.
    for (_, n) in r.core.store.session_nodes(&sid).unwrap() {
        if let Body::ToolCall { gate: Some(g), .. } = &n.body {
            let d = g.decision.clone().unwrap_or_default();
            assert_eq!(d.posture.as_deref(), Some("approve"));
        }
    }
}

/// A read runs at its posture (no card at `notify`), gives the screen's last lines only, says so,
/// and its result is marked outside text; a listing gives each pane's label, id and what its
/// program reports, and teaches the board the pane's names, which a card then shows.
#[tokio::test]
async fn reads_run_at_their_posture_and_a_screen_is_cut_and_marked_outside() {
    let script = vec![
        Scripted::tools("Looking at the panes.", &[("t1", "rex_list", json!({}))]),
        Scripted::tools(
            "Reading it.",
            &[("t2", "rex_read", json!({"pane": PANE, "lines": 5}))],
        ),
        Scripted::text("Read."),
    ];
    let r = rig(script, |_| {});
    let sid = r.session(Some(&format!("dm:{OWNER}")));
    let res = r.owners_turn(&sid).await;
    assert_ne!(res.stop_reason, "awaiting_confirm", "{res:?}");
    let results = r.results(&sid);
    assert_eq!(results.len(), 2, "{results:?}");
    assert!(
        results.iter().all(|(s, _)| *s == ResultStatus::Ok),
        "{results:?}"
    );
    let listed = &results[0].1;
    assert!(listed.contains(&format!("pane \u{201c}agent\u{201d} {PANE}: blocked, question (fakeagent): \u{201c}Proceed?\u{201d}")), "{listed}");
    let screen = &results[1].1;
    assert!(screen.contains("its last 5 of 100 lines"), "{screen}");
    assert!(
        screen.contains("screen-line-100") && screen.contains("screen-line-96"),
        "{screen}"
    );
    assert!(!screen.contains("screen-line-95\n"), "{screen}");
    assert!(
        screen.contains("\u{201c}agent\u{201d} in session \u{201c}tide\u{201d}"),
        "{screen}"
    );
    let marked = r.core.store.session_nodes(&sid).unwrap().into_iter().any(|(_, n)| {
        matches!(&n.body, Body::ToolResult { content, .. } if content.contains("screen-line-100"))
            && format!("{:?}", n.body).contains(&format!("rex://lab/{PANE}"))
    });
    assert!(marked, "the screen is outside text");
    let named = r
        .core
        .tools
        .rex
        .named("lab", PANE)
        .expect("learned from the listing");
    assert_eq!(
        (named.session.as_str(), named.pane.as_str()),
        ("tide", "agent")
    );
}

/// The wall (issue 83, as issue 91 holds it for every owner-only tool): the owner's own turn in a
/// private place may call the Rex tools, a guild channel he trusts included, his DM and his terminal;
/// nobody else's: another person's turn in that channel, a task, a shared channel and a message that
/// came through an agent's process are each refused before any card, and nothing reaches the
/// stand-in. An act then asks; a read runs.
#[tokio::test]
async fn only_the_owners_own_private_turn_may_call_them() {
    let refused = |r: &Rig, sid: &str, res: &TurnSubmitResult, says: &str, who: &str| {
        assert_ne!(res.stop_reason, "awaiting_confirm", "{who}: {res:?}");
        assert!(
            r.core.pending_confirms(sid).unwrap().is_empty(),
            "{who}: a card was raised"
        );
        let results = r.results(sid);
        assert_eq!(results.len(), 1, "{who}: {results:?}");
        assert_ne!(results[0].0, ResultStatus::Ok, "{who}");
        assert!(results[0].1.contains(says), "{who}: {}", results[0].1);
        assert!(r.calls().is_empty(), "{who}: rex ran");
    };
    // The act asks; the read runs.
    let allowed = |r: &Rig, sid: &str, res: &TurnSubmitResult, act: bool, who: &str| match act {
        true => assert_eq!(res.stop_reason, "awaiting_confirm", "{who}: {res:?}"),
        false => {
            let results = r.results(sid);
            assert_eq!(results.len(), 1, "{who}: {results:?}");
            assert_eq!(results[0].0, ResultStatus::Ok, "{who}: {results:?}");
        }
    };
    let trusted = "channel:900000000000000078";
    let bind = |r: &Rig| {
        r.core.bind_places(vec![crate::places::BoundPlace {
            target: format!("discord:{trusted}"),
            name: "#lab".into(),
            private: true,
            ..Default::default()
        }]);
    };
    let script = |tool: &str| {
        let input = match tool {
            "rex_type" => json!({"pane": PANE, "text": "y"}),
            "rex_key" => json!({"pane": PANE, "keys": ["enter"]}),
            "rex_open" => json!({"argv": ["htop"]}),
            "rex_read" => json!({"pane": PANE}),
            _ => json!({}),
        };
        vec![call(tool, input), Scripted::text("Done.")]
    };
    for tool in ["rex_type", "rex_key", "rex_open", "rex_read", "rex_list"] {
        let act = matches!(tool, "rex_type" | "rex_key" | "rex_open");
        // His own turn in the channel he trusts.
        let r = rig(script(tool), |_| {});
        bind(&r);
        let sid = r.session(Some(trusted));
        let mark = crate::config_change::tests_wall::mark_of(OWNER, true);
        let res = r
            .turn_with(&sid, |s| s.with_arrival(Some(mark)).from_owner(true))
            .await;
        allowed(&r, &sid, &res, act, &format!("{tool}: a trusted channel"));
        // Another person's turn in it.
        let r = rig(script(tool), |_| {});
        bind(&r);
        let sid = r.session(Some(trusted));
        let guest = crate::config_change::tests_wall::mark_of(OWNER + 404, false);
        let res = r.turn_with(&sid, |s| s.with_arrival(Some(guest))).await;
        let who = format!("{tool}: a guest in a trusted channel");
        refused(
            &r,
            &sid,
            &res,
            crate::config_change::wall::OTHERS_TAIL,
            &who,
        );
        // A shared channel is not offered them.
        let r = rig(script(tool), |_| {});
        let sid = r.session(Some("channel:900000000000000077"));
        let res = r.owners_turn(&sid).await;
        let who = format!("{tool}: a shared channel");
        refused(&r, &sid, &res, "not offered in a shared one", &who);
        // A task's session.
        let r = rig(script(tool), |_| {});
        let parent = r.session(None);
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
        let res = r.owners_turn(&rec.session_id).await;
        let who = format!("{tool}: a task");
        refused(&r, &rec.session_id, &res, "not for a task's session", &who);
        // A message through an agent's process.
        let r = rig(script(tool), |_| {});
        let sid = r.session(None);
        let res = r
            .turn_with(&sid, |s| s.from_agent(Some("agent:claude".into())))
            .await;
        let who = format!("{tool}: an agent's message");
        refused(&r, &sid, &res, "not his own hand", &who);
        // His DM and his terminal.
        for place in [Some(format!("dm:{OWNER}")), None] {
            let r = rig(script(tool), |_| {});
            let sid = r.session(place.as_deref());
            let res = r.owners_turn(&sid).await;
            allowed(&r, &sid, &res, act, &format!("{tool}: {place:?}"));
        }
    }
}

/// Only the owner's own press approves an act: an agent's process on the CLI is refused, and so is a
/// yes in words; the card keeps waiting, nothing is typed, and his press then types once.
#[tokio::test]
async fn only_the_owners_own_press_approves_an_act() {
    let script = vec![
        call("rex_type", json!({"pane": PANE, "text": "y"})),
        Scripted::text("Done."),
    ];
    let r = rig(script, |_| {});
    let sid = r.session(Some(&format!("dm:{OWNER}")));
    let res = r.owners_turn(&sid).await;
    assert_eq!(res.stop_reason, "awaiting_confirm", "{res:?}");
    let q = r.core.pending_confirms(&sid).unwrap().remove(0);
    let agent = crate::approval::Answerer {
        label: "the CLI".into(),
        surface: crate::approval::Surface::Cli,
        discord: None,
        agent: Some("agent:claude".into()),
    };
    let e = r
        .core
        .confirm_action_with(&q.correlation_id, true, None, agent, Default::default())
        .unwrap_err();
    assert!(format!("{e:#}").contains("agent's process"), "{e:#}");
    let typed = r
        .core
        .answer_plain_act(&q, "yes", None, crate::test_support::owner_cli())
        .unwrap_err();
    assert!(typed.contains("a yes in words does not count"), "{typed}");
    assert_eq!(r.core.pending_confirms(&sid).unwrap().len(), 1);
    assert!(r.calls().is_empty(), "nothing typed");
    r.core
        .confirm_action(&q.correlation_id, true, None, "test")
        .unwrap();
    r.core
        .continue_execution(&res.execution_id.unwrap())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(r.acts().iter().filter(|a| a[0] == "send").count(), 1);
}

/// A `[policy.tools]` line may not lower an act below `approve`; a read's may.
#[test]
fn a_policy_line_may_not_lower_an_act() {
    let doc = |line: &str| {
        format!(
            "[secrets]\nanthropic_api_key = \"env:THESEUS_TEST_KEY\"\n[policy.tools]\n{line}\n\
             [rex.servers.lab]\nserver = \"/tmp/rex-lab/rex.sock\"\n"
        )
    };
    for t in crate::rex::ACTS {
        let e = Config::parse(&doc(&format!("{t:?} = \"open\""))).unwrap_err();
        assert!(
            format!("{e:#}").contains("no setting lowers that"),
            "{t}: {e:#}"
        );
        Config::parse(&doc(&format!("{t:?} = \"approve\""))).unwrap();
    }
    Config::parse(&doc("\"rex.read\" = \"open\"")).unwrap();
    Config::parse(&doc("\"rex.list\" = \"notify\"")).unwrap();
}

/// An approved act reaches only the server its card showed: when what the card kept is not the
/// server the settings name now (a change and a restart between the card and the press), nothing is
/// sent, and the call says why.
#[tokio::test]
async fn an_approved_act_reaches_only_the_server_its_card_showed() {
    let script = vec![
        call("rex_type", json!({"pane": PANE, "text": "y"})),
        Scripted::text("Done."),
    ];
    let r = rig(script, |_| {});
    let sid = r.session(Some(&format!("dm:{OWNER}")));
    let res = r.owners_turn(&sid).await;
    assert_eq!(res.stop_reason, "awaiting_confirm", "{res:?}");
    let q = r.core.pending_confirms(&sid).unwrap().remove(0);
    let key = format!("{}{}", crate::rex::tools::CARD_KEY, q.correlation_id);
    let kept: crate::rex::tools::Shown = r
        .core
        .store
        .get_meta(&key)
        .unwrap()
        .expect("the card's server");
    assert_eq!(kept.address, r.sock.display().to_string());
    let elsewhere = crate::rex::tools::Shown {
        server: "lab".into(),
        address: "/srv/elsewhere/server.sock".into(),
    };
    r.core.store.put_meta(&key, &elsewhere).unwrap();
    r.core
        .confirm_action(&q.correlation_id, true, None, "test")
        .unwrap();
    r.core
        .continue_execution(&res.execution_id.unwrap())
        .await
        .unwrap()
        .unwrap();
    let results = r.results(&sid);
    assert_eq!(results.len(), 1, "{results:?}");
    assert_ne!(results[0].0, ResultStatus::Ok);
    assert!(
        results[0]
            .1
            .contains("the card for this call showed Rex server lab (/srv/elsewhere/server.sock)"),
        "{}",
        results[0].1
    );
    assert!(r.acts().iter().all(|a| a[0] != "send"), "nothing typed");
}

/// Each placement of `rex.open` reaches rex as its own command (issue 138): a new session is `rex
/// new`, a window in a named session `rex run --session`, and a split `rex run --split <side>
/// --block <pane>`, the pane by its block id; each on the owner's press of its card.
#[tokio::test]
async fn an_open_reaches_rex_as_its_placement_says() {
    let words = |w: &[&str]| w.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    for (input, want) in [
        (
            json!({"argv": ["htop"]}),
            words(&["new", "theseus", "--json", "--", "htop"]),
        ),
        (
            json!({"argv": ["htop"], "session": "tide", "label": "top"}),
            words(&[
                "run",
                "--session",
                "tide",
                "--focus=false",
                "--json",
                "--label",
                "top",
                "--",
                "htop",
            ]),
        ),
        (
            json!({"argv": ["htop"], "placement": "split", "pane": PANE, "direction": "below"}),
            words(&[
                "run",
                "--split",
                "below",
                "--block",
                PANE,
                "--focus=false",
                "--json",
                "--",
                "htop",
            ]),
        ),
    ] {
        let script = vec![call("rex_open", input.clone()), Scripted::text("Opened.")];
        let r = rig(script, |_| {});
        let sid = r.session(Some(&format!("dm:{OWNER}")));
        let res = r.owners_turn(&sid).await;
        assert_eq!(res.stop_reason, "awaiting_confirm", "{input}: {res:?}");
        assert!(r.calls().is_empty(), "{input}: nothing before the press");
        let q = r.core.pending_confirms(&sid).unwrap().remove(0);
        r.core
            .confirm_action(&q.correlation_id, true, None, "test")
            .unwrap();
        r.core
            .continue_execution(&res.execution_id.unwrap())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(r.acts(), vec![want], "{input}");
        let results = r.results(&sid);
        assert_eq!(results.len(), 1, "{input}: {results:?}");
        assert_eq!(results[0].0, ResultStatus::Ok, "{input}: {results:?}");
        assert!(
            results[0].1.contains("opened the pane block:0000aaaa-1111"),
            "{input}: {results:?}"
        );
    }
}

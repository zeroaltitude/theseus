//! The owner's acts through the whole core (`owner_acts`): each act, one [`Case`], goes through the same tests. The model
//! asks in the owner's DM; the card names the exact item; his own press does it, and its row says who pressed and where.
//! Decline, an agent's process, a channel, a yes in words, a shared place, a task, another person's turn, and an item
//! that moved since the card each change nothing.

use std::path::Path;
use std::sync::Arc;

use serde_json::{json, Value};
use theseus_protocol::{ConfirmPreview, SessionKind, TurnSubmitResult};

use crate::policy::Posture;
use crate::provider::{FakeProvider, Scripted};
use crate::session::SessionRecord;
use crate::store::Store;
use crate::turn::TurnRequest;
use crate::{Config, Core};

/// The owner's Discord id, as `[places] owner` names it.
const OWNER: u64 = 900_000_000_000_000_007;

fn now() -> u64 {
    theseus_protocol::now_unix_ms()
}

/// A daemon started from a settings file (so the acts are registered), whose owner is [`OWNER`], answered by `fake`.
fn rig_with(dir: &Path, fake: Arc<FakeProvider>) -> Arc<Core> {
    rig_of(dir, fake, |_| {})
}

/// [`rig_with`], its settings changed by `edit` last.
fn rig_of(dir: &Path, fake: Arc<FakeProvider>, edit: impl FnOnce(&mut Config)) -> Arc<Core> {
    let root = dir.join("work");
    std::fs::create_dir_all(&root).unwrap();
    let mut cfg = Config::example();
    cfg.server.state_dir = dir.join("state").to_string_lossy().into_owned();
    cfg.tools.projects_dir = Some(root.canonicalize().unwrap().to_string_lossy().into_owned());
    cfg.tools.roots = vec![];
    cfg.policy.enforcement = Posture::Notify;
    cfg.places.owner = Some(vec![format!("discord:{OWNER}")]);
    cfg.config_file = Some(dir.join("theseus.toml"));
    cfg.index.enabled = false;
    edit(&mut cfg);
    cfg.validate().unwrap();
    let store = Store::open(&dir.join("store")).unwrap();
    Core::build(crate::rpc::Parts::for_tests(cfg, fake, store)).unwrap()
}

/// The tool results of `sid`, for a failure's message.
fn said(core: &Core, sid: &str) -> Vec<String> {
    core.store
        .session_nodes(sid)
        .unwrap()
        .into_iter()
        .filter_map(|(_, n)| match n.body {
            crate::node::Body::ToolResult { content, .. } => Some(content),
            _ => None,
        })
        .collect()
}

fn rows(core: &Core, kind: &str) -> Vec<Value> {
    crate::test_support::rows(core, kind)
}

/// A conversation bound to `place`.
fn session(core: &Core, place: &str) -> String {
    let r = SessionRecord::new(SessionKind::Conversation, None);
    core.store.put_session(&r.session_id, &r).unwrap();
    core.outbox.bind_place(place, &r.session_id).unwrap();
    r.session_id
}

/// The owner's own turn in `sid`, typed in person.
async fn owners_turn(core: &Arc<Core>, sid: &str, input: &str) -> TurnSubmitResult {
    let mark = crate::view_gate::test_mark(&core.runner, sid, true);
    turn_as(core, sid, input, |s| {
        s.with_arrival(Some(mark)).from_owner(true)
    })
    .await
}

/// A turn in `sid` whose input arrives as `sink` says.
async fn turn_as(
    core: &Arc<Core>,
    sid: &str,
    input: &str,
    sink: impl FnOnce(crate::bus::EventSink) -> crate::bus::EventSink,
) -> TurnSubmitResult {
    let rec: SessionRecord = core.store.get_session(sid).unwrap().unwrap();
    let (live, _) = core.live_profile();
    let target = core.runner.resolve_target(&live, None, None, None).unwrap();
    let sink = sink(crate::bus::EventSink::new(core.bus.clone(), sid, None));
    core.runner
        .run(TurnRequest {
            prompt: None,
            surface: None,
            session: rec,
            input: Some(input.into()),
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

/// One act, and the item its tests act on.
struct Case {
    tool: &'static str,
    wire: &'static str,
    /// Makes the item, and the call's input that names it.
    make: fn(&Core) -> Value,
    /// Every line the card must hold, given the input.
    card: fn(&Value) -> Vec<String>,
    /// Moves the item under a card.
    moves: fn(&Core, &Value),
    /// The act's row.
    row: &'static str,
    /// Whether the act was done to the item.
    done: fn(&Core, &Value) -> bool,
}

fn cases() -> Vec<Case> {
    vec![grant(), reopen(), settle(), forgive()]
}

/// A group of calls allowed in another conversation, whose call is longer than its listed words.
fn grant() -> Case {
    fn long() -> String {
        format!("reply in thread {} END", "x".repeat(180))
    }
    fn make(core: &Core) -> Value {
        let b = &core.tools.call_groups;
        let kind = crate::call_groups::Kind::ReviewPosts;
        b.offer("ses_else", "c1", kind, &long(), "jdg_1");
        let g = b.grant("ses_else", "c1", kind, now()).unwrap();
        json!({"id": g.id})
    }
    Case {
        tool: "grant.end",
        wire: "grant_end",
        make,
        card: |i| {
            vec![
                i["id"].as_str().unwrap().into(),
                long(),
                "in conversation ses_else".into(),
                "it would end by itself".into(),
                "asks again".into(),
            ]
        },
        moves: |core, i| {
            core.grant_end(i["id"].as_str().unwrap(), "another hand")
                .unwrap();
        },
        row: "grant.ended",
        done: |core, _| core.grants_list().grants.is_empty(),
    }
}

/// A task that spent $8.02 of its $8.00, reopened at $12.50.
fn reopen() -> Case {
    use theseus_kernel::{ExecState, Execution};
    fn put(core: &Core, e: &Execution) {
        let row = theseus_store::NewRecord::json(theseus_store::kinds::EXECUTION, Some(&e.id), e);
        core.store
            .append(&[row.unwrap().scoped(&e.session_id)])
            .unwrap();
    }
    fn of(core: &Core, i: &Value) -> Execution {
        let id = i["work"].as_str().unwrap();
        core.kernel.execution(id).unwrap().unwrap()
    }
    fn make(core: &Core) -> Value {
        let mut rec = SessionRecord::new(SessionKind::Conversation, None);
        rec.title = Some("Tide tables".into());
        core.store.put_session(&rec.session_id, &rec).unwrap();
        let who = theseus_kernel::Authority {
            principal: crate::turn::OPERATOR.into(),
            ..Default::default()
        };
        let kind = SessionKind::Conversation;
        let mut e = core
            .kernel
            .open_execution(&rec.session_id, kind, who, None, None)
            .unwrap();
        e.state = ExecState::BudgetExhausted;
        e.wake = None;
        e.ended_reason = Some("the budget is exhausted".into());
        e.budget.limit_micros = 8_000_000;
        e.budget.spent_micros = 8_020_000;
        put(core, &e);
        json!({"work": e.id, "limit_usd": 12.5})
    }
    Case {
        tool: "budget.reopen",
        wire: "budget_reopen",
        make,
        card: |i| {
            vec![
                i["work"].as_str().unwrap().into(),
                "Tide tables".into(),
                "spent so far: $8.02".into(),
                "$8.00 now, $12.50 after Approve ($4.50 more)".into(),
                "$4.48 above what it has spent".into(),
                "starts nothing by itself".into(),
            ]
        },
        // A late bill: it still can be reopened, but not on the figures he read.
        moves: |core, i| {
            let mut e = of(core, i);
            e.budget.spent_micros += 1_000_000;
            put(core, &e);
        },
        row: "budget.reopened",
        done: |core, i| {
            let e = of(core, i);
            assert!([8_000_000, 12_500_000].contains(&e.budget.limit_micros));
            e.state == ExecState::Waiting && e.budget.limit_micros == 12_500_000
        },
    }
}

/// A call of `tool` that holds $0.31245 as unknown spend: its id.
fn held(core: &Core, tool: &str) -> String {
    let who = theseus_kernel::Authority {
        principal: crate::turn::OPERATOR.into(),
        ..Default::default()
    };
    let k = &core.kernel;
    let kind = SessionKind::Conversation;
    let e = k
        .open_execution("ses_held", kind, who, Some(10_000_000), None)
        .unwrap();
    k.wake_input(&e.id).unwrap();
    let g = k.admit(&e.id).unwrap();
    let p = theseus_kernel::gate::Proposal {
        tool: tool.into(),
        args: json!({}),
        resource: None,
        policy_context: json!({}),
    };
    let class = theseus_kernel::RetryClass::SafeToRepeat;
    let a = k.plan_action(&g, &p, class, None, 312_450).unwrap();
    k.authorize(&a.correlation_id, &p, None).unwrap();
    k.dispatch(&a.correlation_id, None).unwrap();
    k.mark_unknown(&a.correlation_id, "connection lost")
        .unwrap();
    a.correlation_id
}

/// What the held call's work has spent and holds.
fn books(core: &Core, i: &Value) -> (u64, u64) {
    let a = core.kernel.action(i["call"].as_str().unwrap());
    let e = core.kernel.execution(&a.unwrap().unwrap().execution_id);
    let b = e.unwrap().unwrap().budget;
    (b.spent_micros, b.held_unknown_micros)
}

/// Another hand settles the call under the card.
fn settled_elsewhere(core: &Core, i: &Value) {
    let id = i["call"].as_str().unwrap();
    core.kernel
        .settle_held_spend(id, 7, "another hand")
        .unwrap();
}

/// A model's answer whose bill never came, settled at $0.12.
fn settle() -> Case {
    Case {
        tool: "spend.settle",
        wire: "spend_settle",
        make: |core| json!({"call": held(core, theseus_kernel::PROVIDER_TOOL), "usd": 0.12}),
        card: |i| {
            vec![
                i["call"].as_str().unwrap().into(),
                "a model's answer".into(),
                "held now, as unknown spend: $0.31245".into(),
                "it will count as: $0.12\n".into(),
                "its spend goes up by $0.12".into(),
                "check it against the provider's bill".into(),
                "The day's total keeps the larger".into(),
            ]
        },
        moves: settled_elsewhere,
        row: "action.resolved",
        done: |core, i| match books(core, i) {
            (120_000, 0) => true,
            b => {
                assert!([(0, 312_450), (7, 0)].contains(&b), "{b:?}");
                false
            }
        },
    }
}

/// A program's call, forgiven.
fn forgive() -> Case {
    Case {
        make: |core| json!({"call": held(core, "proc.run"), "forgive": true}),
        card: |i| {
            vec![
                i["call"].as_str().unwrap().into(),
                "Forgive a call".into(),
                "a call of proc.run".into(),
                "it will count as: $0.00: nothing".into(),
                "the $0.31245 held against".into(),
            ]
        },
        done: |core, i| books(core, i) == (0, 0),
        ..settle()
    }
}

/// The case's call, waiting at its card in the owner's DM: the core, its session, the question and the execution.
struct Asked {
    core: Arc<Core>,
    sid: String,
    q: theseus_protocol::ConfirmRequest,
    exe: String,
    input: Value,
    _dir: tempfile::TempDir,
}

/// A core with the case's item made, and the script that calls for it.
fn ready(c: &Case) -> (Arc<Core>, Value, tempfile::TempDir) {
    ready_of(c, |_| {})
}

fn ready_of(c: &Case, edit: impl FnOnce(&mut Config)) -> (Arc<Core>, Value, tempfile::TempDir) {
    let dir = crate::scratch::tempdir();
    let fake = Arc::new(FakeProvider::scripted(vec![]));
    let core = rig_of(dir.path(), fake.clone(), edit);
    let input = (c.make)(&core);
    fake.script.lock().unwrap().extend([
        Scripted::tools("On it.", &[("t1", c.wire, input.clone())]),
        Scripted::text("Done."),
    ]);
    (core, input, dir)
}

async fn asked(c: &Case) -> Asked {
    asked_of(c, |_| {}).await
}

async fn asked_of(c: &Case, edit: impl FnOnce(&mut Config)) -> Asked {
    let (core, input, _dir) = ready_of(c, edit);
    let sid = session(&core, &format!("dm:{OWNER}"));
    let res = owners_turn(&core, &sid, "do that one").await;
    assert_eq!(
        res.stop_reason,
        "awaiting_confirm",
        "{}: {res:?} {:?}",
        c.wire,
        said(&core, &sid)
    );
    let q = core.pending_confirms(&sid).unwrap().remove(0);
    assert_eq!(q.tool, c.tool);
    assert!(!(c.done)(&core, &input), "{}: a card alone acts", c.wire);
    Asked {
        exe: res.execution_id.unwrap(),
        core,
        sid,
        q,
        input,
        _dir,
    }
}

impl Asked {
    fn press(&self, approve: bool) {
        self.core
            .confirm_action(
                &self.q.correlation_id,
                approve,
                None,
                crate::test_support::owner_cli(),
            )
            .unwrap();
    }

    /// The turn goes on, and what the call's result said.
    async fn goes_on(&self) -> String {
        self.core.continue_execution(&self.exe).await.unwrap();
        said(&self.core, &self.sid).join("\n")
    }
}

/// The card names the exact item and what follows, is frozen, and his press does exactly that; the row says who pressed,
/// on which card and from where.
#[tokio::test]
async fn the_owners_press_does_exactly_what_the_card_said() {
    for c in cases() {
        let a = asked(&c).await;
        let p = a.q.preview.clone().expect("a card");
        println!("--- {}\n{}", c.wire, p.body);
        assert_eq!(p.kind, ConfirmPreview::POST, "no surface cuts it");
        for want in (c.card)(&a.input) {
            assert!(p.body.contains(&want), "{}: {want}: {}", c.wire, p.body);
        }
        a.press(true);
        // A double press: the second is told so, and takes nothing from the first.
        let id = &a.q.correlation_id;
        let owner = crate::test_support::owner_cli();
        let twice = a.core.confirm_action(id, true, None, owner).unwrap_err();
        assert!(twice.to_string().contains("already approved"), "{twice:#}");
        let result = a.goes_on().await;
        assert!((c.done)(&a.core, &a.input), "{}: {result}", c.wire);
        let got = rows(&a.core, c.row);
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(
            got[0]["by"],
            format!("the CLI by the card of {} (cli)", c.wire)
        );
    }
}

/// The first press holds as long as the confirmation it was bound to, on the one clock that ends that confirmation: up to
/// its end a second press changes nothing, however long the process has run since the first; past it, a second press is a
/// new one, and the act is that one's.
#[tokio::test]
async fn a_second_press_waits_for_the_firsts_confirmation_to_end() {
    use theseus_protocol::time::move_clock_to;
    let c = settle();
    let named = |label: &str| crate::approval::Answerer {
        label: label.into(),
        ..crate::test_support::owner_cli()
    };
    for past in [false, true] {
        let a = asked_of(&c, |cfg| cfg.kernel.confirm_ttl_secs = 2).await;
        let id = &a.q.correlation_id;
        let press = |label: &str| a.core.confirm_action(id, true, None, named(label));
        press("first").unwrap();
        let confirm = |core: &Core| core.kernel.action(id).unwrap().unwrap().confirm.unwrap();
        let first = confirm(&a.core);
        // Its very end is still its own.
        assert!(!first.expired(first.expires_at_ms) && first.expired(first.expires_at_ms + 1));
        if past {
            move_clock_to(first.expires_at_ms + 1);
            press("second").unwrap();
            assert!(confirm(&a.core).expires_at_ms > first.expires_at_ms);
        } else {
            // Longer than a confirmation lasts by any other clock, and still before its end by its own.
            std::thread::sleep(std::time::Duration::from_millis(2_100));
            move_clock_to(first.expires_at_ms - 1_500);
            let twice = press("second").unwrap_err();
            assert!(twice.to_string().contains("already approved"), "{twice:#}");
            assert_eq!(confirm(&a.core), first, "the first one's, as it was");
            move_clock_to(first.expires_at_ms - 1_500);
        }
        let result = a.goes_on().await;
        assert!((c.done)(&a.core, &a.input), "{past}: {result}");
        let by = rows(&a.core, c.row)[0]["by"].to_string();
        let who = if past { "second" } else { "first" };
        assert!(by.contains(who), "{by}");
        theseus_protocol::time::reset_clock();
    }
}

/// Decline changes nothing.
#[tokio::test]
async fn decline_changes_nothing() {
    for c in cases() {
        let a = asked(&c).await;
        a.press(false);
        a.goes_on().await;
        assert!(!(c.done)(&a.core, &a.input), "{}", c.wire);
        assert!(rows(&a.core, c.row).is_empty(), "{}", c.wire);
    }
}

/// An agent's process, a channel and a yes in words are not his press: each is refused, and the card keeps waiting.
#[tokio::test]
async fn only_his_own_press_counts() {
    for c in cases() {
        let a = asked(&c).await;
        let agent = crate::approval::Answerer {
            label: "the CLI".into(),
            surface: crate::approval::Surface::Cli,
            discord: None,
            agent: Some("agent:claude".into()),
        };
        for who in [agent, crate::test_support::stranger()] {
            let id = &a.q.correlation_id;
            let r = a
                .core
                .confirm_action_with(id, true, None, who.clone(), Default::default());
            assert!(r.is_err(), "{}: {who:?}", c.wire);
        }
        let typed = a
            .core
            .answer_plain_act(&a.q, "yes", None, crate::test_support::owner_cli())
            .unwrap_err();
        assert!(typed.contains("a yes in words does not count"), "{typed}");
        // And at the place an answer becomes a decision, whoever calls it.
        let rides = crate::rpc::Rides {
            typed: true,
            ..Default::default()
        };
        let owner = crate::test_support::owner_cli();
        let r = a
            .core
            .confirm_action_with(&a.q.correlation_id, true, None, owner, rides);
        let said = r.unwrap_err().to_string();
        assert!(said.contains("a yes in words does not count"), "{said}");
        assert_eq!(a.core.pending_confirms(&a.sid).unwrap().len(), 1);
        assert!(!(c.done)(&a.core, &a.input), "{}", c.wire);
        assert!(rows(&a.core, c.row).is_empty(), "{}", c.wire);
    }
}

/// An item that moved since the card: the card keeps its first words, and the press does nothing and says so. So does a
/// press whose kept card is gone.
#[tokio::test]
async fn a_press_on_an_item_that_changed_is_refused() {
    for c in cases() {
        let a = asked(&c).await;
        let first = a.q.preview.clone().unwrap().body;
        (c.moves)(&a.core, &a.input);
        let before = rows(&a.core, c.row).len();
        let again = a.core.pending_confirms(&a.sid).unwrap().remove(0);
        assert_eq!(again.preview.unwrap().body, first, "the card is frozen");
        a.press(true);
        let result = a.goes_on().await;
        assert!(
            result.contains("changed since the card was made"),
            "{}: {result}",
            c.wire
        );
        assert_eq!(rows(&a.core, c.row).len(), before, "{}", c.wire);

        let a = asked(&c).await;
        let key = format!("{}{}", crate::owner_acts::CARD_KEY, a.q.correlation_id);
        a.core.store.delete_meta(&key).unwrap();
        a.press(true);
        let result = a.goes_on().await;
        assert!(result.contains("was not kept"), "{}: {result}", c.wire);
        assert!(!(c.done)(&a.core, &a.input), "{}", c.wire);
    }
}

/// The call refused in a turn, before any card.
fn refused_here(c: &Case, core: &Core, sid: &str, res: &TurnSubmitResult, says: &str) {
    assert_ne!(res.stop_reason, "awaiting_confirm", "{}: {res:?}", c.wire);
    assert!(core.pending_confirms(sid).unwrap().is_empty(), "{}", c.wire);
    let results = said(core, sid).join("\n");
    assert!(results.contains(says), "{}: {results}", c.wire);
    assert!(rows(core, c.row).is_empty(), "{}", c.wire);
}

/// The wall: a shared channel, another person's turn in a channel he trusts, a task's session, and a message an agent's
/// process typed are each refused before any card; his own turn in the trusted channel, and his terminal, ask.
#[tokio::test]
async fn only_the_owners_own_private_turn_may_ask() {
    let trusted = "channel:900000000000000078";
    for c in &cases() {
        let fresh = || {
            let (core, input, dir) = ready(c);
            core.bind_places(vec![crate::places::BoundPlace {
                target: format!("discord:{trusted}"),
                name: "#lab".into(),
                private: true,
                ..Default::default()
            }]);
            (core, input, dir)
        };
        let (core, _i, _d) = fresh();
        let sid = session(&core, trusted);
        let mark = crate::config_change::tests_wall::mark_of(OWNER, true);
        let res = turn_as(&core, &sid, "do it", |s| {
            s.with_arrival(Some(mark)).from_owner(true)
        })
        .await;
        assert_eq!(res.stop_reason, "awaiting_confirm", "{}: {res:?}", c.wire);
        // Another person's turn in it.
        let (core, _i, _d) = fresh();
        let sid = session(&core, trusted);
        let guest = crate::config_change::tests_wall::mark_of(OWNER + 404, false);
        let res = turn_as(&core, &sid, "do it", |s| s.with_arrival(Some(guest))).await;
        refused_here(
            c,
            &core,
            &sid,
            &res,
            crate::config_change::wall::OTHERS_TAIL,
        );
        // A shared channel.
        let (core, _i, _d) = fresh();
        let sid = session(&core, "channel:900000000000000077");
        let res = owners_turn(&core, &sid, "do it").await;
        refused_here(c, &core, &sid, &res, "not offered in a shared one");
        // A task's session.
        let (core, _i, _d) = fresh();
        let parent = session(&core, "dm:1");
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
        core.store.put_session(&rec.session_id, &rec).unwrap();
        let res = owners_turn(&core, &rec.session_id, "do it").await;
        refused_here(c, &core, &rec.session_id, &res, "not for a task's session");
        // A message an agent's process typed.
        let (core, _i, _d) = fresh();
        let sid = session(&core, &format!("dm:{OWNER}"));
        let key = crate::rpc::agent_input_key(&sid);
        core.store.put_meta(&key, &"claude".to_string()).unwrap();
        let res = owners_turn(&core, &sid, "do it").await;
        refused_here(c, &core, &sid, &res, "not his own hand");
        // His terminal.
        let (core, _i, _d) = fresh();
        let rec = SessionRecord::new(SessionKind::Conversation, None);
        core.store.put_session(&rec.session_id, &rec).unwrap();
        let res = owners_turn(&core, &rec.session_id, "do it").await;
        assert_eq!(res.stop_reason, "awaiting_confirm", "{}: {res:?}", c.wire);
    }
}

/// What `wire` answers `input` with in the owner's DM, when that makes no card.
async fn told(core: &Arc<Core>, fake: &FakeProvider, wire: &str, input: Value) -> String {
    fake.script.lock().unwrap().extend([
        Scripted::tools("On it.", &[("t1", wire, input)]),
        Scripted::text("Done."),
    ]);
    let rec = SessionRecord::new(SessionKind::Conversation, None);
    core.store.put_session(&rec.session_id, &rec).unwrap();
    let res = owners_turn(core, &rec.session_id, "do it").await;
    assert_ne!(res.stop_reason, "awaiting_confirm", "{wire}: {res:?}");
    said(core, &rec.session_id).join("\n")
}

/// A call that names no item is told what there is; one that names an item that is not there is refused. No card.
#[tokio::test]
async fn a_call_that_could_do_nothing_makes_no_card() {
    for c in cases() {
        let dir = crate::scratch::tempdir();
        let fake = Arc::new(FakeProvider::scripted(vec![]));
        let core = rig_with(dir.path(), fake.clone());
        let none = told(&core, &fake, c.wire, json!({})).await;
        assert!(none.contains("there is nothing to"), "{none}");
        let input = (c.make)(&core);
        let id = input
            .as_object()
            .unwrap()
            .values()
            .find_map(Value::as_str)
            .unwrap();
        let list = told(&core, &fake, c.wire, json!({})).await;
        assert!(list.contains(id), "{}: {list}", c.wire);
        let mut other = input.clone();
        for v in other.as_object_mut().unwrap().values_mut() {
            if v.is_string() {
                *v = json!("nope_1");
            }
        }
        let gone = told(&core, &fake, c.wire, other).await;
        assert!(gone.contains("nope_1"), "{}: {gone}", c.wire);
        assert!(!(c.done)(&core, &input), "{}", c.wire);
    }
}

/// Every act is registered, in the config's names, and deferred in every place's first request, in one family.
#[test]
fn every_act_is_deferred_everywhere() {
    let (started, _dir) =
        crate::tests_first_request::rig_started(crate::tests_first_request::OWNER_SHAPE);
    let tools: Vec<&str> = crate::owner_acts::ACTS.iter().map(|a| a.tool).collect();
    assert_eq!(tools, crate::owner_acts::NAMES);
    let mut driven: Vec<&str> = cases().iter().map(|c| c.tool).collect();
    driven.dedup();
    driven.extend(again::DRIVEN.map(|(tool, _)| tool));
    assert_eq!(tools, driven, "every act has its case here");
    for a in crate::owner_acts::ACTS {
        assert!(started.tools.registry.get(a.tool).is_some());
        assert_eq!(crate::tools_defer::family::of_wire(a.wire), "owner-acts");
        for kind in crate::tools_defer::PlaceKind::ALL {
            let loaded = started.first_request(kind.as_str()).unwrap().loaded;
            assert!(!loaded.iter().any(|t| t == a.wire), "{}", a.wire);
        }
    }
}

/// An amount is shown exactly.
#[test]
fn amounts_are_exact() {
    for (m, says) in [
        (0, "$0.00"),
        (8_000_000, "$8.00"),
        (8_020_000, "$8.02"),
        (312_450, "$0.31245"),
        (1, "$0.000001"),
    ] {
        assert_eq!(crate::owner_acts::dollars(m), says);
    }
    let most: u64 = 1 << 50;
    for m in (1..2_000).chain(most - 100_000..=most) {
        let usd = theseus_kernel::micros_to_usd(m);
        assert_eq!(theseus_kernel::usd_to_micros(usd), m);
        assert!(crate::owner_acts::amount_ok(usd));
    }
    for usd in [0.0, -1.0, 1e-9, 1e30, f64::NAN, f64::INFINITY] {
        assert!(!crate::owner_acts::amount_ok(usd), "{usd}");
    }
}

/// A reopen with no limit, or one not above what was spent, makes no card and names the figures: the amount is the
/// owner's to say.
#[tokio::test]
async fn a_reopen_needs_the_owners_limit_above_what_was_spent() {
    let dir = crate::scratch::tempdir();
    let fake = Arc::new(FakeProvider::scripted(vec![]));
    let core = rig_with(dir.path(), fake.clone());
    let input = (reopen().make)(&core);
    for (limit, says) in [
        (json!(null), "Ask the owner for its new limit"),
        (json!(8.02), "must be above what"),
        (json!(-1), "above zero"),
        (json!(1e30), "the books can hold"),
    ] {
        let i = json!({"work": input["work"], "limit_usd": limit});
        let got = told(&core, &fake, "budget_reopen", i).await;
        assert!(got.contains(says), "{got}");
    }
    assert!(!(reopen().done)(&core, &input));
}

/// A settle that says no cost, or both a cost and a forgiveness, or a cost of nothing, makes no card.
#[tokio::test]
async fn a_settle_needs_the_owners_figure_or_his_forgiveness() {
    let dir = crate::scratch::tempdir();
    let fake = Arc::new(FakeProvider::scripted(vec![]));
    let core = rig_with(dir.path(), fake.clone());
    let input = (settle().make)(&core);
    let call = &input["call"];
    for (i, says) in [
        (json!({"call": call}), "Ask the owner what it cost"),
        (json!({"call": call, "usd": 1, "forgive": true}), "not both"),
        (json!({"call": call, "usd": 0}), "above zero"),
        (json!({"call": call, "usd": 1e30}), "the books can hold"),
    ] {
        let got = told(&core, &fake, "spend_settle", i).await;
        assert!(got.contains(says), "{got}");
    }
    assert!(!(settle().done)(&core, &input));
}

/// The three that set work going again (`owner_acts::again`, build 307): each takes his second proof, and a code given in a place
/// covers the next ones there for a day.
mod again {
    use super::*;
    use crate::approval::Answerer;
    use crate::owner_proof::Proofs;
    use crate::rpc::Rides;
    use theseus_protocol::owner_proof::ProofCode;

    fn in_dm() -> Answerer {
        Answerer {
            label: "discord:owner".into(),
            surface: crate::approval::Surface::Discord,
            discord: Some(theseus_protocol::DiscordOrigin {
                user_id: OWNER.to_string(),
                channel_id: "900000000000000008".into(),
                guild_id: None,
            }),
            agent: None,
        }
    }

    fn press(core: &Core, q: &str, code: Option<&str>) -> Result<(), String> {
        let code = code.map(ProofCode::new);
        let rides = Rides {
            code: code.as_ref(),
            ..Default::default()
        };
        core.confirm_action_with(q, true, None, in_dm(), rides)
            .map(drop)
            .map_err(|e| format!("{e:#}"))
    }

    /// The model calls `wire` with `input` in the owner's DM: the question, or what it was told instead.
    async fn calls(
        core: &Arc<Core>,
        fake: &FakeProvider,
        wire: &str,
        input: Value,
    ) -> Result<theseus_protocol::ConfirmRequest, String> {
        fake.script.lock().unwrap().extend([
            Scripted::tools("On it.", &[("t1", wire, input)]),
            Scripted::text("Done."),
        ]);
        let sid = session(core, &format!("dm:{OWNER}"));
        let res = owners_turn(core, &sid, "let it go on").await;
        match res.stop_reason.as_str() {
            "awaiting_confirm" => Ok(core.pending_confirms(&sid).unwrap().remove(0)),
            _ => Err(said(core, &sid).join("\n")),
        }
    }

    fn rig() -> (Arc<Core>, Arc<FakeProvider>, tempfile::TempDir) {
        let dir = crate::scratch::tempdir();
        let fake = Arc::new(FakeProvider::scripted(vec![]));
        (rig_with(dir.path(), fake.clone()), fake, dir)
    }

    /// Each act here, and the name a model calls it by.
    pub(super) const DRIVEN: [(&str, &str); 3] = [
        ("self.resume", "self_resume"),
        ("self.retry", "self_retry"),
        ("task.resume", "task_resume"),
    ];

    /// The wall, as for the others: a shared channel, another person's turn, a task, and what an agent's process typed.
    #[tokio::test]
    async fn only_his_own_private_turn_may_ask() {
        for (tool, wire) in DRIVEN {
            for place in ["shared", "guest", "task", "agent"] {
                let (core, fake, _dir) = rig();
                let trusted = "channel:900000000000000078";
                core.bind_places(vec![crate::places::BoundPlace {
                    target: format!("discord:{trusted}"),
                    name: "#lab".into(),
                    private: true,
                    ..Default::default()
                }]);
                fake.script.lock().unwrap().extend([
                    Scripted::tools("On it.", &[("t1", wire, json!({}))]),
                    Scripted::text("Done."),
                ]);
                let dm = format!("dm:{OWNER}");
                let sid = session(
                    &core,
                    match place {
                        "shared" => "channel:900000000000000077",
                        "guest" => trusted,
                        _ => dm.as_str(),
                    },
                );
                let (sid, says) = match place {
                    "shared" => (sid, "not offered in a shared one"),
                    "guest" => (sid, crate::config_change::wall::OTHERS_TAIL),
                    "agent" => {
                        let key = crate::rpc::agent_input_key(&sid);
                        core.store.put_meta(&key, &"claude".to_string()).unwrap();
                        (sid, "not his own hand")
                    }
                    _ => {
                        let mut rec = SessionRecord::new(SessionKind::Task, None);
                        rec.task = Some(crate::session::TaskOf {
                            parent_session: sid,
                            parent_execution: "exe_none".into(),
                            by: "call_none".into(),
                            target: None,
                            arrangement: None,
                            check: None,
                            notify_done: false,
                        });
                        core.store.put_session(&rec.session_id, &rec).unwrap();
                        (rec.session_id, "not for a task's session")
                    }
                };
                let res = match place {
                    "guest" => {
                        let mark = crate::config_change::tests_wall::mark_of(OWNER + 404, false);
                        turn_as(&core, &sid, "do it", |s| s.with_arrival(Some(mark))).await
                    }
                    _ => owners_turn(&core, &sid, "do it").await,
                };
                assert_ne!(res.stop_reason, "awaiting_confirm", "{tool} {place}");
                let told = said(&core, &sid).join("\n");
                assert!(told.contains(says), "{tool} {place}: {told}");
            }
        }
    }

    #[tokio::test]
    async fn a_halt_is_released_with_a_code_and_the_next_act_there_with_a_press_alone() {
        let (core, fake, _dir) = rig();
        let halt = theseus_protocol::rsi::SelfHaltParams {
            why: Some("the harbour is full".into()),
            ..Default::default()
        };
        core.self_halt(&halt, &crate::test_support::owner_cli())
            .unwrap();
        let q = calls(&core, &fake, "self_resume", json!({})).await.unwrap();
        let body = q.preview.clone().unwrap().body;
        println!("{body}");
        assert!(
            body.contains("Let self-improvement go on.") && body.contains("the harbour is full"),
            "{body}"
        );
        assert!(q.needs_proof && !q.needs_fresh_proof);
        assert!(press(&core, &q.correlation_id, None)
            .unwrap_err()
            .contains("no authenticator app is enrolled"));
        let secret = core.proofs.enrol_stand_in();
        assert!(press(&core, &q.correlation_id, None)
            .unwrap_err()
            .contains("second proof"));
        assert!(press(&core, &q.correlation_id, Some("000000")).is_err());
        assert!(core.self_state().halted, "nothing yet");
        press(
            &core,
            &q.correlation_id,
            Some(&Proofs::stand_in_code(&secret, 0)),
        )
        .unwrap();
        core.continue_execution(&q.execution_id).await.unwrap();
        assert!(!core.self_state().halted);
        assert!(rows(&core, "self.resumed")[0]["by"]
            .as_str()
            .unwrap()
            .contains("by the card of self_resume"));

        // For a day, once is enough in this place; and what is not halted makes no card.
        assert!(calls(&core, &fake, "self_resume", json!({}))
            .await
            .unwrap_err()
            .contains("not halted"));
        core.self_halt(&halt, &crate::test_support::owner_cli())
            .unwrap();
        let q = calls(&core, &fake, "self_resume", json!({})).await.unwrap();
        press(&core, &q.correlation_id, None).unwrap();
        core.continue_execution(&q.execution_id).await.unwrap();
        assert!(!core.self_state().halted, "with no code");
    }

    #[tokio::test]
    async fn a_paused_task_goes_on_and_one_that_is_not_makes_no_card() {
        let (core, fake, _dir) = rig();
        let me = crate::test_support::owner_cli();
        assert!(calls(&core, &fake, "task_resume", json!({}))
            .await
            .unwrap_err()
            .contains("No task is paused"));
        let p = theseus_protocol::task_start::TaskStartParams {
            brief: "Survey the north quay".into(),
            start_after_ms: Some(3_600_000),
            budget_usd: Some(0.25),
            ..Default::default()
        };
        let task = core.task_start(&p, me.clone()).unwrap().session_id;
        core.task_hold(&task, true, &me).unwrap();
        let listed = calls(&core, &fake, "task_resume", json!({}))
            .await
            .unwrap_err();
        assert!(listed.contains("Survey the north quay"), "{listed}");
        let q = calls(&core, &fake, "task_resume", json!({"task": task}))
            .await
            .unwrap();
        let body = q.preview.clone().unwrap().body;
        println!("{body}");
        assert!(
            body.contains("\"Survey the north quay\"") && body.contains("of its limit of"),
            "{body}"
        );
        assert!(q.needs_proof);
        core.proofs.open_stand_in_window("discord:dm");
        press(&core, &q.correlation_id, None).unwrap();
        core.continue_execution(&q.execution_id).await.unwrap();
        assert!(!core.runner.task_paused(&task));
        assert!(calls(&core, &fake, "task_resume", json!({"task": task}))
            .await
            .is_err());
    }

    #[tokio::test]
    async fn a_change_that_failed_is_tried_again() {
        let (core, fake, _dir) = rig();
        let none = calls(&core, &fake, "self_retry", json!({}))
            .await
            .unwrap_err();
        assert!(none.contains("nothing to try again"), "{none}");
        let me = crate::test_support::owner_cli();
        let p = theseus_protocol::rsi::SelfFileParams {
            finding: "The beat's notice repeats its last line.".into(),
            ..Default::default()
        };
        let id = core.self_file(&p, &me).unwrap().item;
        assert!(calls(&core, &fake, "self_retry", json!({"item": id}))
            .await
            .unwrap_err()
            .contains("has not stopped"));
        let mut t = crate::task_graph::get(&core.store, &id).unwrap().unwrap();
        t.state = theseus_protocol::tasks::TaskState::Failed;
        core.store
            .append(&[crate::task_graph::record(&t).unwrap()])
            .unwrap();
        let q = calls(&core, &fake, "self_retry", json!({"item": id}))
            .await
            .unwrap();
        println!("{}", q.preview.clone().unwrap().body);
        assert!(q.needs_proof);
        core.proofs.open_stand_in_window("discord:dm");
        press(&core, &q.correlation_id, None).unwrap();
        core.continue_execution(&q.execution_id).await.unwrap();
        let t = crate::task_graph::get(&core.store, &id).unwrap().unwrap();
        assert_eq!(t.state, theseus_protocol::tasks::TaskState::Proposed);
        assert!(t
            .evidence
            .last()
            .unwrap()
            .by
            .contains("by the card of self_retry"));
    }
}

//! The pursuit (issue 73, Phase 2) through a whole core, with a stand-in model,
//! the driver running, a paused clock and invented names: the owner's yes in
//! his DM opens one task that carries the yes, its plan, its lane and its
//! budget; the harness drives it turn after turn, with no word from him,
//! until it closes itself and reports; a stall waits on one named question,
//! his ▶️ goes on; his Stop closes it `abandoned`; the same yes opens one
//! pursuit; a quote that is not his, a shared place and the switch off open
//! none.

use serde_json::{json, Value};
use theseus_kernel::ExecState;

use crate::approval::{Answerer, Surface};
use crate::provider::{ProviderRequest, Scripted};
use crate::pursuit::{self, Pursuit, State};
use crate::test_support::{rows_100k as rows, until_within, ClockPin};
use crate::tests_promise_guard::{answered, first_user, last_user, rig_parts, Rig};

/// The reply the owner says yes to, and his yes.
pub(crate) const PROPOSAL: &str =
    "I can build the tide card for the Wrenfield lane in four items. Should I start?";
pub(crate) const YES: &str = "Please do, $4";
/// A yes whose budget cannot cover one call's worst case.
const SMALL_YES: &str = "Please do, $1";
/// A yes that names no sum: the budget is the call's own, and it only tells him.
const PLAIN_YES: &str = "Please go ahead with it";
/// The commit that a pursuit's close names, and which main holds ([`landed`]).
pub(crate) const COMMIT: &str = "commit:0a1b2c3d";
/// The task's brief, which its turns are known by.
const BRIEF: &str = "TASKBRIEF Build the tide card for the Wrenfield lane, item by item.";

pub(crate) fn cli() -> Answerer {
    Answerer {
        label: "the CLI".into(),
        surface: Surface::Cli,
        discord: None,
        agent: None,
    }
}

/// The opening call: the yes quoted, the plan, the lane.
fn open_call(id: &str, approval: &str) -> Scripted {
    open_with(id, approval, None)
}

/// The opening call, asking for `budget` dollars.
fn open_with(id: &str, approval: &str, budget: Option<f64>) -> Scripted {
    let mut call = json!({
        "brief": BRIEF,
        "title": "Tide card",
        "pursue": true,
        "approval": approval,
        "plan": ["item one", "item two", "item three", "item four"],
        "lane": "~/lanes/tide on feat/tide",
        "fidelity_ack": true,
        "arrangement": {"pieces": [{"quote": "the tide card for the Wrenfield lane in four items", "role": "objective"}]},
    });
    if let Some(b) = budget {
        call["budget_usd"] = json!(b);
    }
    Scripted::tools("Opening it.", &[(id, "task_create", call)])
}

/// The task view's lines in a request: `(id, title, state, version)`.
pub(crate) fn view_lines(req: &ProviderRequest) -> Vec<(String, String, String, u64)> {
    let text = serde_json::to_string(&req.messages).unwrap_or_default();
    let mut out = Vec::new();
    for seg in text.split("tsk_").skip(1) {
        let id: String = seg
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '_')
            .collect();
        let line = seg.split("\\n").next().unwrap_or("");
        let Some(state) = line.split('[').nth(1).and_then(|s| s.split(']').next()) else {
            continue;
        };
        let Some(title) = line.split("\\\"").nth(1) else {
            continue;
        };
        let Some(v) = line.rsplit(", v").next().and_then(|v| {
            v.chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
                .parse()
                .ok()
        }) else {
            continue;
        };
        out.push((format!("tsk_{id}"), title.to_string(), state.to_string(), v));
    }
    out
}

/// `task_close` on `(id, version)`, done.
fn close(id: &str, v: u64) -> Scripted {
    Scripted::tools(
        "Closing it.",
        &[(
            &format!("c_{id}"),
            "task_close",
            json!({"id": id, "version": v, "outcome": "done",
                   "evidence": [{"identity": COMMIT, "note": "written and checked"}]}),
        )],
    )
}

/// The task's turns: in `work`, each turn closes the next plan item, and the
/// last closes the task itself; in `stall`, nothing moves.
fn task_turn(req: &ProviderRequest, mode: &str) -> Scripted {
    if answered(req).is_some() {
        return Scripted::text("That step is closed.");
    }
    if mode == "stall" {
        return Scripted::text("Still thinking about the tide card.");
    }
    let begins = last_user(req).contains("⏰ wake")
        || !req.messages.iter().any(|m| m["role"] == "assistant");
    if mode == "over" && !begins {
        return Scripted::text("The card is written.");
    }
    if ["spend", "over", "tenfold"].contains(&mode) {
        // One call billed past the $4 budget, with a call to answer: at a sum he named no second call is made
        // (review R1); past a budget he did not name the turn goes on.
        let usage = theseus_protocol::Usage {
            input_tokens: 1_000,
            output_tokens: 450_000,
            ..Default::default()
        };
        let write = json!({"path": "card.txt", "content": "tide"});
        return Scripted::Billed {
            usage,
            then: Box::new(Scripted::tools(
                "Writing the card.",
                &[(&format!("w_{}", req.messages.len()), "fs_write", write)],
            )),
        };
    }
    if mode == "fail" {
        return Scripted::Fail(crate::provider::ProviderError::Overloaded {
            message: "overloaded_error".into(),
        });
    }
    let lines = view_lines(req);
    if let Some((id, _, _, v)) = lines
        .iter()
        .find(|(_, t, s, _)| t.starts_with("item ") && s == "accepted")
    {
        return close(id, *v);
    }
    match lines
        .iter()
        .find(|(_, t, s, _)| t == "Tide card" && s == "in_progress")
    {
        Some((id, _, _, v)) => close(id, *v),
        None => Scripted::text("Nothing is left of the tide card."),
    }
}

/// The brief of a task the pursuit makes, with a budget one call's worst case is past.
const CHILD_BRIEF: &str = "CHILDBRIEF Check the tide card for the Wrenfield lane.";

/// The pursuit's first turn starts that task, its call billed `output` tokens; its later ones do nothing.
fn starts_a_child(req: &ProviderRequest, output: u64) -> Scripted {
    if req.messages.iter().any(|m| m["role"] == "assistant") {
        return Scripted::text("The check is under way.");
    }
    let quote = "the tide card for the Wrenfield lane";
    let call = json!({"brief": CHILD_BRIEF, "title": "Tide check", "budget_usd": 0.5, "wake_parent": true,
        "fidelity_ack": true, "arrangement": {"pieces": [{"quote": quote, "role": "objective"}]}});
    Scripted::Billed {
        usage: theseus_protocol::Usage {
            input_tokens: 1_000,
            output_tokens: output,
            ..Default::default()
        },
        then: Box::new(Scripted::tools(
            "Having it checked.",
            &[("t_child", "task_create", call)],
        )),
    }
}

fn script(req: &ProviderRequest, mode: &str) -> Scripted {
    let (first, last) = (first_user(req), last_user(req));
    if first.contains("CHILDBRIEF") {
        return Scripted::text("Checked: the card is right.");
    }
    if first.contains("TASKBRIEF") && mode == "child" {
        return starts_a_child(req, 1_000);
    }
    if first.contains("TASKBRIEF") && mode == "child_late" {
        return starts_a_child(req, 300_000);
    }
    if first.contains("TASKBRIEF") {
        return task_turn(req, mode);
    }
    if answered(req).is_some() {
        return Scripted::text("It is under way.");
    }
    if last.contains("PROPOSAL") {
        return Scripted::text(PROPOSAL);
    }
    // Its conversation closes it: `shut|<id>|<version>`.
    if let ["shut", id, v] = mode.split('|').collect::<Vec<_>>().as_slice() {
        return close(id, v.parse().unwrap());
    }
    match mode {
        "small" if last.contains(SMALL_YES) => open_call("t_open", SMALL_YES),
        // The model asks for $4, and for a budget whose tenfold one billed call nearly fills.
        "over" if last.contains(PLAIN_YES) => open_with("t_open", PLAIN_YES, Some(4.0)),
        "tenfold" if last.contains(PLAIN_YES) => open_with("t_open", PLAIN_YES, Some(0.7)),
        "child" if last.contains(PLAIN_YES) => open_with("t_open", PLAIN_YES, Some(9.0)),
        // It asks for less than his sum: his sum is what counts.
        "less" if last.contains(YES) => open_with("t_open", YES, Some(1.5)),
        "again" => open_call("t_again", YES),
        "not_owners" => open_call(
            "t_open",
            "the tide card for the Wrenfield lane in four items",
        ),
        _ if last.contains(YES) => open_call("t_open", YES),
        _ => Scripted::text("Noted."),
    }
}

/// A rig on the template, the driver running when `driven`, `tweak` applied.
fn rig(driven: bool, tweak: impl FnOnce(&mut crate::Config)) -> Rig {
    let r = rig_parts(script, driven, tweak, |_| {});
    landed(&r);
    r
}

/// Main holds [`COMMIT`], by a landing that is over.
pub(crate) fn landed(r: &Rig) {
    use crate::landing::book::{add, Landing, Step};
    let l = Landing {
        commit: COMMIT["commit:".len()..].into(),
        merged_ms: 1,
        ended_ms: 1,
        step: Step::Live,
        ..Default::default()
    };
    add(&r.core.store, l).unwrap();
}

/// The owner's DM, with the proposal made and his yes given: the result of
/// the yes's turn.
pub(crate) async fn said_yes(r: &Rig, mode: &str) -> (String, theseus_protocol::TurnSubmitResult) {
    let sid = r.owners();
    r.turn(&sid, "plain", "PROPOSAL for the tide card?").await;
    let (res, _) = r.turn(&sid, mode, YES).await;
    (sid, res)
}

pub(crate) fn pursuits(r: &Rig) -> Vec<Pursuit> {
    pursuit::all(&r.core.store).unwrap()
}

/// The lines the pursuit posted to its conversation's place.
pub(crate) fn lines(r: &Rig) -> Vec<Value> {
    (r.core.kernel.outbox_actions().unwrap().into_iter())
        .filter(|a| crate::outbox::kind_of(a) == "notice")
        .map(|a| crate::outbox::body_of(&a).clone())
        .filter(|b| b.get("pursuit").is_some())
        .collect()
}

/// Wait for the pursuit's line that says `words`. A line is a post in a frame of its own, written after the
/// pursuit's record is kept (`pursuit_lines::stage`), so a test that has just read the record may be ahead of it.
async fn said(r: &Rig, words: &str) {
    let has = |l: &Value| l["text"].as_str().is_some_and(|t| t.contains(words));
    until_within("line of the pursuit's", 30, || lines(r).iter().any(has)).await;
}

fn graph(r: &Rig) -> Vec<crate::task_graph::TaskRecord> {
    crate::task_graph::all(&r.core.store).unwrap()
}

/// What a test that timed out saw: the pursuit, its execution, its session's nodes, its rows and its requests.
fn dump(r: &Rig, p: &Pursuit) {
    eprintln!("META {:?}", pursuit::read(&r.core.store, &p.session));
    let e = r.core.kernel.execution(&p.execution).unwrap();
    eprintln!(
        "EXEC {:?}",
        e.map(|e| (
            e.state,
            e.wake,
            e.wakes.len(),
            e.queued_results.len(),
            e.outstanding.len()
        ))
    );
    for (_, n) in r.core.store.transcript(&p.session).unwrap() {
        let body = serde_json::to_string(&n.body).unwrap_or_default();
        let body: String = body.chars().take(300).collect();
        eprintln!("NODE {:?} {:?} {body}", n.kind, n.author);
    }
    for k in [
        "pursuit.driven",
        "pursuit.asked",
        "pursuit.ended",
        "task.ended",
        "task.paused",
        "task.resumed",
    ] {
        eprintln!("ROWS {k}: {:?}", rows(&r.core, k));
    }
    for e in r.core.kernel.tasks(Some(&p.execution)).unwrap_or_default() {
        eprintln!("BELOW {e:?}");
        let of = |v: &Value| {
            v["execution_id"] == e.id.as_str() || v["session_id"] == e.session_id.as_str()
        };
        for (at, row) in r
            .core
            .store
            .ledger_tail::<crate::ledger::LedgerRow>(5000)
            .unwrap()
        {
            if row.session_id.as_deref() == Some(&e.session_id) || of(&row.data) {
                let data: String = row.data.to_string().chars().take(300).collect();
                eprintln!("BELOW {at} {} {} {data}", row.at_unix_ms, row.kind);
            }
        }
    }
    for t in graph(r) {
        eprintln!(
            "GRAPH {} {:?} {:?} v{} parent {:?}",
            t.id, t.title, t.state, t.version, t.parent
        );
    }
    for q in
        (r.model.requests.lock().unwrap().iter()).filter(|q| first_user(q).contains("TASKBRIEF"))
    {
        let last: String = last_user(q).chars().take(600).collect();
        let tools: Vec<String> = q.tools.iter().map(|t| t["name"].to_string()).collect();
        eprintln!("REQ last {last}\nREQ tools {tools:?}");
    }
}

/// `until_within`, with the pursuit's state dumped before the panic.
async fn until_or_dump(r: &Rig, p: &Pursuit, what: &str, f: impl Fn() -> bool) {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while std::time::Instant::now() < end {
        if f() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    dump(r, p);
    panic!("no {what} in 30 s");
}

/// The owner's yes opens one pursuit: its record holds the yes (his own
/// message, proved), the reply it answered, the lane and the budget the yes
/// named; its plan is four plan items under its record; its first line goes
/// to the DM, naming the budget and the lane; its brief opens with the yes and
/// "don't ask whether to start or continue".
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_owners_yes_opens_one_pursuit_with_its_plan_lane_and_budget() {
    let r = rig(false, |_| {});
    let (sid, res) = said_yes(&r, "yes").await;
    assert!(res.output.ends_with("It is under way."), "{}", res.output);
    let ps = pursuits(&r);
    assert_eq!(ps.len(), 1, "{ps:?}");
    let p = &ps[0];
    assert_eq!(
        (p.conversation.as_str(), p.title.as_str()),
        (sid.as_str(), "Tide card")
    );
    assert_eq!(p.yes.quote, YES);
    assert!(p.yes.proposal.is_some(), "the reply it answered");
    assert_eq!(p.lane.as_deref(), Some("~/lanes/tide on feat/tide"));
    assert_eq!(p.budget_micros, 4_000_000, "the yes named $4");
    assert_eq!((p.state, p.items), (State::InProgress, 4));
    // The yes is the owner's message, as its mark says.
    let mark = crate::exchange::mark(&r.core.store, &p.yes.node)
        .unwrap()
        .unwrap();
    assert_eq!(mark.person().as_deref(), Some(crate::exchange::OWNER));
    // Its plan, under its own record.
    let g = graph(&r);
    let items: Vec<_> = g
        .iter()
        .filter(|t| t.parent.as_deref() == Some(p.record.as_str()))
        .collect();
    assert_eq!(items.len(), 4, "{g:#?}");
    assert!(items
        .iter()
        .all(|t| t.state == crate::task_graph::TaskState::Accepted));
    // Its first line, to the DM.
    let ls = lines(&r);
    assert_eq!(ls.len(), 1, "{ls:?}");
    let text = ls[0]["text"].as_str().unwrap();
    assert!(
        text.contains("pursuing it on your yes (\"Please do, $4\")"),
        "{text}"
    );
    assert!(
        text.contains("$4.00") && text.contains("~/lanes/tide on feat/tide"),
        "{text}"
    );
    assert_eq!(ls[0]["pursuit"], p.execution.as_str());
    assert_eq!(rows(&r.core, "pursuit.opened").len(), 1);
    // Its brief opens with the yes, and the rule against asking again.
    let brief = r.core.store.transcript(&p.session).unwrap();
    let first = brief
        .iter()
        .find_map(|(_, n)| match &n.body {
            crate::node::Body::UserMessage { text, .. } => Some(text.clone()),
            _ => None,
        })
        .unwrap_or_default();
    assert!(
        first.contains("Don't ask whether to start or continue"),
        "{first}"
    );
    assert!(
        first.contains("\"Please do, $4\"") && first.contains("TASKBRIEF"),
        "{first}"
    );
}

/// With no word from the owner, the driver keeps it moving: each turn closes a
/// plan item and parks on the driver's wake (60 s out) instead of reporting;
/// the fifth closes the task, which reports once and ends `done`. The DM hears
/// the opening, the items (paced), and the end.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn four_items_are_driven_to_done_with_no_word_from_the_owner() {
    let _clock = ClockPin;
    let r = rig(true, |_| {});
    said_yes(&r, "yes").await;
    let p = pursuits(&r).pop().unwrap();
    let task = || r.core.kernel.execution(&p.execution).unwrap().unwrap();
    for n in 1..=4u32 {
        until_or_dump(&r, &p, "the task parks on the driver's wake", || {
            let e = task();
            let done = pursuit::read(&r.core.store, &p.session)
                .unwrap()
                .unwrap()
                .items_done;
            done >= n && e.state == ExecState::Waiting && !e.wakes.is_empty()
        })
        .await;
        let e = task();
        assert_eq!(e.wakes.len(), 1, "item {n}: {:?}", e.wakes);
        assert!(crate::wake::is_pursuit(&e.wakes[0]), "{}", e.wakes[0].by);
        let now = pursuit::read(&r.core.store, &p.session).unwrap().unwrap();
        assert_eq!((now.items_done, now.state), (n, State::InProgress));
        assert!(
            rows(&r.core, "task.ended").is_empty(),
            "parked, not reported"
        );
        r.fire(e.wakes[0].due_at_ms).await;
    }
    until_within("the pursuit reports", 30, || {
        !rows(&r.core, "task.ended").is_empty()
    })
    .await;
    let done = pursuit::read(&r.core.store, &p.session).unwrap().unwrap();
    assert_eq!(
        (done.state, done.ended.as_deref()),
        (State::Ended, Some("done"))
    );
    assert_eq!(rows(&r.core, "task.ended").len(), 1, "one report");
    assert_eq!(rows(&r.core, "pursuit.ended").len(), 1);
    assert!(rows(&r.core, "pursuit.driven").len() >= 4);
    assert_eq!(task().state, ExecState::Complete);
    let ls: Vec<String> = lines(&r)
        .iter()
        .map(|l| l["text"].as_str().unwrap().to_string())
        .collect();
    assert!(
        ls.first().unwrap().contains("pursuing it on your yes"),
        "{ls:?}"
    );
    assert!(
        ls.last().unwrap().ends_with("is done; its report follows."),
        "{ls:?}"
    );
    // No turn of the DM ran but the two the owner started: nobody asked again.
    let dm_turns = (r.model.requests.lock().unwrap().iter())
        .filter(|q| !first_user(q).contains("TASKBRIEF"))
        .count();
    assert_eq!(dm_turns, 3, "the proposal, the yes and its call's answer");
}

/// A pursuit that moves nothing: the first idle turn parks 5 minutes, the
/// second asks delay.v1's adviser (none here: it goes on), the third waits on
/// one named question, held, with its line. The owner's ▶️ (`task.resume`)
/// goes on: its turn's end is a fresh count, and the DM hears it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stall_waits_on_one_named_question_and_the_owners_resume_goes_on() {
    let _clock = ClockPin;
    let r = rig(true, |_| {});
    said_yes(&r, "stall").await;
    let p = pursuits(&r).pop().unwrap();
    let task = || r.core.kernel.execution(&p.execution).unwrap().unwrap();
    let read = || pursuit::read(&r.core.store, &p.session).unwrap().unwrap();
    for idle in 1..=2u32 {
        until_within("an idle turn parks", 30, || {
            read().idle >= idle && !task().wakes.is_empty()
        })
        .await;
        let e = task();
        let opened = read().opened_ms;
        assert!(
            e.wakes[0].due_at_ms >= opened + pursuit::IDLE_NEXT_MS,
            "5 minutes out"
        );
        r.fire(e.wakes[0].due_at_ms).await;
    }
    until_within("it waits on the owner", 30, || {
        read().state == State::WaitingHuman
    })
    .await;
    said(&r, "waits on you").await;
    let w = read();
    assert!(
        w.question.as_deref().unwrap().contains("no progress"),
        "{w:?}"
    );
    assert!(r.core.runner.task_paused(&p.session), "held");
    assert!(task().wakes.is_empty(), "no driver's wake while it waits");
    assert_eq!(rows(&r.core, "pursuit.asked").len(), 1);
    assert!(lines(&r)
        .iter()
        .any(|l| l["text"].as_str().unwrap().contains("waits on you")));
    // The owner says go on.
    r.model.mode("yes");
    r.core.task_hold(&p.session, false, &cli()).unwrap();
    until_or_dump(&r, &p, "it goes on", || read().state == State::InProgress).await;
    assert!(lines(&r)
        .iter()
        .any(|l| l["text"].as_str().unwrap().ends_with("going on.")));
    assert!(rows(&r.core, "task.ended").is_empty(), "never reported");
}

/// The owner's Stop closes it `abandoned`: its record, its graph record, its
/// row and its line, in the cancel's frame (a cancel alone leaves a task
/// reading `suspended`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_owners_stop_closes_it_abandoned() {
    let r = rig(false, |_| {});
    said_yes(&r, "yes").await;
    let p = pursuits(&r).pop().unwrap();
    r.core
        .cancel_execution(&p.execution, "the owner")
        .await
        .unwrap();
    let ended = pursuit::read(&r.core.store, &p.session).unwrap().unwrap();
    assert_eq!(
        (ended.state, ended.ended.as_deref()),
        (State::Ended, Some("abandoned"))
    );
    let rec = graph(&r).into_iter().find(|t| t.id == p.record).unwrap();
    assert_eq!(rec.state, crate::task_graph::TaskState::Abandoned);
    assert!(rec
        .evidence
        .iter()
        .any(|e| e.note.as_deref() == Some("stopped by the owner")));
    assert_eq!(rows(&r.core, "pursuit.ended")[0]["how"], "abandoned");
    assert!(lines(&r).last().unwrap()["text"]
        .as_str()
        .unwrap()
        .ends_with("was stopped."));
}

/// `task_close` from its conversation ends it `done`, as it was closed, and stops its run.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_close_from_its_conversation_ends_it_done_and_stops_its_run() {
    let r = rig(false, |_| {});
    let (sid, _) = said_yes(&r, "yes").await;
    let p = pursuits(&r).pop().unwrap();
    let record = || graph(&r).into_iter().find(|t| t.id == p.record).unwrap();
    let shut = format!("shut|{}|{}", p.record, record().version);
    r.turn(&sid, &shut, "that one is done, close it").await;
    until_within("end of the pursuit's run", 30, || {
        exec(&r, &p).state == theseus_kernel::ExecState::Cancelled
    })
    .await;
    let ended = pursuit::read(&r.core.store, &p.session).unwrap().unwrap();
    assert_eq!(
        (ended.state, ended.ended.as_deref()),
        (State::Ended, Some("done"))
    );
    assert_eq!(record().state, crate::task_graph::TaskState::Done);
    assert_eq!(rows(&r.core, "pursuit.ended").len(), 1);
}

/// The same yes opens one pursuit: a second call that quotes it is told the
/// first, and nothing new starts.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_same_yes_twice_opens_one_pursuit() {
    let r = rig(false, |_| {});
    let (sid, _) = said_yes(&r, "yes").await;
    r.turn(&sid, "again", "And again, please.").await;
    assert_eq!(pursuits(&r).len(), 1);
    let said = (r.model.requests.lock().unwrap().iter())
        .any(|q| last_user(q).contains("That yes is already pursued"));
    assert!(said, "the call was told the first");
    let tasks = r.core.kernel.tasks(None).unwrap();
    assert_eq!(tasks.len(), 1, "{tasks:?}");
}

/// A quote that is not the owner's own message opens nothing, and says why;
/// so does a shared place, and `[tasks] pursue = false`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_pursuit_without_the_owners_yes_in_a_private_place_with_the_switch_on() {
    let r = rig(false, |_| {});
    let (_, _) = said_yes(&r, "not_owners").await;
    assert!(pursuits(&r).is_empty());
    let refused = (r.model.requests.lock().unwrap().iter())
        .any(|q| last_user(q).contains("is not his message"));
    assert!(refused, "the model read why");

    let r = rig(false, |c| c.tasks.pursue = false);
    said_yes(&r, "yes").await;
    assert!(pursuits(&r).is_empty());
    let off = (r.model.requests.lock().unwrap().iter())
        .any(|q| last_user(q).contains("pursuits are off here"));
    assert!(off);

    let r = rig(false, |_| {});
    let shared = r.session(&format!("dm:{}", 222_222_222_222_222_222_u64));
    r.turn(&shared, "plain", "PROPOSAL for the tide card?")
        .await;
    r.turn(&shared, "yes", YES).await;
    assert!(pursuits(&r).is_empty(), "a shared place opens none");
}

/// A pursuit backs a promise of its conversation's: "I'll tell you when it
/// lands" in the DM while it goes on is kept, and the guard holds nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_open_pursuit_backs_its_conversations_promise() {
    let r = rig(false, |_| {});
    let (sid, _) = said_yes(&r, "yes").await;
    let p = pursuits(&r).pop().unwrap();
    let back = crate::pursuit::driving(&r.core.store, &sid).unwrap();
    assert_eq!(back, Some(format!("the pursuit {} goes on", p.short())));
    assert!(crate::pursuit::driving(&r.core.store, &p.session)
        .unwrap()
        .is_some());
    assert!(crate::pursuit::driving(&r.core.store, "ses_elsewhere")
        .unwrap()
        .is_none());
}

/// Review R1: a pursuit that spent its budget makes no call past it. The call that crossed it is the last; the
/// turn stops at the loop boundary and waits on the owner's one question. His ▶️ adds $10 at that moment.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_spent_budget_stops_the_calls_and_the_owners_resume_adds_ten_dollars() {
    let r = rig(true, |_| {});
    said_yes(&r, "spend").await;
    let p = pursuits(&r).pop().unwrap();
    let read = || pursuit::read(&r.core.store, &p.session).unwrap().unwrap();
    until_or_dump(&r, &p, "it waits on its budget", || {
        read().state == State::WaitingHuman
    })
    .await;
    said(&r, "of the $4.00 you allowed it").await;
    let w = read();
    assert_eq!(w.asked_for.as_deref(), Some("budget"), "{w:?}");
    assert_eq!(task_calls(&r), 1, "no call past the budget");
    let line = lines(&r).pop().unwrap();
    let text = line["text"].as_str().unwrap();
    assert!(
        text.starts_with("✋ ") && text.ends_with("; Stop ends it."),
        "{text}"
    );
    assert_eq!(line["buttons"], json!(["answer", "stop"]), "{line}");
    assert!(
        told(&r).is_empty(),
        "a limit he set asks; it does not tell him too"
    );
    assert!(r.core.runner.task_paused(&p.session), "held");
    let spent = exec(&r, &p).budget.spent_micros;
    r.core.task_hold(&p.session, false, &cli()).unwrap();
    let on = read();
    assert_eq!(
        (on.state, on.budget_micros),
        (State::InProgress, spent.max(4_000_000) + 10_000_000),
        "{on:?}"
    );
    assert_eq!(
        exec(&r, &p).budget.limit_micros,
        on.budget_micros,
        "the task's own limit goes with it"
    );
}

/// "resume" is no answer to a question about money: it gives a pursuit nothing more to spend (issue 325).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plain_resume_raises_no_budget() {
    let r = rig(true, |_| {});
    said_yes(&r, "spend").await;
    let p = pursuits(&r).pop().unwrap();
    let read = || pursuit::read(&r.core.store, &p.session).unwrap().unwrap();
    until_or_dump(&r, &p, "it waits on its budget", || {
        read().state == State::WaitingHuman && r.core.runner.task_paused(&p.session)
    })
    .await;
    let was = read().budget_micros;
    let ask = format!("resume {}", p.short());
    let said = r.core.steer_words(&ask, &cli()).await.unwrap();
    assert!(said.contains("waits on your answer"), "{said}");
    assert!(r.core.runner.task_paused(&p.session));
    assert_eq!(read().budget_micros, was);
}

fn exec(r: &Rig, p: &Pursuit) -> theseus_kernel::Execution {
    r.core.kernel.execution(&p.execution).unwrap().unwrap()
}

/// The budget's notices: the operator's posts that name a pursuit.
fn told(r: &Rig) -> Vec<Value> {
    (r.core.kernel.outbox_actions().unwrap().into_iter())
        .filter(|a| crate::outbox::target_of(a) == crate::outbox::OPERATOR_TARGET)
        .map(|a| crate::outbox::body_of(&a).clone())
        .filter(|b| b.get("pursuit").is_some())
        .collect()
}

fn task_calls(r: &Rig) -> usize {
    (r.model.requests.lock().unwrap().iter())
        .filter(|q| first_user(q).contains("TASKBRIEF"))
        .count()
}

/// The owner's DM, with the proposal made and a yes that names no sum.
async fn went_ahead(r: &Rig, mode: &str) -> Pursuit {
    let sid = r.owners();
    r.turn(&sid, "plain", "PROPOSAL for the tide card?").await;
    r.turn(&sid, mode, PLAIN_YES).await;
    pursuits(r).pop().expect("the pursuit")
}

/// Build 304: a budget he did not name only tells him. The call that passed it is followed by the turn's next; he gets
/// one notice, an FYI for the notify place with a Stop, once a multiple, and nothing asks or is held. A restart's
/// forgetting changes nothing: what he was told of is in the pursuit's record.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_budget_he_did_not_name_tells_him_once_and_the_work_goes_on() {
    let _clock = ClockPin;
    let r = rig(true, |_| {});
    let p = went_ahead(&r, "over").await;
    assert_eq!((p.budget_micros, p.is_his()), (4_000_000, false));
    let read = || pursuit::read(&r.core.store, &p.session).unwrap().unwrap();
    until_or_dump(
        &r,
        &p,
        "the turn past the budget parks on the driver's wake",
        || !exec(&r, &p).wakes.is_empty() && read().turns == 1,
    )
    .await;
    // The call past the budget, and those that answered its tool and the harness's notes after it.
    assert!(task_calls(&r) >= 2, "{}", task_calls(&r));
    let spent = exec(&r, &p).budget.spent_micros;
    assert!(spent > 4_000_000, "{spent}");
    let multiple = spent / 4_000_000;
    let now = read();
    assert_eq!(
        (now.state, now.told),
        (State::InProgress, multiple),
        "{now:?}"
    );
    let t = told(&r);
    assert_eq!(t.len(), 1, "one notice: {t:?}");
    assert_eq!(
        (&t[0]["announce"], &t[0]["buttons"], &t[0]["pursuit"]),
        (&json!(true), &json!(["stop"]), &json!(p.execution))
    );
    let text = t[0]["text"].as_str().unwrap();
    assert!(
        text.starts_with("ℹ️ FYI · \"Tide card\" has spent "),
        "{text}"
    );
    assert!(
        text.contains("and goes on.") && text.contains("It stops and asks you at $8.00"),
        "{text}"
    );
    assert!(!r.core.runner.task_paused(&p.session), "not held");
    assert!(rows(&r.core, "pursuit.asked").is_empty());
    let row = rows(&r.core, "budget.reached");
    assert_eq!(
        row.len(),
        1,
        "the notice of any task is not said beside it: {row:?}"
    );
    assert_eq!(row[0]["multiple"], multiple);
    assert!(
        lines(&r)
            .iter()
            .all(|l| !l["text"].as_str().unwrap().contains("waits on you")),
        "{:?}",
        lines(&r)
    );
    // The next turn spends as much again: twice its budget is spent, and it asks (issue 325).
    r.fire(exec(&r, &p).wakes[0].due_at_ms).await;
    until_or_dump(&r, &p, "its question", || {
        read().state == State::WaitingHuman
    })
    .await;
    assert_eq!(told(&r).len(), 1, "told once, then asked");
}

/// At twice its budget it stops and asks (issue 325; ten times since build 304). The line says
/// what it may spend and what Go on gives; Go on raises the task's own limit with the budget, so the kernel lets it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn at_twice_its_budget_it_stops_and_asks() {
    let r = rig(true, |_| {});
    let p = went_ahead(&r, "tenfold").await;
    assert_eq!(p.budget_micros, 700_000);
    let read = || pursuit::read(&r.core.store, &p.session).unwrap().unwrap();
    until_or_dump(&r, &p, "it waits on its budget", || {
        read().state == State::WaitingHuman
    })
    .await;
    said(&r, "of the $1.40 it may spend, 2 times its budget").await;
    assert_eq!(read().asked_for.as_deref(), Some("budget"));
    assert_eq!(task_calls(&r), 1, "it had spent more");
    assert!(
        rows(&r.core, "task.ended").is_empty(),
        "the kernel ended nothing"
    );
    let text = lines(&r).pop().unwrap()["text"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        text.contains("Go on lets it spend up to $21.40; Stop ends it."),
        "{text}"
    );
    let spent = exec(&r, &p).budget.spent_micros;
    r.model.mode("yes");
    r.core.task_hold(&p.session, false, &cli()).unwrap();
    let on = read();
    assert_eq!(
        (on.state, on.budget_micros),
        (State::InProgress, 10_700_000)
    );
    assert_eq!(
        on.told,
        spent / 10_700_000,
        "what is behind is told no more"
    );
    assert_eq!(exec(&r, &p).budget.limit_micros, 10_700_000);
    until_or_dump(&r, &p, "it goes on", || task_calls(&r) > 1).await;
}

/// Where limits ask (`spend_limit_mode = "ask"`), a budget he did not name asks as it always did.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn where_limits_ask_a_budget_asks() {
    let r = rig(true, |c| {
        c.kernel.spend_limit_mode = crate::config::SpendLimitMode::Ask;
    });
    let p = went_ahead(&r, "over").await;
    let first = lines(&r)[0]["text"].as_str().unwrap().to_string();
    assert!(
        first.ends_with("It stops and asks you at $4.00."),
        "{first}"
    );
    until_or_dump(&r, &p, "it waits on its budget", || {
        pursuit::read(&r.core.store, &p.session)
            .unwrap()
            .unwrap()
            .state
            == State::WaitingHuman
    })
    .await;
    said(&r, "of its budget of $4.00").await;
    assert!(told(&r).is_empty());
}

/// His sum is the limit, whatever the call asked for.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_sum_he_names_is_the_limit_whatever_the_call_asks_for() {
    let r = rig(false, |_| {});
    said_yes(&r, "less").await;
    let p = pursuits(&r).pop().unwrap();
    assert_eq!((p.budget_micros, p.is_his()), (4_000_000, true));
    let first = lines(&r)[0]["text"].as_str().unwrap().to_string();
    assert!(
        first.ends_with("It stops and asks you at $4.00."),
        "{first}"
    );
    // A budget he sets himself later is a limit he set too, and the pursuit follows it.
    r.core
        .task_budget(
            &theseus_protocol::ops::TaskBudgetParams {
                task: p.session,
                limit_usd: 9.0,
                author: None,
                discord: None,
            },
            &cli(),
        )
        .unwrap();
    let p = pursuits(&r).pop().unwrap();
    assert_eq!((p.budget_micros, p.is_his()), (9_000_000, true));
}

/// Review R2: a Stop that lands while the turn's end waits on the adviser wins. The end finds the pursuit ended
/// and writes nothing over it: no hold, no question, no wake.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_while_the_turns_end_waits_on_the_adviser_wins() {
    let _clock = ClockPin;
    let jev = theseus_judge::fake::FakeJev::start().unwrap();
    // The adviser's own state, and no turn's stop.
    const ADVISER: &str = "plan items closed";
    jev.hold_when(ADVISER);
    let r = crate::tests_promise_guard::rig_judged(script, &jev, true, |c| {
        // Asked here, beside a turn's stops.
        c.judge.packs.remove("delay.v1");
    });
    said_yes(&r, "stall").await;
    let p = pursuits(&r).pop().unwrap();
    let read = || pursuit::read(&r.core.store, &p.session).unwrap().unwrap();
    let task = || r.core.kernel.execution(&p.execution).unwrap().unwrap();
    until_or_dump(&r, &p, "the first idle turn parks", || {
        read().idle >= 1 && !task().wakes.is_empty()
    })
    .await;
    r.fire(task().wakes[0].due_at_ms).await;
    let asked = || {
        jev.seen()
            .iter()
            .any(|s| s.body.to_string().contains(ADVISER))
    };
    until_or_dump(&r, &p, "the adviser is asked", asked).await;
    r.core
        .cancel_execution(&p.execution, "the owner")
        .await
        .unwrap();
    jev.release();
    until_or_dump(&r, &p, "the turn ends", || {
        !r.core.kernel.is_held(&p.execution)
    })
    .await;
    let ended = read();
    assert_eq!(
        (ended.state, ended.ended.as_deref()),
        (State::Ended, Some("abandoned")),
        "{ended:?}"
    );
    assert!(!r.core.runner.task_paused(&p.session), "no hold");
    assert!(task().wakes.is_empty(), "no wake");
    assert!(!lines(&r)
        .iter()
        .any(|l| l["text"].as_str().unwrap().contains("waits on you")));
}

/// Review R3: a transient failure is tried again a minute out instead of ending the task; and a record left open
/// beside a task that ended is closed after a restart, so it backs no promise and holds no slot.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_turn_is_tried_again_and_a_stale_record_is_closed() {
    let r = rig(true, |c| c.model.retries.transient = 0);
    said_yes(&r, "fail").await;
    let p = pursuits(&r).pop().unwrap();
    let read = || pursuit::read(&r.core.store, &p.session).unwrap().unwrap();
    let task = || r.core.kernel.execution(&p.execution).unwrap().unwrap();
    until_or_dump(&r, &p, "the failed turn waits on a retry", || {
        // Parked too: the retry's wake and record are written before the turn's end parks the task.
        let e = task();
        read().retries == 1 && !e.wakes.is_empty() && e.state == ExecState::Waiting
    })
    .await;
    let e = task();
    assert_eq!(e.state, ExecState::Waiting);
    assert!(crate::wake::is_pursuit(&e.wakes[0]));
    assert!(rows(&r.core, "task.ended").is_empty(), "not reported");

    let r = rig(false, |_| {});
    let (sid, _) = said_yes(&r, "yes").await;
    let p = pursuits(&r).pop().unwrap();
    // Cancelled by the kernel alone, as if the path that closes it had been missed.
    r.core
        .kernel
        .cancel_execution_with(&p.execution, "test", |_| Ok(vec![]))
        .unwrap();
    assert!(read_open(&r, &p));
    let woke = pursuit::catch_up(&r.core.store, &r.core.kernel, &|_| false).unwrap();
    assert_eq!(woke, 0);
    let p2 = pursuit::read(&r.core.store, &p.session).unwrap().unwrap();
    assert_eq!(
        (p2.state, p2.ended.as_deref()),
        (State::Ended, Some("abandoned"))
    );
    assert!(pursuit::open(&r.core.store).unwrap().is_empty());
    assert!(pursuit::driving(&r.core.store, &sid).unwrap().is_none());
}

fn read_open(r: &Rig, p: &Pursuit) -> bool {
    pursuit::read(&r.core.store, &p.session)
        .unwrap()
        .is_some_and(|p| p.is_open())
}

/// Review R4: a yes whose pursuit ended does not open another; a new pursuit needs a new yes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_yes_whose_pursuit_ended_opens_no_other() {
    let r = rig(false, |_| {});
    let (sid, _) = said_yes(&r, "yes").await;
    let p = pursuits(&r).pop().unwrap();
    r.core
        .cancel_execution(&p.execution, "the owner")
        .await
        .unwrap();
    r.turn(&sid, "again", "Start it again, please.").await;
    assert_eq!(pursuits(&r).len(), 1, "no second pursuit");
    let refused = (r.model.requests.lock().unwrap().iter())
        .any(|q| last_user(q).contains("that yes was pursued already"));
    assert!(refused, "the call read why");
}

/// Review R1, round 2: the pursuit asks before it goes past its budget. A call whose worst case could take it past
/// is not made: a $1 pursuit, which no call's reservation fits, makes none and waits on its budget's question.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_call_that_could_pass_the_budget_is_not_made() {
    let r = rig(true, |_| {});
    let sid = r.owners();
    r.turn(&sid, "plain", "PROPOSAL for the tide card?").await;
    r.turn(&sid, "small", SMALL_YES).await;
    let p = pursuits(&r).pop().expect("the pursuit");
    assert_eq!(p.budget_micros, 1_000_000, "the yes named $1");
    let read = || pursuit::read(&r.core.store, &p.session).unwrap().unwrap();
    until_or_dump(&r, &p, "it waits on its budget", || {
        read().state == State::WaitingHuman
    })
    .await;
    assert_eq!(read().asked_for.as_deref(), Some("budget"));
    let task_calls = (r.model.requests.lock().unwrap().iter())
        .filter(|q| first_user(q).contains("TASKBRIEF"))
        .count();
    assert_eq!(task_calls, 0, "no call that could pass the budget");
    assert!(
        rows(&r.core, "task.ended").is_empty(),
        "it waits; it does not report"
    );
}

/// Review 1 of build 304: a budget he sets while the work waits because of money is what he set. Go on goes on with it,
/// and raises nothing; the task's own limit and the pursuit's move in one frame.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_budget_he_sets_while_it_waits_is_kept_as_he_set_it() {
    let r = rig(true, |_| {});
    let p = went_ahead(&r, "tenfold").await;
    let read = || pursuit::read(&r.core.store, &p.session).unwrap().unwrap();
    until_or_dump(&r, &p, "it waits on its budget", || {
        read().state == State::WaitingHuman
    })
    .await;
    let frames = theseus_store::frames_written_here();
    let set = r
        .core
        .task_budget(
            &theseus_protocol::ops::TaskBudgetParams {
                task: p.session.clone(),
                limit_usd: 30.0,
                author: None,
                discord: None,
            },
            &cli(),
        )
        .unwrap();
    assert_eq!(
        theseus_store::frames_written_here(),
        frames + 1,
        "one frame"
    );
    assert!(set.note.contains("waits on you still"), "{}", set.note);
    r.model.mode("yes");
    r.core.task_hold(&p.session, false, &cli()).unwrap();
    let on = read();
    assert_eq!(
        (on.state, on.budget_micros, on.is_his()),
        (State::InProgress, 30_000_000, true)
    );
    assert_eq!(exec(&r, &p).budget.limit_micros, 30_000_000);
}

/// The task a pursuit started, once it is there.
async fn child(r: &Rig, p: &Pursuit) -> theseus_kernel::Execution {
    let kids = || r.core.kernel.tasks(Some(&p.execution)).unwrap();
    until_or_dump(r, p, "the task it starts", || !kids().is_empty()).await;
    kids().remove(0)
}

/// Build 306, the morning of 2026-12-27: a pursuit nobody named a sum for makes a task with a small budget, and that task's
/// first call could alone cost more. It waited for hours on a card whose one button could not help. Now it goes on, he is
/// told once, where he is told things, what the figure is, and the pursuit is not stopped for what the task only held.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_small_budget_far_down_only_notifies_and_the_work_goes_on() {
    let r = rig(true, |_| {});
    let sid = r.owners();
    r.turn(&sid, "plain", "PROPOSAL for the tide card?").await;
    r.turn(&sid, "child", PLAIN_YES).await;
    let p = pursuits(&r).pop().expect("the pursuit");
    assert_eq!((p.budget_micros, p.is_his()), (9_000_000, false));
    let kid = child(&r, &p).await;
    assert_eq!(kid.budget.limit_micros, 500_000);
    let now = || r.core.kernel.execution(&kid.id).unwrap().unwrap();
    until_or_dump(&r, &p, "its end", || now().state == ExecState::Complete).await;
    let planned = rows(&r.core, "action.planned");
    let most = (planned.iter())
        .filter(|a| a["tool"] == "provider.messages" && a["execution_id"] == kid.id.as_str())
        .filter_map(|a| a["reserved_usd"].as_f64())
        .fold(0.0, f64::max);
    assert!(
        most > 0.5,
        "its call could cost more than its budget: {most}"
    );
    assert!(rows(&r.core, "budget.asked").is_empty(), "nobody was asked");
    let told: Vec<Value> = lines(&r)
        .into_iter()
        .filter(|l| l["pursuit"] == kid.id.as_str())
        .collect();
    assert_eq!(told.len(), 1, "{told:?}");
    let text = told[0]["text"].as_str().unwrap();
    assert!(
        text.starts_with("ℹ️ FYI · \"Tide check\" began with a small budget of $0.50\nIts first call could cost up to $"),
        "{text}"
    );
    assert!(
        text.contains("the most it can cost") && text.contains("It stops and asks you at $1.00."),
        "{text}"
    );
    assert_eq!(
        (&told[0]["announce"], &told[0]["buttons"]),
        (&json!(true), &json!(["stop"]))
    );
    let on = pursuit::read(&r.core.store, &p.session).unwrap().unwrap();
    assert_eq!(on.state, State::InProgress, "{on:?}");
}

/// The other side of it: a sum he did name holds the task under it too. Its call is not made, the card says whose sum it is
/// and offers what helps, and his yes gives exactly that: the pursuit's sum, still his, and the call goes on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sum_he_named_holds_the_tasks_below_it_and_his_yes_raises_it() {
    let r = rig(true, |_| {});
    let sid = r.owners();
    r.turn(&sid, "plain", "PROPOSAL for the tide card?").await;
    r.turn(&sid, "child_late", YES).await;
    let p = pursuits(&r).pop().expect("the pursuit");
    let kid = child(&r, &p).await;
    let now = || r.core.kernel.execution(&kid.id).unwrap().unwrap();
    until_or_dump(&r, &p, "its question", || now().budget.question.is_some()).await;
    let calls = || {
        (r.model.requests.lock().unwrap().iter())
            .filter(|q| first_user(q).contains("CHILDBRIEF"))
            .count()
    };
    assert_eq!(calls(), 0, "no call past his sum");
    let q = r.core.confirm_list().unwrap().remove(0);
    let words = q.reason.clone();
    assert!(
        words.starts_with("\"Tide check\" waits on you: its next call, to ")
            && words.contains(
                "\"Tide card\", which it is part of, may spend the $4.00 you allowed it, with $"
            )
            && words.contains(
                "Go on lets \"Tide card\" spend up to $14.00. Stop ends \"Tide check\" alone."
            ),
        "{words}"
    );
    let ids: Vec<(&str, &str)> = (q.options.iter())
        .map(|o| (o.id.as_str(), o.label.as_str()))
        .collect();
    assert_eq!(
        ids,
        [("go_on", "Go on"), ("stop", "Stop")],
        "nothing that cannot help"
    );
    assert_eq!(q.budget.as_ref().unwrap().go_on_usd, Some(14.0));
    // The sum he says with his yes, not the one the card suggests.
    r.core
        .confirm_action(&q.correlation_id, true, Some("$12"), "discord:owner")
        .unwrap();
    until_or_dump(&r, &p, "its end", || now().state == ExecState::Complete).await;
    let on = pursuit::read(&r.core.store, &p.session).unwrap().unwrap();
    assert_eq!((on.budget_micros, on.is_his()), (12_000_000, true));
    // The pursuit waited for the same money: that yes is its Go on too.
    until_or_dump(&r, &p, "the pursuit goes on", || {
        let p = pursuit::read(&r.core.store, &p.session).unwrap().unwrap();
        p.state == State::InProgress
    })
    .await;
    let answered = rows(&r.core, "action.confirm_answered");
    assert_eq!(answered.last().unwrap()["option"], "go_on");
    assert!(now().budget.resets == 0, "nothing was reset");
    let fyi = |l: &Value| {
        l["text"]
            .as_str()
            .is_some_and(|t| t.contains("small budget"))
    };
    assert!(
        !lines(&r).iter().any(fyi),
        "he answered for this call: no notice after it"
    );
}

/// His yes comes while the turn that asked is still ending, as a quick press does: the task goes on all the same. That turn
/// took the answer out of the queue as something settled while it ran, and then waited for it, for good.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_yes_that_comes_before_the_asking_turn_has_ended_is_not_lost() {
    let r = rig(true, |_| {});
    let sid = r.owners();
    let core = r.core.clone();
    crate::turn::over_hook(
        &r.core.kernel,
        crate::turn::Over::Asked,
        Box::new(move |q| {
            core.confirm_action(q, true, None, "discord:owner").unwrap();
        }),
    );
    r.turn(&sid, "plain", "PROPOSAL for the tide card?").await;
    r.turn(&sid, "child_late", YES).await;
    let p = pursuits(&r).pop().expect("the pursuit");
    let kid = child(&r, &p).await;
    let now = || r.core.kernel.execution(&kid.id).unwrap().unwrap();
    until_or_dump(&r, &p, "its end", || now().state == ExecState::Complete).await;
    let answered = rows(&r.core, "action.confirm_answered");
    assert_eq!(answered.len(), 1, "asked once: {answered:?}");
    assert_eq!(answered[0]["option"], "go_on");
}

/// The pursuit's own next step was refused at his sum, and before that turn has ended he says yes to its task's card, which
/// raises the sum: the pursuit goes on at once, and asks him nothing. It asked, by the figures of after the yes: "it has spent
/// $3.00 of the $14.00 you allowed it, and its next step could pass that".
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sum_raised_before_the_refused_turn_has_ended_asks_nothing() {
    let r = rig(true, |_| {});
    let sid = r.owners();
    let core = r.core.clone();
    let yes = move |_: &str| {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let q = loop {
            match core.confirm_list().unwrap().pop() {
                Some(q) => break q,
                None => assert!(std::time::Instant::now() < end, "its task asks"),
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        core.confirm_action(&q.correlation_id, true, None, "discord:owner")
            .unwrap();
    };
    crate::turn::over_hook(&r.core.kernel, crate::turn::Over::Refused, Box::new(yes));
    r.turn(&sid, "plain", "PROPOSAL for the tide card?").await;
    r.turn(&sid, "child_late", YES).await;
    let p = pursuits(&r).pop().expect("the pursuit");
    let read = || pursuit::read(&r.core.store, &p.session).unwrap().unwrap();
    until_or_dump(&r, &p, "its next turn", || read().turns >= 2).await;
    let on = read();
    assert_eq!(
        (on.budget_micros, on.state),
        (14_000_000, State::InProgress)
    );
    let asked = rows(&r.core, "pursuit.asked");
    assert!(asked.is_empty(), "{asked:?}");
}

/// A pursuit that waits on his answer lets what it started go on, until he pauses it himself; and its question outlives a
/// pause of everything whole, with its answers under it (issue 325).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn his_own_pause_of_a_waiting_pursuit_holds_what_it_started() {
    let r = rig(true, |_| {});
    let sid = r.owners();
    r.turn(&sid, "plain", "PROPOSAL for the tide card?").await;
    r.turn(&sid, "child_late", YES).await;
    let p = pursuits(&r).pop().expect("the pursuit");
    let kid = child(&r, &p).await;
    until_or_dump(&r, &p, "both wait", || {
        let now = r.core.kernel.execution(&kid.id).unwrap().unwrap();
        let p = pursuit::read(&r.core.store, &p.session).unwrap().unwrap();
        now.budget.question.is_some() && p.state == State::WaitingHuman
    })
    .await;
    let held = || r.core.runner.task_paused(&kid.session_id);
    assert!(!held());
    let say = |t: String| {
        let core = r.core.clone();
        async move { core.steer_words(&t, &cli()).await.unwrap() }
    };
    say(format!("pause {}", p.short())).await;
    assert!(held());
    let said = say(format!("resume {}", p.short())).await;
    assert!(said.contains("waits on your answer") && !held(), "{said}");
    let place = r.core.outbox.target(&sid).unwrap();
    let asks = || {
        let open = r.core.outbox.open_for(&place);
        open.iter()
            .filter(|a| crate::outbox::body_of(a)["buttons"][0] == "answer")
            .count()
    };
    assert_eq!(asks(), 1);
    say("pause everything".into()).await;
    assert_eq!(asks(), 0, "it waits");
    say("resume".into()).await;
    assert_eq!(asks(), 1, "and is posted whole");
}

/// Stop is Stop: the task that asked ends, and the work above it does not.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stop_on_a_budgets_card_ends_the_task_that_asked() {
    let r = rig(true, |_| {});
    let sid = r.owners();
    r.turn(&sid, "plain", "PROPOSAL for the tide card?").await;
    r.turn(&sid, "child_late", YES).await;
    let p = pursuits(&r).pop().expect("the pursuit");
    let kid = child(&r, &p).await;
    let now = || r.core.kernel.execution(&kid.id).unwrap().unwrap();
    until_or_dump(&r, &p, "its question", || now().budget.question.is_some()).await;
    let q = r.core.confirm_list().unwrap().remove(0);
    r.core
        .confirm_action(&q.correlation_id, false, None, "discord:owner")
        .unwrap();
    until_or_dump(&r, &p, "its end", || now().state == ExecState::Cancelled).await;
    let above = r.core.kernel.execution(&p.execution).unwrap().unwrap();
    assert!(!above.state.is_terminal());
    // His word is kept until the task has ended, and a start that finds it ends the task.
    let intent = format!("task.stop.{}", kid.id);
    let kept = || r.core.store.get_meta::<String>(&intent).unwrap();
    until_or_dump(&r, &p, "the intent to go", || kept().is_none()).await;
    let by = theseus_store::NewRecord::json(
        theseus_store::kinds::META,
        Some(&format!("task.stop.{}", p.execution)),
        &"discord:owner",
    );
    r.core.store.append(&[by.unwrap()]).unwrap();
    // Awaited by the driver before it lets anything go on: the task has ended when it returns.
    r.core.stops_left().await;
    let above = r.core.kernel.execution(&p.execution).unwrap().unwrap();
    assert_eq!(above.state, ExecState::Cancelled);
}

/// A pursuit that waits on him reads so everywhere: it needs him, it says what for, and it is not \"paused by you\".
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pursuit_that_waits_on_him_is_in_needs_you_and_says_what_for() {
    let r = rig(true, |_| {});
    let sid = r.owners();
    r.turn(&sid, "plain", "PROPOSAL for the tide card?").await;
    r.turn(&sid, "small", SMALL_YES).await;
    let p = pursuits(&r).pop().expect("the pursuit");
    let read = || pursuit::read(&r.core.store, &p.session).unwrap().unwrap();
    until_or_dump(&r, &p, "it waits", || read().state == State::WaitingHuman).await;
    let e = || r.core.kernel.execution(&p.execution).unwrap().unwrap();
    until_or_dump(&r, &p, "its park", || crate::task::parked_on_hold(&e())).await;
    let view = crate::push::view_asking(&r.core.store, &e(), vec![], None, (0, 0));
    assert_eq!(view.attention.level, theseus_protocol::Level::NeedsYou);
    let label = &view.attention.label;
    assert!(
        label.starts_with("waits on you: it has spent ") && label.contains("$1.00 you allowed it"),
        "{label}"
    );
    let w = theseus_protocol::work::WorkView::from_execution(&view);
    assert_eq!(w.state, theseus_protocol::work::WorkState::NeedsYou);
    // Paused by himself, it asks nothing.
    r.core.task_hold(&p.session, false, &cli()).unwrap();
    assert_eq!(pursuit::asks(&r.core.store, &e()), None);
}

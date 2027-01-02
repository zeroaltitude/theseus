//! `log.read` (352): a made-up day, every turn of it once: a talk he went on in, two places at once, a report, a reminder, a
//! program at the terminal, a person in a channel, tasks beside them, and the end of a longer talk. Every name is invented.

use std::collections::{HashMap, HashSet};

use serde_json::json;
use theseus_kernel::{ExecState, Execution};
use theseus_protocol::fleet::FleetState;
use theseus_protocol::log::{LogReadParams, LogResult, LogTurn};
use theseus_protocol::SessionKind::{Conversation, Task};
use theseus_store::kinds;

use super::tests_spend_part::{world, Rig};
use crate::exchange::{exchange_record, touch, Exchange, Opener, OwnerMark, Peer, Root, OWNER};
use crate::node::{Body, Node};
use crate::session::SessionRecord;

const MIN: u64 = 60_000;
const DAY: u64 = 24 * 60 * MIN;
const DM: &str = "discord:dm:7";

/// Who spoke: nobody, he from a surface, a person in a channel, or a program.
#[derive(Clone, Copy)]
enum By {
    Nobody,
    Him(&'static str),
    Person,
    Program,
}

struct Said<'a> {
    how: Opener,
    by: By,
    ask: &'a str,
    reply: &'a str,
}

const WENT_ON: Said<'static> = Said {
    how: Opener::Continuation,
    by: By::Nobody,
    ask: "",
    reply: "",
};

impl Rig {
    /// A turn of `e`'s at `place`, `ago` minutes before now and a minute long, written as a turn writes itself.
    fn said(&mut self, e: &Execution, place: &str, ago: u64, s: &Said<'_>) -> String {
        self.n += 1;
        let (turn, sid) = (format!("trn_{}", self.n), e.session_id.as_str());
        let end = self.now - ago * MIN;
        let start = end - MIN;
        let mut frame = Vec::new();
        let (author, surface, peer) = match s.by {
            By::Nobody => ("wake:w1", "", Peer::Unknown),
            By::Him(on) => ("web#1", on, Peer::Person),
            By::Person => ("discord:ben", "discord", Peer::Transport),
            By::Program => ("sock#2", "cli", Peer::Agent),
        };
        let asked = (!s.ask.is_empty()).then(|| Node::user(sid, Some(&turn), author, s.ask));
        let spoke = asked.as_ref().filter(|_| !surface.is_empty());
        let mut ex = Exchange {
            turn_id: turn.clone(),
            session_id: sid.into(),
            place: place.into(),
            private: true,
            opened_by: s.how,
            person: None,
            start_ms: start,
            end_ms: None,
            ask: spoke.map(|n| n.id.clone()),
            reply: None,
            messages: vec![],
            stop: None,
            rebuilt: false,
        };
        if let Some(n) = spoke {
            let him = matches!(s.by, By::Him(_));
            let mark = OwnerMark {
                node: n.id.clone(),
                in_person: him,
                owner_handle: None,
                peer,
                agent: matches!(s.by, By::Program).then(|| "claude".into()),
                surface: surface.into(),
                place: place.into(),
                arrived_session: sid.into(),
                ran_session: sid.into(),
                author: Some("discord:9".into()),
                at_ms: start,
            };
            ex.person = him.then(|| OWNER.into());
            frame.push(crate::exchange::mark_record(&mark).unwrap());
            frame.push(n.record().unwrap());
        }
        // What a turn begins with stands before its exchange: a wake's line, a result that came late.
        if let Some(n) = asked.as_ref().filter(|_| spoke.is_none()) {
            frame.push(n.record().unwrap());
        }
        frame.extend(std::mem::take(&mut self.first));
        frame.push(exchange_record(&ex).unwrap());
        frame.extend(touch(Root::Place(place), &turn, sid, start));
        self.core.store.append(&frame).unwrap();
        self.row(start, "turn.started", Some(sid), Some(&turn), json!({}));
        if s.reply == "…" {
            return turn;
        }
        if !s.reply.is_empty() {
            let body = json!({"kind": "assistant_message", "model": "m", "provider": "p", "blocks": [{"type": "text", "text": s.reply}]});
            let n = Node::assistant(sid, &turn, 0, serde_json::from_value(body).unwrap());
            self.core.store.append(&[n.record().unwrap()]).unwrap();
            ex.reply = Some(n.id);
        }
        ex.end_ms = Some(end);
        let done = exchange_record(&ex).unwrap();
        self.core.store.append(&[done]).unwrap();
        let data = json!({"cost_usd": 0.5, "elapsed_ms": MIN, "loops": 1, "tool_calls": 2});
        self.row(end, "turn.ended", Some(sid), Some(&turn), data);
        turn
    }

    fn him(&mut self, e: &Execution, place: &str, on: &'static str, ago: u64, ask: &str) -> String {
        let s = Said {
            how: Opener::Message,
            by: By::Him(on),
            ask,
            reply: "Done as you asked.",
        };
        self.said(e, place, ago, &s)
    }

    /// The next turn of `e` begins with the late result of a call that was made `ago` minutes ago.
    fn late(&mut self, e: &Execution, ago: u64) {
        let id = format!("act_{ago}");
        let call = json!({"correlation_id": id, "schema": 1, "execution_id": e.id, "session_id": e.session_id, "tool": "proc.run",
            "args_digest": "", "retry_class": {"class": "non_repeatable"}, "state": "succeeded", "deadline_at_ms": 0,
            "planned_at_ms": self.now - ago * MIN, "completions_seen": 1});
        self.put(&id, kinds::ACTION, &call);
        let body = json!({"kind": "tool_result", "tool_use_id": "use_1", "tool": "proc_run", "status": "ok", "is_error": false,
            "content": "ok", "correlation_id": id, "truncated": false, "bytes_total": 2, "late": true});
        let body = serde_json::from_value(body).unwrap();
        let n = Node::tool_result(&e.session_id, None, None, body);
        self.first = vec![n.record().unwrap()];
    }

    /// Erases the node `id`, as an erasure does: under its own id, after it.
    fn erase(&self, id: &str) {
        let (_, mut n) = self.core.store.get_node(id).unwrap().unwrap();
        let (was, why) = ("user_message".into(), "the owner asked".into());
        n.body = Body::Erased {
            was,
            at_ms: self.now,
            why,
        };
        self.core.store.append(&[n.record().unwrap()]).unwrap();
    }

    /// The task `e` began and ended so many minutes ago.
    fn lasted(&self, e: &Execution, began: u64, ended: Option<(u64, ExecState, &str)>) {
        let mut e = e.clone();
        e.created_at_ms = self.now - began * MIN;
        e.state = ExecState::Waiting;
        e.updated_at_ms = e.created_at_ms;
        if let Some((ago, state, why)) = ended {
            e.state = state;
            e.updated_at_ms = self.now - ago * MIN;
            e.ended_reason = Some(why.into());
        }
        self.put(&e.id, kinds::EXECUTION, &e);
    }

    /// The session of `e` knows its last turn, as a turn leaves it.
    fn left_at(&self, e: &Execution, turn: &str) {
        let rec = self.core.store.get_session::<SessionRecord>(&e.session_id);
        let mut rec = rec.unwrap().unwrap();
        rec.last_turn_id = Some(turn.into());
        rec.cost_usd = 0.5;
        self.core.store.put_session(&e.session_id, &rec).unwrap();
    }

    fn log(&self, since: u64) -> LogResult {
        let p = LogReadParams {
            since_ms: since,
            ..Default::default()
        };
        self.core.log_read(&p).unwrap()
    }
}

fn by_turn(r: &LogResult) -> HashMap<&str, &LogTurn> {
    let all: HashMap<_, _> = (r.turns.iter())
        .map(|t| (t.turn.turn_id.as_str(), t))
        .collect();
    assert_eq!(all.len(), r.turns.len(), "no turn twice");
    all
}

/// The made-up day: each turn by what it is, and the sessions of two of its places.
struct Made {
    r: Rig,
    ids: HashMap<&'static str, String>,
    dm: Execution,
}

fn nobody<'a>(how: Opener, ask: &'a str, reply: &'a str) -> Said<'a> {
    let by = By::Nobody;
    Said {
        how,
        by,
        ask,
        reply,
    }
}

fn made() -> Made {
    let mut r = Rig::new();
    let mut ids = HashMap::new();
    let dm = r.open(Conversation, "operator", "How is it going?", None);
    let web = r.open(Conversation, "operator", "A look at the tides", None);
    let cli = r.open(Conversation, "an-agent", "Check the links", None);
    // A talk that began the day before, and went on into this one.
    ids.insert(
        "opened",
        r.him(&dm, DM, "discord", 25 * 60, "Draw the tide table."),
    );
    ids.insert("on before", r.said(&dm, DM, 24 * 60 + 30, &WENT_ON));
    ids.insert("on", r.said(&dm, DM, 23 * 60, &WENT_ON));
    ids.insert(
        "asked",
        r.him(
            &dm,
            DM,
            "discord",
            600,
            "Matt then. jev-test-key-0123456789",
        ),
    );
    for ago in [590, 580, 570, 560] {
        r.said(&dm, DM, ago, &WENT_ON);
    }
    ids.insert(
        "page",
        r.him(&web, "local:/b", "web", 585, "Which lens was it?"),
    );
    let long = "high water? ".repeat(60);
    let spoke = |by, ask, reply| Said {
        how: Opener::Message,
        by,
        ask,
        reply,
    };
    let program = spoke(By::Program, "Check the links on the page.", "Two are dead.");
    ids.insert("program", r.said(&cli, "local:/a", 500, &program));
    ids.insert(
        "guest",
        r.said(&dm, DM, 490, &spoke(By::Person, &long, "At ten past six.")),
    );
    ids.insert(
        "report",
        r.said(&dm, DM, 400, &nobody(Opener::Report, "", "It reads well.")),
    );
    let note = "⏰ wake (set 13:05): is the page still on the wall?";
    ids.insert(
        "wake",
        r.said(&dm, DM, 300, &nobody(Opener::Wake, note, "It hangs.")),
    );
    // Its tasks: one with a check, one that failed, one that is out for days, one that is none of the day's.
    let tasks = [
        "Chart the harbour",
        "Redraw the plates",
        "Mend the net",
        "Count the gulls",
    ];
    let [chart, plates, net, gulls] = tasks.map(|t| r.open(Task, "operator", t, Some(&dm)));
    let check = r.open(Task, "operator", "Check the chart", Some(&chart));
    let report = nobody(
        Opener::Continuation,
        "",
        "Here is what I found:\n\nResult: both fit.",
    );
    for (e, ago) in [(&chart, 450), (&check, 440), (&plates, 430), (&net, 420)] {
        let turn = r.said(e, "task:1", ago, &report);
        r.left_at(e, &turn);
    }
    let (done, old) = (ExecState::Complete, 9 * 24 * 60);
    r.lasted(&chart, 460, Some((435, done, "")));
    r.lasted(
        &plates,
        431,
        Some((429, ExecState::Failed, "two drawings have no known size")),
    );
    r.lasted(&net, old, None);
    r.lasted(&gulls, old, Some((old - 60, done, "")));
    ids.insert(
        "runs",
        r.said(&web, "local:/b", 0, &spoke(By::Him("web"), "And now?", "…")),
    );
    let state = ExecState::Running;
    r.put(
        &web.id,
        kinds::EXECUTION,
        &Execution {
            state,
            ..web.clone()
        },
    );
    Made { r, ids, dm }
}

#[test]
fn a_day_has_every_turn_once_with_who_spoke_and_what_he_answered() {
    let Made { r, ids, dm } = made();
    let day = r.log(r.now - DAY);
    let all = by_turn(&day);
    let of = |k: &str| all[ids[k].as_str()];
    let held: usize = day.boats.iter().map(|b| b.turns.len()).sum();
    // Four are its tasks'. The two from the day before are here, since the talk went on from them.
    assert_eq!((day.turns.len(), held), (r.n as usize - 4, 4));
    let t = of("asked");
    assert_eq!(
        (t.who.as_deref(), t.on, t.name.as_str()),
        (Some("You"), false, "DM @ada")
    );
    let said = t.said.as_deref().unwrap();
    assert!(
        said.starts_with("Matt then.") && !said.contains("0123456789"),
        "{said}"
    );
    assert_eq!(t.answer.as_deref(), Some("Done as you asked."));
    let first = r
        .core
        .session_history(theseus_protocol::SessionHistoryParams {
            session_id: dm.session_id,
            n: Some(1),
            after: Some(t.from.unwrap() - 1),
            before: Some(t.turn.position),
        });
    let first = first.unwrap().nodes.remove(0);
    assert_eq!(
        first.turn_id.as_ref(),
        Some(&ids["asked"]),
        "it opens at its first word"
    );
    assert_eq!(of("page").key, "place:web");
    assert_eq!(of("program").who.as_deref(), Some("claude"));
    let g = of("guest");
    assert_eq!(
        (g.who.as_deref(), g.said.as_ref().unwrap().len()),
        (Some("ben"), 240)
    );
    let woke = |k: &str| (of(k).woke.as_deref(), of(k).said.as_deref());
    assert_eq!(woke("report"), (Some("A report came back"), None));
    assert_eq!(
        woke("wake"),
        (Some("A reminder"), Some("is the page still on the wall?"))
    );
    assert!(of("runs").runs && of("runs").answer.is_none());
    assert!(!of("opened").on && of("on before").on && of("on").on);
}

fn ids_of(l: &LogResult) -> HashSet<String> {
    l.turns.iter().map(|t| t.turn.turn_id.clone()).collect()
}

/// The read before goes on where this one ends, and the read of what is new brings that alone.
#[test]
fn the_reads_meet_and_what_is_new_comes_alone() {
    let Made { mut r, ids, dm } = made();
    let day = r.log(r.now - DAY);
    let (row, at) = day.older.unwrap();
    assert_eq!(at, r.now - (24 * 60 + 30) * MIN);
    let p = LogReadParams {
        since_ms: 0,
        until_ms: Some(r.now - DAY - 1),
        to: Some(row),
        ..Default::default()
    };
    let before = r.core.log_read(&p).unwrap();
    let two = [&ids["opened"], &ids["on before"]].map(String::clone);
    assert_eq!((ids_of(&before), before.older), (HashSet::from(two), None));
    let later = r.him(&dm, DM, "discord", 0, "One more.");
    let p = LogReadParams {
        since_ms: r.now - DAY,
        after: Some(day.last),
        ..Default::default()
    };
    let new = r.core.log_read(&p).unwrap();
    assert_eq!(ids_of(&new), HashSet::from([later, ids["runs"].clone()]));
}

#[test]
fn a_task_says_when_it_began_and_ended_what_it_cost_and_what_came_of_it() {
    let Made { r, .. } = made();
    let day = r.log(r.now - DAY);
    let boat = |name: &str| day.boats.iter().find(|b| b.name == name);
    let c = boat("Chart the harbour").unwrap();
    assert_eq!(
        (c.turns.len(), c.state),
        (2, FleetState::Reported),
        "its check's turn is its own"
    );
    assert_eq!(c.line.as_deref(), Some("Both fit."));
    assert_eq!((c.end_ms, c.usd), (Some(r.now - 435 * MIN), 1.0));
    let p = boat("Redraw the plates").unwrap();
    assert_eq!(p.state, FleetState::Failed);
    assert!(
        p.line.as_deref().unwrap().contains("no known size"),
        "{p:?}"
    );
    let n = boat("Mend the net").unwrap();
    assert_eq!(
        (n.end_ms, n.line.as_deref(), n.turns.len()),
        (None, None, 1)
    );
    assert!(boat("Count the gulls").is_none() && boat("Check the chart").is_none());
}

/// What a day also holds: a restart in the middle of a turn, an answer that came late, and a message that was erased.
#[test]
fn a_cut_turn_a_late_answer_and_an_erased_message_are_told_as_they_were() {
    let mut r = Rig::new();
    let dm = r.open(Conversation, "operator", "How is it going?", None);
    let tests = r.him(&dm, DM, "discord", 100, "Run the tests.");
    let sky = r.him(&dm, DM, "discord", 90, "And the weather?");
    r.late(&dm, 101);
    let came = r.said(
        &dm,
        DM,
        80,
        &nobody(Opener::Continuation, "", "All 400 passed."),
    );
    // The daemon stopped while he was at it, and a turn without a message went on from it.
    let by = By::Him("discord");
    let (how, ask) = (Opener::Message, "Is the boathouse clear?");
    let cut = r.said(
        &dm,
        DM,
        60,
        &Said {
            how,
            by,
            ask,
            reply: "…",
        },
    );
    let day = r.log(r.now - DAY);
    assert!(
        by_turn(&day)[cut.as_str()].cut,
        "told before anything goes on from it"
    );
    let after = r.said(
        &dm,
        DM,
        58,
        &nobody(Opener::Continuation, "", "It is clear."),
    );
    let gone = r.him(&dm, DM, "discord", 40, "A word I regret.");
    let x = crate::exchange::exchange(&r.core.store, &gone)
        .unwrap()
        .unwrap();
    r.erase(&x.ask.unwrap());
    // One that reached him while he was at the last one.
    let mut x = crate::exchange::exchange(&r.core.store, &sky)
        .unwrap()
        .unwrap();
    x.messages = vec!["msg_1".into(), "msg_2".into()];
    r.core
        .store
        .append(&[exchange_record(&x).unwrap()])
        .unwrap();

    let day = r.log(r.now - DAY);
    let all = by_turn(&day);
    assert_eq!(all.len() as u64, r.n);
    let t = all[cut.as_str()];
    assert_eq!((t.cut, t.runs, t.on), (true, false, false));
    assert_eq!(
        (t.said.as_deref(), t.turn.ms, t.answer.as_ref()),
        (Some("Is the boathouse clear?"), 0, None)
    );
    assert!(all.values().filter(|t| t.cut).count() == 1 && all[after.as_str()].on);
    let of = all[came.as_str()].since_ms.unwrap();
    let asked = &all[tests.as_str()].turn;
    assert!(
        of >= asked.at_ms - asked.ms && of <= asked.at_ms,
        "the call was made in the first talk"
    );
    assert_eq!(
        (all[after.as_str()].since_ms, all[sky.as_str()].more),
        (None, Some(1))
    );
    let t = all[gone.as_str()];
    assert_eq!(
        (t.said.as_deref(), t.who.as_deref()),
        (Some("erased"), Some("You"))
    );
    assert!(
        t.from.unwrap() < t.turn.position,
        "its talk opens where it was said"
    );
}

/// A talk from before the stretch whose first turn a restart cut off is there from its beginning.
#[test]
fn a_talk_from_before_that_was_cut_is_read_from_its_first_word() {
    let mut r = Rig::new();
    let dm = r.open(Conversation, "operator", "How is it going?", None);
    let (how, by) = (Opener::Message, By::Him("discord"));
    let (ask, reply) = ("Draw the tide table.", "…");
    let cut = r.said(
        &dm,
        DM,
        25 * 60,
        &Said {
            how,
            by,
            ask,
            reply,
        },
    );
    let on = r.said(&dm, DM, 23 * 60, &WENT_ON);
    let day = r.log(r.now - DAY);
    let all = by_turn(&day);
    assert_eq!((all.len(), all[on.as_str()].on), (2, true));
    let t = all[cut.as_str()];
    assert_eq!((t.cut, t.said.as_deref()), (true, Some(ask)));
}

/// The world of `tests_spend_part`: each of its turns is a turn here, or is in exactly one boat.
#[test]
fn every_hard_case_of_the_parts_is_on_the_page_once() {
    let (r, by) = world();
    let day = r.log(0);
    let held: usize = day.boats.iter().map(|b| b.turns.len()).sum();
    assert_eq!((by_turn(&day).len() + held) as u64, r.n);
    let old = day.turns.iter().filter(|t| t.key == "work:self-before");
    assert_eq!(old.count(), 2, "the loop that is gone is no boat");
    let names: Vec<_> = day
        .boats
        .iter()
        .map(|b| (b.name.as_str(), b.turns.len()))
        .collect();
    assert_eq!(
        (
            names.iter().filter(|n| **n == ("Weekly review", 1)).count(),
            names.len()
        ),
        (2, 3),
        "the routine's run, and its own turn: {names:?}"
    );
    assert_eq!(
        day.boats
            .iter()
            .find(|b| b.session_id == by["task"].session_id)
            .unwrap()
            .turns
            .len(),
        3
    );
}

/// He files a talk while a job of it still runs, and asks something else, which he files elsewhere. The job's result comes: what
/// Theseus says to it stands in the first talk, here as on the page, and so does its cost; and what goes on from that too.
#[test]
fn a_late_result_is_paid_by_the_talk_it_answers() {
    let mut r = Rig::new();
    let dm = r.open(
        theseus_protocol::SessionKind::Conversation,
        "operator",
        "DM",
        None,
    );
    let project = |r: &Rig, title: &str| {
        let p = theseus_protocol::projects::ProjectCreateParams {
            title: title.into(),
            objective: Some("the goal".into()),
            review: Some("none".into()),
            ..Default::default()
        };
        r.core.project_create(&p, "the CLI").unwrap().project.id
    };
    let (harbour, quay) = (project(&r, "Harbour"), project(&r, "Quay"));
    // A turn's start, as it stands before the turn's end.
    let begins = |r: &Rig, ago: u64| {
        let turn = format!("trn_{}", r.n + 1);
        let at = r.now - (ago + 1) * MIN;
        let sid = Some(dm.session_id.as_str());
        r.row(at, "turn.started", sid, Some(&turn), json!({}));
    };
    let file = |r: &Rig, e: &Execution, turn: &str, to: &str| {
        let p = theseus_protocol::projects::ProjectAttachParams {
            session: e.session_id.clone(),
            turns: vec![turn.into()],
            project: Some(to.into()),
            was: Some("none".into()),
            ..Default::default()
        };
        r.core.project_attach(&p, "the CLI")
    };
    begins(&r, 60);
    let first = r.him(&dm, DM, "discord", 60, "Measure the whole harbour.");
    begins(&r, 50);
    let second = r.him(&dm, DM, "discord", 50, "And the quay?");
    file(&r, &dm, &first, &harbour).unwrap();
    file(&r, &dm, &second, &quay).unwrap();
    begins(&r, 40);
    r.late(&dm, 60);
    let came = r.said(&dm, DM, 40, &WENT_ON);
    begins(&r, 35);
    let on = r.said(&dm, DM, 35, &WENT_ON);
    begins(&r, 30);
    let other = r.him(&dm, DM, "discord", 30, "Thank you.");

    let of = |p: &str| {
        let p = LogReadParams {
            project: Some(p.into()),
            ..Default::default()
        };
        ids_of(&r.core.log_read(&p).unwrap())
    };
    assert_eq!(of(&harbour), HashSet::from([first, came.clone(), on]));
    assert_eq!(of(&quay), HashSet::from([second]));
    assert!(r.core.beside.said_of(&other).is_none(), "a talk of its own");
    let said = r.core.beside.said_of(&came).unwrap();
    assert_eq!(said.micros, 500_000, "with what it cost");
    // A start reads the same out of the rows.
    let again = crate::beside::Beside::default();
    while again.read_on(&r.core).unwrap() == Some(false) {}
    assert_eq!(again.said_of(&came).unwrap().project, Some(harbour.clone()));

    // A task's own turns are a task's.
    let task = r.open(
        theseus_protocol::SessionKind::Task,
        "operator",
        "Chart it",
        None,
    );
    let turn = r.him(&task, DM, "discord", 20, "Go on.");
    let no = file(&r, &task, &turn, &harbour).unwrap_err();
    assert!(no.message.contains("task's own work"), "{no:?}");
}

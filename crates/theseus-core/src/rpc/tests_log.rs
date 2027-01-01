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
use crate::node::Node;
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
        frame.push(exchange_record(&ex).unwrap());
        frame.extend(touch(Root::Place(place), &turn, sid, start));
        // A wake's line is written in the turn it opens.
        if let Some(n) = asked.as_ref().filter(|_| spoke.is_none()) {
            frame.push(n.record().unwrap());
        }
        self.core.store.append(&frame).unwrap();
        if s.reply == "…" {
            self.row(start, "turn.started", Some(sid), Some(&turn), json!({}));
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

    fn log(&self, since: u64, until: Option<u64>) -> LogResult {
        let p = LogReadParams {
            since_ms: since,
            until_ms: until,
            after: None,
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

#[test]
fn a_day_has_every_turn_once_with_who_spoke_and_what_came_of_it() {
    let mut r = Rig::new();
    let dm = r.open(Conversation, "operator", "How is it going?", None);
    let web = r.open(Conversation, "operator", "A look at the tides", None);
    let cli = r.open(Conversation, "an-agent", "Check the links", None);
    // A talk that began the day before yesterday's end, and went on into the day.
    let opened = r.him(&dm, DM, "discord", 25 * 60, "Draw the tide table.");
    let on: Vec<String> = [24 * 60 + 30, 23 * 60]
        .map(|ago| r.said(&dm, DM, ago, &WENT_ON))
        .into();
    let asked = r.him(
        &dm,
        DM,
        "discord",
        600,
        "Matt then. jev-test-key-0123456789",
    );
    for ago in [590, 580, 570, 560] {
        r.said(&dm, DM, ago, &WENT_ON);
    }
    let page = r.him(&web, "local:/b", "web", 585, "Which lens was it?");
    let program = Said {
        how: Opener::Message,
        by: By::Program,
        ask: "Check the links on the page.",
        reply: "Two are dead.",
    };
    let program = r.said(&cli, "local:/a", 500, &program);
    let guest = Said {
        how: Opener::Message,
        by: By::Person,
        ask: &"high water? ".repeat(60),
        reply: "At ten past six.",
    };
    let guest = r.said(&dm, DM, 490, &guest);
    let report = Said {
        how: Opener::Report,
        by: By::Nobody,
        ask: "",
        reply: "It reads from two metres.",
    };
    let report = r.said(&dm, DM, 400, &report);
    let wake = Said {
        how: Opener::Wake,
        by: By::Nobody,
        ask: "⏰ wake (set 13:05): is the page still on the wall?",
        reply: "It hangs.",
    };
    let wake = r.said(&dm, DM, 300, &wake);
    // Its tasks: one with a check, one that failed, one that is out for days, one that is none of the day's.
    let tasks = [
        "Chart the harbour",
        "Redraw the plates",
        "Mend the net",
        "Count the gulls",
    ];
    let [chart, plates, net, gulls] = tasks.map(|t| r.open(Task, "operator", t, Some(&dm)));
    let check = r.open(Task, "operator", "Check the chart", Some(&chart));
    for (e, ago) in [(&chart, 450), (&check, 440), (&plates, 430), (&net, 420)] {
        let s = Said {
            reply: "Here is what I found:\n\nResult: both fit.",
            ..WENT_ON
        };
        let turn = r.said(e, "task:1", ago, &s);
        r.left_at(e, &turn);
    }
    r.lasted(&chart, 460, Some((435, ExecState::Complete, "")));
    r.lasted(
        &plates,
        431,
        Some((429, ExecState::Failed, "two drawings have no known size")),
    );
    r.lasted(&net, 9 * 24 * 60, None);
    r.lasted(
        &gulls,
        9 * 24 * 60,
        Some((8 * 24 * 60, ExecState::Complete, "")),
    );
    let now_on = Said {
        how: Opener::Message,
        by: By::Him("web"),
        ask: "And now?",
        reply: "…",
    };
    let runs = r.said(&web, "local:/b", 0, &now_on);
    let going = Execution {
        state: ExecState::Running,
        ..web.clone()
    };
    r.put(&going.id, kinds::EXECUTION, &going);

    let day = r.log(r.now - DAY, None);
    let all = by_turn(&day);
    let held: usize = day.boats.iter().map(|b| b.turns.len()).sum();
    // The day's own: one from the day before, five in the DM's talk, seven more, and the one that goes on.
    assert_eq!((day.turns.len(), held), (r.n as usize - 4, 4));
    let t = all[asked.as_str()];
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
            session_id: dm.session_id.clone(),
            n: Some(1),
            after: Some(t.from.unwrap() - 1),
            before: Some(t.turn.position),
        });
    let first = first.unwrap().nodes.remove(0);
    assert_eq!(
        first.turn_id.as_deref(),
        Some(asked.as_str()),
        "it opens at its first word"
    );
    assert_eq!(all[page.as_str()].key, "place:web");
    assert_eq!(all[program.as_str()].who.as_deref(), Some("claude"));
    let g = all[guest.as_str()];
    assert_eq!(
        (g.who.as_deref(), g.said.as_ref().unwrap().len()),
        (Some("ben"), 240)
    );
    let woke = |id: &str| (all[id].woke.as_deref(), all[id].said.as_deref());
    assert_eq!(woke(&report), (Some("A report came back"), None));
    assert_eq!(
        woke(&wake),
        (Some("A reminder"), Some("is the page still on the wall?"))
    );
    assert!(all[runs.as_str()].runs && all[runs.as_str()].answer.is_none());
    // The talk that goes on from before is there from its beginning; and the next read begins where this one ends.
    assert!(!all[opened.as_str()].on && on.iter().all(|t| all[t.as_str()].on));
    assert_eq!(day.older_ms, Some(r.now - (24 * 60 + 30) * MIN));
    let before = r.log(0, day.older_ms);
    let ids = |l: &LogResult| {
        l.turns
            .iter()
            .map(|t| t.turn.turn_id.clone())
            .collect::<HashSet<_>>()
    };
    assert_eq!(ids(&before), HashSet::from([opened, on[0].clone()]));
    assert_eq!(before.older_ms, None);

    let boat = |name: &str| day.boats.iter().find(|b| b.name == name);
    let c = boat("Chart the harbour").unwrap();
    assert_eq!(
        (c.turns.len(), c.state, c.line.as_deref()),
        (2, FleetState::Reported, Some("Both fit."))
    );
    assert_eq!(
        (c.end_ms, c.usd),
        (Some(r.now - 435 * MIN), 1.0),
        "its check's dollars are its own"
    );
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

    // What is new alone: the one turn since, and the one that goes on.
    let later = r.him(&dm, DM, "discord", 0, "One more.");
    let p = LogReadParams {
        since_ms: r.now - DAY,
        until_ms: None,
        after: Some(day.last),
    };
    let new = r.core.log_read(&p).unwrap();
    assert_eq!(ids(&new), HashSet::from([later, runs]));
}

/// The world of `tests_spend_part`: each of its turns is a turn here, or is in exactly one boat.
#[test]
fn every_hard_case_of_the_parts_is_on_the_page_once() {
    let (r, by) = world();
    let day = r.log(0, None);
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

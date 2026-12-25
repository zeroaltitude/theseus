//! The one rule and the acts under it (issue 157), on records alone: an act is done, and he is told of what was not done
//! by his own hand; what came of an act is judged whole; an undo gives back what was changed and nothing else. Through the daemon, by every
//! door, is `tests_plan_doors`.

use super::*;
use crate::store::Store;
use theseus_protocol::plan::PlanAct as A;
use theseus_protocol::tasks::TaskClaim;

const NOW: u64 = 1_790_000_000_000;

struct Rig {
    store: Store,
    _dir: tempfile::TempDir,
    tasks: Vec<TaskRecord>,
    alive: Vec<String>,
    reached: Vec<String>,
    n: std::cell::Cell<u64>,
    /// `[tasks] start = "auto"`.
    auto: std::cell::Cell<bool>,
}

fn his() -> Hand {
    Hand {
        by: "the CLI".into(),
        his: true,
        ..Hand::default()
    }
}

/// Theseus, in the turn `turn`, which his message began.
fn turn(turn: &str) -> Hand {
    Hand {
        by: "Theseus".into(),
        his: false,
        turn: Some(("ses_talk".into(), format!("turn_{turn}"))),
        there: true,
        ..Hand::default()
    }
}

fn theseus() -> Hand {
    turn("1")
}

/// Theseus, with nobody there.
fn alone(t: &str) -> Hand {
    Hand {
        there: false,
        ..turn(t)
    }
}

fn undo(id: Option<String>) -> A {
    A::Undo {
        id: id.expect("an undo"),
    }
}

fn to(v: &[&str], to: &str) -> A {
    A::Move {
        ids: ids(v),
        to: match to {
            "inbox" => to.into(),
            t => format!("tsk_{t}"),
        },
    }
}

fn task(id: &str, parent: Option<&str>) -> TaskRecord {
    TaskRecord {
        id: format!("tsk_{id}"),
        version: 1,
        title: id.to_string(),
        objective: id.to_string(),
        state: TaskState::Accepted,
        parent: parent.map(|p| match p {
            "inbox" => INBOX.to_string(),
            p => format!("tsk_{p}"),
        }),
        owner: "agent".into(),
        ..Default::default()
    }
}

fn kind(mut t: TaskRecord, k: TaskKind) -> TaskRecord {
    t.kind = k;
    t
}

fn ids(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| format!("tsk_{s}")).collect()
}

fn drop(v: &[&str]) -> A {
    A::Drop {
        ids: ids(v),
        with_parts: false,
    }
}

fn done(v: &[&str]) -> A {
    A::Done {
        ids: ids(v),
        note: None,
    }
}

fn add(to: &str, title: &str) -> A {
    A::Add {
        to: to.into(),
        title: title.into(),
        objective: None,
        acceptance: vec![],
        due: None,
        milestone: false,
        waits_for: vec![],
        owner: None,
        budget_usd: None,
        more: MorePatch::default(),
    }
}

fn close(open: Option<OpenGoes>, seen: Option<String>) -> A {
    A::Close {
        id: "tsk_harbour".into(),
        how: ProjectEnd::Done,
        open,
        reason: None,
        seen,
    }
}

fn retitle(id: &str, title: &str) -> A {
    A::Edit {
        id: format!("tsk_{id}"),
        patch: PlanPatch {
            title: Some(title.into()),
            ..Default::default()
        },
    }
}

/// A harbour project: a milestone with a task that has a part, a loose task of a conversation's own, one in the Inbox, and
/// a run under the chart with a step of its own.
fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let mut run = task("run", Some("chart"));
    run.session = Some("ses_run".into());
    run.state = TaskState::InProgress;
    let mut loose = task("loose", None);
    loose.origin.session = "ses_talk".into();
    loose.origin.by_model = true;
    let mut step = task("step", Some("run"));
    step.origin.session = "ses_run".into();
    step.origin.by_model = true;
    Rig {
        store: Store::open(&dir.path().join("store")).unwrap(),
        _dir: dir,
        tasks: vec![
            kind(task("harbour", None), TaskKind::Project),
            kind(task("spring", Some("harbour")), TaskKind::Milestone),
            task("chart", Some("spring")),
            task("depths", Some("chart")),
            task("paint", Some("harbour")),
            task("rope", Some("inbox")),
            loose,
            run,
            step,
        ],
        alive: vec![],
        reached: vec![],
        n: std::cell::Cell::new(0),
        auto: std::cell::Cell::new(false),
    }
}

impl Rig {
    fn try_(&self, act: A, hand: &Hand) -> Result<Written, No> {
        self.asked(act, hand, &Asked::default())
    }

    fn asked(&self, act: A, hand: &Hand, asked: &Asked) -> Result<Written, No> {
        self.n.set(self.n.get() + 1);
        let when = |s: &str| match s {
            "fri" => Ok(NOW + 5),
            other => Err(format!("`{other}` is no date")),
        };
        let alive = |e: &str| self.alive.iter().any(|a| a == e);
        let w = World {
            store: &self.store,
            now_ms: NOW + self.n.get(),
            when: &when,
            alive: &alive,
            // `w9000` comes then.
            pending: &|w| Some((NOW + w.strip_prefix('w')?.parse::<u64>().ok()?, false)),
            // How a task stands is `tests_drive`'s to try, on a whole daemon.
            stage: &|_, _, _| None,
            budget_micros: 5_000_000,
            look_micros: 500_000,
            taker: &|n| {
                Ok(theseus_protocol::plan_more::Given {
                    to: "ses_paint".into(),
                    name: n.into(),
                    ..Default::default()
                })
            },
            auto: self.auto.get(),
            max_milestones: 3,
            reached: &|p| self.reached.iter().any(|r| r == p),
            apart: Some("tsk_self".into()),
            key: format!("act_{:04}", self.n.get()),
            origin: TaskOrigin {
                session: "ses_home".into(),
                by_model: !hand.his,
                ..Default::default()
            },
        };
        write(&w, self.tasks.clone(), &[act], hand, asked)
    }

    /// The act, written: the records and what is beside them as they are after it.
    fn act(&mut self, act: A, hand: &Hand) -> Written {
        let out = self.try_(act, hand).unwrap_or_else(|e| panic!("{e:?}"));
        for (_, t, _) in &out.changed {
            match self.tasks.iter_mut().find(|x| x.id == t.id) {
                Some(x) => *x = t.clone(),
                None => self.tasks.push(t.clone()),
            }
        }
        let mut metas = out.metas.clone();
        metas.extend(out.changes.clone().map(|c| changes_record(c, 0).unwrap()));
        if !metas.is_empty() {
            self.store.append(&metas).unwrap();
        }
        out
    }

    fn no(&self, act: A, hand: &Hand) -> String {
        self.try_(act, hand)
            .expect_err("it should be refused")
            .words()
            .to_string()
    }

    fn get(&self, id: &str) -> &TaskRecord {
        by_id(&self.tasks, &format!("tsk_{id}")).unwrap()
    }

    /// What he has still to be told.
    fn news(&self) -> Vec<String> {
        let all = changes(&self.store, &|p| self.reached.iter().any(|r| r == p)).unwrap();
        all.iter()
            .filter(|c| c.news())
            .map(PlanChange::said)
            .collect()
    }

    fn state(&self, id: &str) -> TaskState {
        self.get(id).state
    }
}

/// What is planned: by its way up, never by who wrote it.
#[test]
fn what_is_planned_is_told_by_where_it_hangs() {
    let r = rig();
    for (id, yes) in [
        ("harbour", true),
        ("spring", true),
        ("chart", true),
        ("depths", true),
        ("rope", true),
        ("loose", false),
        ("run", false),
        ("step", false),
    ] {
        assert_eq!(planned(&r.tasks, r.get(id)), yes, "{id}");
    }
    let open = super::super::planned::unplanned(r.tasks.clone());
    let left: Vec<&str> = open.iter().map(|t| t.title.as_str()).collect();
    // A run under a plan is told his words, and is named where others read no more than they are.
    assert_eq!(left, ["loose"]);
    assert!(super::super::planned::under_a_plan(&r.tasks, r.get("run")));
    assert!(!super::super::planned::under_a_plan(
        &r.tasks,
        r.get("loose")
    ));
}

/// THE RULE. The same act is done by either hand; of what was not done by his own there is a line for him, in the same
/// frame, until the message that says it is with him, or he has seen it.
#[test]
fn an_act_is_done_and_he_is_told_of_what_was_not_his_own() {
    let acts = [
        (done(&["depths"]), "“depths” is done."),
        (drop(&["paint"]), "“paint” won't be done."),
        (
            retitle("chart", "Chart them all"),
            "“chart” is called “Chart them all” now.",
        ),
        (to(&["paint"], "inbox"), "“paint” is in the Inbox now."),
        (
            add("harbour", "Order rope"),
            "“Order rope” is added to “harbour”.",
        ),
    ];
    for (act, said) in acts {
        let mut r = rig();
        let mine = r.act(act.clone(), &his());
        assert_eq!(mine.said, said);
        assert!(mine.undo.is_some() && mine.told().is_none());
        assert!(r.news().is_empty(), "his own act is no news to him");
        for hand in [theseus(), alone("1")] {
            let mut r = rig();
            let out = r.act(act.clone(), &hand);
            assert_eq!(out.said, said, "done, whoever asked");
            assert_eq!(out.undo, out.told().map(|c| c.id.clone()));
            assert_eq!(r.news(), [said]);
        }
    }
}

/// A line leaves the list when its message is with him, and when he has seen it: as it was then. A turn that goes on is
/// news again.
#[test]
fn he_is_told_until_it_has_reached_him() {
    let mut r = rig();
    let hand = theseus();
    let send = |r: &mut Rig, act: A, post: &str| {
        let mut out = r.try_(act, &hand).unwrap();
        out.told_by(post);
        let (records, _) = (out.changes.clone().unwrap(), ());
        r.store
            .append(&[changes_record(records, 0).unwrap()])
            .unwrap();
        r.store.append(&out.metas).unwrap();
        for (_, t, _) in &out.changed {
            let at = r.tasks.iter().position(|x| x.id == t.id).unwrap();
            r.tasks[at] = t.clone();
        }
    };
    send(&mut r, done(&["depths"]), "p1");
    assert_eq!(r.news().len(), 1, "a post that waits has told him nothing");
    r.reached = vec!["p1".into()];
    assert!(r.news().is_empty());
    send(&mut r, done(&["paint"]), "p2");
    assert_eq!(
        r.news(),
        ["2 tasks are done: “depths”, “paint”."],
        "one line for the turn, and the first message does not say it"
    );
    let seen = |acts: u32| A::Seen {
        changes: [("und_1".to_string(), acts)].into(),
    };
    r.act(seen(1), &his());
    assert_eq!(r.news().len(), 1, "he saw it before the second");
    r.act(seen(2), &his());
    assert!(r.news().is_empty());
}

/// What it made and finished in one turn is there, and is told; what it made and dropped is nobody's news. A task of its
/// making that he has touched since is his: dropping it counts.
#[test]
fn what_a_turn_makes_and_ends_is_told_as_it_is() {
    let mut r = rig();
    let made = r.act(add("harbour", "Order rope"), &alone("1"));
    let id = made.changed[0].1.id.clone();
    let end = |id: &str, ended: bool| match ended {
        true => A::Done {
            ids: vec![id.into()],
            note: None,
        },
        false => A::Drop {
            ids: vec![id.into()],
            with_parts: false,
        },
    };
    r.act(end(&id, true), &alone("1"));
    assert_eq!(
        r.news(),
        ["“Order rope” is added to “harbour”, and done already."]
    );
    let mut r = rig();
    let mine = r.act(add("harbour", "Order rope"), &alone("1"));
    r.act(end(&mine.changed[0].1.id, false), &alone("1"));
    assert!(r.news().is_empty());
    let his_now = r.act(add("harbour", "Order tar"), &alone("1"));
    let id = his_now.changed[0].1.id.clone();
    let words = A::Edit {
        id: id.clone(),
        patch: PlanPatch {
            title: Some("Order pine tar".into()),
            ..Default::default()
        },
    };
    r.act(words, &his());
    r.act(done(&["depths"]), &his());
    r.act(drop(&["paint", "rope", "chart"]), &alone("1"));
    assert!(r.no(end(&id, false), &alone("1")).contains("asked first"));
}

/// KEY: written down and given away in one turn, it is said to be with whom it was given to, and not his to do.
#[test]
fn what_is_added_and_given_in_one_turn_says_who_has_it() {
    let mut r = rig();
    let id = r.act(add("inbox", "Order tar"), &theseus()).changed[0]
        .1
        .id
        .clone();
    let give = A::Give {
        ids: vec![id],
        to: "Paint the buoys".into(),
    };
    r.act(give, &theseus());
    assert_eq!(
        r.news(),
        ["\u{201c}Order tar\u{201d} is added to the Inbox, and with \u{201c}Paint the buoys\u{201d}."]
    );
}

/// Nobody's hold outlives what ended it: taken back into its end, or taken up from the list it was held in.
#[test]
fn an_old_hold_does_not_come_back() {
    let hold = |r: &mut Rig, id: &str| {
        let at = r.tasks.iter().position(|t| t.id == format!("tsk_{id}"));
        r.tasks[at.unwrap()].claim = Some(TaskClaim {
            by: "exe_x".into(),
            session: "ses_talk".into(),
            until_ms: NOW + 9_000,
        });
    };
    let mut r = rig();
    r.act(done(&["paint"]), &his());
    let back = r.act(
        A::Reopen {
            ids: ids(&["paint"]),
        },
        &his(),
    );
    hold(&mut r, "paint");
    r.act(undo(back.undo), &his());
    assert!(r.get("paint").state.is_closed() && r.get("paint").claim.is_none());
    let mut r = rig();
    r.tasks.push(task("part", Some("loose")));
    hold(&mut r, "part");
    r.act(to(&["loose"], "harbour"), &his());
    // Whoever holds a part of it is at work on that: he alone takes it from them.
    assert!(r.get("part").claim.is_some());
    r.act(
        A::Mine {
            ids: ids(&["loose"]),
        },
        &his(),
    );
    assert!(r.get("part").claim.is_some());
    r.act(
        A::Mine {
            ids: ids(&["part"]),
        },
        &his(),
    );
    assert!(r.get("part").claim.is_none());
}

/// All that a turn did is one line and one undo; what it did and took back itself is neither.
#[test]
fn a_turn_is_taken_back_in_one_press() {
    let mut r = rig();
    let before = r.tasks.clone();
    r.act(done(&["depths"]), &theseus());
    r.act(done(&["chart"]), &theseus());
    r.act(retitle("paint", "Paint it blue"), &theseus());
    r.act(retitle("paint", "Paint it red"), &theseus());
    r.act(to(&["rope"], "harbour"), &theseus());
    let out = r.act(add("harbour", "Order rope"), &theseus());
    assert_eq!(
        r.news(),
        ["2 tasks are done: “depths”, “chart”. “paint” is called “Paint it red” now. “rope” is in “harbour” now. \
          “Order rope” is added to “harbour”."]
    );
    // Another turn has its own.
    r.act(retitle("spring", "By May"), &turn("2"));
    assert_eq!(r.news().len(), 2);
    let made = out.changed[0].1.id.clone();
    let back = r.act(undo(out.undo.clone()), &his());
    assert!(
        back.said.starts_with("Undone. As before: "),
        "{}",
        back.said
    );
    for t in &before {
        let now = by_id(&r.tasks, &t.id).unwrap();
        if t.title == "spring" {
            assert_eq!(now.title, "By May");
            continue;
        }
        assert_eq!(
            (&t.title, t.state, &t.parent),
            (&now.title, now.state, &now.parent)
        );
    }
    assert_eq!(by_id(&r.tasks, &made).unwrap().state, TaskState::Abandoned);
    assert_eq!(r.news().len(), 1, "what is undone is told no more");
    assert!(r.no(undo(out.undo), &his()).contains("undone already"));
    // The turn goes on after his press: a line of its own.
    let out = r.act(done(&["paint"]), &theseus());
    assert_eq!(out.undo.as_deref(), Some("und_1_2"));
    let mut r = rig();
    r.act(done(&["paint"]), &theseus());
    r.act(
        A::Reopen {
            ids: ids(&["paint"]),
        },
        &theseus(),
    );
    assert!(r.news().is_empty(), "it stands as it did");
    // One that had been begun does not: he is told, and can have it back.
    let mut r = rig();
    let at = r.tasks.iter().position(|t| t.id == "tsk_paint").unwrap();
    r.tasks[at].state = TaskState::InProgress;
    r.act(done(&["paint"]), &theseus());
    let again = A::Reopen {
        ids: ids(&["paint"]),
    };
    let out = r.act(again, &theseus());
    assert_eq!(r.news(), ["“paint” is not begun any more."]);
    r.act(undo(out.undo), &his());
    assert_eq!(r.state("paint"), TaskState::InProgress);
    // Nor does one that ended the other way: he says that it was not done after all.
    let mut r = rig();
    r.act(done(&["paint"]), &his());
    let again = A::Reopen {
        ids: ids(&["paint"]),
    };
    r.act(again, &theseus());
    let out = r.act(drop(&["paint"]), &theseus());
    assert_eq!(r.news(), ["“paint” won't be done."]);
    r.act(undo(out.undo), &his());
    assert_eq!(r.state("paint"), TaskState::Done);
}

/// What was put inside a task since its move is not taken back into: the move stays, and nothing falls out of the project.
#[test]
fn an_undo_makes_no_circle() {
    let mut r = rig();
    let u = r.act(to(&["depths"], "harbour"), &his()).undo;
    r.act(to(&["chart"], "depths"), &his());
    let why = r.no(undo(u), &his());
    assert!(why.contains("left as it is: “depths”"), "{why}");
    // Both by one turn are both given back.
    let mut r = rig();
    r.act(to(&["depths"], "harbour"), &theseus());
    let u = r.act(to(&["chart"], "depths"), &theseus()).undo;
    r.act(undo(u), &his());
    let up = |id: &str| r.get(id).parent.clone().unwrap();
    assert_eq!(
        (up("depths"), up("chart")),
        ("tsk_chart".into(), "tsk_spring".into())
    );
}

/// A project of its making that he has put to use stays, with what is open in it; what else the turn did is given back.
#[test]
fn an_undo_leaves_what_still_holds_something() {
    let mut r = rig();
    let new: A = serde_json::from_value(serde_json::json!({"do": "new", "title": "Lamp"})).unwrap();
    let lamp = r.act(new, &theseus()).changed[0].1.id.clone();
    let add = |title: &str| A::Add {
        to: lamp.clone(),
        title: title.into(),
        objective: None,
        acceptance: vec![],
        due: None,
        milestone: false,
        waits_for: vec![],
        owner: None,
        budget_usd: None,
        more: MorePatch::default(),
    };
    let mine = r.act(add("Lit"), &theseus()).changed[0].1.id.clone();
    let other = r.act(add("Oil"), &theseus()).changed[0].1.id.clone();
    let u = r.act(done(&["paint"]), &theseus()).undo;
    let named = mine.strip_prefix("tsk_").unwrap();
    r.act(retitle(named, "Lit at dusk"), &his());
    let out = r.act(undo(u), &his());
    let open = |r: &Rig, id: &str| !by_id(&r.tasks, id).unwrap().state.is_closed();
    assert!(open(&r, &lamp) && open(&r, &mine) && open(&r, "tsk_paint"));
    assert!(!open(&r, &other));
    let kept = "Kept, since something in it is still open: “Lamp”.";
    assert!(out.said.contains(kept), "{}", out.said);
}

/// What he closed since stays closed: a branch falls into the Inbox whole, and a milestone, which has no other place, stays
/// as it is and holds up nothing.
#[test]
fn an_undo_under_a_project_that_ended_keeps_a_branch_together() {
    let mut r = rig();
    let run = r.tasks.iter().position(|t| t.id == "tsk_run").unwrap();
    r.tasks.truncate(run);
    for id in ["depths", "chart", "spring"] {
        r.act(done(&[id]), &theseus());
    }
    r.act(done(&["paint"]), &his());
    r.act(close(None, None), &his());
    let out = r.act(undo(Some("und_1".into())), &his());
    assert!(r.state("spring").is_closed() && r.state("harbour").is_closed());
    assert!(!r.state("chart").is_closed() && !r.state("depths").is_closed());
    assert_eq!(r.get("chart").parent.as_deref(), Some(INBOX));
    assert_eq!(r.get("depths").parent.as_deref(), Some("tsk_chart"));
    for said in [
        "what it was in has ended: “chart”.",
        "its project has ended: “spring”.",
    ] {
        assert!(out.said.contains(said), "{}", out.said);
    }
}

/// What a record's row says of its act: how many a split made and which, and what it added to the history, not all of it.
#[test]
fn a_row_says_what_its_act_did() {
    let mut r = rig();
    let of = Asked {
        touches: Some("tsk_chart".into()),
        ..Default::default()
    };
    let out = r.asked(add("chart", "North"), &theseus(), &of).unwrap();
    let kid = &out.changed[0].1.id;
    let split = &out.more["tsk_chart"];
    assert_eq!(split["children"], 1);
    assert_eq!(split["ids"][0], kid.as_str());
    r.act(done(&["paint"]), &his());
    let again = A::Reopen {
        ids: ids(&["paint"]),
    };
    r.act(again, &his());
    let out = r.act(done(&["paint"]), &his());
    assert!(out.changed[0].1.evidence.len() > 1);
    assert_eq!(out.more["tsk_paint"]["added"], 1);
}

/// What he changed since stays his, by task: an undo goes round it, says so, and never behind it.
#[test]
fn an_undo_goes_round_what_he_changed_since() {
    let mut r = rig();
    r.act(retitle("paint", "Paint it blue"), &theseus());
    let u = r.act(done(&["rope"]), &theseus()).undo;
    r.act(retitle("paint", "Paint it green"), &his());
    let out = r.act(undo(u), &his());
    assert_eq!(
        out.said,
        "Undone. As before: “rope”. Changed since, and left as it is: “Paint it green”."
    );
    assert_eq!(r.get("paint").title, "Paint it green");
    // In between: the turn comes back to it, and the undo gives back his.
    let mut r = rig();
    r.act(retitle("paint", "Paint it blue"), &theseus());
    r.act(retitle("paint", "Paint it green"), &his());
    let u = r.act(retitle("paint", "Paint it red"), &theseus()).undo;
    r.act(undo(u), &his());
    assert_eq!(r.get("paint").title, "Paint it green");
    let mark: Option<String> = r.store.get_meta(&graph::title_by_key("tsk_paint")).unwrap();
    assert_eq!(mark.as_deref(), Some(HIS), "and his words are his");
    // The same letters, by his own hand, are his words now.
    let mut r = rig();
    let u = r.act(retitle("paint", "Paint it blue"), &theseus()).undo;
    r.act(retitle("paint", "Paint it green"), &his());
    r.act(retitle("paint", "Paint it blue"), &his());
    assert!(matches!(r.try_(undo(u), &his()), Err(No::Stale(_))));
    // Moved on and moved back by him is his decision, though it looks as the turn left it.
    let mut r = rig();
    let u = r.act(to(&["rope"], "harbour"), &theseus()).undo;
    r.act(to(&["rope"], "inbox"), &his());
    r.act(to(&["rope"], "harbour"), &his());
    assert!(matches!(r.try_(undo(u), &his()), Err(No::Stale(_))));
    // More was done in the turn than his page showed.
    let mut r = rig();
    let u = r.act(done(&["paint"]), &theseus()).undo;
    r.act(done(&["rope"]), &theseus());
    let old = undo(u.map(|u| format!("{u}:1")));
    assert!(matches!(r.try_(old, &his()), Err(No::Stale(_))));
}

/// Words said again as they were stay whose they are, and are no change.
#[test]
fn an_edit_that_changes_nothing_changes_no_mark() {
    let mut r = rig();
    r.act(retitle("paint", "Paint it blue"), &his());
    let out = r.act(retitle("paint", "Paint it blue"), &theseus());
    assert!(out.changed.is_empty() && out.metas.is_empty() && out.undo.is_none());
    assert_eq!(out.said, "It is so already: nothing changed.");
    assert!(r.news().is_empty());
    // Said otherwise and put back in one turn: his words are his again, and there is nothing to tell.
    r.act(retitle("paint", "Paint it red"), &theseus());
    let mark = |r: &Rig| -> Option<String> {
        r.store.get_meta(&graph::title_by_key("tsk_paint")).unwrap()
    };
    assert_eq!(mark(&r).as_deref(), Some("ses_talk"));
    r.act(retitle("paint", "Paint it blue"), &theseus());
    assert_eq!(mark(&r).as_deref(), Some(HIS));
    assert!(r.news().is_empty());
}

/// A run's own step is the run's: nobody's act on the plan takes it out, ends it, or puts anything under it.
#[test]
fn a_runs_own_step_is_no_ones_plan() {
    let r = rig();
    let acts = [
        to(&["step"], "inbox"),
        done(&["step"]),
        retitle("step", "Another"),
        to(&["rope"], "step"),
        add("tsk_step", "Part"),
    ];
    for act in acts {
        assert!(r.no(act, &his()).contains("run's own step"));
    }
}

/// Only he takes back; and with nobody there to ask, no project is closed and no more than a few tasks are dropped, over
/// the whole turn.
#[test]
fn what_is_asked_first_is_not_done_alone() {
    let mut r = rig();
    assert!(matches!(
        r.try_(undo(Some("und_x".into())), &theseus()),
        Err(No::NotHis(_))
    ));
    let c = close(Some(OpenGoes::Inbox), None);
    assert!(r.no(c.clone(), &alone("1")).contains("asked first"));
    r.tasks.push(task("one", Some("inbox")));
    r.tasks.push(task("two", Some("inbox")));
    r.act(drop(&["paint", "rope"]), &alone("1"));
    r.act(drop(&["one"]), &alone("1"));
    assert!(r.no(drop(&["two"]), &alone("1")).contains("asked first"));
    // Opened again, a drop still counts: what is asked is how much one turn may end.
    r.act(A::Reopen { ids: ids(&["one"]) }, &alone("1"));
    assert!(r.no(drop(&["two"]), &alone("1")).contains("asked first"));
    r.act(drop(&["two"]), &alone("2"));
    // He asked for it: it is done, and can be taken back.
    let out = r.act(c, &theseus());
    assert_eq!(r.state("harbour"), TaskState::Done);
    r.act(undo(out.undo), &his());
    assert_eq!(r.state("harbour"), TaskState::Accepted);
}

/// A project of its making: told whole, and taken back whole, unless he has used it.
#[test]
fn a_project_of_its_making_is_there_and_can_be_taken_back() {
    let new = A::New {
        title: "Lighthouse".into(),
        objective: None,
        acceptance: vec![],
        due: None,
        milestones: vec![theseus_protocol::projects::MilestoneSpec {
            title: "Lit".into(),
            due: Some("fri".into()),
        }],
    };
    let mut r = rig();
    let out = r.act(new.clone(), &alone("1"));
    assert_eq!(
        r.news(),
        ["“Lighthouse” is a project now. “Lit” is added to “Lighthouse”."]
    );
    let id = out.changed[0].1.id.clone();
    assert!(out
        .changed
        .iter()
        .all(|(_, t, _)| t.state == TaskState::Accepted));
    r.act(undo(out.undo), &his());
    assert_eq!(by_id(&r.tasks, &id).unwrap().state, TaskState::Abandoned);
    let mut r = rig();
    let out = r.act(new, &alone("1"));
    r.act(add(&out.changed[0].1.id, "Buy oil"), &his());
    // What he put into it holds it.
    let said = r.act(undo(out.undo), &his()).said;
    assert!(said.contains("still open: “Lighthouse”"), "{said}");
}

/// An open part stops an end, named; told to go with it, or finished first, it does not.
#[test]
fn nothing_ends_over_an_open_part() {
    let mut r = rig();
    let said = r.no(done(&["chart"]), &his());
    assert!(said.contains("“chart” has 1 part open: “depths”"), "{said}");
    assert!(r.no(drop(&["chart"]), &his()).contains("“depths”"));
    let all = A::Drop {
        ids: ids(&["chart"]),
        with_parts: true,
    };
    let out = r.act(all, &his());
    assert_eq!(out.said, "2 tasks won't be done: “chart”, “depths”.");
    assert_eq!(r.state("depths"), TaskState::Abandoned);
    assert_eq!(
        r.state("run"),
        TaskState::InProgress,
        "a run is not ended by it"
    );
    let mut r = rig();
    r.act(done(&["depths"]), &his());
    r.act(done(&["chart"]), &his());
    assert_eq!(r.state("chart"), TaskState::Done);
}

/// A run at work under a task, or one that holds it, stops its end by name; a conversation's hold does not.
#[test]
fn a_run_at_work_stops_the_end_of_its_task() {
    let mut r = rig();
    r.act(done(&["depths"]), &his());
    r.alive = vec!["exe_run".into()];
    let said = r.no(done(&["chart"]), &his());
    assert!(
        said.contains("“run” works on “chart”") && said.contains("theseus cancel"),
        "{said}"
    );
    let claim = |session: &str| {
        Some(TaskClaim {
            by: "exe_x".into(),
            session: session.into(),
            until_ms: NOW + 60_000,
        })
    };
    let at = r.tasks.iter().position(|t| t.title == "paint").unwrap();
    r.tasks[at].claim = claim("ses_run");
    assert!(r.no(drop(&["paint"]), &his()).contains("works on “paint”"));
    r.tasks[at].claim = claim("ses_talk");
    let out = r.act(drop(&["paint"]), &his());
    assert!(out.changed[0].1.claim.is_none());
}

/// A move: whole branches, no circle through parts or through what waits, no deeper than a plan goes, nothing under what
/// ended or a run.
#[test]
fn a_move_leaves_a_plan_that_can_stand() {
    let mut r = rig();
    let out = r.act(to(&["chart"], "inbox"), &his());
    assert_eq!(out.said, "“chart” is in the Inbox now.");
    assert_eq!(
        out.changed.len(),
        1,
        "what hangs under it comes along unchanged"
    );
    assert!(planned(&r.tasks, r.get("depths")));
    r.act(to(&["chart"], "harbour"), &his());
    assert!(r
        .no(to(&["chart"], "depths"), &his())
        .contains("wait for itself"));
    // depths waits for paint; paint cannot go under depths' own whole, nor wait for it.
    let at = r.tasks.iter().position(|t| t.title == "paint").unwrap();
    r.tasks[at].deps = ids(&["chart"]);
    assert!(r
        .no(to(&["paint"], "depths"), &his())
        .contains("wait for itself"));
    r.tasks[at].deps.clear();
    assert!(r.no(to(&["paint"], "run"), &his()).contains("is a run"));
    assert!(r.no(to(&["spring"], "inbox"), &his()).contains("milestone"));
    r.act(done(&["paint"]), &his());
    assert!(r
        .no(to(&["rope"], "paint"), &his())
        .contains("nothing open goes under it"));
    for n in 0..7 {
        let up = if n == 0 {
            "rope".into()
        } else {
            format!("d{}", n - 1)
        };
        r.tasks.push(task(&format!("d{n}"), Some(&up)));
    }
    assert!(r.no(to(&["rope"], "depths"), &his()).contains("deep"));
}

/// A loose task that is touched is planned from then on; one that is only ended is not, until it is opened again. Taken
/// back, it stays in the Inbox: what was put under it since would show in the list of the conversation it came from.
#[test]
fn a_loose_task_becomes_his_when_he_takes_it_up() {
    let mut r = rig();
    r.act(retitle("loose", "Buy a new rope"), &his());
    let t = r.get("loose");
    assert_eq!(t.parent.as_deref(), Some(INBOX));
    assert!(taken_up(t) && planned(&r.tasks, t));
    assert!(t.origin.by_model, "who wrote it down stays said");
    let mut r = rig();
    r.act(done(&["loose"]), &his());
    assert!(!planned(&r.tasks, r.get("loose")));
    r.act(
        A::Reopen {
            ids: ids(&["loose"]),
        },
        &his(),
    );
    assert!(planned(&r.tasks, r.get("loose")));
    let mut r = rig();
    let out = r.act(add("tsk_loose", "Part"), &his());
    assert!(planned(&r.tasks, r.get("loose")));
    assert_eq!(out.changed.len(), 2);
    let mut r = rig();
    let u = r.act(to(&["loose"], "harbour"), &theseus()).undo;
    let back = r.act(undo(u), &his());
    assert!(
        back.said.contains("kept in the Inbox: “loose”"),
        "{}",
        back.said
    );
    assert_eq!(r.get("loose").parent.as_deref(), Some(INBOX));
    assert!(planned(&r.tasks, r.get("loose")));
}

/// A step keeps its number in its conversation's checklist when it is taken up, and one that is only ended keeps its place
/// when that is taken back; a part of a step never had a number, and gets none.
#[test]
fn a_checklists_numbers_do_not_move() {
    let is = |r: &Rig, id: &str| crate::task_graph::plan::is_item(r.get(id));
    let mut r = rig();
    let mut part = task("part", Some("loose"));
    part.origin.session = "ses_talk".into();
    r.tasks.push(part);
    assert_eq!((is(&r, "loose"), is(&r, "part")), (true, false));
    let u = r.act(done(&["part", "loose"]), &his());
    r.act(undo(u.undo), &his());
    assert_eq!(r.get("loose").parent, None, "it was not taken up");
    assert_eq!((is(&r, "loose"), is(&r, "part")), (true, false));
    r.act(retitle("part", "Another part"), &his());
    r.act(retitle("loose", "Another"), &his());
    assert_eq!((is(&r, "loose"), is(&r, "part")), (true, false));
}

/// Reopened together, a part is in its whole again, whichever was named first.
#[test]
fn a_whole_and_its_part_are_reopened_together() {
    let mut r = rig();
    r.act(done(&["depths"]), &his());
    let run = r.tasks.iter().position(|t| t.id == "tsk_run").unwrap();
    r.tasks.truncate(run);
    r.act(done(&["chart"]), &his());
    let again = A::Reopen {
        ids: ids(&["depths", "chart"]),
    };
    r.act(again, &his());
    assert_eq!(r.get("depths").parent.as_deref(), Some("tsk_chart"));
}

/// Reopened where what it was in has ended, a task is in the Inbox, and it is said.
#[test]
fn reopened_under_what_ended_it_goes_to_the_inbox() {
    let mut r = rig();
    r.act(done(&["paint"]), &his());
    let c = close(Some(OpenGoes::Drop), None);
    r.act(c, &his());
    let out = r.act(
        A::Reopen {
            ids: ids(&["paint"]),
        },
        &his(),
    );
    assert!(out.said.contains("in the Inbox now"), "{}", out.said);
    assert_eq!(r.get("paint").parent.as_deref(), Some(INBOX));
    assert!(r
        .no(
            A::Reopen {
                ids: ids(&["spring"])
            },
            &his()
        )
        .contains("closed"));
    assert!(r
        .no(
            A::Reopen {
                ids: ids(&["harbour"])
            },
            &his()
        )
        .contains("stays closed"));
}

/// A close: "done" waits until he says where the open tasks go; they go whole, and are never done because the project is;
/// milestones not reached end as dropped; runs are left; the list he saw is the list that ends.
#[test]
fn a_close_says_where_open_tasks_go() {
    let mut r = rig();
    let said = r.no(close(None, None), &his());
    assert!(
        said.contains("3 tasks are open") && said.contains("not done because"),
        "{said}"
    );
    let seen = ends(&r.tasks, r.get("harbour"));
    assert_eq!((seen.tasks.len(), seen.milestones.len()), (3, 1));
    let mut r2 = rig();
    r2.act(add("harbour", "One more"), &his());
    let stale = r2.try_(
        close(Some(OpenGoes::Inbox), Some(seen.seen.clone())),
        &his(),
    );
    assert!(matches!(stale, Err(No::Stale(_))));
    assert_eq!(r2.state("harbour"), TaskState::Accepted);
    let out = r.act(close(Some(OpenGoes::Inbox), Some(seen.seen)), &his());
    assert_eq!(out.closed.as_ref().unwrap().id, "tsk_harbour");
    assert_eq!(
        out.said,
        "“harbour” is closed as done. “spring” won't be done. 2 tasks are in the Inbox now: “chart”, “paint”."
    );
    assert_eq!(r.state("harbour"), TaskState::Done);
    assert_eq!(r.state("spring"), TaskState::Abandoned);
    for id in ["chart", "depths", "paint"] {
        assert_eq!(r.state(id), TaskState::Accepted, "{id}");
        assert!(planned(&r.tasks, r.get(id)));
    }
    assert_eq!(r.get("chart").parent.as_deref(), Some(INBOX));
    assert_eq!(
        r.get("depths").parent.as_deref(),
        Some("tsk_chart"),
        "a branch goes whole"
    );
    assert_eq!(r.state("run"), TaskState::InProgress);
    // Taken back: the project, its milestone, and its tasks in it again.
    r.act(undo(out.undo), &his());
    assert_eq!(r.state("harbour"), TaskState::Accepted);
    assert_eq!(r.state("spring"), TaskState::Accepted);
    assert_eq!(r.get("chart").parent.as_deref(), Some("tsk_spring"));
}

/// An undo gives back what the act changed and nothing since: a claim taken meanwhile stays; one whose place
/// has ended goes to the Inbox.
#[test]
fn an_undo_gives_back_only_what_was_changed() {
    let mut r = rig();
    let u = r.act(drop(&["paint", "rope"]), &his()).undo.unwrap();
    let out = r.act(undo(Some(u.clone())), &his());
    assert_eq!(
        (r.state("paint"), r.state("rope")),
        (TaskState::Accepted, TaskState::Accepted)
    );
    assert_eq!(r.get("paint").version, 3, "a new version, not the old one");
    assert!(out.undo.is_none());
    assert!(r.no(undo(Some(u)), &his()).contains("already"));
    let u = r
        .act(retitle("paint", "Paint it blue"), &his())
        .undo
        .unwrap();
    let at = r.tasks.iter().position(|t| t.id == "tsk_paint").unwrap();
    r.tasks[at].claim = Some(TaskClaim {
        by: "exe_x".into(),
        session: "ses_talk".into(),
        until_ms: NOW + 9_000,
    });
    r.act(undo(Some(u)), &his());
    assert_eq!(r.get("paint").title, "paint");
    assert!(r.get("paint").claim.is_some());
    let u = r
        .act(retitle("paint", "Paint it red"), &his())
        .undo
        .unwrap();
    r.act(retitle("paint", "Paint it green"), &his());
    assert!(matches!(r.try_(undo(Some(u)), &his()), Err(No::Stale(_))));
    // Its old project ended since: it cannot go back there.
    let u = r.act(to(&["paint"], "inbox"), &his()).undo;
    r.act(close(Some(OpenGoes::Drop), None), &his());
    let said = r.act(undo(u), &his()).said;
    assert!(
        said.contains("since what it was in has ended: “Paint it green”"),
        "{said}"
    );
    assert_eq!(r.get("paint").parent.as_deref(), Some(INBOX));
    // A task that was added is dropped, not unmade.
    let out = r.act(add("inbox", "Buy salt"), &his());
    let id = out.changed[0].1.id.clone();
    r.act(undo(out.undo), &his());
    assert_eq!(by_id(&r.tasks, &id).unwrap().state, TaskState::Abandoned);
}

/// The self loop's own list, a run, and a version he has not seen.
#[test]
fn what_no_act_is_about_is_refused() {
    let mut r = rig();
    r.tasks.push(task("self", None));
    r.tasks.push(task("selfitem", Some("self")));
    assert!(r
        .no(drop(&["selfitem"]), &his())
        .contains("improving itself"));
    assert!(r.no(drop(&["run"]), &his()).contains("is a run"));
    assert!(r
        .no(drop(&["nothing"]), &his())
        .contains("no task is named"));
    let seen = Asked {
        versions: [("tsk_paint".to_string(), 7)].into(),
        ..Asked::default()
    };
    assert!(matches!(
        r.asked(drop(&["paint"]), &his(), &seen),
        Err(No::Stale(_))
    ));
}

/// Whose the goal is, field by field: his edit of one does not make a model's other line his.
#[test]
fn a_goal_and_what_done_means_each_have_their_own_author() {
    use crate::content::Hand as Words;
    let mut r = rig();
    let at = r.tasks.iter().position(|t| t.id == "tsk_paint").unwrap();
    r.tasks[at].origin.by_model = true;
    r.tasks[at].origin.session = "ses_talk".into();
    let edit = |objective: Option<&str>, acceptance: Option<&str>| A::Edit {
        id: "tsk_paint".into(),
        patch: PlanPatch {
            objective: objective.map(Into::into),
            acceptance: acceptance.map(|a| vec![a.into()]),
            ..Default::default()
        },
    };
    let hand = |r: &Rig| super::super::kept::goal_hands(&r.store, r.get("paint")).unwrap();
    r.act(edit(Some("So it is seen"), None), &his());
    assert!(matches!(hand(&r), (Words::Owner, Words::Model(s)) if s == "ses_talk"));
    let u = r.act(edit(None, Some("Seen from the pier")), &his()).undo;
    assert!(matches!(hand(&r), (Words::Owner, Words::Owner)));
    r.act(undo(u), &his());
    assert!(matches!(hand(&r), (Words::Owner, Words::Model(_))));
}

/// Work that begins between two acts of a turn is neither's: the words go back, what was begun stays begun, and he is not
/// told of it as something they did. A reopen among them still goes back to the end it had.
#[test]
fn an_undo_leaves_work_that_began_between_the_acts() {
    let begin = |r: &mut Rig| {
        let at = r.tasks.iter().position(|t| t.id == "tsk_loose").unwrap();
        r.tasks[at].state = TaskState::InProgress;
        r.tasks[at].version += 1;
    };
    let goal = || A::Edit {
        id: "tsk_loose".into(),
        patch: PlanPatch {
            objective: Some("so that nobody slips".into()),
            ..Default::default()
        },
    };
    let mut r = rig();
    r.act(retitle("loose", "Buy a rope"), &theseus());
    begin(&mut r);
    let u = r.act(goal(), &theseus());
    let said = u.told().unwrap().said();
    assert!(
        said.contains("called “Buy a rope”") && !said.contains("begun"),
        "{said}"
    );
    r.act(undo(u.undo), &his());
    let t = r.get("loose");
    assert_eq!(
        (t.title.as_str(), t.objective.as_str(), t.state),
        ("loose", "loose", TaskState::InProgress)
    );
    let mut r = rig();
    r.act(done(&["loose"]), &his());
    let open = A::Reopen {
        ids: ids(&["loose"]),
    };
    r.act(open, &theseus());
    begin(&mut r);
    let u = r.act(goal(), &theseus());
    r.act(undo(u.undo), &his());
    assert_eq!(r.state("loose"), TaskState::Done);
}

/// KEY: what a task of Theseus's waits for in vain is struck out by his answer, and by no edit of another hand; and one that
/// is given again keeps its budget, and is told, also when the same turn does something else after it.
#[test]
fn a_dead_wait_is_his_to_let_go_and_given_again_is_told() {
    let start = |budget_usd| A::Start {
        ids: ids(&["rope"]),
        budget_usd,
        say: None,
        without: None,
    };
    let wait = |on: &[&str]| A::Edit {
        id: "tsk_rope".into(),
        patch: PlanPatch {
            waits_for: Some(ids(on)),
            ..Default::default()
        },
    };
    let mut r = rig();
    r.act(wait(&["paint"]), &his());
    r.act(start(Some(1.0)), &his());
    r.act(drop(&["paint"]), &his());
    let said = r.no(wait(&[]), &theseus());
    assert!(said.contains("the owner's answer"), "{said}");
    let u = r.act(start(None), &theseus());
    let told = u.told().unwrap().said();
    assert_eq!(
        told,
        "“rope” is Theseus's to do, told again, with a budget of $1."
    );
    let u = r.act(add("inbox", "Sweep"), &theseus());
    let told = u.told().unwrap().said();
    assert!(
        told.contains("told again") && told.contains("“Sweep”"),
        "{told}"
    );
    r.act(wait(&[]), &his());
    assert!(r.get("rope").deps.is_empty());
}

// ---------------------------------------------------------------- what a task has beside its record, and his order

fn more(id: &str, m: MorePatch) -> A {
    A::Edit {
        id: format!("tsk_{id}"),
        patch: PlanPatch {
            more: m,
            ..Default::default()
        },
    }
}

fn priority(id: &str, p: &str) -> A {
    let priority = Some(p.to_string());
    more(
        id,
        MorePatch {
            priority,
            ..Default::default()
        },
    )
}

fn before(id: &str, by: &str) -> A {
    A::Order {
        id: format!("tsk_{id}"),
        before: Some(format!("tsk_{by}")),
        after: None,
    }
}

impl Rig {
    /// The open tasks of the harbour as they come next.
    fn next(&self) -> Vec<String> {
        let beside = crate::project::more::Beside::read(&self.store).unwrap();
        let all = next::ordered(&self.tasks, &beside, Some("tsk_harbour"));
        all.iter()
            .map(|id| id.trim_start_matches("tsk_").to_string())
            .collect()
    }

    fn more(&self, id: &str) -> PlanMore {
        crate::project::more::get(&self.store, &format!("tsk_{id}")).unwrap()
    }
}

/// KEY: a task is put where he puts it, with what stood above it; a priority given later takes it out of his order; each is
/// taken back whole, and an undo never goes behind what he did to the order since.
#[test]
fn his_order_is_kept_and_given_back() {
    let mut r = rig();
    assert_eq!(r.next(), ["chart", "depths", "paint"]);
    let u = r.act(before("paint", "depths"), &his());
    assert_eq!(
        u.said,
        "“paint” is in “harbour › chart” now. “paint” is right before “depths” in your order now."
    );
    // It went where that one is, and what stood above stays above.
    assert_eq!(r.next(), ["chart", "paint", "depths"]);
    let paint = |r: &Rig| {
        let t = r.tasks.iter().find(|t| t.id == "tsk_paint").unwrap();
        (t.parent.clone().unwrap(), t.version)
    };
    assert_eq!(paint(&r).0, "tsk_chart");
    let first = r.act(priority("paint", "first"), &his());
    assert_eq!(first.said, "“paint” is of priority “first” now.");
    assert_eq!(
        r.next(),
        ["chart", "paint", "depths"],
        "chart is in his order still"
    );
    r.act(undo(first.undo), &his());
    assert_eq!(r.more("paint").priority, None);
    // One act back: the older one is behind a change now, and stays.
    let no = r.no(undo(u.undo), &his());
    assert!(no.contains("Your order was changed since"), "{no}");
    let mut r = rig();
    let u = r.act(before("paint", "depths"), &his()).undo;
    let back = r.act(undo(u), &his());
    assert!(
        back.said.ends_with("Your order is as before."),
        "{}",
        back.said
    );
    assert_eq!(r.next(), ["chart", "depths", "paint"]);
    assert_eq!(paint(&r).0, "tsk_harbour");
    // Put again, and put back by his own hand: the old undo leaves the order as he has it.
    let again = r.act(before("depths", "chart"), &his()).undo;
    assert!(r.no(before("paint", "paint"), &his()).contains("itself"));
    r.act(before("paint", "depths"), &his());
    r.act(
        A::Order {
            id: "tsk_paint".into(),
            before: None,
            after: None,
        },
        &his(),
    );
    let now = r.next();
    r.try_(undo(again), &his()).ok();
    assert_eq!(r.next(), now);
}

/// A move to another place leaves the order of the old one: moved back, a task goes by priority and date.
#[test]
fn a_task_that_moves_leaves_the_order_it_stood_in() {
    let mut r = rig();
    r.act(before("paint", "chart"), &his());
    assert_eq!(r.next()[0], "paint");
    r.act(to(&["paint"], "inbox"), &his());
    r.act(to(&["paint"], "harbour"), &his());
    assert_eq!(r.next(), ["chart", "depths", "paint"]);
}

/// What an edit says of what is beside the record is told, taken back and refused where it cannot be; a turn's notes keep whose
/// they are.
#[test]
fn priority_start_notes_and_links_are_changed_as_a_title_is() {
    let mut r = rig();
    let link = wire::PlanLink {
        url: "https://harbour.example/a".into(),
        title: None,
    };
    let all = MorePatch {
        priority: Some("later".into()),
        start: Some("fri".into()),
        notes: Some("Bring the rope.".into()),
        links: Some(vec![link]),
        ..Default::default()
    };
    let out = r.act(more("chart", all), &theseus());
    assert!(
        out.said
            .starts_with("“chart” is of priority “later” now, not to begin before "),
        "{}",
        out.said
    );
    assert!(
        out.said.ends_with("changed in its notes and its links."),
        "{}",
        out.said
    );
    assert!(out.told().is_some(), "he is told of what another hand did");
    assert_eq!(marks(&r.store, "tsk_chart").unwrap().noted_by, ["ses_talk"]);
    assert_eq!(r.more("chart").start_at_ms, Some(NOW + 5));
    r.act(undo(out.undo), &his());
    assert!(r.more("chart").is_empty());
    let bad = |p: &str| r.no(priority("chart", p), &his());
    assert!(bad("p1").contains("`first`, `normal`, `later` or `none`"));
    assert!(r
        .no(priority("spring", "first"), &his())
        .contains("a milestone and a project have a date"));
    // An edit that says nothing new is no change.
    assert_eq!(
        r.act(priority("chart", "none"), &his()).said,
        "It is so already: nothing changed."
    );
}

/// A project has Theseus take its next task by his own hand alone, and the same press twice is one budget; closed and opened
/// again by an undo, it takes nothing by itself.
#[test]
fn a_projects_budget_is_his_to_give_and_does_not_come_back_by_itself() {
    let mut r = rig();
    let take = |usd: Option<f64>| A::Take {
        id: "tsk_harbour".into(),
        budget_usd: usd,
        at_once: None,
        tasks: Some(ids(&["chart"])),
    };
    assert!(r.no(take(Some(5.0)), &theseus()).contains("Only the owner"));
    r.act(take(Some(5.0)), &his());
    let yes = |r: &Rig, id: &str| {
        let t = r
            .tasks
            .iter()
            .find(|t| t.id == format!("tsk_{id}"))
            .unwrap();
        crate::project::kept::has_yes(&r.store, t, "tsk_harbour").unwrap()
    };
    assert_eq!(
        (yes(&r, "chart"), yes(&r, "paint")),
        (true, false),
        "to those he was shown"
    );
    r.act(retitle("chart", "Chart it"), &theseus());
    assert!(!yes(&r, "chart"), "another hand reworded it");
    let mut r2 = rig();
    r2.act(take(Some(5.0)), &his());
    r2.act(retitle("chart", "Chart it"), &his());
    assert!(yes(&r2, "chart"), "his own word goes with it");
    let shut = A::Close {
        id: "tsk_harbour".into(),
        how: ProjectEnd::Done,
        open: Some(OpenGoes::Drop),
        reason: None,
        seen: None,
    };
    let u = r2.act(shut, &his()).undo;
    r2.act(undo(u), &his());
    assert!(r2.more("harbour").takes.is_none());
    assert!(!yes(&r2, "chart"));
}

/// KEY (review 1): a yes is said where he puts a task somewhere, and never by a move that moves nothing, to what is under it,
/// or by taking an act back.
#[test]
fn a_yes_is_said_by_what_he_does_and_by_no_undo() {
    let mut r = rig();
    let yes = |r: &Rig, id: &str| {
        let t = r
            .tasks
            .iter()
            .find(|t| t.id == format!("tsk_{id}"))
            .unwrap();
        crate::project::kept::has_yes(&r.store, t, "tsk_harbour").unwrap()
    };
    r.act(to(&["paint"], "harbour"), &his());
    assert!(!yes(&r, "paint"), "it is there already");
    r.act(before("paint", "chart"), &his());
    assert!(!yes(&r, "paint"), "nor does its order say it");
    r.act(to(&["chart"], "inbox"), &his());
    r.act(to(&["chart"], "harbour"), &his());
    assert_eq!((yes(&r, "chart"), yes(&r, "depths")), (true, false));
    let mine = A::Mine {
        ids: ids(&["chart"]),
    };
    let u = r.act(mine, &his()).undo;
    r.act(undo(u), &his());
    assert!(
        !yes(&r, "chart"),
        "nothing starts because something was taken back"
    );
}

/// KEY (review 1): a budget that was taken away is not given again by an undo, nor by the same confirmation that comes again;
/// and a new one is a yes to what was shown with it and to nothing else.
#[test]
fn a_budget_is_given_once() {
    let mut r = rig();
    let take = |usd: Option<f64>, shown: &[&str]| A::Take {
        id: "tsk_harbour".into(),
        budget_usd: usd,
        at_once: None,
        tasks: usd.map(|_| ids(shown)),
    };
    let first = take(Some(5.0), &["chart", "paint"]);
    let n = r.n.get();
    r.act(first.clone(), &his());
    let given = r.more("harbour").takes.unwrap();
    let off = r.act(take(None, &[]), &his());
    let back = r.act(undo(off.undo), &his());
    assert!(
        back.said.contains("that takes a new budget"),
        "{}",
        back.said
    );
    assert!(r.more("harbour").takes.is_none());
    // The press of the first card, once more.
    let now = r.n.get();
    r.n.set(n);
    assert_eq!(
        r.act(first, &his()).said,
        "It is so already: nothing changed."
    );
    assert!(r.more("harbour").takes.is_none());
    r.n.set(now);
    r.act(take(Some(5.0), &["paint"]), &his());
    assert_ne!(r.more("harbour").takes.unwrap().id, given.id);
    let yes = |id: &str| {
        let t = r
            .tasks
            .iter()
            .find(|t| t.id == format!("tsk_{id}"))
            .unwrap();
        crate::project::kept::has_yes(&r.store, t, "tsk_harbour").unwrap()
    };
    assert_eq!((yes("paint"), yes("chart")), (true, false));
}

/// What is Theseus's to do already is asked about again where another hand gives it another start or another place.
#[test]
fn another_hands_start_or_move_is_asked_about() {
    let mut r = rig();
    let start = |v: &[&str]| A::Start {
        ids: ids(v),
        budget_usd: None,
        say: None,
        without: None,
    };
    let first = |r: &Rig, id: &str| {
        let d = doing::get(&r.store, &format!("tsk_{id}")).unwrap().unwrap();
        d.first
    };
    let sooner = MorePatch {
        start: Some("fri".into()),
        ..Default::default()
    };
    for (id, act) in [
        ("paint", more("paint", sooner)),
        ("rope", to(&["rope"], "harbour")),
    ] {
        r.act(start(&[id]), &his());
        assert_eq!(first(&r, id), None);
        r.act(act, &alone("7"));
        assert_eq!(first(&r, id).as_deref(), Some(doing::CHANGED), "{id}");
    }
    r.act(start(&["paint"]), &his());
    r.act(priority("paint", "later"), &alone("8"));
    assert_eq!(
        first(&r, "paint"),
        None,
        "how soon it goes is no part of the word"
    );
}

/// KEY (review 2): a task that goes to another place takes no yes along for what is in it, and none waits there for its return.
#[test]
fn what_is_in_a_task_that_moves_loses_its_yes() {
    let mut r = rig();
    r.act(
        A::Take {
            id: "tsk_harbour".into(),
            budget_usd: Some(5.0),
            at_once: None,
            tasks: None,
        },
        &his(),
    );
    let yes = |r: &Rig, id: &str| {
        let t = (r.tasks.iter()).find(|t| t.id == format!("tsk_{id}"));
        crate::project::kept::has_yes(&r.store, t.unwrap(), "tsk_harbour").unwrap()
    };
    assert!(yes(&r, "chart") && yes(&r, "depths"));
    r.act(to(&["chart"], "inbox"), &his());
    r.act(to(&["chart"], "spring"), &his());
    assert_eq!((yes(&r, "chart"), yes(&r, "depths")), (true, false));
}

/// KEY (review 2): what is Theseus's and comes to another place because something was taken back is asked about first.
#[test]
fn a_part_that_comes_back_by_an_undo_is_asked_about() {
    let mut r = rig();
    let u = r.act(to(&["chart"], "inbox"), &his()).undo;
    let start = A::Start {
        ids: ids(&["depths"]),
        budget_usd: None,
        say: None,
        without: None,
    };
    r.act(start, &his());
    let first = |r: &Rig| doing::get(&r.store, "tsk_depths").unwrap().unwrap().first;
    assert_eq!(first(&r), None);
    r.act(undo(u), &his());
    assert_eq!(first(&r).as_deref(), Some(doing::AGAIN));
}

/// KEY (review 2): where his order was changed since, what an act took out of it stays with it, and the rest is given back.
#[test]
fn an_undo_after_a_new_order_leaves_what_stands_in_it() {
    let mut r = rig();
    r.act(before("paint", "chart"), &his());
    r.act(to(&["rope"], "harbour"), &his());
    let one = r.act(to(&["paint", "rope"], "inbox"), &his());
    r.act(before("depths", "chart"), &his());
    let back = r.act(undo(one.undo), &his());
    assert!(
        back.said.contains("left as it is: \u{201c}paint\u{201d}"),
        "{}",
        back.said
    );
    let at = |id: &str| {
        (r.tasks.iter())
            .find(|t| t.id == format!("tsk_{id}"))
            .unwrap()
            .parent
            .clone()
    };
    assert_eq!(at("paint").as_deref(), Some(INBOX));
    assert_eq!(at("rope").as_deref(), Some("tsk_harbour"));
}

/// KEY (review 4): a yes he gave after an act is not taken back with it, and what he put before another in a place that an undo
/// takes it from does not stand there when it comes again.
#[test]
fn an_undo_takes_back_no_yes_and_no_place_it_did_not_give() {
    let mut r = rig();
    let named = r.act(retitle("harbour", "The outer harbour"), &his()).undo;
    r.act(add("tsk_harbour", "Lamp"), &his());
    r.act(undo(named), &his());
    let lamp = r.tasks.iter().find(|t| t.title == "Lamp").unwrap().clone();
    assert!(crate::project::kept::has_yes(&r.store, &lamp, "tsk_harbour").unwrap());
    // Nor is one taken back with how many go at once, which leaves the budget what it was.
    let take = |usd: Option<f64>, at_once: Option<u32>| A::Take {
        id: "tsk_harbour".into(),
        budget_usd: usd,
        at_once,
        tasks: None,
    };
    r.act(take(Some(5.0), None), &his());
    let two = r.act(take(None, Some(2)), &his()).undo;
    r.act(undo(two), &his());
    assert_eq!(r.more("harbour").takes.unwrap().at_once, 1);
    let lamp = r.tasks.iter().find(|t| t.title == "Lamp").unwrap().clone();
    assert!(crate::project::kept::has_yes(&r.store, &lamp, "tsk_harbour").unwrap());
    let away = r.act(to(&["chart"], "inbox"), &his()).undo;
    r.act(before("depths", "rope"), &his());
    r.act(to(&["depths"], "chart"), &his());
    r.act(undo(away), &his());
    let inbox = crate::project::more::order_of(&r.store, INBOX).unwrap().ids;
    assert!(!inbox.contains(&"tsk_depths".to_string()), "{inbox:?}");
}

/// KEY (review 3): the same where what is in the task stood in his order, and not the task itself.
#[test]
fn an_undo_after_a_new_order_leaves_a_task_whose_part_stood_in_it() {
    let mut r = rig();
    r.act(add("tsk_chart", "Buoys"), &his());
    let buoys = r
        .tasks
        .iter()
        .find(|t| t.title == "Buoys")
        .unwrap()
        .id
        .clone();
    let order = A::Order {
        id: buoys,
        before: Some("tsk_depths".into()),
        after: None,
    };
    r.act(order, &his());
    let one = r.act(to(&["chart"], "inbox"), &his());
    r.act(priority("paint", "first"), &his());
    r.act(before("rope", "paint"), &his());
    let no = r.no(undo(one.undo), &his());
    assert!(no.contains("left as it is: \u{201c}chart\u{201d}"), "{no}");
}

#[path = "acts/tests_help.rs"]
mod help;

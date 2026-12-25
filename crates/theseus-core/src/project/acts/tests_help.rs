//! What Theseus does about a task, on records alone (issue 167): whose word sets it, what a question holds, and what an undo
//! gives back. On a whole daemon it is `tests_todo`'s.

use super::super::help::{noted, Noted};
use super::*;
use crate::project::look;
use theseus_protocol::help::{Apart, Help, HelpBy, HelpChoice, HelpHow, RemindAt, Slot};

fn help(id: &str, how: &str, when: Option<&str>) -> A {
    A::Edit {
        id: format!("tsk_{id}"),
        patch: PlanPatch {
            more: MorePatch {
                help: Some(how.into()),
                remind: when.map(Into::into),
                ..MorePatch::default()
            },
            ..PlanPatch::default()
        },
    }
}

fn of(r: &Rig, id: &str) -> Option<Help> {
    let m = crate::project::more::get(&r.store, &format!("tsk_{id}"));
    m.unwrap().help
}

/// Theseus's, in the turn his message began; and the same where it read what others wrote.
fn outside() -> Hand {
    Hand {
        outside: true,
        ..theseus()
    }
}

/// KEY: his hand and his own words say what is done about a task, and nobody else's do.
#[test]
fn only_his_word_says_what_is_done_about_a_task() {
    let mut r = rig();
    for hand in [alone("9"), outside()] {
        for how in ["keep", "look"] {
            assert!(r
                .no(help("rope", how, None), &hand)
                .contains("the owner's to say"));
        }
    }
    // The rig's Friday is a moment away.
    r.n.set(0);
    r.act(help("rope", "remind", Some("fri")), &theseus());
    let h = of(&r, "rope").unwrap();
    assert_eq!(
        (h.remind, h.by),
        (Some(RemindAt::At(NOW + 5)), HelpBy::Owner)
    );
    assert_eq!(
        r.get("rope").owner,
        stage::HIS,
        "whose it is, is said with it"
    );
    // Looking into it holds beside a reminder; keeping it lets go of both.
    let out = r.act(help("rope", "look", None), &his());
    assert!(
        out.said.contains("looked into by Theseus now"),
        "{}",
        out.said
    );
    let h = of(&r, "rope").unwrap();
    assert!(h.look && h.remind.is_some());
    r.act(help("rope", "keep", None), &his());
    assert!(of(&r, "rope").unwrap().keeps());
    assert!(
        look::all(&r.store).unwrap().is_empty(),
        "one that had not begun is not begun"
    );
    // Without a time and without a date there is nothing to remind at.
    assert!(r
        .no(help("rope", "remind", None), &his())
        .contains("say when"));
    assert!(r
        .no(help("spring", "keep", None), &his())
        .contains("milestone"));
    assert!(r
        .no(help("rope", "fetch", None), &his())
        .contains("not `fetch`"));
}

/// KEY: out of his words a look begins by itself only where `[tasks] start` says so; a press always may, and one at a time.
#[test]
fn a_look_begins_on_a_press_or_on_his_word_with_auto() {
    let mut r = rig();
    assert!(r
        .no(help("rope", "look", None), &theseus())
        .contains("presses"));
    r.auto.set(true);
    r.act(help("rope", "look", None), &theseus());
    let all = look::all(&r.store).unwrap();
    let l = &all["tsk_rope"];
    assert_eq!(
        (l.pressed, l.his_word, l.budget_micros),
        (false, true, 500_000)
    );
    assert!(r.no(help("rope", "look", None), &his()).contains("already"));
    let paint = r.tasks.iter_mut().find(|t| t.id == "tsk_paint").unwrap();
    paint.owner = stage::THESEUS.into();
    assert!(r
        .no(help("paint", "look", None), &his())
        .contains("Theseus's to do"));
}

impl Rig {
    /// A look into `task` ended, and found `text`.
    fn found(&mut self, task: &str, text: &str) {
        let how = look::Ended::Found(theseus_protocol::help::Found {
            text: text.into(),
            ..Default::default()
        });
        let engine = Hand {
            by: "Theseus".into(),
            engine: true,
            ..Hand::default()
        };
        self.frame(|w, tasks| super::super::help::looked(w, tasks, (task, &how), &engine));
    }

    /// What a message of his named, written down in the turn `t`.
    fn noted(&mut self, t: &str, things: &[Noted]) -> Written {
        self.frame(|w, tasks| noted(w, tasks, things, &turn(t)))
    }

    fn frame(
        &mut self,
        f: impl FnOnce(&World<'_>, Vec<TaskRecord>) -> Result<Written, super::super::No>,
    ) -> Written {
        let when = |_: &str| Ok(NOW + 5);
        self.n.set(self.n.get() + 1);
        let w = World {
            store: &self.store,
            now_ms: NOW + self.n.get(),
            when: &when,
            alive: &|_| false,
            pending: &|w| Some((NOW + w.strip_prefix('w')?.parse::<u64>().ok()?, false)),
            stage: &|_, _, _| None,
            budget_micros: 5_000_000,
            look_micros: 500_000,
            taker: &|n| Err(format!("nobody is called {n}")),
            auto: self.auto.get(),
            max_milestones: 3,
            reached: &|_| false,
            apart: None,
            key: format!("act_n{:04}", self.n.get()),
            origin: TaskOrigin {
                session: "ses_talk".into(),
                by_model: true,
                ..Default::default()
            },
        };
        let out = f(&w, self.tasks.clone()).unwrap_or_else(|e| panic!("{e:?}"));
        for (_, t, _) in &out.changed {
            self.tasks.retain(|x| x.id != t.id);
            self.tasks.push(t.clone());
        }
        let mut metas = out.metas.clone();
        metas.extend(out.changes.clone().map(|c| changes_record(c, 0).unwrap()));
        self.store.append(&metas).unwrap();
        out
    }
}

fn mentioned(title: &str) -> Noted {
    let choice = |how, at_ms| HelpChoice {
        label: String::new(),
        how,
        at_ms,
        slot: at_ms.map(|_| Slot::Weekend),
    };
    Noted {
        title: title.into(),
        help: Help {
            kind: Some("errands".into()),
            ..Help::default()
        },
        choices: vec![
            choice(HelpHow::Remind, Some(NOW + 1_000)),
            choice(HelpHow::Do, None),
            choice(HelpHow::Keep, None),
        ],
        ..Noted::default()
    }
}

fn answer(change: &str, task: &str, choice: u32) -> A {
    A::Answer {
        id: change.into(),
        task: task.into(),
        choice: Some(choice),
        how: None,
        when: None,
    }
}

/// KEY: the question is about the task as it stood: a press on an old button does not stand for other words, and one that was
/// undone or ended is not answered; where it lies may change.
#[test]
fn a_question_is_about_the_task_as_it_stood() {
    let mut r = rig();
    let things = [
        mentioned("Buy nails"),
        mentioned("Oil the gate"),
        mentioned("Mend the net"),
    ];
    let out = r.noted("7", &things);
    let c = out.told().unwrap().clone();
    let ids: Vec<String> = c.asks.iter().map(|a| a.task.clone()).collect();
    assert_eq!(ids.len(), 3);
    let end = |id: &str| id.trim_start_matches("tsk_").to_string();
    r.act(retitle(&end(&ids[0]), "Buy a boat"), &his());
    let no = r.no(answer(&c.id, &ids[0], 1), &his());
    assert!(no.contains("not as it was when you were asked"), "{no}");
    r.act(to(&[&end(&ids[1])], "harbour"), &his());
    let out = r.act(answer(&c.id, &ids[1], 1), &his());
    assert!(
        out.retold.is_some() && out.said.contains("Theseus's to do"),
        "{}",
        out.said
    );
    assert_eq!(r.get(&end(&ids[1])).owner, stage::THESEUS);
    r.act(done(&[&end(&ids[2])]), &his());
    assert!(r.try_(answer(&c.id, &ids[2], 0), &his()).is_err());
    // No other hand answers it.
    assert!(r
        .no(answer(&c.id, &ids[0], 2), &alone("8"))
        .contains("Only the owner"));
}

/// KEY: a time that has passed is no other day's.
#[test]
fn an_offer_whose_time_has_passed_is_refused() {
    let mut r = rig();
    let out = r.noted("7", &[mentioned("Buy nails")]);
    let c = out.told().unwrap().clone();
    r.n.set(5_000);
    let no = r.no(answer(&c.id, &c.asks[0].task, 0), &his());
    assert!(no.contains("That time is over"), "{no}");
}

/// The answer is a part of what asked: one Undo takes both back; and what was made twice is there once.
#[test]
fn one_undo_takes_back_the_task_and_the_answer() {
    let mut r = rig();
    let c = r
        .noted("7", &[mentioned("Buy nails")])
        .told()
        .unwrap()
        .clone();
    let task = c.asks[0].task.clone();
    let out = r.act(answer(&c.id, &task, 0), &his());
    let now = out.retold.unwrap();
    assert!(now.said().contains("with a reminder on"), "{}", now.said());
    assert_eq!(out.undo.as_deref(), Some(c.id.as_str()));
    r.act(undo(Some(now.undo())), &his());
    assert_eq!(
        r.state(task.trim_start_matches("tsk_")),
        TaskState::Abandoned
    );
    // It counted for its kind, and says nothing yet of the next.
    let all = crate::project::habits::all(&r.store).unwrap();
    assert_eq!((all[0].kind.as_str(), all[0].answers.len()), ("errands", 1));
}

/// A thing of a kind that he has always answered with "just keep it".
fn assumed_kept(r: &Rig, title: &str) -> Noted {
    let keep = theseus_protocol::help::HabitAnswer {
        how: HelpHow::Keep,
        slot: None,
    };
    let mut all = vec![];
    for t in ["a", "b", "c"] {
        crate::project::habits::answered(&mut all, "errands", t, keep, 1);
    }
    let habits = crate::project::habits::record(&all).unwrap();
    r.store.append(&[habits]).unwrap();
    let mut n = mentioned(title);
    n.help.by = HelpBy::Assumed;
    n.assumes = Some(keep);
    n
}

/// KEY (review 1): what he took off the list while the message was judged is asked, and not assumed.
#[test]
fn what_is_assumed_no_more_is_asked() {
    let mut r = rig();
    let n = assumed_kept(&r, "Buy nails");
    let again = assumed_kept(&r, "Buy rope");
    assert!(r.noted("7", &[n]).told().unwrap().asks.is_empty());
    let forget = A::Habit {
        kind: "errands".into(),
        how: "ask".into(),
        slot: None,
    };
    r.act(forget, &his());
    let c = r.noted("8", &[again]).told().unwrap().clone();
    assert_eq!(c.asks.len(), 1);
    assert!(!c.said().contains("always answered"), "{}", c.said());
}

/// KEY (review 1): what the turn wrote down itself is asked about in the turn's own message, and its Undo still takes it back.
#[test]
fn what_the_turn_wrote_down_keeps_its_undo() {
    let mut r = rig();
    let mine = A::Add {
        to: "inbox".into(),
        title: "Buy nails".into(),
        objective: None,
        acceptance: vec![],
        due: None,
        milestone: false,
        waits_for: vec![],
        owner: Some(stage::HIS.into()),
        budget_usd: None,
        more: MorePatch::default(),
    };
    let first = r.act(mine, &turn("7"));
    let id = first.changed[0].1.id.clone();
    let n = Noted {
        task: Some(id.clone()),
        ..mentioned("Buy nails")
    };
    let c = r.noted("7", &[n]).told().unwrap().clone();
    assert_eq!(
        (Some(c.id.as_str()), c.asks.len()),
        (first.undo.as_deref(), 1)
    );
    let out = r.act(undo(Some(c.undo())), &his());
    assert!(out.said.starts_with("Undone."), "{}", out.said);
    assert_eq!(r.state(id.trim_start_matches("tsk_")), TaskState::Abandoned);
}

/// KEY (review 1): a look that has not begun goes with what asked for it, and with the task's end; and what another hand made
/// of the task since is not what he asked it for.
#[test]
fn a_look_that_has_not_begun_goes_with_its_reason() {
    let pending = |r: &Rig| look::all(&r.store).unwrap().contains_key("tsk_rope");
    let press = |r: &mut Rig| r.act(help("rope", "look", None), &his()).undo;
    let mut r = rig();
    let u = press(&mut r);
    assert!(pending(&r));
    r.act(undo(u), &his());
    assert!(!pending(&r), "taken back");
    press(&mut r);
    r.act(done(&["rope"]), &his());
    assert!(!pending(&r), "ended");
    let mut r = rig();
    press(&mut r);
    let start = A::Start {
        ids: ids(&["rope"]),
        budget_usd: None,
        say: None,
        without: None,
    };
    r.act(start, &his());
    assert!(!pending(&r), "Theseus does it now");
    let mut r = rig();
    press(&mut r);
    let as_it_is = |r: &Rig| {
        let more = crate::project::more::get(&r.store, "tsk_rope").unwrap();
        look::all(&r.store).unwrap()["tsk_rope"].mark == look::mark(r.get("rope"), &more)
    };
    assert!(as_it_is(&r));
    r.act(retitle("rope", "Order the long rope"), &his());
    assert!(as_it_is(&r), "his own change is what he wants looked into");
    r.act(retitle("rope", "Order chain"), &alone("9"));
    assert!(pending(&r) && !as_it_is(&r));
    // Nothing he does next approves that (review 2): not a pause and a resume, nor an act on another task.
    r.act(
        A::Pause {
            ids: ids(&["rope"]),
        },
        &his(),
    );
    r.act(
        A::Resume {
            ids: ids(&["rope"]),
        },
        &his(),
    );
    r.act(done(&["paint"]), &his());
    assert!(!as_it_is(&r));
}

/// KEY (review 2): a task of before that reminds at its date goes on doing so when it is looked into; and each look is said.
#[test]
fn a_look_leaves_the_reminder_and_is_said_each_time() {
    let mut r = rig();
    let dated = A::Edit {
        id: "tsk_rope".into(),
        patch: PlanPatch {
            due: Some("fri".into()),
            ..PlanPatch::default()
        },
    };
    r.act(dated, &his());
    assert_eq!(of(&r, "rope"), None);
    let one = r.act(help("rope", "look", None), &his());
    assert!(
        one.said.contains("looked into by Theseus now"),
        "{}",
        one.said
    );
    assert_eq!(of(&r, "rope").unwrap().remind, Some(RemindAt::Due));
    r.found("tsk_rope", "The chandler has it.");
    let two = r.act(help("rope", "look", None), &his());
    assert!(
        two.said.contains("looked into by Theseus once more now"),
        "{}",
        two.said
    );
    // It ended, and what it found is no act: the Undo of the press holds, and that stays on the task.
    r.found("tsk_rope", "It is out of stock.");
    r.act(undo(two.undo), &his());
    assert_eq!(of(&r, "rope").unwrap().looks, 1);
    let found = crate::project::more::get(&r.store, "tsk_rope")
        .unwrap()
        .found;
    assert_eq!(found.unwrap().text, "It is out of stock.");
}

/// KEY (review 2): what he sets on the task's page answers the question there, in the same message with the same Undo; once the
/// task is another, it is only over, and teaches nothing.
#[test]
fn what_he_sets_on_the_task_answers_the_question() {
    let mut r = rig();
    let things = ["Buy nails", "Oil the gate"].map(mentioned);
    let c = r.noted("7", &things).told().unwrap().clone();
    let id = |n: usize| c.asks[n].task.trim_start_matches("tsk_").to_string();
    let out = r.act(help(&id(0), "keep", None), &his());
    assert_eq!(out.undo.as_deref(), Some(c.id.as_str()));
    let now = out.retold.unwrap();
    assert!(!now.asks[0].open() && now.asks[1].open());
    let learnt = |r: &Rig| {
        crate::project::habits::all(&r.store).unwrap()[0]
            .answers
            .len()
    };
    assert_eq!(learnt(&r), 1);
    r.act(retitle(&id(1), "Compare bids"), &his());
    let out = r.act(help(&id(1), "look", None), &his());
    assert!(!out.retold.unwrap().asks[1].open());
    assert_eq!(learnt(&r), 1);
}

/// KEY (review 3): a second look that is taken back before it began does not begin, though the first one stands.
#[test]
fn a_second_look_taken_back_does_not_begin() {
    let mut r = rig();
    r.act(help("rope", "look", None), &his());
    r.found("tsk_rope", "The chandler has it.");
    let two = r.act(help("rope", "look", None), &his()).undo;
    assert_eq!(look::all(&r.store).unwrap().len(), 1);
    r.act(undo(two), &his());
    assert!(look::all(&r.store).unwrap().is_empty());
    assert_eq!(of(&r, "rope").unwrap().looks, 1);
}

/// KEY (review 3): a look and a reminder said together are both done; and nothing is promised of what he holds.
#[test]
fn a_look_and_a_reminder_go_together_and_a_paused_task_promises_nothing() {
    let mut r = rig();
    r.act(help("rope", "look", Some("fri")), &his());
    let h = of(&r, "rope").unwrap();
    assert_eq!((h.look, h.remind), (true, Some(RemindAt::At(NOW + 5))));
    let mut r = rig();
    r.act(
        A::Pause {
            ids: ids(&["rope"]),
        },
        &his(),
    );
    for no in [
        help("rope", "remind", Some("fri")),
        help("rope", "look", None),
    ] {
        assert!(r.no(no, &his()).contains("resume it first"));
    }
}

/// KEY (review 7): a reminder that he moved since he was asked is not moved back by the old button.
#[test]
fn an_old_button_does_not_move_a_reminder_back() {
    let mut r = rig();
    let mut n = mentioned("Find a fare");
    n.help.by = HelpBy::Owner;
    n.help.remind = Some(RemindAt::At(NOW + 1_000));
    let c = r.noted("7", &[n]).told().unwrap().clone();
    let task = c.asks[0].task.clone();
    let hand = his();
    r.frame(|w, tasks| {
        super::super::help::reminder_moved(w, tasks, (&task, Some(NOW + 9_000)), &hand)
    });
    let no = r.no(answer(&c.id, &task, 0), &his());
    assert!(no.contains("not as it was when you were asked"), "{no}");
    let h = of(&r, task.trim_start_matches("tsk_")).unwrap();
    assert_eq!(h.remind, Some(RemindAt::At(NOW + 9_000)));
}

/// A conversation's reminder that comes `ms` from now.
fn apart_at(ms: u64) -> Option<Apart> {
    Some(Apart {
        wake: format!("w{ms}"),
        at_ms: NOW + ms,
        held: false,
    })
}

/// KEY (review 8): a reminder that a conversation set beside the task is not silenced by "Just keep it", and no silence is
/// promised.
#[test]
fn a_reminder_set_apart_is_not_promised_away() {
    let mut r = rig();
    let n = Noted {
        task: Some("tsk_rope".into()),
        help: Help {
            apart: apart_at(9_000),
            ..Help::default()
        },
        ..Noted::default()
    };
    r.noted("7", &[n]);
    assert!(of(&r, "rope").unwrap().apart.is_some());
    let no = r.no(help("rope", "keep", None), &his());
    assert!(no.contains("cancel it where your reminders are"), "{no}");
    // One of its own beside it, and that taken off again: what the conversation set is there all the while (review 9).
    let out = r.act(help("rope", "remind", Some("fri")), &his());
    let said = &out.said;
    assert!(
        said.contains("beside what a conversation had set"),
        "{said}"
    );
    let out = r.act(help("rope", "keep", None), &his());
    let said = &out.said;
    assert!(
        said.contains("with no reminder but what a conversation had set"),
        "{said}"
    );
    assert!(of(&r, "rope").unwrap().apart.is_some());
    r.act(help("rope", "look", None), &his());
    r.act(help("rope", "keep", None), &his());
    let h = of(&r, "rope").unwrap();
    assert!(
        h.apart.is_some() && h.keeps(),
        "the look goes, and that it is set stays"
    );
}

/// KEY (review 13): what he asks for in a conversation takes the place of a reminder that was assumed, and is no second one at
/// the same time; another time that he gave the task himself stays.
#[test]
fn a_reminder_set_apart_is_no_second_one() {
    use HelpBy::{Assumed, Owner};
    for (by, comes, stays) in [
        (Assumed, 9_000, false),
        (Owner, 9_000, false),
        (Owner, 5_000, true),
    ] {
        let mut r = rig();
        let mut n = mentioned("The dentist");
        n.choices = vec![];
        (n.help.by, n.help.remind) = (by, Some(RemindAt::At(NOW + 9_000)));
        let c = r.noted("7", &[n]).told().unwrap().clone();
        let id = c.lines[0].ids[0].clone();
        let apart = Noted {
            task: Some(id.clone()),
            help: Help {
                apart: apart_at(comes),
                ..Help::default()
            },
            ..Noted::default()
        };
        let c = r
            .noted("8", std::slice::from_ref(&apart))
            .told()
            .unwrap()
            .clone();
        let h = of(&r, id.trim_start_matches("tsk_")).unwrap();
        assert_eq!(
            (h.apart.clone(), h.remind.is_some()),
            (apart_at(comes), stays)
        );
        // An Undo of that alone cannot take the conversation's reminder back: it says so, and brings no second one (review 14).
        let no = r.no(undo(Some(c.undo())), &his());
        assert!(no.contains("the reminder is a conversation's"), "{no}");
        assert_eq!(of(&r, id.trim_start_matches("tsk_")).unwrap(), h);
        if stays {
            // A second one, at the very time he gave the task: that goes, and an Undo does not bring it back (review 15).
            let mut second = apart;
            second.help.apart = apart_at(9_000);
            let c = r.noted("9", &[second]).told().unwrap().clone();
            let h = of(&r, id.trim_start_matches("tsk_")).unwrap();
            assert_eq!((h.apart.clone(), h.remind), (apart_at(9_000), None));
            r.no(undo(Some(c.undo())), &his());
            assert_eq!(of(&r, id.trim_start_matches("tsk_")).unwrap(), h);
        }
    }
}

/// KEY (review 8): the button "At its time" is at its date from then on; a time that he says himself is that time.
#[test]
fn a_reminder_at_its_time_is_at_its_date() {
    let before = RemindAt::Before {
        slot: Slot::HourBefore,
        at_ms: NOW + 5,
    };
    for (pressed, slot, wants) in [
        (true, Slot::Then, RemindAt::Due),
        (true, Slot::HourBefore, before),
        (false, Slot::Then, RemindAt::At(NOW + 5)),
    ] {
        let mut r = rig();
        let mut n = mentioned("The dentist");
        n.due_at_ms = Some(NOW + 5);
        n.choices[0].at_ms = n.due_at_ms;
        n.choices[0].slot = Some(slot);
        let c = r.noted("7", &[n]).told().unwrap().clone();
        let task = c.asks[0].task.clone();
        let id = task.trim_start_matches("tsk_").to_string();
        match pressed {
            true => r.act(answer(&c.id, &task, 0), &his()),
            false => {
                let says = A::Answer {
                    id: c.id.clone(),
                    task: task.clone(),
                    choice: None,
                    how: Some("remind".into()),
                    when: Some("fri".into()),
                };
                r.act(says, &his())
            }
        };
        assert_eq!(of(&r, &id).unwrap().remind, Some(wants));
    }
}

/// KEY (seen live): he chose a time for it, and asks for a second reminder in a conversation: both come, and the task shows
/// both; at its date alone the one he asks for takes the place.
#[test]
fn a_second_reminder_leaves_the_one_he_chose() {
    for chose in [true, false] {
        let mut r = rig();
        let mut n = mentioned("The dentist");
        n.choices = vec![];
        n.due_at_ms = Some(NOW + 9_500);
        n.help.by = HelpBy::Owner;
        n.help.remind = Some(match chose {
            true => RemindAt::At(NOW + 9_000),
            false => RemindAt::Due,
        });
        let c = r.noted("7", &[n]).told().unwrap().clone();
        let id = c.lines[0].ids[0].clone();
        let second = Noted {
            task: Some(id.clone()),
            reminds: Some(RemindAt::At(NOW + 5_000)),
            takes: Some(crate::project::heard::words::Wake {
                id: "w5000".into(),
                at_ms: NOW + 5_000,
                ..Default::default()
            }),
            ..Noted::default()
        };
        let out = r.noted("8", &[second]);
        let said = out.told().unwrap().said();
        assert_eq!(said.contains(" too"), chose, "{said}");
        let h = of(&r, id.trim_start_matches("tsk_")).unwrap();
        let wants = match chose {
            true => (apart_at(5_000), RemindAt::At(NOW + 9_000), 0),
            false => (None, RemindAt::At(NOW + 5_000), 1),
        };
        assert_eq!((h.apart, h.remind.unwrap(), out.taken.len()), wants);
    }
}

/// KEY (review 5): the reminder alone goes, and whose the task is stays.
#[test]
fn a_reminder_alone_is_let_go() {
    let mut r = rig();
    let start = A::Start {
        ids: ids(&["rope"]),
        budget_usd: None,
        say: None,
        without: None,
    };
    r.act(start, &his());
    let remind = |when: &str| A::Edit {
        id: "tsk_rope".into(),
        patch: PlanPatch {
            more: MorePatch {
                remind: Some(when.into()),
                ..MorePatch::default()
            },
            ..PlanPatch::default()
        },
    };
    r.act(remind("fri"), &his());
    assert!(of(&r, "rope").unwrap().remind.is_some());
    r.act(remind("none"), &his());
    assert_eq!(of(&r, "rope").unwrap().remind, None);
    assert_eq!(r.get("rope").owner, stage::THESEUS);
}

/// KEY (review 4): what he asks to be reminded of may stand on his list already; and what is Theseus's to do has no reminder at
/// a date that is Theseus's.
#[test]
fn a_task_that_stood_on_his_list_gets_its_reminder() {
    let mut r = rig();
    let n = Noted {
        task: Some("tsk_rope".into()),
        title: "Order the rope".into(),
        reminds: Some(RemindAt::At(NOW + 1_000)),
        ..Noted::default()
    };
    let c = r.noted("7", &[n]).told().unwrap().clone();
    assert!(c.said().contains("to be reminded of on") && c.asks.is_empty());
    assert_eq!(
        of(&r, "rope").unwrap().remind,
        Some(RemindAt::At(NOW + 1_000))
    );
    let start = A::Start {
        ids: ids(&["rope"]),
        budget_usd: None,
        say: None,
        without: None,
    };
    r.act(start, &his());
    let no = r.no(help("rope", "remind", None), &his());
    assert!(no.contains("say a time"), "{no}");
}

/// A time that is over is no time to be reminded at.
#[test]
fn a_reminder_in_the_past_is_refused() {
    let mut r = rig();
    let dated = A::Edit {
        id: "tsk_rope".into(),
        patch: PlanPatch {
            due: Some("fri".into()),
            ..PlanPatch::default()
        },
    };
    r.act(dated, &his());
    r.n.set(5_000);
    let no = r.no(help("rope", "remind", None), &his());
    assert!(no.contains("that time is over"), "{no}");
}

/// KEY (review 1): an old button does not go behind a pause, a note or a reopening of his.
#[test]
fn an_old_button_does_not_go_behind_what_he_did_since() {
    let mut r = rig();
    let things = ["Buy nails", "Oil the gate", "Mend the net"].map(mentioned);
    let c = r.noted("7", &things).told().unwrap().clone();
    let id = |n: usize| c.asks[n].task.trim_start_matches("tsk_").to_string();
    r.act(
        A::Pause {
            ids: ids(&[&id(0)]),
        },
        &his(),
    );
    let note = MorePatch {
        notes: Some("Not the brass ones.".into()),
        ..MorePatch::default()
    };
    r.act(more(&id(1), note), &his());
    r.act(done(&[&id(2)]), &his());
    r.act(
        A::Reopen {
            ids: ids(&[&id(2)]),
        },
        &his(),
    );
    for n in 0..3 {
        let no = r.no(answer(&c.id, &c.asks[n].task, 1), &his());
        assert!(no.contains("not as it was when you were asked"), "{no}");
    }
    assert_eq!(r.state(&id(0)), TaskState::Suspended);
}

/// The most that one message asks about; what is over is kept.
#[test]
fn a_message_asks_about_a_few() {
    let mut r = rig();
    let things = ["a", "b", "c", "d", "e", "f"].map(mentioned);
    let c = r.noted("7", &things).told().unwrap().clone();
    assert_eq!(c.asks.len(), theseus_protocol::help::ASKED);
    assert_eq!(c.lines[0].ids.len(), 6);
}

/// What was assumed is assumed no more after an Undo, also where the task has to stay; and it says so.
#[test]
fn an_undo_takes_the_assumption_off_where_the_task_stays() {
    let mut r = rig();
    let mut n = assumed_kept(&r, "Buy nails");
    n.choices = vec![];
    let c = r.noted("7", &[n]).told().unwrap().clone();
    assert!(
        c.asks.is_empty() && c.said().contains("as you always answered for errands"),
        "{}",
        c.said()
    );
    let id = c.lines[0].ids[0].trim_start_matches("tsk_").to_string();
    r.act(retitle(&id, "Buy brass nails"), &his());
    let out = r.act(undo(Some(c.undo())), &his());
    assert!(out.said.contains("Nothing was undone"), "{}", out.said);
    assert!(
        out.said.contains("You are asked again about"),
        "{}",
        out.said
    );
    assert_eq!(r.state(&id), TaskState::Accepted);
}

/// KEY (review 8): what he takes back is what is given up: an Undo of another change to the task leaves the habit.
#[test]
fn an_undo_of_another_change_leaves_the_habit() {
    let mut r = rig();
    let n = assumed_kept(&r, "Buy nails");
    let c = r.noted("7", &[n]).told().unwrap().clone();
    let id = c.lines[0].ids[0].trim_start_matches("tsk_").to_string();
    let renamed = r.act(retitle(&id, "Buy brass nails"), &his());
    let out = r.act(undo(renamed.undo), &his());
    assert!(!out.said.contains("asked again"), "{}", out.said);
    let all = crate::project::habits::all(&r.store).unwrap();
    assert!(crate::project::habits::assumed(&all, "errands").is_some());
}

/// A project may say what is done about its tasks: what he puts there takes it, unless it has a word of its own; what
/// Theseus puts there with nobody there does not.
#[test]
fn what_comes_into_a_project_starts_as_it_says() {
    let mut r = rig();
    r.act(help("harbour", "keep", None), &his());
    r.act(to(&["rope"], "harbour"), &his());
    let h = of(&r, "rope").unwrap();
    assert_eq!((h.keeps(), h.by), (true, HelpBy::Project));
    // Also where he puts it between two lines of it, and not where he only orders what is there.
    r.act(add("inbox", "Oil the gate"), &his());
    let gate = r.tasks.iter().find(|t| t.title == "Oil the gate").unwrap();
    let gate = gate.id.trim_start_matches("tsk_").to_string();
    r.act(before(&gate, "paint"), &his());
    r.act(before("paint", &gate), &his());
    assert_eq!(of(&r, &gate).map(|h| h.by), Some(HelpBy::Project));
    assert_eq!(of(&r, "paint"), None);
    r.act(add("tsk_harbour", "Count the lamps"), &alone("3"));
    let made = r
        .tasks
        .iter()
        .find(|t| t.title == "Count the lamps")
        .unwrap()
        .id
        .clone();
    assert_eq!(of(&r, made.trim_start_matches("tsk_")), None);
    let none = A::Edit {
        id: "tsk_harbour".into(),
        patch: PlanPatch {
            more: MorePatch {
                help: Some("none".into()),
                ..MorePatch::default()
            },
            ..PlanPatch::default()
        },
    };
    r.act(none, &his());
    assert_eq!(of(&r, "harbour"), None);
}

/// He pauses and lets go on in his own words too; what read others' words, or nobody's turn, does not.
#[test]
fn he_pauses_a_task_in_his_own_words() {
    let mut r = rig();
    let pause = || A::Pause {
        ids: ids(&["rope"]),
    };
    for hand in [alone("4"), outside()] {
        assert!(r.no(pause(), &hand).contains("in his own words"));
    }
    r.act(pause(), &theseus());
    assert_eq!(r.state("rope"), TaskState::Suspended);
    r.act(
        A::Resume {
            ids: ids(&["rope"]),
        },
        &theseus(),
    );
    assert_eq!(r.state("rope"), TaskState::Accepted);
}

//! Where a thing is listed (issue 166): **now**, or in which drawer. The owner, 2026-12-23: "we want the list to be
//! highly focused on what the user needs to know about right now"; everything else he asks for.
//!
//! One function, [`shelf`], over facts the daemon has. The daemon sends its answer with each view, and every surface
//! draws that answer: a page, a terminal or a board that worked it out again would show another number. The rows of the
//! owner's table are the tests below.

use serde::{Deserialize, Serialize};

/// Where a thing is listed, in the order the lists are drawn: what matters now, then the drawers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum Shelf {
    /// A question, an approval, a failure not dismissed: whoever started it.
    NeedsYou,
    /// Running, or waiting on its own calls and helpers; a task that is ready, too.
    InFlight,
    /// A task that is his to do (`stage::Stage::WithYou`).
    Open,
    /// It has a time: a wake, a routine, a later start, a date.
    Scheduled,
    /// Blocked, or held.
    Paused,
    /// A person's conversation in which something happened lately.
    Conversation,
    /// A drawer: ended well.
    Done,
    /// A drawer: ended badly, and asks nobody.
    Failed,
    /// A drawer: a failure the owner dismissed.
    Dismissed,
    /// A drawer: cancelled, abandoned, or never answered. A person reads "Won't do" (the owner's word, 2026-12-23).
    Dropped,
    /// A drawer: no person takes part in it (issue 165).
    Agents,
    /// A drawer: a person's conversation, or a project, in which nothing happened lately.
    Quiet,
}

impl Shelf {
    pub const ALL: [Shelf; 12] = [
        Shelf::NeedsYou,
        Shelf::InFlight,
        Shelf::Open,
        Shelf::Scheduled,
        Shelf::Paused,
        Shelf::Conversation,
        Shelf::Done,
        Shelf::Failed,
        Shelf::Dismissed,
        Shelf::Dropped,
        Shelf::Agents,
        Shelf::Quiet,
    ];

    /// Whether it is shown without being asked for.
    pub fn is_now(self) -> bool {
        self <= Shelf::Conversation
    }

    /// Its name over a list, the same on every surface.
    pub fn name(self) -> &'static str {
        match self {
            Shelf::NeedsYou => "Needs you",
            Shelf::InFlight => "Working",
            Shelf::Open => "With you",
            Shelf::Scheduled => "Scheduled",
            Shelf::Paused => "Blocked or paused",
            Shelf::Conversation => "Conversations",
            Shelf::Done => "Done",
            Shelf::Failed => "Failed",
            Shelf::Dismissed => "Dismissed",
            Shelf::Dropped => crate::plan::DROP.name,
            Shelf::Agents => "Agents",
            Shelf::Quiet => "Quiet",
        }
    }

    /// What is in it, in a few words beside its name, the same on every surface (issue 164: "what is the difference between
    /// the two?").
    pub fn says(self) -> &'static str {
        match self {
            Shelf::NeedsYou => "it asks you something, or failed",
            Shelf::InFlight => {
                "it runs, waits on its own work, or starts as soon as a place is free"
            }
            Shelf::Open => "yours to do",
            Shelf::Scheduled => "it has a time",
            Shelf::Paused => "held, or blocked",
            Shelf::Conversation => "yours, with something in the last days",
            Shelf::Done => "what ended well, the newest first",
            Shelf::Failed => "what ended badly and asks nothing of you",
            Shelf::Dismissed => "failures you dismissed",
            Shelf::Dropped => "what was cancelled, or won\u{2019}t be done",
            Shelf::Agents => "conversations and tasks no person takes part in",
            Shelf::Quiet => "your conversations with nothing in the last days",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Shelf::NeedsYou => "needs_you",
            Shelf::InFlight => "in_flight",
            Shelf::Open => "open",
            Shelf::Scheduled => "scheduled",
            Shelf::Paused => "paused",
            Shelf::Conversation => "conversation",
            Shelf::Done => "done",
            Shelf::Failed => "failed",
            Shelf::Dismissed => "dismissed",
            Shelf::Dropped => "dropped",
            Shelf::Agents => "agents",
            Shelf::Quiet => "quiet",
        }
    }

    /// What a person types for it, one word: its name, plain.
    pub fn typed(self) -> &'static str {
        match self {
            Shelf::Dropped => "wont-do",
            s => s.as_str(),
        }
    }

    /// The shelf a person names: as it is shown, as it is typed, or as the wire says it.
    pub fn parse(s: &str) -> Option<Shelf> {
        let plain = |s: &str| {
            let s = s
                .trim()
                .to_ascii_lowercase()
                .replace(['\'', '\u{2019}'], "");
            s.replace([' ', '-'], "_")
        };
        let said = plain(s);
        let names = |x: &Shelf| [x.as_str(), x.typed(), x.name()].map(plain).contains(&said);
        Self::ALL.into_iter().find(names)
    }
}

/// How a thing ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Done,
    Failed,
    Dropped,
}

/// What the rule reads of one thing.
#[derive(Debug, Clone, Copy, Default)]
pub struct Facts {
    /// It asks the owner for something: a question, an approval, a failure he has not dismissed.
    pub asks: bool,
    /// It is told inside something else and is no line of its own: a run's own step, a job under a turn.
    pub part: bool,
    /// It is held, or blocked.
    pub held: bool,
    /// No person takes part in it (`Started::others`).
    pub agents: bool,
    pub ended: Option<End>,
    /// The owner dismissed its failure.
    pub dismissed: bool,
    /// It runs, or waits on its own calls and helpers.
    pub working: bool,
    /// It has a time at which something happens.
    pub scheduled: bool,
    /// It is planned work: a task's record that no run works on.
    pub planned: bool,
    /// A conversation, or a project: something that has no end of its own.
    pub standing: bool,
    /// The owner put it away: a retired conversation.
    pub retired: bool,
    /// Something happened in it within the setting's days (`[sessions] quiet_after_days`).
    pub lately: bool,
}

/// Where a thing with these facts is listed; none for what is told only inside something else. The first that holds:
/// what asks for the owner is never only in a drawer, so it is asked first.
pub fn shelf(f: &Facts) -> Option<Shelf> {
    if f.asks {
        return Some(Shelf::NeedsYou);
    }
    if f.part {
        return None;
    }
    if f.held && f.ended.is_none() {
        return Some(Shelf::Paused);
    }
    if f.agents {
        return Some(Shelf::Agents);
    }
    match f.ended {
        Some(End::Failed) if f.dismissed => return Some(Shelf::Dismissed),
        Some(End::Failed) => return Some(Shelf::Failed),
        Some(End::Dropped) => return Some(Shelf::Dropped),
        Some(End::Done) => return Some(Shelf::Done),
        None => {}
    }
    if f.working {
        return Some(Shelf::InFlight);
    }
    // A conversation with a wake is still a conversation: its wake has a line of its own.
    if f.scheduled && !f.standing {
        return Some(Shelf::Scheduled);
    }
    if f.planned {
        return Some(Shelf::Open);
    }
    match f.standing {
        true if f.retired => Some(Shelf::Quiet),
        true if f.lately || f.scheduled => Some(Shelf::Conversation),
        true => Some(Shelf::Quiet),
        false => None,
    }
}

/// The drawers that hold something, each with how many: what a row of drawers draws under a list of what is now.
pub fn drawers(of: impl IntoIterator<Item = Option<Shelf>>) -> Vec<(Shelf, usize)> {
    let at: Vec<Shelf> = of.into_iter().flatten().collect();
    (Shelf::ALL.into_iter().filter(|s| !s.is_now()))
        .map(|d| (d, at.iter().filter(|s| **s == d).count()))
        .filter(|(_, n)| *n > 0)
        .collect()
}

/// A project's: that of the most urgent thing under it that is shown now, else at rest.
pub fn of_project(ended: Option<End>, under: impl IntoIterator<Item = Shelf>) -> Shelf {
    match ended {
        Some(End::Done) => Shelf::Done,
        Some(End::Failed) => Shelf::Failed,
        Some(End::Dropped) => Shelf::Dropped,
        None => (under.into_iter().filter(|s| s.is_now()).min()).unwrap_or(Shelf::Quiet),
    }
}

/// The views a list draws with the drawers `show` open (none: what is now): each that is on one of those shelves or asks for
/// the owner, what stands above it, and what is told only inside it.
pub fn drawn(views: &[super::WorkView], show: &[Shelf]) -> Vec<super::WorkView> {
    use std::collections::{HashMap, HashSet};
    let by: HashMap<&str, &super::WorkView> = views.iter().map(|v| (v.id.as_str(), v)).collect();
    let on = |v: &super::WorkView| {
        v.shelf.is_some_and(|s| {
            s == Shelf::NeedsYou || show.contains(&s) || (show.is_empty() && s.is_now())
        })
    };
    let up = |v: &super::WorkView| v.parent.as_deref().and_then(|p| by.get(p).copied());
    let mut keep: HashSet<&str> = HashSet::new();
    for v in views {
        // Its own shelf, or that of the first thing above it that has one.
        let mut placed = Some(v);
        for _ in 0..32 {
            match placed {
                Some(x) if x.shelf.is_none() && x.parent.is_some() => placed = up(x),
                _ => break,
            }
        }
        // Nothing says where it is (an older daemon): it is shown.
        if !placed.is_none_or(|x| x.shelf.is_none() || on(x)) {
            continue;
        }
        let mut at = Some(v);
        for _ in 0..32 {
            let Some(x) = at else { break };
            if !keep.insert(x.id.as_str()) {
                break;
            }
            at = up(x);
        }
    }
    (views.iter())
        .filter(|v| keep.contains(v.id.as_str()))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A row of drawers holds what has something in it, in the drawers' order, and nothing that is shown now.
    #[test]
    fn a_row_of_drawers_counts_what_is_put_away() {
        let of = [
            Some(Shelf::Agents),
            None,
            Some(Shelf::Open),
            Some(Shelf::Done),
            Some(Shelf::Agents),
        ];
        assert_eq!(drawers(of), [(Shelf::Done, 1), (Shelf::Agents, 2)]);
        for s in Shelf::ALL {
            let said = s.says();
            assert!(
                !said.is_empty() && said.len() < 60 && !said.ends_with('.'),
                "{said}"
            );
        }
    }

    fn at(f: Facts) -> Option<Shelf> {
        shelf(&f)
    }

    /// Needs you, whoever started it and whatever else is true of it: nothing that waits for the owner is ever only in a
    /// drawer. Every combination of the other facts is tried.
    #[test]
    fn what_waits_for_him_is_never_in_a_drawer() {
        for n in 0..1024u32 {
            let b = |i: u32| n & (1 << i) != 0;
            for ended in [None, Some(End::Done), Some(End::Failed), Some(End::Dropped)] {
                let f = Facts {
                    asks: true,
                    part: b(0),
                    held: b(1),
                    agents: b(2),
                    ended,
                    dismissed: b(3),
                    working: b(4),
                    scheduled: b(5),
                    planned: b(6),
                    standing: b(7),
                    retired: b(8),
                    lately: b(9),
                };
                assert_eq!(at(f), Some(Shelf::NeedsYou), "{f:?}");
            }
        }
    }

    #[test]
    fn in_flight_runs_or_waits_on_its_own() {
        let f = Facts {
            working: true,
            ..Facts::default()
        };
        assert_eq!(at(f), Some(Shelf::InFlight));
        // A conversation in which a turn runs is in flight too.
        assert_eq!(
            at(Facts {
                standing: true,
                ..f
            }),
            Some(Shelf::InFlight)
        );
    }

    #[test]
    fn open_is_planned_and_not_started() {
        let f = Facts {
            planned: true,
            ..Facts::default()
        };
        assert_eq!(at(f), Some(Shelf::Open));
        // A run's own step is told on the run's card and nowhere else (issue 164).
        assert_eq!(at(Facts { part: true, ..f }), None);
    }

    #[test]
    fn scheduled_has_a_time() {
        let f = Facts {
            scheduled: true,
            ..Facts::default()
        };
        assert_eq!(at(f), Some(Shelf::Scheduled));
        // A planned task with a date is scheduled, not merely open.
        assert_eq!(at(Facts { planned: true, ..f }), Some(Shelf::Scheduled));
    }

    #[test]
    fn paused_is_held_or_blocked_and_shown_whoever_started_it() {
        let f = Facts {
            held: true,
            scheduled: true,
            ..Facts::default()
        };
        assert_eq!(at(f), Some(Shelf::Paused));
        assert_eq!(at(Facts { agents: true, ..f }), Some(Shelf::Paused));
        // What ended while it was held has ended.
        let over = Facts {
            ended: Some(End::Dropped),
            ..f
        };
        assert_eq!(at(over), Some(Shelf::Dropped));
    }

    #[test]
    fn a_persons_conversation_is_shown_while_something_happens_in_it_and_then_is_quiet() {
        let f = Facts {
            standing: true,
            lately: true,
            ..Facts::default()
        };
        assert_eq!(at(f), Some(Shelf::Conversation));
        assert_eq!(at(Facts { lately: false, ..f }), Some(Shelf::Quiet));
        // Scheduled work keeps it in sight; putting it away does not.
        let waits = Facts {
            lately: false,
            scheduled: true,
            ..f
        };
        assert_eq!(at(waits), Some(Shelf::Conversation));
        assert_eq!(at(Facts { retired: true, ..f }), Some(Shelf::Quiet));
    }

    #[test]
    fn what_ended_is_in_the_drawer_of_how_it_ended() {
        let f = |e| Facts {
            ended: Some(e),
            ..Facts::default()
        };
        assert_eq!(at(f(End::Done)), Some(Shelf::Done));
        assert_eq!(at(f(End::Dropped)), Some(Shelf::Dropped));
        assert_eq!(at(f(End::Failed)), Some(Shelf::Failed));
        let seen = Facts {
            dismissed: true,
            ..f(End::Failed)
        };
        assert_eq!(at(seen), Some(Shelf::Dismissed));
    }

    #[test]
    fn agents_have_a_drawer_of_their_own_at_any_state() {
        let f = Facts {
            agents: true,
            ..Facts::default()
        };
        for g in [
            Facts { working: true, ..f },
            Facts {
                standing: true,
                lately: true,
                ..f
            },
            Facts {
                ended: Some(End::Done),
                ..f
            },
        ] {
            assert_eq!(at(g), Some(Shelf::Agents), "{g:?}");
        }
    }

    #[test]
    fn a_project_is_as_urgent_as_what_is_under_it() {
        use Shelf::*;
        assert_eq!(of_project(None, [Done, Open, InFlight]), InFlight);
        assert_eq!(of_project(None, [Open, NeedsYou]), NeedsYou);
        assert_eq!(of_project(None, [Done, Agents]), Quiet);
        assert_eq!(of_project(None, []), Quiet);
        assert_eq!(of_project(Some(End::Done), [Open]), Shelf::Done);
    }

    /// What a list draws: what is now with what stands above it, a job inside its turn, and a drawer only when it is asked for.
    #[test]
    fn a_tree_is_drawn_by_the_shelf_of_each_view() {
        use crate::work::{WorkKind, WorkState};
        let v = |id: &str, parent: Option<&str>, shelf: Option<Shelf>| super::super::WorkView {
            id: id.into(),
            parent: parent.map(str::to_string),
            shelf,
            ..super::super::tests::view(WorkKind::Task, WorkState::Running, None)
        };
        let views = [
            v("his", None, Some(Shelf::Conversation)),
            v("run", Some("his"), Some(Shelf::InFlight)),
            v("job", Some("run"), None),
            v("over", Some("his"), Some(Shelf::Done)),
            v("theirs", None, Some(Shelf::Agents)),
            v("theirs_job", Some("theirs"), None),
            v("asks", Some("theirs2"), Some(Shelf::NeedsYou)),
            v("theirs2", None, Some(Shelf::Agents)),
        ];
        let ids = |show: &[Shelf]| -> Vec<String> {
            drawn(&views, show).into_iter().map(|v| v.id).collect()
        };
        assert_eq!(ids(&[]), ["his", "run", "job", "asks", "theirs2"]);
        assert_eq!(
            ids(&[Shelf::Agents]),
            ["theirs", "theirs_job", "asks", "theirs2"]
        );
        assert_eq!(ids(&[Shelf::Done]), ["his", "over", "asks", "theirs2"]);
    }

    #[test]
    fn a_name_reads_back_and_now_comes_before_the_drawers() {
        for s in Shelf::ALL {
            assert_eq!(Shelf::parse(s.as_str()), Some(s));
        }
        assert_eq!(Shelf::parse("Needs you"), Some(Shelf::NeedsYou));
        let now: Vec<Shelf> = Shelf::ALL.into_iter().filter(|s| s.is_now()).collect();
        assert_eq!(now, Shelf::ALL[..6]);
    }
}

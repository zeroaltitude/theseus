//! The table of stages, tried whole: every combination of the facts, every step, and the page written from both.

use super::*;

/// Every combination of what is read of a task, some tens of thousands.
fn every() -> Vec<StageFacts> {
    let at = || "Fri 25 Dec, 09:00".to_string();
    let runs = [
        None,
        Some(RunAt::Asks),
        Some(RunAt::Paused(at())),
        Some(RunAt::Works),
        Some(RunAt::Queued),
        Some(RunAt::Asleep(at())),
    ];
    let waits = [None, Some(None), Some(Some("failed"))];
    let left = [
        None,
        Some(Left::Needs("the key".into())),
        Some(Left::Unsaid),
        Some(Left::Stopped),
    ];
    let mut out = Vec::new();
    for state in TaskState::ALL {
        for run in &runs {
            for w in waits {
                for l in &left {
                    for whose in [ToDo::Unsaid, ToDo::His, ToDo::Theseus] {
                        for own in [None, Some(false), Some(true)] {
                            for due in [None, Some(false), Some(true)] {
                                for b in 0..128u32 {
                                    let on = |i: u32| b & (1 << i) != 0;
                                    out.push(StageFacts {
                                        state,
                                        why: at(),
                                        change_waits: on(0),
                                        run: run.clone(),
                                        held: on(1).then(|| "Harbour notes".into()),
                                        given: on(5)
                                            .then(|| "\u{201c}Paint the buoys\u{201d}".into()),
                                        waits: w.map(|dead: Option<&str>| Waits {
                                            title: "Chart".into(),
                                            dead: dead.map(Into::into),
                                        }),
                                        left: l.clone(),
                                        whose,
                                        first: on(2).then(|| "Shall Theseus do this?".into()),
                                        own: own.map(|left| ("Harbour notes".into(), left)),
                                        noted: on(6),
                                        due: due.map(|past| (at(), past)),
                                        turn: on(3).then(|| ("Harbour survey".into(), on(4))),
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    out
}

/// KEY: no task stands for ever. Whatever is true of it, it has one stage; what has not ended has something that moves it,
/// and a step out by it; what only he can move, and is not his own to do, asks him.
#[test]
fn whatever_is_true_of_a_task_something_moves_it() {
    let all = every();
    assert!(all.len() > 50_000, "{}", all.len());
    for f in &all {
        let why = Why::of(f);
        let v = why.view();
        assert_eq!(v.stage.has_ended(), f.state.is_closed(), "{f:?}");
        assert!(!v.line.is_empty() && !v.line.contains('\n'));
        assert!(
            v.line != Stage::Blocked.word(),
            "a block says what it waits for: {f:?}"
        );
        let Some(mover) = why.mover() else {
            assert!(v.stage.has_ended(), "nothing moves {why:?}");
            continue;
        };
        if v.asks {
            assert!(matches!(v.stage, Stage::Blocked | Stage::Failed), "{why:?}");
            assert!(
                !v.offers.is_empty(),
                "he is asked and can answer nothing: {why:?}"
            );
        }
        let who = match mover {
            Mover::He | Mover::HeIsAsked => Some(Who::Owner),
            Mover::Engine | Mover::Turn => Some(Who::Engine),
            _ => None,
        };
        let by = |s: &Step| match who {
            Some(w) => s.who.contains(&w),
            // Its run opens, then waits its turn: the same stage.
            None => s.who.is_empty() || s.who == ENGINE,
        };
        let out = STEPS
            .iter()
            .any(|s| s.from.contains(&v.stage) && s.to != [v.stage] && by(s));
        assert!(out, "nothing takes it out of {why:?}");
    }
}

/// KEY: the pill and the stage say one thing: what has ended reads so, what asks him waits for him or is stuck, and the line
/// of a chat is made of the same words.
#[test]
fn a_pill_says_what_the_stage_says() {
    for why in rows() {
        let (v, p) = (why.view(), why.pill());
        let ended = matches!(p, Pill::Done | Pill::WontDo) || why.stage() == Stage::Failed;
        assert_eq!(ended, v.stage.has_ended(), "{why:?}");
        let waits = matches!(p, Pill::WaitingForYou | Pill::Stuck);
        assert!(!v.asks || waits, "{why:?}");
        assert!(p != Pill::WaitingForYou || v.asks, "{why:?}");
        assert!(!v.beside.contains("nobody is on it"), "{why:?}");
        let told = matches!(why, Why::His | Why::DatePassed(_)) || v.line.contains(&v.beside);
        assert!(told, "{} / {}", v.line, v.beside);
    }
    assert_eq!(Why::Noted.line(), Pill::NotStarted.word());
}

/// Every stage is reached, and from every stage that has not ended an end is reached.
#[test]
fn every_stage_is_reached_and_ends() {
    let mut seen: Vec<Stage> = (STEPS.iter().filter(|s| s.from.is_empty()))
        .flat_map(|s| s.to)
        .copied()
        .collect();
    for _ in 0..Stage::ALL.len() {
        for s in STEPS {
            if s.from.iter().any(|f| seen.contains(f)) {
                seen.extend(s.to);
            }
        }
    }
    for s in Stage::ALL {
        assert!(seen.contains(&s), "nothing leads to {s:?}");
        if !s.has_ended() {
            assert!(may_step(Some(s), Stage::Done, Who::Owner), "{s:?}");
            assert!(may_step(Some(s), Stage::WontDo, Who::Owner), "{s:?}");
        }
    }
}

fn ends_or_paused(s: Stage) -> bool {
    s.has_ended() || s == Stage::Paused
}

/// KEY: he alone pauses, and he alone lets go; a conversation takes nothing that he holds.
#[test]
fn he_alone_pauses_and_resumes() {
    for s in Stage::ALL {
        for who in [Who::Theseus, Who::Engine] {
            assert!(s == Stage::Paused || !may_step(Some(s), Stage::Paused, who));
            let ends = s == Stage::Paused || s.has_ended();
            assert!(ends || !may_step(Some(Stage::Paused), s, who), "{s:?}");
        }
        // What he paused and what has ended is nobody's to take.
        let taken = may_step(Some(s), Stage::InProgress, Who::Theseus);
        assert_eq!(taken, !ends_or_paused(s), "{s:?}");
    }
    assert!(!may_step(None, Stage::Done, Who::Owner));
    assert!(!may_step(None, Stage::InProgress, Who::Owner));
}

/// A date is waited for, whoever's the task is; then it is somebody's move.
#[test]
fn a_date_that_comes_moves_the_task_on() {
    // Of a date: Theseus's and his wait for it, and what nobody said stands with him when it has come.
    let due = |whose, past| StageFacts {
        whose,
        due: Some(("Fri 25 Dec, 09:00".into(), past)),
        ..Default::default()
    };
    for (whose, before, after) in [
        (ToDo::Theseus, Stage::Scheduled, Stage::Ready),
        (ToDo::His, Stage::Scheduled, Stage::WithYou),
        (ToDo::Unsaid, Stage::Scheduled, Stage::WithYou),
    ] {
        assert_eq!(Why::of(&due(whose, false)).stage(), before);
        assert_eq!(Why::of(&due(whose, true)).stage(), after);
    }
}

/// KEY: what a project has Theseus take asks nobody whose it is, waits for its date all the same, and is never his own; where
/// the budget is used up the project says so, and not each of its tasks.
#[test]
fn a_projects_turn_asks_nothing() {
    let of = |whose, turn: Option<bool>, due: Option<bool>, first: bool| {
        Why::of(&StageFacts {
            whose,
            turn: turn.map(|b| ("Harbour survey".into(), b)),
            due: due.map(|past| ("Fri 25 Dec, 09:00".into(), past)),
            first: first.then(|| "Shall Theseus do this?".into()),
            ..Default::default()
        })
    };
    let turn = Why::Turn("Harbour survey".into());
    for whose in [ToDo::Unsaid, ToDo::Theseus] {
        assert_eq!(of(whose, Some(true), None, false), turn);
        assert!(matches!(
            of(whose, Some(true), Some(false), false),
            Why::Dated(_)
        ));
        let spent = of(whose, Some(false), None, false);
        assert_eq!(spent, Why::Spent("Harbour survey".into()));
        assert!(!spent.asks() && spent.stage() == Stage::Blocked);
    }
    assert_eq!(turn.stage(), Stage::Ready);
    assert!(!turn.asks());
    assert_eq!(of(ToDo::His, Some(true), None, false), Why::His);
    // A question that is his stays one.
    assert!(of(ToDo::Theseus, Some(true), None, true).asks());
}

/// KEY (build 318): whose a task is, is no question that waits for him: what he wrote and left open stands with him, and says
/// so; what Theseus wrote down for itself is Theseus's, wherever it hangs, and is no question at all.
#[test]
fn whose_it_is_never_waits_for_him() {
    for own in [None, Some(("Harbour notes".to_string(), true))] {
        for noted in [false, true] {
            let v = Why::of(&StageFacts {
                own: own.clone(),
                noted,
                ..Default::default()
            })
            .view();
            assert!(!v.asks, "{v:?}");
            assert_eq!(v.unsaid, !noted, "{v:?}");
            assert_eq!(v.stage == Stage::WithYou, !noted, "{v:?}");
            assert!(v.offers.contains(&StageOffer::Start) && v.offers.contains(&StageOffer::Drop));
        }
    }
}

// ---------------------------------------------------------------- the page

fn words(l: &[Stage]) -> String {
    l.iter().map(|s| s.word()).collect::<Vec<_>>().join(", ")
}

/// One of each reason, as the page lists them.
fn rows() -> Vec<Why> {
    let (chart, at) = ("Chart the moorings".to_string(), "Fri 25 Dec, 09:00");
    vec![
        Why::RunWorks,
        Why::Held("Harbour notes".into()),
        Why::With("\u{201c}Paint the buoys\u{201d}".into()),
        Why::OwnList("Harbour notes".into()),
        Why::Queued,
        Why::Starting,
        Why::Turn("Harbour survey".into()),
        Why::RunAsks,
        Why::ChangeWaits,
        Why::Marked,
        Why::WaitsFor(chart.clone()),
        Why::DeadWait(chart, DROP.past.into()),
        Why::Needs("the key to the boathouse".into()),
        Why::Stopped,
        Why::Back,
        Why::AsksFirst("Shall Theseus do this?".into()),
        Why::Unsaid,
        Why::Noted,
        Why::Spent("Harbour survey".into()),
        Why::Asleep(at.into()),
        Why::Dated(at.into()),
        Why::Paused("Fri 18 Dec".into()),
        Why::His,
        Why::DatePassed("Fri 18 Dec".into()),
        Why::Ended(Stage::Done, String::new()),
        Why::Ended(
            Stage::Failed,
            "the harbour's site did not answer, twice".into(),
        ),
        Why::Ended(Stage::WontDo, String::new()),
    ]
}

fn page() -> String {
    let mut out = String::from(
        "# The stages of a task\n\n\
         Written from `crates/theseus-protocol/src/stage.rs` by its test. Do not edit this file by hand: \
         `THESEUS_WRITE_DOCS=1` writes it.\n\n\
         How a task stands is worked out in one place from what is stored, and every surface shows that answer. Three families, \
         and nothing outside them: *working* goes on until it has ended, *waiting* names what ends the wait, *ended* stays as it \
         is unless it is opened again.\n\n\
         ## Where a task stands, and what moves it\n\n\
         | family | stage | its line | its pill | what moves it on |\n|---|---|---|---|---|\n",
    );
    for why in rows() {
        let family = match why.stage().family() {
            Family::Working => "Working",
            Family::Waiting => "Waiting",
            Family::Ended => "Ended",
        };
        let moves = why.mover().map_or("he opens it again", Mover::words);
        let (stage, line) = (why.stage().word(), why.line());
        let pill = why.pill().word();
        out.push_str(&format!(
            "| {family} | {stage} | {line} | {pill} | {moves} |\n"
        ));
    }
    out.push_str(
        "\nThe pill of what is at work says how far it is, where the record does: the first of Landing (the landings' book), \
         Testing (a job that builds or tests), In review (a check task), Live (the book again), Coding (its edits changed a \
         file of a git checkout).\n",
    );
    out.push_str(
        "\n## Every step\n\nWhat is not here cannot happen: the one place that changes what the owner plans refuses it.\n\n\
         | from | to | what fires it | whose act |\n|---|---|---|---|\n",
    );
    for s in STEPS {
        let from = match s.from {
            [] => "(new)".to_string(),
            f => words(f),
        };
        let who = match s.who {
            [] => "nobody's: it happens",
            [Who::Owner] => "his alone",
            [Who::Theseus] => "Theseus's",
            [Who::Engine] => "Theseus's engine: he is told of an end",
            _ => "his, or Theseus's for him, with Undo",
        };
        out.push_str(&format!(
            "| {from} | {} | {} | {who} |\n",
            words(s.to),
            s.by
        ));
    }
    out.push_str("\n## The picture\n\n```mermaid\nstateDiagram-v2\n");
    let id = |s: Stage| s.word().replace([' ', '\''], "");
    for (name, family) in [
        ("Working", Family::Working),
        ("Waiting", Family::Waiting),
        ("Ended", Family::Ended),
    ] {
        out.push_str(&format!("  state {name} {{\n"));
        for s in Stage::ALL.into_iter().filter(|s| s.family() == family) {
            out.push_str(&format!("    {}: {}\n", id(s), s.word()));
        }
        out.push_str("  }\n");
    }
    let mut drawn = std::collections::BTreeSet::new();
    for s in STEPS {
        for to in s.to {
            if s.from.is_empty() {
                drawn.insert(format!("  [*] --> {}\n", id(*to)));
            }
            for from in s.from.iter().filter(|f| *f != to) {
                drawn.insert(format!("  {} --> {}\n", id(*from), id(*to)));
            }
        }
    }
    out.extend(drawn);
    out.push_str("```\n");
    out
}

/// The page is what the table says.
#[test]
fn the_page_is_written_from_the_table() {
    let at = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/design/task-stages.md"
    );
    let text = page();
    if std::env::var_os("THESEUS_WRITE_DOCS").is_some() {
        std::fs::write(at, &text).unwrap();
    }
    let kept = std::fs::read_to_string(at).unwrap_or_default();
    assert!(
        kept == text,
        "docs/design/task-stages.md is not what the table says: run this test with THESEUS_WRITE_DOCS=1"
    );
}

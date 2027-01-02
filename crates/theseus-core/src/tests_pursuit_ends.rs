//! The pursuit to its end (branch 333), through a whole core with a stand-in model: it sleeps while its builder works, a review that
//! sends the work back is no end and never reads as done, and `done` is refused until the review is answered and main holds the
//! commit; and the seventh of a conversation waits in line.

use serde_json::json;
use theseus_kernel::ExecState;
use theseus_protocol::tasks::TaskEvidence;
use theseus_protocol::work::WorkState;

use crate::provider::{ProviderRequest, Scripted};
use crate::pursuit::{self, Pursuit, State, LOOK_MS};
use crate::task_graph::TaskState;
use crate::test_support::{until_within, ClockPin};
use crate::tests_promise_guard::{answered, first_user, last_user, rig_parts, Rig};
use crate::tests_pursuit::{cli, landed, lines, pursuits, said_yes, view_lines, COMMIT, YES};

const BRIEF: &str = "TASKBRIEF Build the tide card for the Wrenfield lane, and see it landed.";
const QUOTE: &str = "the tide card for the Wrenfield lane in four items";

fn task(id: &str, brief: &str, more: serde_json::Value) -> Scripted {
    let mut call = json!({"brief": brief, "title": brief, "budget_usd": 0.5, "fidelity_ack": true,
        "arrangement": {"pieces": [{"quote": "the tide card for the Wrenfield lane", "role": "objective"}]}});
    for (k, v) in more.as_object().unwrap() {
        call[k] = v.clone();
    }
    Scripted::tools("Starting it.", &[(id, "task_create", call)])
}

/// The pursuit's turns, by how often it has spoken: a builder, a review, a close that is too early, a look at the mends, a close
/// that names a commit main does not hold, and the end.
fn pursues(req: &ProviderRequest) -> Scripted {
    let said = (req.messages.iter())
        .filter(|m| m["role"] == "assistant")
        .count();
    let all = serde_json::to_string(&req.messages).unwrap();
    let builder = || {
        let (_, after) = all.split_once("Started task ").expect("the builder's id");
        after.chars().take(6).collect::<String>()
    };
    let close = |n: usize, commit: &str| {
        let lines = view_lines(req);
        let own = lines.iter().find(|(_, t, ..)| t == "Tide card").unwrap();
        let call = json!({"id": own.0, "version": own.3, "outcome": "done", "evidence": [{"identity": commit}]});
        Scripted::tools(
            "Closing it.",
            &[(&format!("t_close{n}"), "task_close", call)],
        )
    };
    let review = |n: &str| {
        let more = json!({"check_of": builder(), "review_of": "feat/tide"});
        task(&format!("t_review{n}"), &format!("REVIEWBRIEF {n}"), more)
    };
    match said {
        0 => task("t_build", "BUILDBRIEF", json!({})),
        2 => review("one"),
        4 => close(1, COMMIT),
        5 => review("two"),
        7 => close(2, "commit:deadbeef"),
        8 => close(3, COMMIT),
        9 => Scripted::text("The tide card is landed."),
        _ => Scripted::text("It works on it; I wait for its report."),
    }
}

fn script(req: &ProviderRequest, mode: &str) -> Scripted {
    let (first, last) = (first_user(req), last_user(req));
    let verdict = |v: &str, to_pass: serde_json::Value| {
        let form = json!({"verdict": v, "reasons": ["read whole"], "to_pass": to_pass});
        Scripted::tools(
            "",
            &[(&format!("v_{}", req.messages.len()), "verdict_give", form)],
        )
    };
    let asked = answered(req);
    match asked.as_deref() {
        _ if first.contains("BUILDBRIEF") => match (asked, last.contains("⏰ wake")) {
            (None, false) => {
                let wake = json!({"after": "2h", "note": "the build is over"});
                Scripted::tools("Building.", &[("w_build", "wake_at", wake)])
            }
            (None, true) => Scripted::text("Built: the tide card is on its branch."),
            _ => Scripted::text("It builds."),
        },
        // A role reads the pursuit's own brief too, as its objective.
        _ if first.contains("WRITEBRIEF") => Scripted::text("The tide card is written."),
        // The first fail says nothing of what would earn a pass, and is not taken.
        None if first.contains("REVIEWBRIEF one") => verdict("fail", json!([])),
        Some("v_1") if first.contains("REVIEWBRIEF one") => verdict(
            "fail",
            json!(["card.rs: say the ebb too; test the_ebb_is_said"]),
        ),
        None if first.contains("REVIEWBRIEF two") => verdict("pass", json!([])),
        _ if first.contains("REVIEWBRIEF one") => Scripted::text("The ebb is missing."),
        _ if first.contains("REVIEWBRIEF two") => Scripted::text("The mend holds."),
        _ if first.contains("TASKBRIEF") && mode == "sleep" => Scripted::text("Looking at it."),
        None if first.contains("TASKBRIEF") && mode == "card" => {
            let ask = json!({"question": "Shall I land the tide card?", "options": [{"label": "Yes"}, {"label": "No"}]});
            Scripted::tools("", &[("t_ask", "owner_ask", ask)])
        }
        _ if first.contains("TASKBRIEF") && mode == "card" => Scripted::text("Asked."),
        None if first.contains("TASKBRIEF") && mode == "panel" => {
            let asks = json!({"pieces": [{"quote": "the tide card for the Wrenfield lane", "role": "objective"}]});
            let roles = json!([{"name": "writer", "brief": "WRITEBRIEF", "arrangement": asks}, {"name": "reviewer", "brief": "REVIEWBRIEF one", "check_of": "writer"}]);
            let panel = json!({"title": "Tide", "rounds": 1, "roles": roles});
            Scripted::tools("", &[("t_panel", "task_panel", panel)])
        }
        Some(_) if first.contains("TASKBRIEF") && mode == "panel" => {
            let all = serde_json::to_string(req.messages.last().unwrap()).unwrap();
            let id = all
                .split("pnl_")
                .nth(1)
                .filter(|_| !all.contains(" ended: "));
            let Some(id) = id else {
                return Scripted::text("The panel is over.");
            };
            let id: String = id.chars().take_while(char::is_ascii_alphanumeric).collect();
            let call = json!({"panel": format!("pnl_{id}")});
            Scripted::tools(
                "",
                &[(&format!("t_{}", req.messages.len()), "task_panel", call)],
            )
        }
        _ if first.contains("TASKBRIEF") => pursues(req),
        Some(_) => Scripted::text("It is under way."),
        None if last.contains("PROPOSAL") => Scripted::text(crate::tests_pursuit::PROPOSAL),
        None => {
            let call = json!({"brief": BRIEF, "title": "Tide card", "pursue": true, "approval": YES, "fidelity_ack": true,
                "lane": "/lanes/that-are-gone/tide on feat/tide",
                "arrangement": {"pieces": [{"quote": QUOTE, "role": "objective"}]}});
            Scripted::tools("Opening it.", &[("t_open", "task_create", call)])
        }
    }
}

fn now(r: &Rig, p: &Pursuit) -> Pursuit {
    pursuit::read(&r.core.store, &p.session).unwrap().unwrap()
}

/// Everything its session's nodes say.
fn read(r: &Rig, session: &str) -> String {
    let nodes = r.core.store.session_nodes(session).unwrap();
    let text = |n: &crate::node::Node| serde_json::to_string(&n.body).unwrap();
    nodes.iter().map(|(_, n)| text(n)).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn it_waits_for_its_builder_and_ends_when_main_holds_what_a_review_sent_back() {
    let _clock = ClockPin;
    let r = rig_parts(script, true, |_| {}, |_| {});
    landed(&r);
    said_yes(&r, "loop").await;
    let p = pursuits(&r).pop().unwrap();
    let exec = |id: &str| r.core.kernel.execution(id).unwrap().unwrap();
    // The builder works: the pursuit sleeps, and the turn that started it is no idle one.
    until_within("the pursuit sleeps and its builder waits", 30, || {
        let kids = r.core.kernel.tasks(Some(&p.execution)).unwrap();
        now(&r, &p).turns == 1 && kids.iter().any(|k| k.state == ExecState::Waiting)
    })
    .await;
    let (at, builder) = (
        r.core.kernel.now_ms(),
        r.core.kernel.tasks(Some(&p.execution)).unwrap().remove(0),
    );
    assert!(
        builder.wake_parent,
        "its report wakes the pursuit, asked for or not"
    );
    let wakes = exec(&p.execution).wakes;
    assert_eq!(wakes.len(), 1);
    assert!(wakes[0].due_at_ms > at + LOOK_MS - 60_000, "{wakes:?}");
    assert_eq!(now(&r, &p).idle, 0);
    // Its report wakes the pursuit, which goes on by itself to the end.
    r.fire(exec(&builder.id).wakes[0].due_at_ms).await;
    until_within("the pursuit ends", 60, || !now(&r, &p).is_open()).await;
    assert_eq!(
        now(&r, &p).ended.as_deref(),
        Some("done"),
        "{}",
        read(&r, &p.session)
    );
    let all = read(&r, &p.session);
    for words in [
        "sent the work back. Mend what is open",
        "main does not hold deadbeef",
        "What would earn a pass",
        "the_ebb_is_said",
    ] {
        assert!(all.contains(words), "{words} in {all}");
    }
    // The review that failed reads as sent back with its round, and nowhere as done.
    let kids = r.core.kernel.tasks(Some(&p.execution)).unwrap();
    let back: Vec<_> = (kids.iter())
        .filter(|k| theseus_protocol::sent_back(k.ended_reason.as_deref()))
        .collect();
    assert_eq!((kids.len(), back.len()), (3, 1));
    let words = "sent back, round 1: 1 thing to mend";
    assert_eq!(back[0].ended_reason.as_deref(), Some(words));
    assert!(read(&r, &back[0].session_id).contains("A fail says in `to_pass`"));
    let of = crate::task_graph::of_session(&back[0].session_id);
    let record = crate::task_graph::get(&r.core.store, &of).unwrap().unwrap();
    assert_eq!(record.state, TaskState::Failed);
    let view = r.core.work_view(&back[0].id).expect("its view");
    assert_eq!(
        (view.state, view.sent_back()),
        (WorkState::Failed, Some(words))
    );
    assert_eq!(view.attention.label, words);
    assert_eq!(
        view.attention.level,
        theseus_protocol::Level::Idle,
        "it asks him nothing"
    );
    let asked = crate::test_support::rows_100k(&r.core, "pursuit.asked");
    assert!(asked.is_empty(), "{asked:?}");
}

/// What `done` needs, one by one: work that is no code needs no commit, a commit that a clone's main holds is enough, and a
/// review nobody can repeat is answered in words.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn done_is_main_or_a_card_he_answered() {
    let r = rig_parts(script, true, |_| {}, |_| {});
    said_yes(&r, "card").await;
    let mut p = pursuits(&r).pop().unwrap();
    let says = |identity: &str| {
        let e = json!({"identity": identity, "by": "t", "at_ms": 1, "note": "the ebb is said now"});
        vec![serde_json::from_value::<TaskEvidence>(e).unwrap()]
    };
    let owed = |p: &Pursuit, e: &str| {
        crate::pursuit_end::owed((&r.core.store, &r.core.kernel), p, None, &says(e))
    };
    let why = owed(&p, "written and checked").unwrap_err();
    assert!(why.contains("nothing says that main holds it"), "{why}");
    let dir = crate::scratch::tempdir();
    p.lane = Some(dir.path().display().to_string());
    assert_eq!(
        owed(&p, "written and checked"),
        Ok(()),
        "no checkout: no code"
    );
    let git = |args: &[&str]| {
        let who = [
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ];
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir.path())
            .args(who)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
        format!("commit:{}", String::from_utf8(out.stdout).unwrap().trim())
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["commit", "-q", "--allow-empty", "-m", "one"]);
    let first = git(&["rev-parse", "HEAD"]);
    git(&["checkout", "-q", "-b", "feat/tide"]);
    git(&["commit", "-q", "--allow-empty", "-m", "two"]);
    let second = git(&["rev-parse", "HEAD"]);
    assert!(owed(&p, "written and checked").is_err());
    assert!(owed(&p, &second)
        .unwrap_err()
        .contains("main does not hold"));
    git(&["branch", "-f", "main", "feat/tide"]);
    assert_eq!((owed(&p, &first), owed(&p, &second)), (Ok(()), Ok(())));
    // His to land: only once he has answered the card about it.
    p.lane = Some("/lanes/that-are-gone/tide".into());
    let pending = || r.core.kernel.pending_confirms().unwrap();
    until_within("the question", 30, || !pending().is_empty()).await;
    assert!(
        owed(&p, "card:land the tide card").is_err(),
        "not answered yet"
    );
    let id = pending().remove(0).correlation_id;
    crate::tests_ask::answer_from_cli(&r.core, &id, "choice:0").await;
    assert_eq!(owed(&p, "card:Land the tide card"), Ok(()));
    assert!(owed(&p, "card:paint the reef").is_err(), "another question");
}

/// A panel in a pursuit opens its reviewer, whose round is the panel's own: nobody can name its work in `review_of`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pursuits_panel_opens_its_reviewer() {
    // `task.panel` is offered where the tools menu is.
    let menu = |cfg: &mut crate::Config| {
        cfg.tools.defer.enabled = true;
        (cfg.tools.defer.always_loaded).extend(["tasks", "helpers"].map(String::from));
    };
    let r = rig_parts(script, true, menu, |_| {});
    said_yes(&r, "panel").await;
    let p = pursuits(&r).pop().unwrap();
    let kids = || r.core.kernel.tasks(Some(&p.execution)).unwrap();
    until_within("the pursuit's turn ends", 30, || now(&r, &p).turns == 1).await;
    assert_eq!(kids().len(), 2, "{}", read(&r, &p.session));
    let back =
        |k: &theseus_kernel::Execution| theseus_protocol::sent_back(k.ended_reason.as_deref());
    assert_eq!(kids().iter().filter(|k| back(k)).count(), 1, "{:?}", kids());
    assert!(!read(&r, &p.session).contains("could not start"));
}

/// He cancels the builder: its orchestrator takes a turn at once and reads it, hours before its next look. Held, or cancelled
/// with what is under it, it takes none.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cancelled_builder_wakes_its_pursuit_unless_it_is_held_or_goes_too() {
    for how in ["builder", "held", "paused", "all"] {
        let r = rig_parts(script, true, |_| {}, |_| {});
        let (sid, _) = said_yes(&r, "loop").await;
        let p = pursuits(&r).pop().unwrap();
        let exec = |id: &str| r.core.kernel.execution(id).unwrap().unwrap();
        let kids = || r.core.kernel.tasks(Some(&p.execution)).unwrap();
        until_within("the pursuit sleeps and its builder waits", 30, || {
            now(&r, &p).turns == 1 && kids().iter().any(|k| k.state == ExecState::Waiting)
        })
        .await;
        let builder = kids().remove(0).id;
        let parent = crate::tests_tasks::parent_exec(&r.core, &sid).id;
        match how {
            "builder" => {
                r.core.cancel_execution(&builder, "him").await.unwrap();
                until_within("its turn", 30, || exec(&p.execution).turns > 1).await;
                until_within("it reads the cancel", 30, || {
                    read(&r, &p.session).contains("cancelled by him")
                })
                .await;
                continue;
            }
            "held" => {
                let said = r.core.steer_words("pause everything", &cli()).await;
                assert!(said.unwrap().contains("Everything is paused"));
                r.core.cancel_execution(&builder, "him").await.unwrap();
                assert_eq!(exec(&p.execution).state, ExecState::Waiting);
                assert_eq!(exec(&p.execution).turns, 1);
                // He lets everything go on: it reads at once what ended meanwhile.
                r.core.steer_words("resume", &cli()).await.unwrap();
                until_within("its turn", 30, || exec(&p.execution).turns > 1).await;
                continue;
            }
            "paused" => {
                // The same where he pauses it alone.
                r.core.task_hold(&p.session, true, &cli()).unwrap();
                r.core.cancel_execution(&builder, "him").await.unwrap();
                assert_eq!(exec(&p.execution).turns, 1);
                r.core.task_hold(&p.session, false, &cli()).unwrap();
                until_within("its turn", 30, || exec(&p.execution).turns > 1).await;
                continue;
            }
            _ => {
                let mut ended = vec![];
                r.core
                    .cancel_tasks_under(&parent, "him", &mut ended)
                    .await
                    .unwrap();
                assert_eq!(ended, [builder, p.execution.clone()]);
                assert_eq!(exec(&p.execution).state, ExecState::Cancelled);
            }
        }
        assert_eq!(exec(&p.execution).turns, 1, "{how}");
        let woken = crate::test_support::rows_100k(&r.core, "execution.queued");
        let mut his = woken
            .iter()
            .filter(|w| w["execution_id"] == p.execution.as_str());
        assert!(!his.any(|w| w["why"] == "report"), "{how}: {woken:?}");
    }
}

/// Two pieces were sent back: an answer for one is none for the other, and the refusal names both.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_piece_that_was_sent_back_is_answered() {
    let r = rig_parts(script, false, |_| {}, |_| {});
    said_yes(&r, "sleep").await;
    let mut p = pursuits(&r).pop().unwrap();
    p.lane = None;
    let k = &r.core.kernel;
    let [reef, sails] = ["reef", "sails"].map(|work| {
        let (how, id) = (theseus_kernel::Opening::default(), format!("act_{work}1"));
        let t = k
            .open_task_owned(&p.execution, &id, 100_000, how, |_| Ok(vec![]))
            .unwrap()
            .task;
        k.cancel_execution(&t.id, "t").unwrap();
        crate::pursuit_end::tests::reviewed(&r.core.store, &t.session_id, work, "fail");
        crate::task::short(&t.session_id)
    });
    let owed = |of: &[&String]| {
        let one = |id: &&String| {
            let e = json!({"identity": format!("answers:{id}"), "by": "t", "at_ms": 1, "note": "mended"});
            serde_json::from_value::<TaskEvidence>(e).unwrap()
        };
        let all: Vec<_> = of.iter().map(one).collect();
        crate::pursuit_end::owed((&r.core.store, k), &p, None, &all)
    };
    for some in [&[][..], &[&reef], &[&sails]] {
        let why = owed(some).unwrap_err();
        assert!(why.contains(&reef) && why.contains(&sails), "{why}");
    }
    assert_eq!(owed(&[&reef, &sails]), Ok(()));
}

/// He paused one and six others began: as he lets it go on it stays held, in line, says so, and goes on when one of them ends. A new
/// pause takes it out of the line.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_paused_one_goes_on_only_when_there_is_room() {
    let r = rig_parts(script, true, |_| {}, |_| {});
    let (sid, _) = said_yes(&r, "loop").await;
    let p = pursuits(&r).pop().unwrap();
    let kids = || r.core.kernel.tasks(Some(&p.execution)).unwrap();
    until_within("the pursuit sleeps and its builder waits", 30, || {
        now(&r, &p).turns == 1 && kids().iter().any(|k| k.state == ExecState::Waiting)
    })
    .await;
    let hold = |on| r.core.task_hold(&p.session, on, &cli()).unwrap();
    let held = || r.core.runner.task_paused(&p.session);
    hold(true);
    let mut others = at_work(&r, &sid);
    let went = hold(false);
    assert!(
        went.paused && went.said.is_some() && held() && now(&r, &p).resumes,
        "{went:?}"
    );
    let last = || lines(&r).pop().unwrap()["text"].to_string();
    assert!(last().contains("in line"), "{}", last());
    hold(true);
    assert!(!now(&r, &p).resumes, "paused again, it is in no line");
    hold(false);
    r.core.pursuits_in_line();
    assert!(held());
    others[0].state = State::Ended;
    r.core.store.append(&[others[0].record().unwrap()]).unwrap();
    r.core.pursuits_in_line();
    assert!(!held() && !now(&r, &p).resumes);
    assert!(last().contains("going on"), "{}", last());
}

/// As many at work in the conversation `sid` as there may be, by their records alone.
fn at_work(r: &Rig, sid: &str) -> Vec<Pursuit> {
    let others: Vec<Pursuit> = (0..pursuit::MAX_OPEN_HERE)
        .map(|n| Pursuit {
            session: format!("ses_other{n}"),
            conversation: sid.into(),
            title: format!("Reef {n}"),
            ..Default::default()
        })
        .collect();
    for o in &others {
        r.core.store.append(&[o.record().unwrap()]).unwrap();
    }
    others
}

/// Six at work in the conversation: the seventh is not refused. It waits in line, takes no turn, and starts when one ends.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_seventh_waits_in_line_and_starts_when_one_ends() {
    let r = rig_parts(script, true, |_| {}, |_| {});
    let sid = r.owners();
    let mut others = at_work(&r, &sid);
    r.turn(&sid, "plain", "PROPOSAL for the tide card?").await;
    let (_, _) = r.turn(&sid, "sleep", YES).await;
    let p = pursuits(&r)
        .into_iter()
        .find(|p| p.title == "Tide card")
        .unwrap();
    assert_eq!(p.state, State::Queued);
    assert!(read(&r, &sid).contains("This one starts by itself when another ends"));
    r.core.pursuits_in_line();
    let exec = || r.core.kernel.execution(&p.execution).unwrap().unwrap();
    assert_eq!((now(&r, &p).state, exec().turns), (State::Queued, 0));
    let view = r.core.work_view(&p.execution).expect("its view");
    assert!(
        view.attention.label.starts_with("in line"),
        "{}",
        view.attention.label
    );
    others[0].state = State::Ended;
    r.core.store.append(&[others[0].record().unwrap()]).unwrap();
    r.core.pursuits_in_line();
    assert_eq!(now(&r, &p).state, State::InProgress);
    let said = lines(&r).pop().unwrap()["text"].to_string();
    assert!(
        said.contains("pursuing it on your yes") && said.contains("$4.00"),
        "{said}"
    );
    until_within("its first turn", 30, || now(&r, &p).turns == 1).await;
}

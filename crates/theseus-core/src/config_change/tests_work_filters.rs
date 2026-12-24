//! `look.work`'s filters and its `digest` part, played through the whole core (the data-gap plan, G8 and G10): a
//! search of the tasks (`words`, `since`, `ended`), the projects with `all` and `id`, a routine's cost and runs,
//! the digest since a time, the wall that stays, and `config.history`'s `since`. All words invented.

use serde_json::json;
use theseus_protocol::SessionKind;

use super::tests::{rig, rig_knowing, Rig};
use super::tests_work_global::{conversation, latest, said, task};
use crate::node::ResultStatus;
use crate::session::SessionRecord;

/// The owner's turn's answer to a call that is refused, in the look's words.
async fn refused(r: &Rig, sid: &str, input: serde_json::Value) -> String {
    r.turn_with("look_work", sid, input).await;
    let (status, text) = latest(r, sid);
    assert_ne!(status, ResultStatus::Ok, "{text}");
    text
}

/// `words`, `ended` and `since` search every task: a task is found by a word of its title wherever it was started,
/// `ended` keeps the ended or the open, a `since` in the future finds none, and the words of another conversation
/// stay marked.
#[tokio::test(flavor = "multi_thread")]
async fn the_tasks_part_searches_every_task() {
    let r = rig();
    let (here, other) = (conversation(&r).await, conversation(&r).await);
    let reef = task(&r, &other, "Chart the outer reef", None);
    task(&r, &other, "Mend the lamp", None);
    task(&r, &here, "Sort the reef charts", None);
    r.core
        .task_cancel_by(&reef.session_id, "test")
        .await
        .unwrap();
    // Words: all of them must appear, in any case.
    let by_words = said(&r, &here, json!({"what": ["tasks"], "words": "REEF"})).await;
    assert!(by_words.contains("words \"REEF\""), "{by_words}");
    assert!(by_words.contains("2 found, newest first."), "{by_words}");
    assert!(
        by_words.contains("Chart the outer reef") && by_words.contains("Sort the reef charts"),
        "{by_words}"
    );
    assert!(!by_words.contains("Mend the lamp"), "{by_words}");
    assert!(
        by_words.contains("Words from other conversations") && by_words.contains("· from "),
        "another conversation's words are marked and say where: {by_words}"
    );
    let both = said(&r, &here, json!({"what": ["tasks"], "words": "reef chart"})).await;
    assert!(both.contains("2 found"), "{both}");
    let none = said(&r, &here, json!({"what": ["tasks"], "words": "reef lamp"})).await;
    assert!(none.contains("none match"), "{none}");
    // Ended, and not ended.
    let ended = said(&r, &here, json!({"what": ["tasks"], "ended": true})).await;
    assert!(ended.contains("Chart the outer reef"), "{ended}");
    assert!(
        !ended.contains("Mend the lamp") && !ended.contains("Sort the reef charts"),
        "{ended}"
    );
    assert!(ended.contains("(ended):"), "the search says it: {ended}");
    let open = said(&r, &here, json!({"what": ["tasks"], "ended": false})).await;
    assert!(
        open.contains("Mend the lamp") && !open.contains("Chart the outer reef"),
        "{open}"
    );
    assert!(open.contains("not ended"), "{open}");
    // Since: a day back finds all three, a time in the far future none.
    let day = said(&r, &here, json!({"what": ["tasks"], "since": "1d"})).await;
    assert!(day.contains("3 found") && day.contains("since "), "{day}");
    let later = said(&r, &here, json!({"what": ["tasks"], "since": "2999-01-01"})).await;
    assert!(later.contains("none match"), "{later}");
    // `scope: here` searches this conversation's alone.
    let alone = said(
        &r,
        &here,
        json!({"what": ["tasks"], "words": "reef", "scope": "here"}),
    )
    .await;
    assert!(
        alone.contains("Sort the reef charts") && !alone.contains("Chart the outer reef"),
        "{alone}"
    );
}

/// More tasks than a search lists are counted and the search says how to narrow it; the plain part is as it was.
#[tokio::test(flavor = "multi_thread")]
async fn a_search_lists_a_bounded_number_and_says_there_are_more() {
    let r = rig();
    let here = conversation(&r).await;
    for i in 0..18 {
        task(&r, &here, &format!("Chart reef number {i:02}"), None);
    }
    let text = said(&r, &here, json!({"what": ["tasks"], "words": "reef"})).await;
    assert!(text.contains("the newest 15 found"), "{text}");
    assert!(text.contains("more match, not listed here"), "{text}");
    assert!(text.contains("Chart reef number 17"), "{text}");
    assert!(!text.contains("Chart reef number 00"), "{text}");
    // No filter: the plain part, with the cap it always had.
    let plain = said(&r, &here, json!({"what": ["tasks"]})).await;
    assert!(plain.contains("Tasks (18 in all):"), "{plain}");
    assert!(
        plain.contains("… and 8 more older tasks not listed here"),
        "{plain}"
    );
}

/// A filter given without its part reads that part (issue: each was refused as invalid input); an unreadable
/// `since` is refused in the look's words, and reads nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_filter_without_its_part_reads_it() {
    let r = rig();
    let here = conversation(&r).await;
    task(&r, &here, "Chart the outer reef", None);
    let text = said(&r, &here, json!({"words": "reef"})).await;
    assert!(text.contains("Chart the outer reef"), "{text}");
    let text = said(&r, &here, json!({"what": ["tasks"], "words": " "})).await;
    assert!(text.contains("Chart the outer reef"), "{text}");
    // `since` for this conversation alone is its tasks': the digest is tied to none, and would say only that.
    let text = said(&r, &here, json!({"scope": "here", "since": "1d"})).await;
    assert!(text.contains("Chart the outer reef"), "{text}");
    assert!(!text.contains("not tied to one conversation"), "{text}");
    let text = refused(&r, &here, json!({"what": ["tasks"], "since": "whenever"})).await;
    assert!(text.contains("`since` is a duration"), "{text}");
}

/// A project: `all` lists the closed ones too, which the plain part does not, and `id` gives one with its
/// objective, what is under it and the tasks involved.
#[tokio::test(flavor = "multi_thread")]
async fn the_projects_part_lists_closed_ones_and_shows_one() {
    let r = rig();
    let here = conversation(&r).await;
    let make = |title: &str| {
        serde_json::from_value(json!({
            "title": title, "objective": "Chart every mooring",
            "acceptance": ["every mooring has a depth", "the chart is kept"],
            "milestones": [{"title": "Outer harbour", "due": "in 30d"}],
            "review": "none"
        }))
        .unwrap()
    };
    let open = r
        .core
        .project_create(&make("Harbour survey"), "the CLI")
        .unwrap();
    let closed = r
        .core
        .project_create(&make("Lighthouse repaint"), "the CLI")
        .unwrap();
    let id = open.project.id.clone();
    r.core
        .project_close(
            &serde_json::from_value(json!({"project": closed.project.id, "how": "dropped"}))
                .unwrap(),
            "the CLI",
        )
        .await
        .unwrap();
    let plain = said(&r, &here, json!({"what": ["projects"]})).await;
    assert!(
        plain.contains("Harbour survey") && !plain.contains("Lighthouse repaint"),
        "{plain}"
    );
    let all = said(&r, &here, json!({"what": ["projects"], "all": true})).await;
    assert!(all.contains("Projects (2, open and closed)."), "{all}");
    assert!(
        all.contains("Harbour survey")
            && all.contains("Lighthouse repaint")
            && all.contains("abandoned"),
        "{all}"
    );
    // One project, by the end of its id.
    let short = &id[id.len() - 6..];
    let one = said(&r, &here, json!({"what": ["projects"], "id": short})).await;
    assert!(one.starts_with("Project. Titles given as data"), "{one}");
    for part in [
        "Harbour survey",
        "Objective: Chart every mooring",
        "Done when: every mooring has a depth",
        "Done when: the chart is kept",
        "Under it (1):",
        "milestone",
        "Outer harbour",
        "due ",
    ] {
        assert!(one.contains(part), "{part} in {one}");
    }
    assert!(!one.contains("Lighthouse repaint"), "{one}");
    // A name that is no project says so, and reads nothing else.
    let none = said(
        &r,
        &here,
        json!({"what": ["projects"], "id": "nosuchproject"}),
    )
    .await;
    assert!(none.starts_with("Project: "), "{none}");
    assert!(!none.contains("Harbour survey"), "{none}");
}

/// A routine's line says what it has spent this month, and `routine` gives its runs, each with its cost; a
/// routine that has not run says so, and a name that is no routine says so.
#[tokio::test(flavor = "multi_thread")]
async fn a_routine_gives_its_cost_and_its_runs() {
    let r = rig();
    let here = conversation(&r).await;
    let routine = r
        .core
        .routine_create(
            &serde_json::from_value(json!({
                "title": "Tide check", "schedule": "weekdays 08:00", "brief": "Read the tides."
            }))
            .unwrap(),
            "the CLI",
        )
        .unwrap()
        .routine;
    let list = said(&r, &here, json!({"what": ["routines"]})).await;
    assert!(list.contains("Tide check"), "{list}");
    assert!(
        list.contains(" this month, $") && list.contains(" a run at most"),
        "the line carries the routine's cost: {list}"
    );
    let none = said(
        &r,
        &here,
        json!({"what": ["routines"], "routine": &routine.short}),
    )
    .await;
    assert!(none.starts_with("Routine. "), "{none}");
    assert!(
        none.contains("Tide check") && none.contains("It has not run yet."),
        "{none}"
    );
    let run = task(&r, &routine.id, "Tide check run", None);
    let one = said(
        &r,
        &here,
        json!({"what": ["routines"], "routine": &routine.short, "runs": 3}),
    )
    .await;
    assert!(one.contains("Its last 1 of "), "{one}");
    assert!(
        one.contains(&format!("- {}", crate::task::short(&run.session_id))),
        "{one}"
    );
    assert!(one.contains("these cost $0.00"), "{one}");
    let missing = said(
        &r,
        &here,
        json!({"what": ["routines"], "routine": "zzzzzz"}),
    )
    .await;
    assert!(
        missing.contains("no routine is named `zzzzzz`"),
        "{missing}"
    );
}

/// The digest part: what ended since a time, in the command's words, from the same daemon read; it is not in the
/// default parts; it never moves where the owner last looked; and `scope: here` says it is not tied to one
/// conversation.
#[tokio::test(flavor = "multi_thread")]
async fn the_digest_part_reads_what_changed_and_never_records_a_look() {
    let r = rig();
    let here = conversation(&r).await;
    let t = task(&r, &here, "Chart the outer reef", None);
    r.core.task_cancel_by(&t.session_id, "test").await.unwrap();
    let before = r.core.store_look().unwrap();
    let text = said(&r, &here, json!({"what": ["digest"]})).await;
    assert!(text.starts_with("Digest since "), "{text}");
    assert!(
        text.contains("Words from other conversations") && text.contains("On the board now: "),
        "{text}"
    );
    assert!(text.contains("◆ 1 cancelled"), "{text}");
    assert!(
        text.contains("Chart the outer reef was cancelled"),
        "{text}"
    );
    assert_eq!(
        r.core.store_look().unwrap(),
        before,
        "the owner's look is not moved"
    );
    // An explicit window in the future has nothing.
    let later = said(
        &r,
        &here,
        json!({"what": ["digest"], "since": "2999-01-01"}),
    )
    .await;
    assert!(later.contains("◆ nothing since "), "{later}");
    // Not in the default set.
    let plain = said(&r, &here, json!({})).await;
    assert!(!plain.contains("Digest since"), "{plain}");
    let alone = said(&r, &here, json!({"what": ["digest"], "scope": "here"})).await;
    assert!(
        alone.contains("Digest: not tied to one conversation"),
        "{alone}"
    );
}

/// The wall is unchanged for the new reads: a session of another principal than the owner's own turn is refused,
/// and reads nothing, with each new part named.
#[tokio::test(flavor = "multi_thread")]
async fn the_wall_holds_for_the_new_reads() {
    let r = rig();
    let other = conversation(&r).await;
    task(&r, &other, "Chart the outer reef", None);
    let mut rec = SessionRecord::new(SessionKind::Conversation, None);
    let e = r
        .core
        .kernel
        .open_execution(
            &rec.session_id,
            SessionKind::Conversation,
            theseus_kernel::Authority {
                principal: crate::mcp_server::PRINCIPAL.into(),
                ..Default::default()
            },
            None,
            None,
        )
        .unwrap();
    rec.execution_id = Some(e.id.clone());
    r.core.store.put_session(&rec.session_id, &rec).unwrap();
    for input in [
        json!({"what": ["digest"]}),
        json!({"what": ["tasks"], "words": "reef"}),
        json!({"what": ["projects"], "all": true}),
        json!({"what": ["routines"], "routine": "abcdef"}),
    ] {
        r.turn_with("look_work", &rec.session_id, input.clone())
            .await;
        let (status, text) = latest(&r, &rec.session_id);
        assert_ne!(status, ResultStatus::Ok, "{input}: {text}");
        assert!(!text.contains("Chart the outer reef"), "{input}: {text}");
    }
}

/// A task search reads masked text: a value the scrubber knows, which a task's title holds, cannot be found by
/// searching for the head of it a character at a time, while an ordinary word of the same title still finds it
/// (review round 1, finding 1).
#[tokio::test(flavor = "multi_thread")]
async fn a_task_search_cannot_find_a_known_value_by_its_head() {
    const VALUE: &str = "tidewrack-7Qm2Zx9Lp4Vb8Kd3";
    let r = rig_knowing(vec![(VALUE.into(), "harbour_key".into())]);
    let here = conversation(&r).await;
    task(&r, &here, &format!("Rotate the key {VALUE} today"), None);
    let by_word = said(&r, &here, json!({"what": ["tasks"], "words": "rotate"})).await;
    assert!(by_word.contains("1 found"), "{by_word}");
    for probe in ["tidewrack", "tidewrack-7q", "7qm2zx9lp4vb8kd3", VALUE] {
        let text = said(&r, &here, json!({"what": ["tasks"], "words": probe})).await;
        assert!(
            text.contains("none match"),
            "a search for {probe:?} found it: {text}"
        );
    }
}

/// The digest gives the flags of every conversation whose words a line may carry, also when the fold names none:
/// three tasks cancelled under one conversation are one line that is filed under it, and the one task that is
/// marked is still given (review round 1, finding 2).
#[tokio::test(flavor = "multi_thread")]
async fn a_folded_digest_line_still_takes_the_marked_tasks_flags() {
    use super::tests_work_global::mark;
    let r = rig();
    let (here, other) = (conversation(&r).await, conversation(&r).await);
    let first = task(&r, &other, "Chart the outer reef", None);
    let marked = task(&r, &other, "Mend the lamp", None);
    let last = task(&r, &other, "Oil the winch", None);
    for t in [&first, &marked, &last] {
        r.core.task_cancel_by(&t.session_id, "test").await.unwrap();
    }
    mark(&r, &marked.session_id);
    let text = said(&r, &here, json!({"what": ["digest"]})).await;
    assert!(text.contains("◆ 3 cancelled"), "{text}");
    let flags = crate::content_wait::flags_of(&r.core.store, &here)
        .filter(|f| !f.labels.is_empty())
        .expect("the marked task's flags were taken on");
    assert!(flags.label(crate::content::Flag::Confidential).is_some());
}

/// The cost of a routine is the owner's private turn's alone: the owner in a shared place is refused the
/// routine's runs, and what they cost is not said (review round 1, note 1).
#[tokio::test(flavor = "multi_thread")]
async fn a_shared_place_is_refused_a_routines_cost() {
    let r = rig();
    let routine = r
        .core
        .routine_create(
            &serde_json::from_value(json!({
                "title": "Tide check", "schedule": "weekdays 08:00", "brief": "Read the tides."
            }))
            .unwrap(),
            "the CLI",
        )
        .unwrap()
        .routine;
    let owner = conversation(&r).await;
    let run = task(&r, &routine.id, "Tide check run", None);
    let seen = said(
        &r,
        &owner,
        json!({"what": ["routines"], "routine": &routine.short, "runs": 3}),
    )
    .await;
    assert!(seen.contains("these cost $"), "{seen}");
    let shared = r.session_at(&format!("dm:{}", super::tests::OWNER + 1));
    r.turn_with(
        "look_work",
        &shared,
        json!({"what": ["routines"], "routine": &routine.short, "runs": 3}),
    )
    .await;
    let (status, text) = r.result(&shared);
    assert_ne!(status, ResultStatus::Ok, "{text}");
    assert!(
        !text.contains("cost $") && !text.contains(&crate::task::short(&run.session_id)),
        "{text}"
    );
}

/// A graph step that failed is named in the digest by its own record, not its creator's session: when another
/// conversation retitled it, that conversation is among the sources whose flags the look takes (review round 2).
#[test]
fn a_failed_steps_retitler_is_a_source_of_the_digest() {
    use crate::rpc::Raw;
    use crate::task_graph::{NewTask, TaskOrigin, TaskState};
    use theseus_protocol::work::{WorkKind, WorkRef};
    use theseus_protocol::DigestKind;
    let r = rig();
    let rec = NewTask {
        id: "tsk_stepx1".into(),
        title: "a step",
        objective: String::new(),
        acceptance: vec![],
        parent: None,
        deps: vec![],
        session: None,
        origin: TaskOrigin {
            session: "ses_creator".into(),
            principal: "agent".into(),
            by_model: true,
            ..Default::default()
        },
        state: TaskState::Failed,
    }
    .build(1_000);
    r.core
        .store
        .append(&[crate::task_graph::record(&rec).unwrap()])
        .unwrap();
    r.core
        .store
        .put_meta(&crate::task_graph::title_by_key(&rec.id), &"ses_marked")
        .unwrap();
    let raw = Raw {
        kind: DigestKind::Failed,
        at_ms: 2_000,
        work: WorkRef {
            id: rec.id,
            kind: WorkKind::Step,
            session_id: Some("ses_creator".into()),
            title: "a step".into(),
        },
        root: "exe_none".into(),
        report: None,
        by: None,
    };
    let sources = r.core.digest_sources(&[raw]);
    assert!(
        sources.contains("ses_marked") && sources.contains("ses_creator"),
        "{sources:?}"
    );
}

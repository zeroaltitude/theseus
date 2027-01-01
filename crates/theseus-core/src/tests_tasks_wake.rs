//! The task tools load when Theseus noticed the work (theseus-o1h3f.3): a turn with no person's
//! input (a wake, a report, a routine's run) is offered the `tasks` family in a DM and at the CLI,
//! and a person's turn is exactly as it was (the owner's 13,290-token rule of 2026-10-14).
//!
//! **Since theseus-6su0y the second half of that held only where `[tools.defer]
//! always_admitted_private` is empty**, which is what the rigs here set; since issue 137 that list
//! is empty by default, so the rigs and the shipped default agree
//! (`a_private_places_person_turn_carries_the_tasks_by_default` holds it). The rigs also load the
//! reminders, so the scripted model can set its wake (`tests_places::reminders_loaded`). The wake's loosening is not retired by this: it is what a turn with no person's
//! input gets in a place that admits nothing standing.

use std::sync::Arc;

use serde_json::{json, Value};
use theseus_protocol::TurnSubmitResult;

use crate::bus::EventSink;
use crate::provider::{ProviderRequest, Scripted};
use crate::session::SessionRecord;
use crate::tests_places::{answers_a_call, last_user, rig_deferring, rows, session, Rig};
use crate::turn::TurnRequest;
use crate::Core;

const DM: &str = "dm:271828182845904523";

fn rig() -> Rig {
    // The exact request census includes the fixture's paths. Keep their width
    // identical to the frozen count, even inside the routine runner's TMPDIR.
    let dir = tempfile::Builder::new()
        .prefix(crate::scratch::PREFIX)
        .permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700))
        .tempdir_in("/tmp")
        .unwrap();
    crate::tests_places::rig_deferring_in(dir, standing, |_| Scripted::text("Hello."))
}

/// What every rig here runs with: no standing admission (the rollback of theseus-6su0y, and the shipped default
/// since issue 137), and the reminders loaded so the scripted model can set its wake (`reminders_loaded`).
fn standing(c: &mut crate::Config) {
    crate::tests_places::no_standing_admissions(c);
    crate::tests_places::reminders_loaded(c);
}

/// One turn: a person's when `input` is given, else a continuation (a wake's).
async fn run(core: &Arc<Core>, sid: &str, input: Option<&str>) -> TurnSubmitResult {
    let rec = core
        .store
        .get_session::<SessionRecord>(sid)
        .unwrap()
        .unwrap();
    let (live, _) = core.live_profile();
    let target = core.runner.resolve_target(&live, None, None, None).unwrap();
    let sink = EventSink::new(core.bus.clone(), sid, None);
    core.runner
        .run(TurnRequest {
            prompt: None,
            answer_at: None,
            session: rec,
            input: input.map(Into::into),
            target,
            sink,
            author: "cli".into(),
            attachments: vec![],
            arrived: None,
            reply_to: None,
        })
        .await
        .unwrap()
}

fn hidden(req: &ProviderRequest, name: &str) -> bool {
    req.tools
        .iter()
        .find(|t| t["name"] == name)
        .is_some_and(|t| t["defer_loading"] == true)
}

/// The families the turn loaded, and the request's tool tokens.
fn first(r: &Rig) -> (Vec<String>, u64, ProviderRequest) {
    let req = r.requests().pop().expect("a request");
    let used = rows(&r.core, "tools.used").pop().expect("a row");
    let loaded = used["loaded"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v: &Value| v.as_str().unwrap().to_string())
        .collect();
    let tokens = (as_on_ten(&req).census()).tokens(crate::catalog::TokenRates::CLAUDE);
    (loaded, tokens, req)
}

/// `req` as a machine of ten CPUs sends it: one that says 4, or that a cgroup holds it to some of them, is a token or ten off.
fn as_on_ten(req: &ProviderRequest) -> ProviderRequest {
    const LINE: &str = "CPUs available to commands: ";
    let mut req = req.clone();
    for b in &mut req.system {
        let text = b["text"].as_str().unwrap_or_default();
        if let Some((head, (_, tail))) =
            (text.split_once(LINE)).and_then(|(head, rest)| Some((head, rest.split_once('.')?)))
        {
            b["text"] = json!(format!("{head}{LINE}10.{tail}"));
        }
    }
    req
}

async fn table(place: Option<&str>, input: Option<&str>) -> (Vec<String>, u64, ProviderRequest) {
    let r = rig();
    let sid = session(&r.core, place);
    run(&r.core, &sid, input).await;
    first(&r)
}

fn has_tasks(f: &[String]) -> bool {
    f.iter().any(|x| x == "tasks")
}

/// A model that sets a one-second wake when asked (`WAKE`), and otherwise answers.
fn waking(req: &ProviderRequest) -> Scripted {
    if answers_a_call(req) {
        return Scripted::text("Set.");
    }
    if last_user(req).starts_with("WAKE") {
        return Scripted::tools(
            "Setting it.",
            &[(
                "w1",
                "wake_at",
                json!({"after": "1s", "note": "look at the build again"}),
            )],
        );
    }
    Scripted::text("Noted.")
}

/// The request of the turn the wake started, in a fresh session at `place`.
async fn woken(place: Option<&str>) -> (Vec<String>, ProviderRequest) {
    let r = rig_deferring(standing, waking);
    let sid = session(&r.core, place);
    run(&r.core, &sid, Some("WAKE me")).await;
    r.until("the wake's turn", 30, |r| r.requests().len() >= 3)
        .await;
    let req = r.requests().pop().unwrap();
    let used = rows(&r.core, "tools.used").pop().unwrap();
    let loaded = used["loaded"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    (loaded, req)
}

/// A wake turn sees the task tools in a DM.
#[tokio::test]
async fn a_turn_with_no_input_is_offered_the_task_tools() {
    // A placeless (CLI) session's wake is a reminder the driver posts, not a turn, so the
    // CLI is not driven here: the read is the same `Turn::continuation` in either place.
    let (loaded, req) = woken(Some(DM)).await;
    let tokens = req.census().tokens(crate::catalog::TokenRates::CLAUDE);
    eprintln!("TABLE dm wake: {loaded:?} {tokens}");
    assert!(offered(&req, "task_create"), "present, and not deferred");
    assert!(req.tools.iter().any(|t| t["name"] == "task_create"));
}

/// The safety property: a person's turn that does not ask for a task is as it was, by family and
/// by the request's token count.
#[tokio::test]
async fn a_persons_turn_loads_what_it_always_did() {
    let (dm, dm_tokens, req) = table(Some(DM), Some("hello")).await;
    let (cli, cli_tokens, cli_req) = table(None, Some("hello")).await;
    eprintln!("TABLE dm person: {dm:?} {dm_tokens}");
    eprintln!("TABLE cli person: {cli:?} {cli_tokens}");
    assert!(hidden(&req, "task_create"));
    assert_eq!(dm, DM_PERSON, "{dm:?}");
    assert_eq!(dm_tokens, DM_PERSON_TOKENS);
    let req = cli_req;
    assert!(hidden(&req, "task_create"));
    assert_eq!(cli, CLI_PERSON, "{cli:?}");
    assert_eq!(cli_tokens, CLI_PERSON_TOKENS);
}

/// The same safety property one turn later: a person's turn after a wake turn is a person's turn
/// again. The wake's recompile recorded the tasks family; the next appended turn must drop it, so
/// it recompiles without it (`Deferral::dropped`) and carries what a person's turn always did.
#[tokio::test]
async fn a_persons_turn_after_a_wake_costs_what_it_always_did() {
    let r = rig_deferring(standing, waking);
    let sid = session(&r.core, Some(DM));
    run(&r.core, &sid, Some("WAKE me")).await;
    r.until("the wake's turn", 30, |r| r.requests().len() >= 3)
        .await;
    let wake = r.requests().pop().unwrap();
    assert!(
        !hidden(&wake, "task_create"),
        "the wake's turn has the tasks"
    );
    run(&r.core, &sid, Some("hello")).await;
    let (loaded, _, req) = first(&r);
    eprintln!("TABLE dm person after a wake: {loaded:?}");
    assert!(hidden(&req, "task_create"));
    assert_eq!(loaded, DM_PERSON, "{loaded:?}");
    // The whole request also holds the earlier turns' messages, so its token count is not
    // `DM_PERSON_TOKENS`; the tools are what the wake could have left behind, and they must be
    // exactly a first person turn's.
    let (_, _, fresh) = table(Some(DM), Some("hello")).await;
    assert_eq!(req.tools, fresh.tools);
}

/// Whether the request carries the tool, loaded: present, and not deferred.
fn offered(req: &ProviderRequest, name: &str) -> bool {
    req.tools.iter().any(|t| t["name"] == name) && !hidden(req, name)
}

/// The tasks ride past the place's budget by their own size on a turn with no person's input, as
/// an admitted family does: a family the ledger learned for the place stays loaded on the wake's
/// turn, where the tasks would otherwise be held to the budget and evict it.
#[tokio::test]
async fn a_wake_turn_loads_the_tasks_and_evicts_no_learned_family() {
    // The ledger's learning is off by default since issue 137 (`learn`); this is the mechanism, turned on.
    let r = rig_deferring(
        |c| {
            standing(c);
            c.tools.defer.learn = true;
        },
        waking,
    );
    let at = theseus_protocol::now_unix_ms() - 3 * 86_400_000;
    for i in 0..12 {
        r.core.runner.tools.defer.apply_used(
            at + i,
            &json!({"place": "dm", "loaded": ["files", "commands"], "used": ["routines"],
            "searched": [], "unused": []}),
        );
    }
    let sid = session(&r.core, Some(DM));
    run(&r.core, &sid, Some("WAKE me")).await;
    let person = r.requests().pop().unwrap();
    assert!(
        offered(&person, "routine_create"),
        "the ledger's family loads"
    );
    assert!(!offered(&person, "task_create"));
    r.until("the wake's turn", 30, |r| r.requests().len() >= 3)
        .await;
    let wake = r.requests().pop().unwrap();
    assert!(
        offered(&wake, "task_create"),
        "the wake is offered the tasks"
    );
    assert!(
        offered(&wake, "routine_create"),
        "the tasks evicted the learned family"
    );
}

/// A task rig whose parent starts a task named `CHILD` (asleep for `start_after`, when given),
/// and whose child answers at once; its tools are deferred as a daemon's are.
fn task_rig(start_after: Option<&str>) -> crate::tests_tasks::Rig {
    use crate::tests_tasks as tt;
    let after = start_after.map(str::to_string);
    tt::rig_deferring(
        move |req| {
            if tt::first_user(req).contains("CHILD") {
                return Scripted::text("Drafted it.");
            }
            if tt::answers_a_call(req) {
                return Scripted::text("Started.");
            }
            if tt::last_user(req).starts_with("START") {
                let mut input = json!({"brief": "CHILD: draft the release notes",
                                       "budget_usd": 1.5, "arrangement": tt::arranged()});
                if let Some(a) = &after {
                    input["start_after"] = json!(a);
                }
                return Scripted::tools("Starting.", &[("t_task", "task_create", input)]);
            }
            Scripted::text("ok")
        },
        |_| {},
    )
}

/// The requests the model got from the task's own session.
fn childs(r: &crate::tests_tasks::Rig) -> Vec<ProviderRequest> {
    let all = r.model.requests.lock().unwrap();
    all.iter()
        .filter(|q| crate::tests_tasks::first_user(q).contains("CHILD"))
        .cloned()
        .collect()
}

fn names(q: &ProviderRequest) -> Vec<Value> {
    q.tools.iter().map(|t| t["name"].clone()).collect()
}

/// The class, not the session kind (1/2): the turn the driver runs in a task's session has no
/// person's input, so it is offered the tasks.
#[tokio::test]
async fn a_task_sessions_driver_turn_is_offered_the_tasks() {
    use crate::tests_tasks as tt;
    let r = task_rig(None);
    let parent = tt::parent_session(&r.core);
    tt::turn(&r.core, &parent, tt::ASK).await;
    let task = tt::only_task(&r.core, &parent);
    tt::until("the child's report", || {
        tt::exec(&r.core, &task.id).state == theseus_kernel::ExecState::Complete
    })
    .await;
    let driver = childs(&r).into_iter().next().expect("the driver's turn");
    assert!(
        offered(&driver, "task_create"),
        "a driver-run turn is offered the tasks: {:?}",
        names(&driver)
    );
}

/// The class, not the session kind (2/2): a person's typed turn in a task's session is a person's
/// and is offered no more than it was. A read of the session's kind (`tc.task`) would give this
/// turn and the driver's the same answer.
#[tokio::test]
async fn a_task_sessions_typed_turn_is_a_persons() {
    use crate::tests_tasks as tt;
    // 60s, not 2s: the rig runs on a real clock, so a loaded host can wake the task before the
    // person's message arrives and the turn under test stops being the session's first
    // (the join-fix review's finding 5).
    let r = task_rig(Some("60s"));
    let parent = tt::parent_session(&r.core);
    tt::turn(&r.core, &parent, tt::ASK).await;
    // The task is asleep until it is due, so a person's message is its session's first turn.
    let task = tt::only_task(&r.core, &parent);
    assert!(childs(&r).is_empty(), "no turn before it is due");
    tt::turn(&r.core, &task.session_id, "CHILD: and the changelog too").await;
    let typed = childs(&r).pop().expect("the typed turn ran");
    assert!(
        !offered(&typed, "task_create"),
        "a typed turn is not offered the tasks: {:?}",
        names(&typed)
    );
}

const DM_PERSON: [&str; 4] = ["commands", "files", "reminders", "tools"];
// 9908 and 7624 until 1.0.4: the tools note's line about the approve list
// became one about the floor, four characters shorter (theseus-c4i8m).
// 9906 and 7622 until theseus-wadu, which put the OS and architecture in
// block 3 beside the CPU fact: one line of 20 characters, the same bytes in
// every test build of this crate, whatever machine runs it (`cpu::os`'s
// `of_block`), so these counts stay machine-independent as they were.
// And 9912 and 7628 until `fs.grep` and `fs.glob` took the hidden-files
// `all` flag (theseus-w2cs): two schema properties and two longer
// descriptions in a family a person's turn loads.
// And 10036 and 7752 until `fs.edit`'s description said what its matching
// rule is (theseus-w2cs): 17 and 16 more tokens in a family a person's turn loads.
// And 10053 and 7768 until `proc.run`'s description sent a look at Theseus or its
// vault to `look_theseus` and `look_vault` (issue 26): 40 more tokens in a family
// every person's turn loads.
// And 10090 and 7806 until `proc.run`'s sentence about Theseus's own command line and the vault's
// program was put in place of issue 26's (issue 28): two tokens fewer, in a family every person's
// turn loads.
// And 10032 and 7747 until `proc.run`'s schema lost words its description and its error already say
// (issue 28): 58 and 59 tokens fewer, in the family every person's turn loads.
// And 10032 and 7747 until the self card said to look a reference up before asking about it
// (issue 43): 53 more tokens in the tools note every person's turn carries.
// And 10085 until the DM loaded `context_history`, the history tool (issue 44): its definition, and the
// self card's sentence naming it, 150 more tokens in the families a person's turn loads.
// And 10235 until every request was the view's (issue 44): 931 more tokens, the memory page and the
// view's own blocks. The count is a guideline, set to what is true; the families above are the rule.
// And 11166 until two changes of issue 44 met: `memory.lookup`'s description no longer speaks of veils
// or a place rule, as memory reads read every place (21 tokens fewer, in the memory family), and the
// memory page says what the view does (version 4: 24 more tokens). Measured at both steps.
// And 11169 until `context_history` read a time span (issue 46, the history head): `when`, `from` and `to`
// in its schema and a longer description, 56 more tokens in the history family, which a DM loads and the
// terminal defers. Measured on a box before and after that merge (11,169 and 11,225).
// And 11225 until `memory.lookup` went (D6 step 6): its definition, its family, its open posture's name and
// the self card's words naming it, 756 fewer. Measured on a box.
// And 10469 until the history tool's description named its search of imported conversations (D6 step 6,
// round 2): 37 more tokens in the history family, which a DM loads and the terminal defers. Measured on a box.
// And 10506 until the memory page's version 5 named a recalled note's handle (issue 44, step 5): one token more.
// Measured on a box.
// And 10507 until who am I headed the first user message (`view::who`): 70 more. Measured on a box.
// And 10507 until `context_history` took a label and read every place by date (issue 44): its longer description
// and `label` for `thing`, 74 more tokens in the history family, which a DM loads and the terminal defers; the
// memory page's version 6 is reworded to its version 5's length. Measured on a box.
// Both: 10651.
// And 10651 until the history tool's description named the every-place pager (`place: "*"`, issue 48): its
// sentence, 17 more tokens in the history family, which a DM loads and the terminal defers. Measured on a box.
// And 10668 until proc.run's description pointed root work at proc.sudo (lane D): its sentence, 35 more tokens in
// the commands family, which every place loads.
// And 10703 until the default safe tools (the owner's amendment to #230, issue 72): `fs_stat`, `git_status`,
// `git_show`, `proc_list`, `host_info` and `time_wait` in the files and commands families that every private
// place loads, and `proc_run`'s pointer to them: 1369 more tokens on their own (12037 without lane D).
// And 12072 until `[policy] allow_argv` was retired (issue 72, lane A, 2026-12-05): the policy block's sentence
// naming what `proc_run` ran open by its argv (` proc_run runs these as open: ls; pwd.`) went, 11 fewer tokens
// in both places (10657 on lane A alone, from 10668).
// Measured by this test on the merge of the four (land train 2).
// And 12061 until the history tool's description said a label takes a category's id or name and open a fold
// (issue 85, the data-gap plan's lane 1, 2026-12-08): 44 more tokens in the history family, which a DM loads and
// the terminal defers. Measured on the M1 Max.
// And 12105 until the history tool took `source`, `include` and `exclude` and said so (issue 86, the data-gap plan's
// lane 5, 2026-12-08): 62 more tokens in the history family, which a DM loads and the terminal defers (the three
// schema fields 11 each, the description's clause the rest). Measured on the M1 Max; no budget in `first_request.rs`
// is touched.
// And 12167 until the memory page said "in a private place" and not "in a private place only they write in"
// (issue 91, the wall's trusted channel, 2026-12-08): 6 fewer, in a DM and at the terminal alike. Measured on
// the M1 Max; a fall, so no budget in `first_request.rs` is touched.
// And 12161 until the history tool took `raw` and `thinking` and said so, and the self card's issue-103 line named the
// raw search (issue 110, 2026-12-12): 82 more tokens in a DM (the history family's description and schema, which a DM
// loads and the terminal defers; the card's few words). Measured on the M1 Max; no budget in `first_request.rs` is
// touched.
// And 12243 until issue 137: a fresh context loads the commands and the files (the looks too, on a daemon started
// from a file, which this rig is not), the DM's standing history and web went, the menu names the rest in the tools
// note, `tools_find` and `tools_describe` are offered, and this rig loads the reminders so its model can set a wake.
// Measured on the M1 Max: the DM's and the terminal's are now the same request.
// And 11674 until the menu named task_message and task_panel (issue 148): 8 more. Measured on the M1 Max.
// And 11682 until `project_attach` became a proposal that writes nothing, in other words (issue 157): 6 fewer.
// And 11676 until the menu said what the task tools are for (issue 167): 10 more.
// And 11686 until proc.run no longer said that a variable is refused for its name (issue 174): 12 fewer.
// And 11674 until fs.grep took `timeout_secs`, the time after which it answers with what it found: 60 more, the
// one property in the files family's schema, which every person's turn loads.
// And 11734 until `work_hold` joined the menu and `task_resume` and `self_pause` left it (issue 325).
// And 11749 until wake.at's schema said how long a note may be: 21 more, in the reminders family, which this rig
// loads.
const DM_PERSON_TOKENS: u64 = 11770;
const CLI_PERSON: [&str; 4] = ["commands", "files", "reminders", "tools"];
// And 7800 until the self card's look-before-asking sentence named `context_history` (issue 44): one
// token more at the terminal, where the tool itself is deferred.
// And 7801 until every request was the view's (issue 44): 931 more tokens, as in the DM. A guideline.
// And 8732 until `memory.lookup`'s shorter description and the memory page's version 4, as in the DM
// (21 fewer, then 24 more).
// And 8735 until `memory.lookup` went (D6 step 6), as in the DM: 755 fewer. Measured on a box.
// And 7980 until the memory page's version 5, as in the DM: one token more. Measured on a box.
// And 7981 until who am I headed the first user message (`view::who`): 70 more, as in the DM. Measured on
// a box.
// And 8051 until proc.run's description pointed root work at proc.sudo (lane D): its sentence, 35 more tokens in
// the commands family, as in the DM.
// And 8086 until the default safe tools (issue 72), as in the DM: 1369 more on their own (9420 without lane D).
// And 9455 until `[policy] allow_argv` was retired (issue 72, lane A): 11 fewer, as in the DM (8040 on lane A
// alone, from 8051).
// Measured by this test on the merge of the four (land train 2).
// And 9438 (9444 until the memory page lost six tokens, issue 91) until issue 137, as in the DM: the menu,
// `tools_find`, `tools_describe`, and the reminders this rig loads. Measured on the M1 Max.
// And 11674 until the menu named task_message and task_panel (issue 148), as in the DM.
// And 11682 until `project_attach` became a proposal (issue 157), as in the DM.
// And 11676 until the menu said what the task tools are for (issue 167), as in the DM.
// And 11686 until proc.run said less of a variable (issue 174), as in the DM.
// And 11674 until fs.grep took `timeout_secs`, as in the DM.
// And 11749 until wake.at's schema said how long a note may be, as in the DM.
const CLI_PERSON_TOKENS: u64 = 11770;

/// The shipped default. Until issue 137 a person's turn in a private place carried the tasks family without
/// asking for one (theseus-6su0y), which the rigs above turned off; since, `always_admitted_private` is empty, so
/// the shipped default is the rigs': the request is what `DM_PERSON`/`CLI_PERSON` say, and no tasks joined. (The
/// name is the test's from before.)
#[tokio::test]
async fn a_private_places_person_turn_carries_the_tasks_by_default() {
    for (place, was) in [(Some(DM), &DM_PERSON[..]), (None, &CLI_PERSON[..])] {
        let r = rig_deferring(crate::tests_places::reminders_loaded, |_| {
            Scripted::text("Hello.")
        });
        let sid = session(&r.core, place);
        run(&r.core, &sid, Some("hello")).await;
        let (loaded, tokens, req) = first(&r);
        eprintln!("TABLE {place:?} person, default: {loaded:?} {tokens}");
        assert!(hidden(&req, "task_create"), "{loaded:?}");
        let mut want: Vec<String> = was.iter().map(|s| s.to_string()).collect();
        want.sort();
        assert_eq!(loaded, want, "nothing joined: no tasks");
    }
}

/// A person's message that asks for a task still loads the family by the ask.
#[tokio::test]
async fn a_persons_ask_for_a_task_still_loads_it() {
    let (loaded, _, req) = table(
        Some(DM),
        Some("please start a new task for the release notes"),
    )
    .await;
    assert!(has_tasks(&loaded), "{loaded:?}");
    assert!(!hidden(&req, "task_create"));
}

/// The words: the refusal carries the sentence. The tool's description does not: the owner's
/// shape reads the channel's first request at 7,889 of 7,900 tokens, and the sentence costs 35.
#[test]
fn the_arrangements_refusal_accepts_work_theseus_noticed() {
    const S: &str =
        "For work you noticed yourself, quote the tool result or your own line that shows it.";
    assert!(crate::arrangement::REFUSAL.contains(S));
    assert!(crate::arrangement::REFUSAL.starts_with("Promotion needs an arrangement:"));
}

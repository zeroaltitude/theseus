//! Whose doing a wake's or a report's turn is (`exchange::cause`), through the whole core: `proc.sudo`
//! runs unasked in one only when the owner's own turn set it off, whoever wrote last. The driver runs, so
//! each wake fires and each task runs and reports.

use theseus_kernel::NewWake;

use super::told::unlined;
use super::*;
use crate::sudo::UNOWNED;
use crate::test_support::until_within;

mod keys;

/// The channel the owner trusts, bound `private = true`.
const TRUSTED: &str = "channel:900000000000000078";

struct Scene {
    r: Rig,
    sid: String,
    driver: tokio::task::JoinHandle<()>,
}

impl Drop for Scene {
    fn drop(&mut self) {
        self.driver.abort();
    }
}

fn wake(after: &str) -> Scripted {
    let input = json!({"after": after, "note": "refresh the lists"});
    Scripted::tools("", &[("w", "wake_at", input)])
}

/// A task whose report starts its parent's turn.
fn task() -> Scripted {
    let input = json!({"brief": "Look at the lists and say how old they are.", "budget_usd": 0.5,
        "wake_parent": true, "because": "the wake's note asked for it",
        "arrangement": {"pieces": [{"quote": "how is the weather out there today", "role": "objective"}]}});
    Scripted::tools("", &[("k", "task_create", input)])
}

/// The model's answers in order, its last a `proc.sudo` call in the turn no one wrote in.
fn scene(script: Vec<Scripted>) -> Scene {
    scene_ending(script, vec![sudo(json!({"argv": ["true"]}))])
}

/// [`scene`], whose turn no one wrote in makes `last`.
fn scene_ending(mut script: Vec<Scripted>, last: Vec<Scripted>) -> Scene {
    script.extend(last);
    script.push(Scripted::text("Done."));
    let r = unlined(script, |c| {
        c.tools.defer.always_loaded.push("tasks".into());
        c.tools.defer.always_loaded.push("vault".into());
    });
    r.core.bind_places(vec![crate::places::BoundPlace {
        target: format!("discord:{TRUSTED}"),
        name: "#lab".into(),
        private: true,
        ..Default::default()
    }]);
    let sid = r.session(Some(TRUSTED));
    let driver = tokio::spawn(crate::harness::drive(r.core.clone()));
    Scene { r, sid, driver }
}

impl Scene {
    async fn says(&self, owner: bool, text: &str) {
        let author = if owner { OWNER } else { OWNER + 404 };
        let mark = crate::config_change::tests_wall::mark_of(author, owner);
        self.r
            .turn_with(&self.sid, text, |s| {
                s.with_arrival(Some(mark)).from_owner(owner)
            })
            .await;
    }

    /// The call ran with no card, and he was told.
    async fn ran(&self) {
        until_within("a job or a card", 30, || {
            !self.r.jobs().is_empty() || self.asked().is_some()
        })
        .await;
        assert_eq!(self.asked(), None);
        assert_eq!((self.r.jobs().len(), self.r.told().len()), (1, 1));
    }

    /// It waits for his press, saying why, and ran nothing.
    async fn waits(&self) {
        until_within("a job or a card", 30, || {
            !self.r.jobs().is_empty() || self.asked().is_some()
        })
        .await;
        assert!(self.r.jobs().is_empty(), "it ran unasked");
        assert!(self.r.told().is_empty());
        let why = self.asked().unwrap();
        assert!(why.ends_with(&format!("({UNOWNED})")), "{why}");
    }

    fn asked(&self) -> Option<String> {
        let mut all = self.r.core.pending_confirms(&self.sid).unwrap();
        all.pop().map(|q| q.reason)
    }
}

const WEATHER: &str = "how is the weather out there today";

/// The review's sequence: a guest's message has the model set a wake, the owner writes about something
/// else, the wake fires, and the model calls sudo in its turn. It waits; his press then runs it, once.
#[tokio::test(flavor = "multi_thread")]
async fn a_guests_wake_does_not_take_the_owners_authority_from_his_later_message() {
    let s = scene(vec![
        wake("2s"),
        Scripted::text("Set."),
        Scripted::text("Fine."),
    ]);
    s.says(false, "look at the lists in a moment").await;
    s.says(true, WEATHER).await;
    s.waits().await;
    let q = s.r.core.pending_confirms(&s.sid).unwrap().remove(0);
    s.r.core
        .confirm_action(&q.correlation_id, true, None, "test")
        .unwrap();
    until_within("the pressed call's job", 30, || !s.r.jobs().is_empty()).await;
    assert_eq!((s.r.jobs().len(), s.r.told().len()), (1, 0));
}

/// The owner's own wake runs it with its notice, and so does a wake that one's turn set.
#[tokio::test(flavor = "multi_thread")]
async fn the_owners_wake_and_the_wake_after_it_keep_his_authority() {
    let s = scene(vec![wake("1s"), Scripted::text("Set.")]);
    s.says(true, "look at the lists in a moment").await;
    s.ran().await;

    let s = scene(vec![
        wake("1s"),
        Scripted::text("Set."),
        wake("1s"),
        Scripted::text("Again."),
    ]);
    s.says(true, "look at the lists twice").await;
    s.ran().await;
}

/// A wake whose origin was not kept (an older build's, or one with no call behind it) waits.
#[tokio::test(flavor = "multi_thread")]
async fn a_wake_of_no_known_origin_waits_for_his_press() {
    let s = scene(vec![Scripted::text("Fine.")]);
    s.says(true, WEATHER).await;
    let rec: SessionRecord = s.r.core.store.get_session(&s.sid).unwrap().unwrap();
    let new = NewWake {
        due_at_ms: s.r.core.kernel.now_ms(),
        note: "refresh the lists".into(),
        ..Default::default()
    };
    s.r.core
        .kernel
        .create_wake(&rec.execution_id.unwrap(), None, new, "someone")
        .unwrap();
    s.waits().await;
}

/// An older build's wake kept who set it and nothing of whoever moved it since, so the owner's own call it
/// names proves nothing; nor do those words on a wake asked for from outside.
#[tokio::test(flavor = "multi_thread")]
async fn a_wake_that_only_names_the_owners_call_waits_for_his_press() {
    for older in [true, false] {
        let s = scene(vec![wake("9h"), Scripted::text("Set.")]);
        s.says(true, WEATHER).await;
        let kernel = &s.r.core.kernel;
        let his = pending(&s);
        let exec = execution(&s);
        let id = older.then(|| his.id.clone());
        kernel.cancel_wake(&exec, &his.id, "test").unwrap();
        if older {
            // As that build left it: the wake, and no record of what made it.
            let none: Vec<crate::exchange::cause::Cause> = vec![];
            let key = format!("cause.{}", his.id);
            s.r.core.store.put_meta(&key, &none).unwrap();
        }
        let new = NewWake {
            due_at_ms: kernel.now_ms(),
            note: "refresh the lists".into(),
            ..Default::default()
        };
        kernel.create_wake(&exec, id, new, &his.by).unwrap();
        s.waits().await;
    }
}

/// A watch the owner's turn set is his too: what it waits for came, and its turn runs the command.
#[tokio::test(flavor = "multi_thread")]
async fn the_owners_watch_keeps_his_authority() {
    let input = json!({"title": "the lists", "check": {"kind": "file", "path": "/nowhere/lists.txt"},
        "until": "equals there", "then": {"kind": "turn"}});
    let s = scene(vec![
        Scripted::tools("", &[("w", "watch", input)]),
        Scripted::text("Watching."),
    ]);
    s.says(true, WEATHER).await;
    let set = s.r.results(&s.sid);
    assert_eq!(set[0].0, ResultStatus::Ok, "{set:?}");
    let w = pending(&s);
    let news = theseus_kernel::watch::ProbeNews {
        verdict: theseus_kernel::watch::ProbeVerdict::Met { turn: true },
        state: Default::default(),
        text: "the lists are there".into(),
        detail: Value::Null,
        keep: None,
    };
    s.r.core
        .kernel
        .probe_result(&execution(&s), &w.id, &news, |_, _| Ok(None))
        .unwrap()
        .expect("met");
    s.ran().await;
}

/// The execution of `s`'s conversation.
fn execution(s: &Scene) -> String {
    let rec: SessionRecord = s.r.core.store.get_session(&s.sid).unwrap().unwrap();
    rec.execution_id.unwrap()
}

/// The wake of `s`'s conversation, pending.
fn pending(s: &Scene) -> theseus_kernel::PendingWake {
    let e = s.r.core.kernel.execution(&execution(s)).unwrap().unwrap();
    e.wakes[0].clone()
}

/// Whoever lets the owner's held wake go on causes its turn too: an agent at the terminal does not run a
/// root command by it, and the owner's own hand does.
#[tokio::test(flavor = "multi_thread")]
async fn the_owners_held_wake_an_agent_lets_go_on_waits_and_his_own_word_runs_it() {
    use crate::peer_proc::Behind;
    for his in [false, true] {
        let s = scene(vec![wake("2s"), Scripted::text("Set.")]);
        s.says(true, WEATHER).await;
        let name = json!({"wake": pending(&s).id});
        let act = |behind: Behind, method: &'static str| {
            let who = crate::tests_m3::surface("sock#1", crate::approval::Surface::Cli);
            crate::tests_m3::rpc_as(&s.r.core, who.behind(behind), method, name.clone())
        };
        act(Behind::Owner, theseus_protocol::method::WAKE_PAUSE)
            .await
            .unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(2_100)).await;
        assert!(s.r.jobs().is_empty(), "held");
        let who = match his {
            true => Behind::Owner,
            false => Behind::Agent("claude".into()),
        };
        act(who, theseus_protocol::method::WAKE_RESUME)
            .await
            .unwrap();
        match his {
            true => s.ran().await,
            false => s.waits().await,
        }
    }
}

/// Where what made his held wake cannot be read just then, no one lets it go on: the change would leave no
/// trace of who made it, and the record, once it reads again, names him alone.
#[tokio::test(flavor = "multi_thread")]
async fn a_held_wake_whose_cause_does_not_read_is_not_let_go_on() {
    let s = scene(vec![wake("9h"), Scripted::text("Set.")]);
    s.says(true, WEATHER).await;
    let w = pending(&s);
    let kernel = &s.r.core.kernel;
    kernel
        .pause_wake(&execution(&s), &w.id, None, "test")
        .unwrap();
    let key = format!("cause.{}", w.id);
    let store = &s.r.core.store;
    let his: Value = store.get_meta(&key).unwrap().unwrap();
    store.put_meta(&key, &"not a cause").unwrap();
    let who = crate::tests_m3::surface("sock#1", crate::approval::Surface::Cli)
        .behind(crate::peer_proc::Behind::Agent("claude".into()));
    let resume = theseus_protocol::method::WAKE_RESUME;
    let res = crate::tests_m3::rpc_as(&s.r.core, who, resume, json!({"wake": w.id})).await;
    assert!(res.is_err(), "{res:?}");
    store.put_meta(&key, &his).unwrap();
    assert!(pending(&s).paused_at_ms.is_some(), "still held");
}

/// The owner's wake a guest's turn moved is the guest's doing too, whatever the owner wrote since; one his
/// own turn moved is his.
#[tokio::test(flavor = "multi_thread")]
async fn the_owners_wake_a_guest_moved_waits_and_one_he_moved_runs() {
    for his in [false, true] {
        let s = scene(vec![wake("9h"), Scripted::text("Set.")]);
        s.says(true, "look at the lists tonight").await;
        let input = json!({"id": pending(&s).id, "after": "2s"});
        let moves = [
            Scripted::tools("", &[("m", "wake_move", input)]),
            Scripted::text("Moved."),
            Scripted::text("Fine."),
        ];
        for (at, answer) in moves.into_iter().enumerate() {
            s.r.fake.script.lock().unwrap().insert(at, answer);
        }
        s.says(his, "sooner, please").await;
        s.says(true, WEATHER).await;
        match his {
            true => s.ran().await,
            false => s.waits().await,
        }
    }
}

/// A task's report starts a turn with the authority of the turn that opened the task: the owner's runs
/// it, and one a guest's wake opened, after an unrelated message of the owner's, waits.
#[tokio::test(flavor = "multi_thread")]
async fn a_reports_turn_has_the_authority_of_whoever_caused_the_task() {
    let s = scene(vec![
        task(),
        Scripted::text("Started."),
        Scripted::text("A day old."),
    ]);
    s.says(true, WEATHER).await;
    s.ran().await;

    let s = scene(vec![
        wake("2s"),
        Scripted::text("Set."),
        Scripted::text("Fine."),
        task(),
        Scripted::text("Started."),
        Scripted::text("A day old."),
    ]);
    s.says(false, "look at the lists in a moment").await;
    s.says(true, WEATHER).await;
    s.waits().await;
    assert_eq!(
        s.r.rows("task.created").len(),
        1,
        "the task ran and reported"
    );
}

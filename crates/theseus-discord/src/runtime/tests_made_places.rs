//! The places made for a task (`made_places.rs`): what they are when something comes from one that no task works in any more,
//! and the open cards that go with a task. The story end to end is in `tests_task_moved.rs`.

use theseus_core::places::{BoundPlace, PlaceClass};
use theseus_protocol::SessionKind;
use theseus_sim::fake_discord::{FakeDiscord, Overwrite, DEFAULT_GUILD};

use super::*;
use crate::runtime::task_channels::work_view;
use crate::runtime::tests::core_with;

const LAB: u64 = 900_000_000_000_000_010;
const HALL: u64 = 900_000_000_000_000_011;
const OLD: u64 = 900_000_000_000_000_501;
const OWNER: u64 = 900_000_000_000_000_101;
const FRIEND: u64 = 900_000_000_000_000_102;
const VIEW: u64 = 1 << 10;

struct Rigged {
    _dir: tempfile::TempDir,
    fake: Arc<FakeDiscord>,
    core: Arc<theseus_core::Core>,
    shared: Arc<Shared>,
}

/// A guild the owner trusts whole, with a private channel, a shared one, and his DM.
fn rig() -> Rigged {
    let dir = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let core = core_with(
        dir.path(),
        theseus_core::secrets::SecretBoard::empty(),
        |c| {
            c.discord.rest_proxy = Some(fake.addr.clone());
            c.places.owner = Some(vec![format!("discord:{OWNER}")]);
        },
    );
    let place = |target: String, private| BoundPlace {
        name: target.clone(),
        target,
        private,
        guild: Some(DEFAULT_GUILD.to_string()),
        ..Default::default()
    };
    core.bind_places(vec![
        place(target_of(LAB), true),
        place(target_of(HALL), false),
        place(format!("discord:dm:{OWNER}"), false),
    ]);
    let shared = crate::runtime::shared_for_tests(&core);
    let file = format!(
        "guild_id = \"{DEFAULT_GUILD}\"\nprivate = true\n\
         [[channel]]\nid = \"{LAB}\"\nname = \"lab\"\nusers = [\"{OWNER}\"]\n\
         [[channel]]\nid = \"{HALL}\"\nname = \"hall\"\nusers = [\"{OWNER}\"]\nprivate = false\n\
         [[dm]]\nuser = \"{OWNER}\"\nname = \"owner\"\n"
    );
    let b = crate::bindings::Bindings::parse(&file).unwrap();
    shared.place_bits.replace(&b);
    Rigged {
        _dir: dir,
        fake,
        core,
        shared,
    }
}

fn row(thread: u64, kind: PlaceKind, parent: u64, private: bool) -> Made {
    Made {
        task: "exe_reef".into(),
        session: "ses_reef".into(),
        thread,
        kind,
        parent,
        parent_session: "ses_parent".into(),
        name: "reef".into(),
        guild: Some(DEFAULT_GUILD),
        private,
        ceiling: None,
        created_ms: theseus_protocol::now_unix_ms(),
        ended_ms: None,
    }
}

impl Rigged {
    fn class(&self, channel: u64) -> PlaceClass {
        let rule = &self.core.runner.place_rule;
        rule.class(&self.core.cfg, Some(&target_of(channel)))
    }

    async fn asked(&self, channel: u64) -> PlaceClass {
        self.shared.know_made_place(channel, DEFAULT_GUILD).await;
        self.class(channel)
    }
}

/// A thread is as private as the channel it hangs in, whatever became of its task; one of a shared channel stays shared, and
/// so does one nobody has a word of.
#[tokio::test]
async fn a_tasks_thread_is_what_its_channel_is_for_as_long_as_it_exists() {
    let r = rig();
    assert_eq!(r.asked(OLD).await, PlaceClass::Shared, "nobody made it");
    let s = &r.shared;
    s.remember_place(
        &row(OLD, PlaceKind::Thread, LAB, true),
        &target_of(LAB),
        LAB,
    );
    assert_eq!(r.class(OLD), PlaceClass::Shared, "nothing asked yet");
    assert_eq!(r.asked(OLD).await, PlaceClass::Private);
    let elsewhere = s.know_made_place(OLD, DEFAULT_GUILD + 1).await;
    assert!(elsewhere.is_none(), "another guild's channel is not it");
    s.remember_place(
        &row(OLD + 1, PlaceKind::Thread, HALL, false),
        &target_of(HALL),
        HALL,
    );
    assert_eq!(r.asked(OLD + 1).await, PlaceClass::Shared);
    // Made for a shared place, it never turns private, whatever its channel is now.
    s.remember_place(
        &row(OLD + 2, PlaceKind::Thread, LAB, false),
        &target_of(LAB),
        LAB,
    );
    assert_eq!(r.asked(OLD + 2).await, PlaceClass::Shared);
    // The conversation it was made for was a private one, in a channel that is shared now.
    s.remember_place(
        &row(OLD + 3, PlaceKind::Thread, HALL, true),
        &target_of(HALL),
        HALL,
    );
    assert_eq!(r.asked(OLD + 3).await, PlaceClass::Shared);
}

/// A channel of its own is read from Discord: hidden from all but the owner and the bot, it is private, also when its task has
/// ended; let anyone else in, and it is shared; a person he brought in himself changes nothing; unread, it is shared.
#[tokio::test]
async fn a_tasks_channel_that_others_can_see_is_shared() {
    let r = rig();
    let s = &r.shared;
    let view = work_view("exe_reef", "running");
    let c = s
        .task_channel_create(DEFAULT_GUILD, "reef", &view)
        .await
        .unwrap();
    let dm = format!("discord:dm:{OWNER}");
    s.remember_place(&row(c, PlaceKind::Channel, 0, true), &dm, 0);
    assert_eq!(r.asked(c).await, PlaceClass::Private);
    assert!(r.fake.put_overwrite(
        c,
        Overwrite {
            id: FRIEND,
            kind: 1,
            allow: VIEW,
            deny: 0
        }
    ));
    assert_eq!(r.asked(c).await, PlaceClass::Shared, "someone else sees it");
    r.core
        .store
        .put_meta("discord.task_guests.exe_reef", &vec![FRIEND])
        .unwrap();
    assert_eq!(r.asked(c).await, PlaceClass::Private, "his own guest");
    // Gone, or not to be read: shared, and once it is deleted there is no word of it.
    s.remember_place(&row(OLD, PlaceKind::Channel, 0, true), &dm, 0);
    assert_eq!(r.asked(OLD).await, PlaceClass::Shared);
    s.forget_made_place(OLD);
    assert!(s.made_at(OLD).is_none());
}

/// A press in such a place is the owner's alone, and goes to the conversation that started the task.
#[tokio::test]
async fn a_press_from_a_place_that_was_left_reaches_the_conversation_and_is_his_alone() {
    let r = rig();
    let s = &r.shared;
    s.remember_place(
        &row(OLD, PlaceKind::Thread, LAB, true),
        &target_of(LAB),
        LAB,
    );
    assert!(
        s.made_place(OLD, DEFAULT_GUILD, OWNER).await.is_none(),
        "no place runs"
    );
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    s.routes.lock().unwrap().by_channel.insert(LAB, tx);
    let his = s
        .made_place(OLD, DEFAULT_GUILD, OWNER)
        .await
        .expect("his press");
    assert!(his.allowed && !his.mention_only);
    let other = s.made_place(OLD, DEFAULT_GUILD, FRIEND).await.unwrap();
    assert!(!other.allowed);
}

/// An open question of `session`, with its card in `at`.
fn asks(core: &theseus_core::Core, session: &str, at: &str) -> String {
    asks_as(core, session, at, |k, g| {
        k.ask_budget(g, 2_000_000).unwrap().correlation_id
    })
}

fn asks_as(
    core: &theseus_core::Core,
    session: &str,
    at: &str,
    ask: impl FnOnce(&theseus_kernel::Kernel, &theseus_kernel::TurnGuard) -> String,
) -> String {
    let k = &core.kernel;
    let e = k
        .open_execution(
            session,
            SessionKind::Conversation,
            theseus_kernel::Authority {
                principal: "test".into(),
                ..Default::default()
            },
            Some(1_000_000),
            None,
        )
        .unwrap();
    k.wake(&e.id, "test").unwrap();
    let g = k.admit(&e.id).unwrap();
    let q = ask(k, &g);
    core.outbox
        .post(session, &e.id, at, json!({"kind": "card", "question": q}))
        .unwrap();
    q
}

fn posts(core: &theseus_core::Core, at: &str) -> Vec<Value> {
    (core.outbox.open_for(at).iter())
        .map(|a| theseus_core::outbox::body_of(a).clone())
        .collect()
}

/// A start finds a task whose card a build before this one left in the thread the task had: the card goes to where the task
/// works, the old one says so, and that thread is known from then on. One answer then closes the one card there is.
#[tokio::test]
async fn a_card_left_behind_goes_to_the_task_at_a_start() {
    let r = rig();
    let here = OLD + 7;
    let q = asks(&r.core, "ses_reef", &target_of(OLD));
    r.shared.task_threads.load(&r.core.store);
    r.shared
        .task_threads
        .add(row(here, PlaceKind::Channel, LAB, true));
    r.shared.revive_made_places();
    let there = target_of(here);
    for _ in 0..200 {
        if r.core.outbox.card_place(&q).as_deref() == Some(there.as_str()) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(r.core.outbox.card_place(&q), Some(there.clone()));
    let card = posts(&r.core, &there);
    assert_eq!(
        (card.len(), &card[0]["kind"]),
        (1, &json!("card")),
        "{card:?}"
    );
    let left = r.shared.made_at(OLD).expect("the thread is known now");
    assert_eq!((left.under, left.private), (LAB, true));
    assert_eq!(r.asked(OLD).await, PlaceClass::Private);
    // Moved once; an answer settles the card that stands.
    r.shared.bring_cards("ses_reef", here);
    assert_eq!(posts(&r.core, &there).len(), 1);
    let again = theseus_core::outbox::Outbox::new(r.core.store.clone(), r.core.kernel.clone());
    assert_eq!(
        again.card_place(&q),
        Some(there.clone()),
        "read from the store too"
    );
    let how = theseus_core::outbox::Closed::new("approved", Some("the CLI"));
    r.core.outbox.closed(&q, how).unwrap().expect("a settle");
    let settles = posts(&r.core, &there);
    assert_eq!(settles.last().unwrap()["closed"]["how"], "approved");
    assert!(r.core.outbox.card_place(&q).is_none());
}

/// A press that did not count says what to do: the owner's own, in a place others can see, takes the card to his DM.
#[tokio::test]
async fn a_refused_press_takes_the_card_where_it_counts() {
    let r = rig();
    let q = asks(&r.core, "ses_reef", &target_of(HALL));
    let e = CallError {
        code: theseus_protocol::error_code::REFUSED,
        message: "refused".into(),
        data: json!({"why": "it came from a shared place"}),
    };
    let guest = r.shared.not_counted(&e, &q, Some(FRIEND));
    assert_eq!(
        guest,
        "🔐 Your answer did not count: it came from a shared place. It keeps waiting for an answer that does."
    );
    (r.shared.routes.lock().unwrap().dm_channel).insert(OWNER, 77);
    let his = r.shared.not_counted(&e, &q, Some(OWNER));
    assert_eq!(
        his,
        "🔐 Your answer did not count: others can see this place. Its card stands in your DM with me now, and a press there \
         counts: https://discord.com/channels/@me/77"
    );
    let dm = format!("discord:dm:{OWNER}");
    assert_eq!(r.core.outbox.card_place(&q), Some(dm));
    // Refused in his DM for another reason: the command that answers it.
    let e = CallError {
        data: json!({"why": "it needs your second proof"}),
        ..e
    };
    let other = r.shared.not_counted(&e, &q, Some(OWNER));
    assert!(
        other.contains("it needs your second proof. It keeps waiting."),
        "{other}"
    );
    assert!(
        other.ends_with(&format!(
            "`theseus answer {}`.",
            theseus_core::task::short(&q)
        )),
        "{other}"
    );
}

/// A place its task still works in, opened to someone while the daemon was away: read at the gateway's start, it is shared,
/// and stays so when its actor starts and tells the rule its conversation's class; closed again, it is private.
#[tokio::test]
async fn a_live_channel_opened_while_nobody_looked_is_shared() {
    let r = rig();
    let s = &r.shared;
    let view = work_view("exe_reef", "running");
    let c = (s.task_channel_create(DEFAULT_GUILD, "reef", &view).await).unwrap();
    let dm = format!("discord:dm:{OWNER}");
    let m = row(c, PlaceKind::Channel, 0, true);
    s.task_threads.load(&r.core.store);
    s.task_threads.add(m.clone());
    s.remember_place(&m, &dm, 0);
    r.core.runner.place_rule.bind_more(BoundPlace {
        target: target_of(c),
        name: "reef".into(),
        private: true,
        ..Default::default()
    });
    let becomes = async |want: PlaceClass| {
        s.check_live_places();
        for _ in 0..200 {
            if r.class(c) == want {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("it never was {want:?}");
    };
    let friend = |allow| Overwrite {
        id: FRIEND,
        kind: 1,
        allow,
        deny: 0,
    };
    assert!(r.fake.put_overwrite(c, friend(VIEW)));
    becomes(PlaceClass::Shared).await;
    assert!(s.task_threads.is_opened(c), "its actor's start keeps it so");
    assert!(r.fake.put_overwrite(c, friend(0)));
    becomes(PlaceClass::Private).await;
    assert!(!s.task_threads.is_opened(c));
    // One that Discord does not answer for is shared, not left as it was.
    let gone = OLD + 9;
    let m = row(gone, PlaceKind::Channel, 0, true);
    s.task_threads.add(m.clone());
    s.remember_place(&m, &dm, 0);
    r.core.runner.place_rule.bind_more(BoundPlace {
        target: target_of(gone),
        name: "gone".into(),
        private: true,
        ..Default::default()
    });
    s.check_live_places();
    for _ in 0..200 {
        if r.class(gone) == PlaceClass::Shared {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(r.class(gone), PlaceClass::Shared);
    assert!(s.task_threads.is_opened(gone));
    assert_eq!(r.class(c), PlaceClass::Private);
}

/// The owner's words in a place whose task is long over: where to write, and to a word to close it, that it is closed.
#[tokio::test]
async fn words_in_a_place_no_task_works_in_say_where_to_write_or_that_it_is_closed() {
    let r = rig();
    let s = &r.shared;
    let made = row(OLD, PlaceKind::Thread, LAB, true);
    s.remember_place(&made, &target_of(LAB), LAB);
    let said = || {
        let all = r.fake.all_messages().into_iter();
        let here: Vec<String> = all
            .filter(|m| m.channel == OLD.to_string())
            .map(|m| m.content)
            .collect();
        here.last().cloned().unwrap_or_default()
    };
    s.point_on(OLD, false).await;
    assert_eq!(
        said(),
        format!("-# No task works here any more. Write in <#{LAB}>, where it was started.")
    );
    s.point_on(OLD, true).await;
    assert_eq!(
        said(),
        "-# This is closed already: no task works here any more."
    );
}

/// A message for a task that is over goes to the conversation that started it; when that one left its place, to the one there
/// now; and to the one in the owner's DM only when they are his own words.
#[tokio::test]
async fn a_message_for_a_task_that_is_over_goes_to_a_conversation_that_has_a_place() {
    let r = rig();
    let s = &r.shared;
    let to = crate::runtime::threads::Joined {
        task: "exe_reef".into(),
        session: "ses_reef".into(),
        parent_session: "ses_parent".into(),
        title: "reef".into(),
    };
    let nobody = ("ses_parent".to_string(), None);
    assert_eq!(s.hearer(&to, Some(OLD), true), nobody);
    let bind = |place: String, session: &str| r.core.outbox.bind_place(&place, session).unwrap();
    bind(format!("dm:{OWNER}"), "ses_dm");
    let dm = Some(format!("discord:dm:{OWNER}"));
    assert_eq!(s.hearer(&to, Some(OLD), true), ("ses_dm".into(), dm));
    assert_eq!(
        s.hearer(&to, Some(OLD), false),
        nobody,
        "a guest's words are never put in his DM"
    );
    let made = row(OLD, PlaceKind::Thread, HALL, false);
    s.remember_place(&made, &target_of(HALL), HALL);
    bind(format!("channel:{HALL}"), "ses_hall");
    let hall = ("ses_hall".to_string(), Some(target_of(HALL)));
    assert_eq!(s.hearer(&to, Some(OLD), false), hall);
    bind(format!("channel:{LAB}"), "ses_parent");
    let own = ("ses_parent".to_string(), Some(target_of(LAB)));
    assert_eq!(s.hearer(&to, Some(OLD), true), own);
}

/// A change of guarded code is answered yes by his press on its card in his DM alone: whatever the refusal says, the words that go to
/// him name that card, and no command.
#[tokio::test]
async fn a_refused_press_on_a_guarded_change_names_no_command() {
    let r = rig();
    let dm = format!("discord:dm:{OWNER}");
    let q = asks_as(&r.core, "ses_reef", &dm, |k, g| {
        let change = theseus_kernel::Proposal {
            tool: theseus_protocol::work::ask::OWN_CARD.into(),
            args: json!({"question": "Merge it?", "protected": "The gate: scripts/gate.sh"}),
            resource: None,
            policy_context: json!({}),
        };
        let class = theseus_kernel::RetryClass::NonRepeatable;
        (k.plan_confirm(g, &change, class, None).unwrap()).correlation_id
    });
    let said = |why: &str| {
        let e = CallError {
            code: theseus_protocol::error_code::REFUSED,
            message: "refused".into(),
            data: json!({"why": why}),
        };
        r.shared.not_counted(&e, &q, Some(OWNER))
    };
    let code = said("it needs your second proof: type the code, or answer with `theseus answer act_1 approve --code <digits>`");
    assert!(
        code.contains("the code from your authenticator app")
            && code.contains("press Approve on its card"),
        "{code}"
    );
    assert!(!code.contains("theseus answer"), "{code}");
    let other = said("that code was used already");
    assert!(
        other.contains("that code was used already") && !other.contains("theseus answer"),
        "{other}"
    );
    // A press through a task board or `/answer` in another private place is refused too: the DM is named, not "here".
    assert!(other.contains("on its card in your DM"), "{other}");
}

/// His words in a task's thread just after a start, before its place runs again: he is not told that no task works there. The
/// place reads them when it is back, once. In a thread whose task is over he is told, as ever.
#[tokio::test]
async fn words_in_a_thread_whose_place_is_coming_back_are_kept_for_it() {
    let r = rig();
    let s = &r.shared;
    r.fake.serve_gateway("127.0.0.1:0").unwrap();
    s.task_threads.load(&r.core.store);
    // One task goes on by its own record; of the other there is none.
    let (authority, kind) = (Default::default(), SessionKind::Conversation);
    let works = (r.core.kernel).open_execution("ses_reef", kind, authority, None, None);
    let (works, over) = (works.unwrap().id, "exe_over".to_string());
    for (task, thread) in [(works, OLD), (over, OLD + 1)] {
        let m = Made {
            task,
            created_ms: 1,
            ..row(thread, PlaceKind::Thread, LAB, true)
        };
        s.remember_place(&m, &target_of(LAB), LAB);
        s.task_threads.add(m);
    }
    let say = |channel: u64| {
        let typed = theseus_sim::fake_discord::Typed {
            user: OWNER,
            name: "ana",
            channel: Some(channel),
            content: "faster",
            file: None,
        };
        let id = r.fake.say_unheard(&typed, None, false, 0).parse().unwrap();
        let at = theseus_sim::fake_gateway::Where {
            channel,
            guild: Some(DEFAULT_GUILD),
        };
        let m = theseus_sim::fake_gateway::message_create(id, at, (OWNER, "ana"), "faster", &[]);
        s.clone().on_message(&serde_json::from_value(m).unwrap());
    };
    let told = |channel: u64| {
        let all = r.fake.messages(channel);
        all.iter().filter(|m| m.content.starts_with("-# ")).count()
    };
    let until = |channel: u64, n: usize| {
        let told = &told;
        async move {
            for _ in 0..1000 {
                if told(channel) == n {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            panic!("{channel}: told {} times, not {n}", told(channel));
        }
    };
    say(OLD);
    // Asked and answered after it: the first would have been too.
    say(OLD + 1);
    until(OLD + 1, 1).await;
    assert_eq!(told(OLD), 0);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    {
        let mut routes = s.routes.lock().unwrap();
        routes.by_channel.insert(OLD, tx);
        routes.users.insert(OLD, vec![OWNER]);
    }
    s.gateway_is_up_for_tests();
    s.place_began(OLD, Some(1));
    let read = tokio::time::timeout(std::time::Duration::from_secs(10), rx.recv()).await;
    let Ok(Some(super::super::PlaceMsg::Inbound(m))) = read else {
        panic!("its place reads it");
    };
    assert_eq!((m.text.as_str(), m.missed), ("faster", true));
    say(OLD + 1);
    until(OLD + 1, 2).await;
    assert_eq!(told(OLD), 0, "nor when its place is back");
    assert!(rx.try_recv().is_err(), "and once");
}

/// Whose task goes on and whose place does not come back, he is told so, and where he is heard: never a place that is not bound.
#[tokio::test]
async fn a_place_that_does_not_come_back_points_only_to_where_he_is_heard() {
    let r = rig();
    let s = &r.shared;
    s.remember_place(
        &row(OLD, PlaceKind::Thread, LAB, true),
        &target_of(LAB),
        LAB,
    );
    const KEPT: &str = "-# This task goes on, but it does not hear you here at the moment. I have kept your message for it.";
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let last = || r.fake.messages(OLD).pop().unwrap().content;
    s.point_from_silent(OLD).await;
    assert_eq!(last(), KEPT, "nothing is bound");
    s.routes
        .lock()
        .unwrap()
        .by_dm_user
        .insert(OWNER, tx.clone());
    s.point_from_silent(OLD).await;
    assert_eq!(last(), format!("{KEPT} To be heard now, write in our DM."));
    s.routes.lock().unwrap().by_channel.insert(LAB, tx);
    s.point_from_silent(OLD).await;
    assert_eq!(
        last(),
        format!("{KEPT} To be heard now, write in <#{LAB}>.")
    );
}

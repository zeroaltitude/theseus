//! The announcement place (theseus-nuqut), through the stand-in's gateway: with a
//! `[[channel]]` bound `notify = true` the operator lane writes the announcements there
//! and nothing else moves, and with none bound every post keeps the owner's DM, which is
//! what a daemon that has not bound one writes today.
//!
//! The owner's rule, 2026-11-12: *"urgency = main dm"*. To the thread: the morning FYI
//! and the digests, the self notices, the AWS month warning and the Google upkeep note.
//! Staying in the DM: approvals and needs-you asks, the questions and cards waiting on
//! him, retractions, and the day ceiling's warning, which can stop work.

use std::sync::Arc;

use serde_json::json;
use theseus_core::provider::{FakeProvider, Provider};
use theseus_sim::fake_discord::{FakeDiscord, Guild, DEFAULT_GUILD};

use super::{Rig, ANA, ANA_DM, BEN, CY, LAB};

/// The announcement channel, `#theseus-notify`, private to the owner.
const NOTIFY: u64 = 900_000_000_000_000_020;

fn model(_: &std::path::Path, _: Arc<FakeDiscord>) -> Arc<dyn Provider> {
    Arc::new(FakeProvider::scripted(vec![]))
}

/// `#lab`, `#theseus-notify` and ana's DM. `notify` says whether the second
/// channel is bound as the announcement place; without it the file binds the
/// same three places and marks none, which is today's shape. The DM shows an
/// FYI's words, not its folded line, as these tests read them (issue 56: a
/// place folds them unless it says `steps = "open"`).
fn file(notify: bool) -> String {
    format!(
        "guild_id = \"{DEFAULT_GUILD}\"\n\
         [[channel]]\nid = \"{LAB}\"\nname = \"lab\"\nusers = [\"{ANA}\"]\nmention_only = false\nprivate = true\n\
         [[channel]]\nid = \"{NOTIFY}\"\nname = \"theseus-notify\"\nusers = [\"{ANA}\"]\nprivate = true\nnotify = {notify}\n\
         [[dm]]\nuser = \"{ANA}\"\nname = \"ana\"\nsteps = \"open\"\n"
    )
}

/// The guild: ana owns it, `#lab` and `#theseus-notify` are hers.
fn guild() -> Guild {
    Guild::new(DEFAULT_GUILD, (ANA, "ana"))
        .member(BEN, "ben")
        .member(CY, "cy")
        .private_channel(LAB, "lab", &[ANA])
        .private_channel(NOTIFY, "theseus-notify", &[ANA])
}

async fn rig(notify: bool) -> Rig {
    Rig::start_tweaked(model, guild(), &file(notify), &[], |c| {
        c.places.owner = Some(vec![format!("discord:{ANA}")]);
    })
    .await
}

/// One operator post, as the core stages it: to `OPERATOR_TARGET`, whose
/// channel the binding picks.
fn stage(r: &Rig, body: serde_json::Value) {
    let (a, frame) = r.core.outbox.stage_to_operator(None, body).unwrap();
    r.core.store.append(&frame).unwrap();
    r.core.outbox.posted(&a);
}

/// Wait until `text` is posted in `channel`, then say where every one of the
/// run's posts of that text landed.
async fn landed(r: &Rig, channel: u64, text: &str) {
    r.until(&format!("{text:?} in {channel}"), || {
        r.posted(channel)
            .iter()
            .any(|m| m.versions[0].contains(text))
    })
    .await;
}

fn carries(r: &Rig, channel: u64, text: &str) -> bool {
    r.posted(channel)
        .iter()
        .any(|m| m.versions[0].contains(text))
}

/// The run's posts in `channel` that are not the place's own bind notice,
/// which every bound place says once.
fn notes(r: &Rig, channel: u64) -> usize {
    r.posted(channel)
        .iter()
        .filter(|m| !m.versions[0].contains("Theseus is bound here"))
        .count()
}

/// With the thread bound: the morning FYI, the posted digest, the self digest,
/// a self build's news and the AWS month warning go to `#theseus-notify`, and
/// the needs-you ask, a card, a retraction and the day ceiling's warning stay
/// in ana's DM. Both sides are counted, so an empty run cannot pass.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_a_notify_thread_bound_the_announcements_go_there_and_the_asks_stay_in_the_dm() {
    let r = rig(true).await;
    let announced = [
        ("initiative", "morning: the pier held"),
        ("digest", "digest: two tasks ended"),
        ("self_digest", "self digest: three items started"),
        ("self_build", "self build: the mend is pushed"),
    ];
    for (kind, text) in announced {
        stage(&r, json!({"kind": kind, "text": text, "id": text}));
    }
    // `spend_ceiling` is written by four sites; the two that announce say so
    // on the body (`announce`), and the day ceiling's does not.
    stage(
        &r,
        json!({"kind": "spend_ceiling", "text": "aws month: 80% of the month's budget",
               "announce": true}),
    );
    let in_the_dm = [
        ("needs_you", "needs you: fs.write asks"),
        ("retraction", "retraction: two tasks to run again"),
        ("self_halt", "self-improvement halted"),
        ("spend_ceiling", "day ceiling: the day's calls stop here"),
    ];
    for (kind, text) in in_the_dm {
        stage(
            &r,
            json!({"kind": kind, "text": text, "prompt": text, "question": text}),
        );
    }
    for (_, text) in announced {
        landed(&r, NOTIFY, text).await;
        assert!(
            !carries(&r, ANA_DM, text),
            "{text:?} announced, so it is not in the DM"
        );
    }
    landed(&r, NOTIFY, "aws month").await;
    assert!(!carries(&r, ANA_DM, "aws month"));
    for (_, text) in in_the_dm {
        landed(&r, ANA_DM, text).await;
        assert!(
            !carries(&r, NOTIFY, text),
            "{text:?} needs the owner, so it is not in the thread"
        );
    }
    // The counts, so neither half can pass on an empty set.
    assert_eq!(notes(&r, NOTIFY), announced.len() + 1);
    assert_eq!(notes(&r, ANA_DM), in_the_dm.len());
    r.stop();
}

/// With no `notify = true` anywhere, every one of those posts is in ana's DM
/// and the announcement channel is untouched: a daemon that has bound no
/// announcement place writes exactly what it wrote before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_no_notify_thread_bound_every_post_keeps_the_owners_dm() {
    let r = rig(false).await;
    let posts = [
        ("initiative", "morning: the pier held"),
        ("self_digest", "self digest: three items started"),
        ("needs_you", "needs you: fs.write asks"),
    ];
    for (kind, text) in posts {
        stage(
            &r,
            json!({"kind": kind, "text": text, "id": text, "prompt": text,
                   "question": text}),
        );
    }
    stage(
        &r,
        json!({"kind": "spend_ceiling", "text": "aws month: 80% of the month's budget",
               "announce": true}),
    );
    for (_, text) in posts {
        landed(&r, ANA_DM, text).await;
    }
    landed(&r, ANA_DM, "aws month").await;
    assert_eq!(notes(&r, ANA_DM), posts.len() + 1);
    assert_eq!(notes(&r, NOTIFY), 0, "the channel took no announcement");
    r.stop();
}

/// `notify here` (theseus-nuqut; the owner's S17-D7: what he binds, he binds by
/// talking) said in `#lab` moves the announcements there with no bindings-file
/// edit, and `notify off` gives them back to his DM. The asks never move.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn notify_here_binds_the_place_from_chat_and_notify_off_gives_it_back() {
    let r = rig(false).await;
    // Before the word: his DM, as today.
    stage(
        &r,
        json!({"kind": "initiative", "text": "before: the DM", "id": "b"}),
    );
    landed(&r, ANA_DM, "before: the DM").await;
    // `notify where` says so, and writes nothing.
    r.say((ANA, "ana"), Some(ANA_DM), "notify where");
    landed(&r, ANA_DM, "The announcements go to your DM").await;
    assert_eq!(r.shared_notify_said(), None, "a read writes nothing");
    // The word, in the channel that should carry them.
    r.say((ANA, "ana"), Some(LAB), "notify here");
    landed(&r, LAB, "The announcements come here now").await;
    assert_eq!(r.shared_notify_said(), Some(LAB));
    stage(
        &r,
        json!({"kind": "initiative", "text": "after: the channel", "id": "a"}),
    );
    landed(&r, LAB, "after: the channel").await;
    assert!(!carries(&r, ANA_DM, "after: the channel"));
    // An ask does not move, whatever is bound.
    stage(
        &r,
        json!({"kind": "needs_you", "text": "needs you: fs.write asks",
               "prompt": "needs you: fs.write asks", "question": "q1"}),
    );
    landed(&r, ANA_DM, "needs you: fs.write asks").await;
    assert!(!carries(&r, LAB, "needs you: fs.write asks"));
    // And back.
    r.say((ANA, "ana"), Some(LAB), "notify off");
    landed(&r, LAB, "go to your DM again").await;
    assert_eq!(r.shared_notify_said(), None);
    stage(
        &r,
        json!({"kind": "digest", "text": "last: the DM again", "id": "l"}),
    );
    landed(&r, ANA_DM, "last: the DM again").await;
    assert!(!carries(&r, LAB, "last: the DM again"));
    r.stop();
}

/// Where the announcements go is the owner's alone: in a shared place the
/// words say so and write nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn in_a_shared_place_the_words_say_it_is_his_alone_and_write_nothing() {
    let shared_lab = file(false).replace(
        &format!("name = \"lab\"\nusers = [\"{ANA}\"]\nmention_only = false\nprivate = true"),
        &format!("name = \"lab\"\nusers = [\"{ANA}\"]\nmention_only = false\nprivate = false"),
    );
    let r = Rig::start_tweaked(
        model,
        Guild::new(DEFAULT_GUILD, (ANA, "ana"))
            .member(BEN, "ben")
            .member(CY, "cy")
            .channel(LAB, "lab")
            .private_channel(NOTIFY, "theseus-notify", &[ANA]),
        &shared_lab,
        &[],
        |c| {
            c.places.owner = Some(vec![format!("discord:{ANA}")]);
        },
    )
    .await;
    r.say((ANA, "ana"), Some(LAB), "notify here");
    landed(&r, LAB, "yours alone").await;
    assert_eq!(r.shared_notify_said(), None, "nothing was written");
    stage(
        &r,
        json!({"kind": "initiative", "text": "still the DM", "id": "s"}),
    );
    landed(&r, ANA_DM, "still the DM").await;
    assert!(!carries(&r, LAB, "still the DM"));
    r.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn notify_off_overrides_the_file_announcement_channel() {
    let r = rig(true).await;
    r.say((ANA, "ana"), Some(LAB), "notify off");
    landed(&r, LAB, "go to your DM again").await;
    r.say((ANA, "ana"), Some(LAB), "notify where");
    landed(&r, LAB, "The announcements go to your DM.").await;
    stage(
        &r,
        json!({"kind": "digest", "text": "explicit DM announcement", "id": "dm"}),
    );
    landed(&r, ANA_DM, "explicit DM announcement").await;
    assert!(!carries(&r, NOTIFY, "explicit DM announcement"));
    r.stop();
}

/// A channel the bindings file does not name.
const UNBOUND: u64 = 900_000_000_000_000_030;

/// The ontology's mint, as the core words it: an FYI with its Undo.
fn mint(text: &str) -> serde_json::Value {
    use theseus_core::owner_note::{note, Kind};
    json!({"kind": "onto_card", "write": "jdg_mint", "undo": true,
           "text": note(Kind::Fyi, "Theseus started keeping track of something new",
                        "In \"pier\", this topic came up and Theseus had no record of it:",
                        &format!("{text}\nUndo: `theseus ontology undo jdg_mint`"))})
}

/// An FYI the core stages as a plain notice (a sweep's stop, the persona move).
fn fyi_notice(text: &str) -> serde_json::Value {
    use theseus_core::owner_note::{note, Kind};
    json!({"kind": "notice", "text": note(Kind::Fyi, "The tide sweep has stopped for today",
                                         "its day budget", text)})
}

/// The disk came back: an FYI the binding words itself.
fn disk_back() -> serde_json::Value {
    json!({"kind": "disk", "state": "ok", "free_mb": 90_000, "total_mb": 100_000,
           "warn_mb": 5_120, "floor_mb": 1_024})
}

/// With the notices place bound, an FYI that answers no conversation goes there
/// and not to the DM, the mint keeping its Undo: the note the owner named, a plain
/// FYI notice and one the binding words itself. A question, an alert, a card and
/// the kept-standing note (his own words just said in his DM, answered there)
/// stay in the DM. Both sides are counted, so an empty run cannot pass.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_a_notices_place_bound_an_fyi_goes_there_and_what_needs_the_owner_stays_in_the_dm() {
    use theseus_core::owner_note::{note, Kind};
    let r = rig(true).await;
    stage(&r, mint("fyi-mint-pier"));
    stage(&r, fyi_notice("fyi-sweep-stopped"));
    stage(&r, disk_back());
    let ask = note(
        Kind::Decision,
        "Is this a topic?",
        "a word came up",
        "dm-onto-ask",
    );
    stage(
        &r,
        json!({"kind": "onto_card", "write": "jdg_ask", "undo": false, "text": ask}),
    );
    let alert = note(
        Kind::Alert,
        "A hand ran away",
        "its spend",
        "dm-hands-alert",
    );
    stage(&r, json!({"kind": "hands_alert", "text": alert}));
    let retraction = note(
        Kind::Decision,
        "Run two tasks again?",
        "a retraction",
        "dm-retraction",
    );
    stage(&r, json!({"kind": "retraction", "text": retraction}));
    let kept =
        theseus_core::capture::kept_card(theseus_protocol::StandingKind::Fact, "dm-kept-standing");
    stage(
        &r,
        json!({"kind": "standing_card", "text": kept, "card": {"mode": "kept", "id": "std_1"}}),
    );
    let moved = ["fyi-mint-pier", "fyi-sweep-stopped", "has room again"];
    for text in moved {
        landed(&r, NOTIFY, text).await;
        assert!(
            !carries(&r, ANA_DM, text),
            "{text:?} only informs: not in the DM"
        );
    }
    let kept_dm = [
        "dm-onto-ask",
        "dm-hands-alert",
        "dm-retraction",
        "dm-kept-standing",
    ];
    for text in kept_dm {
        landed(&r, ANA_DM, text).await;
        assert!(!carries(&r, NOTIFY, text), "{text:?} stays in the DM");
    }
    let posted = r.posted(NOTIFY);
    let mint = posted
        .iter()
        .find(|m| m.versions[0].contains("fyi-mint-pier"))
        .unwrap();
    assert!(mint.versions[0].contains("started keeping track of something new"));
    let labels: Vec<&str> = mint.buttons.iter().map(|b| b.label.as_str()).collect();
    assert_eq!(labels, ["Undo"], "the mint keeps its undo: {mint:?}");
    assert_eq!(mint.buttons[0].custom_id, "onto:undo:jdg_mint");
    assert_eq!(notes(&r, NOTIFY), moved.len());
    assert_eq!(notes(&r, ANA_DM), kept_dm.len());
    r.stop();
}

/// With no notices place bound, every FYI is in the owner's DM, as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_no_notices_place_bound_an_fyi_keeps_the_owners_dm() {
    let r = rig(false).await;
    stage(&r, mint("fyi-mint-pier"));
    stage(&r, fyi_notice("fyi-sweep-stopped"));
    stage(&r, disk_back());
    for text in ["fyi-mint-pier", "fyi-sweep-stopped", "has room again"] {
        landed(&r, ANA_DM, text).await;
    }
    assert_eq!(notes(&r, ANA_DM), 3);
    assert_eq!(notes(&r, NOTIFY), 0, "the channel took no FYI");
    r.stop();
}

/// The place named from chat is one the bindings no longer name: the binding
/// cannot post there, so an FYI falls back to the owner's DM and is not lost.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_fyi_whose_notices_place_is_not_bound_falls_back_to_the_dm() {
    let r = Rig::start_tweaked(
        model,
        guild().private_channel(UNBOUND, "gone", &[ANA]),
        &file(false),
        &[],
        |c| {
            c.places.owner = Some(vec![format!("discord:{ANA}")]);
        },
    )
    .await;
    r.core
        .store
        .put_meta("discord.notify_place", &UNBOUND.to_string())
        .unwrap();
    assert_eq!(r.shared_notify_said(), Some(UNBOUND));
    stage(&r, mint("fyi-mint-pier"));
    landed(&r, ANA_DM, "fyi-mint-pier").await;
    assert!(!carries(&r, UNBOUND, "fyi-mint-pier"));
    assert_eq!(notes(&r, NOTIFY), 0);
    r.stop();
}

/// The self watch's note, as the watch words and stages it (issue 100): an FYI of the post kind
/// `notice`, which asks nothing and stops nothing.
fn self_watch_note(what: &str) -> serde_json::Value {
    let run = theseus_core::rsi::watch::Begin {
        kind: "command".into(),
        branch: Some("self/pier-mend".into()),
        tree: std::path::PathBuf::from("/srv/state/self/trees/pier-mend"),
        command: "cargo nextest run -p theseusd".into(),
        mark: "command-1".into(),
        pid: None,
        paths: theseus_core::rsi::watch::look::Paths::default(),
    };
    json!({"kind": "notice", "text": theseus_core::rsi::watch::note(&run, what)})
}

/// Issue 100 (the owner, 2026-12-11: "this should be in the notify channel not my DM"): the self
/// watch's note goes to `#theseus-notify` when it is bound, and to the DM when none is, as every
/// FYI does. Its head says FYI, its words what was seen.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_self_watchs_note_goes_to_the_notify_thread_and_to_the_dm_with_none_bound() {
    for bound in [true, false] {
        let r = rig(bound).await;
        stage(
            &r,
            self_watch_note("the daemon's config (/etc/x.toml) changed"),
        );
        let (to, not) = if bound {
            (NOTIFY, ANA_DM)
        } else {
            (ANA_DM, NOTIFY)
        };
        landed(&r, to, "touched something outside its own copy").await;
        assert!(
            !carries(&r, not, "touched something outside"),
            "bound: {bound}"
        );
        let posted = r.posted(to);
        let note = posted
            .iter()
            .find(|m| m.versions[0].contains("touched something outside"))
            .unwrap();
        assert!(note.versions[0].contains("FYI"), "{note:?}");
        assert!(note.versions[0].contains("The daemon's config"), "{note:?}");
        assert_eq!(notes(&r, to), 1, "bound: {bound}");
        assert_eq!(notes(&r, not), 0, "bound: {bound}");
        r.stop();
    }
}

/// A background rule's notice, as the core stages it, with `detail` for the test to find.
fn rule_body(rule: theseus_core::rule_notice::Rule, detail: &str) -> serde_json::Value {
    use theseus_core::rule_notice::{body_of, Notice};
    body_of(&Notice {
        rule,
        limit_usd: 3.0,
        spent_usd: 3.1,
        scope: "today",
        ids: detail,
        ..Notice::default()
    })
}

fn disk(state: &str) -> serde_json::Value {
    json!({"kind": "disk", "state": state, "free_mb": 900, "total_mb": 100_000,
           "warn_mb": 5_120, "floor_mb": 1_024})
}

/// Issue 100 (the owner, 2026-12-11: "the distinction should be 'async, timed, scheduled' vs
/// conversational"). With the thread bound, what is async and asks nothing goes there: a
/// background rule's stop (D18), the disk running low, the loop's revert of its own
/// change, and a scheduled routine's dropped call. What can stop work or is born of his own turn or
/// press stays in his DM: the AWS month's stop (F1), the disk below its floor, a vault key used in
/// his turn and his veto done (`"announce": false`, whatever the kind and head say).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn async_notes_go_to_the_notify_thread_and_conversational_ones_stay_in_the_dm() {
    use theseus_core::owner_note::{note, Kind};
    use theseus_core::rule_notice::Rule;
    let r = rig(true).await;
    stage(&r, rule_body(Rule::D18, "notify-d18"));
    stage(&r, disk("low"));
    stage(
        &r,
        json!({"kind": "self_join",
               "text": note(Kind::Fyi, "Theseus reverted its own change", "its gate signal", "notify-revert")}),
    );
    stage(
        &r,
        json!({"kind": "notice", "text": "notify-routine: the call was dropped", "quiet": true,
               "announce": true}),
    );
    stage(&r, rule_body(Rule::F1, "dm-f1"));
    stage(&r, disk("below_floor"));
    stage(
        &r,
        json!({"kind": "notice", "announce": false,
               "text": note(Kind::Fyi, "A key from the vault, for one run", "in your turn", "dm-vault")}),
    );
    stage(
        &r,
        json!({"kind": "self_join", "announce": false,
               "text": note(Kind::Fyi, "Your veto of self branch x is done", "you vetoed it", "dm-veto")}),
    );
    let moved = [
        "notify-d18",
        "The disk is getting full",
        "notify-revert",
        "notify-routine",
    ];
    for text in moved {
        landed(&r, NOTIFY, text).await;
        assert!(
            !carries(&r, ANA_DM, text),
            "{text:?} is async: not in the DM"
        );
    }
    let kept = ["dm-f1", "The disk is almost full", "dm-vault", "dm-veto"];
    for text in kept {
        landed(&r, ANA_DM, text).await;
        assert!(!carries(&r, NOTIFY, text), "{text:?} stays in the DM");
    }
    assert!(carries(
        &r,
        NOTIFY,
        "A replay of a past turn stopped at what one replay may cost"
    ));
    assert_eq!(notes(&r, NOTIFY), moved.len());
    assert_eq!(notes(&r, ANA_DM), kept.len());
    r.stop();
}

/// Issue 105 and build 304: a flagged call's notice, whatever ran the call, a task, the self loop or his own
/// conversation, goes to the notify thread as an FYI that asks nothing, with its label buttons, and a press
/// there counts as the owner's, from a private place, and edits the notice. None is in his DM.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_flagged_calls_notice_goes_to_the_notify_thread_and_its_buttons_work_there() {
    // The judge on, against a fake Jev, so the gate pack stands live and a label's press edits its notice.
    let jev = theseus_judge::fake::FakeJev::start().unwrap();
    let base = jev.base();
    let r = Rig::start_tweaked(model, guild(), &file(true), &[], move |c| {
        c.places.owner = Some(vec![format!("discord:{ANA}")]);
        c.judge.enabled = true;
        c.judge.api_base = base;
        c.judge.connect_secs = 1;
        c.judge.total_secs = 15;
    })
    .await;
    // The record the core writes beside each post: the notice's row, which a press finds its judgment by.
    stage_jev_notice(&r, "jdg_bg0001", true);
    stage_jev_notice(&r, "jdg_dm0001", false);
    landed(&r, NOTIFY, "summary-jdg_bg0001").await;
    landed(&r, NOTIFY, "summary-jdg_dm0001").await;
    for j in ["jdg_bg0001", "jdg_dm0001"] {
        assert!(
            !carries(&r, ANA_DM, &format!("summary-{j}")),
            "{j}: no notice gums up the DM"
        );
    }
    let bg = r
        .posted(NOTIFY)
        .into_iter()
        .find(|m| m.versions[0].contains("summary-jdg_bg0001"))
        .unwrap();
    let dm = r
        .posted(NOTIFY)
        .into_iter()
        .find(|m| m.versions[0].contains("summary-jdg_dm0001"))
        .unwrap();
    use theseus_core::owner_note::{kind_of, Kind};
    for m in [&bg, &dm] {
        let text = &m.versions[0];
        assert_eq!(kind_of(text), Some(Kind::Fyi), "{text}");
        assert!(!text.contains('?'), "it asks nothing: {text}");
        assert!(text.contains("It may hide what it runs."), "{text}");
    }
    let labels: Vec<&str> = bg.buttons.iter().map(|b| b.label.as_str()).collect();
    assert_eq!(
        labels,
        ["Right: worth knowing", "Wrong: nothing in it", "Noise"]
    );
    // Ana's press in the notify thread counts, as hers, from that place, and the notice says so.
    r.press(&bg.id, "Wrong: nothing in it", (ANA, "ana"));
    r.until("the label", || !r.ledger("judge.label").is_empty())
        .await;
    let l = &r.ledger("judge.label")[0];
    assert_eq!(
        (
            l["judgment"].as_str(),
            l["label"].as_str(),
            l["via"].as_str()
        ),
        (
            Some("jdg_bg0001"),
            Some("wrong"),
            Some(format!("discord:{NOTIFY}").as_str())
        )
    );
    r.until("the notice says it", || {
        r.posted(NOTIFY)
            .iter()
            .any(|m| m.id == bg.id && m.content.contains("labeled **wrong**"))
    })
    .await;
    r.stop();
}

/// Build 304: with a notify place others see too, a flagged call's notice and a pursuit's budget notice keep his DM:
/// they hold words of his conversations, and their buttons count from a private place alone. What announces and holds
/// neither goes there as ever.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_shared_notify_place_gets_no_words_of_his_conversations() {
    let shared = file(true).replace(
        "users = [\"{ANA}\"]\nprivate = true\nnotify"
            .replace("{ANA}", &ANA.to_string())
            .as_str(),
        &format!("users = [\"{ANA}\"]\nprivate = false\nnotify"),
    );
    assert!(
        shared.contains("private = false\nnotify = true"),
        "{shared}"
    );
    let r = Rig::start_tweaked(model, guild(), &shared, &[], |c| {
        c.places.owner = Some(vec![format!("discord:{ANA}")]);
    })
    .await;
    stage_jev_notice(&r, "jdg_dm0002", false);
    stage(
        &r,
        json!({"kind": "notice", "text": "budget-of-the-reef", "announce": true,
               "pursuit": "exe_reef", "buttons": ["stop"]}),
    );
    stage(
        &r,
        json!({"kind": "notice", "text": "waits-of-the-reef", "announce": true, "quiet": true,
               "purpose": "question_waiting", "correlation_id": "act_reef"}),
    );
    stage(
        &r,
        json!({"kind": "initiative", "text": "morning-pier", "id": "m1"}),
    );
    landed(&r, NOTIFY, "morning-pier").await;
    landed(&r, ANA_DM, "summary-jdg_dm0002").await;
    landed(&r, ANA_DM, "budget-of-the-reef").await;
    landed(&r, ANA_DM, "waits-of-the-reef").await;
    assert!(!carries(&r, NOTIFY, "waits-of-the-reef"));
    assert!(!carries(&r, NOTIFY, "summary-jdg_dm0002"));
    assert!(!carries(&r, NOTIFY, "budget-of-the-reef"));
    r.stop();
}

/// A flagged call's notice as the core stages it (`judge::notice::post_notice`): the `jev_notice` post, for
/// labels (`concealed`), of a task's call or of his own conversation's, and its `tool.notified` row in
/// the same frame, which a press finds the judgment by. Its summary is `summary-<judgment>`.
fn stage_jev_notice(r: &Rig, judgment: &str, task: bool) {
    use theseus_core::ledger::LedgerRow;
    use theseus_protocol::LedgerKind;
    let task = if task { json!("a1b2c3") } else { json!(null) };
    let body = json!({"kind": "jev_notice", "judgment": judgment, "tool": "proc.run",
           "summary": format!("summary-{judgment}"), "percent": 65, "reasons": [],
           "line": "Jev: labels concealed 91% (risky 65%)", "call": format!("act_{judgment}"), "task": task,
           "labels": ["concealed 91%"], "for_labels": true, "announce": true});
    let (a, mut frame) = r.core.outbox.stage_to_operator(None, body).unwrap();
    let row = LedgerRow::new(
        LedgerKind::ToolNotified,
        None,
        None,
        json!({"id": format!("notice_{judgment}"), "by": "judge", "judgment": judgment,
               "pack": "security.v6", "for_labels": true, "labels": ["concealed 91%"],
               "post": a.correlation_id, "tool": "proc.run"}),
    );
    let mut rec = theseus_store::NewRecord::json(theseus_store::kinds::LEDGER, None, &row).unwrap();
    rec.key = Some(format!("notice_{judgment}"));
    frame.push(rec.scoped("judge:security"));
    r.core.store.append(&frame).unwrap();
    r.core.outbox.posted(&a);
}

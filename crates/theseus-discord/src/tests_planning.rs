//! A turn's planning under **Show planning** (issue 153), end to end through
//! the stand-in's gateway: what a turn writes before it calls its tools is in
//! sight while it runs and folds beside its steps when its reply is there; the
//! button opens it, from the session's record too, however old the turn; a
//! place that shows its steps open keeps it where it was written; and a turn's
//! last words are never in it.

use std::path::Path;
use std::sync::Arc;

use serde_json::json;
use theseus_core::provider::{FakeProvider, Scripted};
use theseus_sim::fake_discord::{Guild, Msg, DEFAULT_GUILD};

use crate::tests_gateway::{Rig, ANA, ANA_DM, LAB};

const FIRST: &str = "Let me look at the tide table first.";
const SECOND: &str = "Now the chart of the south side.";
const REPLY: &str = "High tide is at 7.";

/// ana's DM, with `words`.
fn without_lab(words: &str) -> String {
    format!("guild_id = \"{DEFAULT_GUILD}\"\n[[dm]]\nuser = \"{ANA}\"\nname = \"ana\"\n{words}")
}

/// `#lab`, bound private, and ana's DM, both with `words`.
fn bindings(words: &str) -> String {
    let lab = format!(
        "[[channel]]\nid = \"{LAB}\"\nname = \"lab\"\nusers = [\"{ANA}\"]\nmention_only = false\nprivate = true\n{words}"
    );
    format!("{}{lab}", without_lab(words))
}

fn guild() -> Guild {
    Guild::new(DEFAULT_GUILD, (ANA, "ana")).private_channel(LAB, "lab", &[ANA])
}

async fn rig(words: &str, script: impl FnOnce(&Path) -> Vec<Scripted>) -> Rig {
    Rig::start_on(
        |dir, _| {
            std::fs::create_dir_all(dir.join("work")).unwrap();
            Arc::new(FakeProvider::scripted(script(dir)))
        },
        guild(),
        &bindings(words),
        &[],
    )
    .await
}

/// A loop that says `words` and reads a file.
fn reads(dir: &Path, id: &str, words: &str) -> Scripted {
    let p = dir.join("work").join("tides.txt");
    std::fs::write(&p, "low tide 06:12\n").unwrap();
    Scripted::tools(
        words,
        &[(id, "fs_read", json!({"path": p.to_string_lossy()}))],
    )
}

/// Two loops of planning, then the reply.
fn planned(dir: &Path) -> Vec<Scripted> {
    vec![
        reads(dir, "r1", FIRST),
        reads(dir, "r2", SECOND),
        Scripted::text(REPLY),
    ]
}

fn labels(m: &Msg) -> Vec<String> {
    m.buttons.iter().map(|b| b.label.clone()).collect()
}

/// The DM's folds, oldest first.
fn folds(r: &Rig) -> Vec<Msg> {
    folds_in(r, ANA_DM)
}

fn folds_in(r: &Rig, channel: u64) -> Vec<Msg> {
    r.posted(channel)
        .into_iter()
        .filter(|m| m.buttons.iter().any(|b| b.custom_id.starts_with("fold:")))
        .collect()
}

fn holds(r: &Rig, words: &str) -> usize {
    r.posted(ANA_DM)
        .iter()
        .filter(|m| m.content.contains(words))
        .count()
}

/// The reply is delivered, and what its post deletes is gone.
fn delivered(r: &Rig, words: &str) -> bool {
    holds(r, words) > 0 && r.core.outbox.status("discord").pending == 0
}

/// The first fold's closed line says its planning. An older state of the fold on its way there may be written over the one the reply's post
/// wrote, for a moment, before the same comes again (`Folding::echo`): the reply being there is not yet the fold as it stays.
fn folded(r: &Rig, notes: &str) -> bool {
    folds(r).first().is_some_and(|f| f.content.ends_with(notes))
}

async fn opens(r: &Rig, fold: &Msg, button: &str, shows: &str) -> Msg {
    r.press(&fold.id, button, (ANA, "ana"));
    let channel = fold.channel.parse().unwrap();
    let now = || folds_in(r, channel).into_iter().find(|m| m.id == fold.id);
    r.until(&format!("{button} shows {shows:?}"), || {
        now().is_some_and(|m| m.content.contains(shows))
    })
    .await;
    now().unwrap()
}

#[tokio::test]
async fn planning_folds_beside_the_steps_when_the_reply_is_there() {
    let r = rig("", planned).await;
    r.say((ANA, "ana"), None, "When is high tide?");
    r.until("the reply and its fold", || {
        delivered(&r, REPLY) && folded(&r, "· 2 planning notes")
    })
    .await;
    let all = r.posted(ANA_DM);
    let f = folds(&r).remove(0);
    assert_eq!(f.content, "-# 2 steps: 2 reads · 2 planning notes");
    assert_eq!(labels(&f), ["Show steps", "Show planning"]);
    assert_eq!((holds(&r, FIRST), holds(&r, SECOND)), (0, 0), "{all:#?}");
    // One message for both, above the reply.
    let at = |id: &str| all.iter().position(|m| m.id == id).unwrap();
    let reply = all.iter().find(|m| m.content.contains(REPLY)).unwrap();
    assert_eq!((folds(&r).len(), at(&f.id) + 1), (1, at(&reply.id)));

    let open = opens(&r, &f, "Show planning", SECOND).await;
    assert_eq!(open.content, format!("-# Planning\n{FIRST}\n\n{SECOND}"));
    assert_eq!(labels(&open), ["Show steps", "Hide planning"]);
    let steps = opens(&r, &f, "Show steps", "`fs.read`").await;
    assert!(!steps.content.contains(FIRST), "one part at a time");
    assert_eq!(labels(&steps), ["Hide steps", "Show planning"]);
    let closed = opens(&r, &f, "Hide steps", "2 planning notes").await;
    assert_eq!(closed.content, f.content);
}

/// While the turn runs its planning is a message as it always was; the reply
/// takes it into the fold.
#[tokio::test]
async fn planning_is_in_sight_while_the_turn_runs() {
    let r = rig("", |dir| {
        let gate = dir.join("work").join("gate");
        let wait = format!(
            "while [ ! -f {} ]; do sleep 0.1; done",
            gate.to_string_lossy()
        );
        vec![
            Scripted::tools(
                FIRST,
                &[("w1", "proc_run", json!({"argv": ["sh", "-c", wait]}))],
            ),
            Scripted::text(REPLY),
        ]
    })
    .await;
    r.say((ANA, "ana"), None, "When is high tide?");
    r.until("the planning and the call", || {
        holds(&r, FIRST) == 1 && !folds(&r).is_empty()
    })
    .await;
    let has = |r: &Rig, l: &str| labels(&folds(r)[0]).contains(&l.to_string());
    assert!(has(&r, "Show steps") && !has(&r, "Show planning"));
    std::fs::write(r.dir.path().join("work").join("gate"), "").unwrap();
    r.until("the reply and its fold", || {
        delivered(&r, REPLY) && folded(&r, "1 planning note")
    })
    .await;
    assert_eq!(holds(&r, FIRST), 0);
    assert!(has(&r, "Show steps") && has(&r, "Show planning"));
}

/// A place bound `steps = "open"` keeps its planning where it was written, as
/// it keeps its steps: no fold, nothing deleted.
#[tokio::test]
async fn a_place_with_open_steps_keeps_its_planning_where_it_was() {
    let r = rig("steps = \"open\"\n", planned).await;
    r.say((ANA, "ana"), None, "When is high tide?");
    r.until("the reply", || delivered(&r, REPLY)).await;
    assert_eq!((holds(&r, FIRST), holds(&r, SECOND)), (1, 1));
    assert!(folds(&r).is_empty());
}

/// The last words of a turn are its reply, though it called a tool after them
/// and said nothing more; only what came before them folds. A turn with one
/// thing to say keeps it.
#[tokio::test]
async fn a_turns_last_words_are_never_hidden() {
    let r = rig("", |dir| {
        vec![
            reads(dir, "r1", FIRST),
            reads(dir, "r2", "High tide is at 7. Checking it once more."),
            Scripted::text(""),
            reads(dir, "r3", "Low tide is at 1."),
            Scripted::text(""),
        ]
    })
    .await;
    // The words are in sight while the turn runs too: wait for its end.
    let ended = |n| r.ledger("turn.ended").len() == n;
    r.say((ANA, "ana"), None, "When is high tide?");
    r.until("the first reply, its planning folded", || {
        ended(1)
            && delivered(&r, "Checking it once more.")
            && holds(&r, FIRST) == 0
            && folded(&r, "· 1 planning note")
    })
    .await;
    assert_eq!(holds(&r, FIRST), 0);
    assert!(folds(&r)[0].content.ends_with("· 1 planning note"));
    r.say((ANA, "ana"), None, "And low tide?");
    r.until("the second reply and its fold", || {
        ended(2) && delivered(&r, "Low tide is at 1.") && folds(&r).len() == 2
    })
    .await;
    assert_eq!(labels(&folds(&r)[1]), ["Show steps"], "no planning");
}

/// A place that shows no steps has no fold's message, so its planning's first
/// message becomes the fold, where it was: over the reply, and still an answer
/// to the owner's message. Its button works after the place starts again too.
#[tokio::test]
async fn with_no_steps_shown_the_plannings_message_becomes_the_fold() {
    const HIDDEN: &str = "show_tools = false\nshow_thinking = false\n";
    let r = rig(HIDDEN, planned).await;
    let asked = r.say((ANA, "ana"), Some(LAB), "When is high tide?");
    let all = || r.posted(LAB);
    let has = |words: &str| all().iter().any(|m| m.content.contains(words));
    r.until("the reply", || {
        has(REPLY) && r.core.outbox.status("discord").pending == 0
    })
    .await;
    let f = folds_in(&r, LAB).remove(0);
    assert_eq!(f.content, "-# 2 planning notes");
    assert_eq!(labels(&f), ["Show planning"]);
    assert_eq!(f.versions[0], FIRST, "the planning's own message");
    assert_eq!(f.reply_to.as_deref(), Some(asked.as_str()));
    assert!(!has(FIRST) && !has(SECOND), "{:#?}", all());
    let open = opens(&r, &f, "Show planning", SECOND).await;
    assert_eq!(labels(&open), ["Hide planning"]);
    opens(&r, &f, "Hide planning", "2 planning notes").await;

    let file = r.dir.path().join("bindings.toml");
    let bound = || {
        let all = r.core.bindings.all();
        let mut places = all.iter().flat_map(|b| &b.places);
        places.any(|p| p.label == "#lab")
    };
    std::fs::write(&file, without_lab(HIDDEN)).unwrap();
    r.until("#lab unbound", || !bound()).await;
    std::fs::write(&file, bindings(HIDDEN)).unwrap();
    r.until("#lab bound again", bound).await;
    opens(&r, &f, "Show planning", FIRST).await;
}

/// However many turns came after it, and in the conversation before a `/new`
/// too, a fold opens: its words are read back from the session's record.
#[tokio::test]
async fn planning_opens_long_after_its_turn() {
    const LATER: usize = 9;
    let r = rig("", |dir| {
        let mut s = planned(dir);
        s.extend((0..LATER).map(|i| Scripted::text(&format!("Later answer {i}."))));
        s
    })
    .await;
    r.say((ANA, "ana"), None, "When is high tide?");
    r.until("the reply", || delivered(&r, REPLY)).await;
    let f = folds(&r).remove(0);
    for i in 0..LATER {
        r.say((ANA, "ana"), None, "And then?");
        let words = format!("Later answer {i}.");
        r.until("a later answer", || delivered(&r, &words)).await;
    }
    r.say((ANA, "ana"), None, "/new");
    r.until("a fresh conversation", || {
        delivered(&r, "A fresh conversation starts here")
    })
    .await;
    let before = r.posted(ANA_DM).len();
    r.say((ANA, "ana"), None, "And here?");
    r.until("its answer", || {
        r.posted(ANA_DM).len() > before && r.core.outbox.status("discord").pending == 0
    })
    .await;
    r.core.store.flush_waiting();
    let open = opens(&r, &f, "Show planning", SECOND).await;
    assert_eq!(open.content, format!("-# Planning\n{FIRST}\n\n{SECOND}"));
    opens(&r, &f, "Show steps", "`fs.read`").await;
    // Opened, it is held as any fold is: a place set to hide its steps takes
    // them out of it at once, and its planning stays behind its button.
    let hidden = "show_tools = false\nshow_thinking = false\n";
    let text = bindings(hidden);
    std::fs::write(r.dir.path().join("bindings.toml"), text).unwrap();
    r.until("the steps gone, the planning not", || {
        let now = folds(&r).into_iter().find(|m| m.id == f.id).unwrap();
        now.content == "-# 2 planning notes" && labels(&now) == ["Show planning"]
    })
    .await;
    opens(&r, &f, "Show planning", FIRST).await;
}

/// A fold with a notified call's control, its steps and its planning, whose
/// place then hides its tools and its thinking: the steps and the control go
/// at once and the planning stays, behind the only button left.
#[tokio::test]
async fn a_place_that_hides_its_steps_later_keeps_the_planning_button() {
    let r = rig("", |_| {
        let call = json!({"argv": ["sh", "-c", "echo tides"]});
        vec![
            Scripted::tools(FIRST, &[("c1", "proc_run", call)]),
            Scripted::text(REPLY),
        ]
    })
    .await;
    r.say((ANA, "ana"), None, "When is high tide?");
    r.until("the reply", || delivered(&r, REPLY)).await;
    let f = folds(&r).remove(0);
    assert_eq!(f.content, "-# 1 step: 1 command · 1 planning note");
    let had = labels(&f);
    assert_eq!(had.len(), 3, "the control too: {had:?}");
    assert!(had.ends_with(&["Show steps".into(), "Show planning".into()]));
    let words = "show_tools = false\nshow_thinking = false\n";
    std::fs::write(r.dir.path().join("bindings.toml"), bindings(words)).unwrap();
    r.until("the planning alone", || {
        let f = folds(&r).remove(0);
        f.content == "-# 1 planning note" && labels(&f) == ["Show planning"]
    })
    .await;
    opens(&r, &f, "Show planning", FIRST).await;
}

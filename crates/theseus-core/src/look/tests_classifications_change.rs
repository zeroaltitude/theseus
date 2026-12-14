//! The classifications tool's writes (issue 118, lines Update, Create, Remove and the owner's press): a drafted
//! version is stored and stands nowhere; a move that makes a version act, or turns off or loosens one that acts, is
//! the owner's card and writes nothing until he presses it; a created classification is asked in shadow beside the
//! inbound batch and recorded, and `remove` retires it without touching its past.

use std::time::{Duration, Instant};

use serde_json::{json, Value};
use theseus_judge::fake::{FakeJev, Scripted as Jev};
use theseus_judge::pack;

use super::classifications::{ask_of, words};
use crate::judge::{created, rubrics};
use crate::tests_judge::{rig_on, texts};
use crate::Core;

fn say(c: &Core, v: Value) -> String {
    words(c, &ask_of(&v).unwrap(), "ses_me", "trn_me").unwrap_or_else(|e| format!("REFUSED {e}"))
}

/// An embedded version's text as another version (and, given one, another classification).
fn text_as(name: &str, id: Option<&str>, version: u32) -> String {
    let (_, t) = pack::EMBEDDED.iter().find(|(n, _)| *n == name).unwrap();
    let from = name.rsplit_once(".v").unwrap();
    let mut t = t.replace(
        &format!("\nversion = {}\n", from.1),
        &format!("\nversion = {version}\n"),
    );
    if let Some(id) = id {
        t = t.replace(
            &format!("\nid = \"{}\"\n", from.0),
            &format!("\nid = \"{id}\"\n"),
        );
    }
    t
}

fn rows(c: &Core, pack: &str) -> Vec<theseus_protocol::packs::PackModeRow> {
    c.runner.judge.ladder().rows_of(pack)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_draft_is_a_new_version_stored_beside_the_old_that_stands_nowhere() {
    let jev = FakeJev::start().unwrap();
    let r = rig_on(texts(0), Some(&jev), |_| {});
    let c = &r.core;
    // A draft is numbered in the learned versions' range, never a shipped version's.
    let wrong = say(
        c,
        json!({"do": "update", "classification": "split", "toml": text_as("split.v1", None, 2)}),
    );
    assert!(wrong.contains("split's next version is 101"), "{wrong}");
    let other = say(
        c,
        json!({"do": "update", "classification": "classify", "toml": text_as("split.v1", None, 101)}),
    );
    assert!(other.contains("the text's id is \"split\""), "{other}");
    let broken = say(
        c,
        json!({"do": "update", "classification": "split", "toml": "id = \"split\""}),
    );
    assert!(
        broken.contains("does not load, so nothing was written"),
        "{broken}"
    );
    // A classification no point asks takes no draft: it would stand nowhere (since bundle 246 every classification a
    // point asks takes one, `tests_classifications_every`).
    let unasked = say(
        c,
        json!({"do": "update", "classification": "citation", "toml": text_as("citation.v1", None, 101)}),
    );
    assert!(unasked.contains("no point asks citation"), "{unasked}");
    // And people, refused before bundle 246 (its point asked only the version code names), now takes one.
    let people = say(
        c,
        json!({"do": "update", "classification": "people", "toml": text_as("people.v2", None, 101)}),
    );
    assert!(people.starts_with("Drafted people.v101"), "{people}");

    let text = text_as("split.v1", None, 101).replace("Would the work", "Would all the work");
    let drafted = say(
        c,
        json!({"do": "update", "classification": "split", "toml": text}),
    );
    assert!(
        drafted.starts_with("Drafted split.v101 (rb_split_1), from split.v1."),
        "{drafted}"
    );
    // Stored twice in one frame: as a learned version is, and as its rubric's record.
    let l = c
        .runner
        .judge
        .lineage()
        .get(&c.store, "split.v101")
        .unwrap();
    assert_eq!(
        (l.root.as_str(), l.parent.as_str()),
        ("split.v1", "split.v1")
    );
    assert!(l.proposal.contains("trn_me"), "{}", l.proposal);
    let stored = rubrics::read(&c.store, "split").unwrap();
    assert_eq!(stored.rubrics.len(), 1);
    assert_eq!(stored.rubrics[0].source, rubrics::DRAFTED);
    // It stands nowhere: the place is the build's until a move.
    assert_eq!(
        c.runner.judge.placed_read("split.v1", "ses_any"),
        "split.v1"
    );
    assert!(rows(c, "split.v101").is_empty());
    // Asked again, nothing more is written; and the seed finds it recorded.
    let again = say(
        c,
        json!({"do": "update", "classification": "split", "toml": text}),
    );
    assert!(
        again.contains("already stored with this text, as rb_split_1"),
        "{again}"
    );
    let learned = c.runner.judge.lineage().all(&c.store);
    let missing = rubrics::missing(&c.store, &learned).unwrap();
    let names: Vec<String> = missing
        .iter()
        .map(|m| String::from_utf8_lossy(&m.payload).to_string())
        .collect();
    assert!(
        !names.iter().any(|n| n.contains("\"split.v101\"")),
        "{names:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn making_a_version_act_or_loosening_one_that_acts_is_the_owners_card() {
    let jev = FakeJev::start().unwrap();
    let r = rig_on(texts(0), Some(&jev), |_| {});
    let c = &r.core;
    // split.v1 is wired in shadow: a draft runs in its place with no card, and comes off it with none.
    say(
        c,
        json!({"do": "update", "classification": "split", "toml": text_as("split.v1", None, 101)}),
    );
    let shadow = say(
        c,
        json!({"do": "place", "version": "split.v101", "move_to": "shadow", "why": "try it"}),
    );
    assert!(
        shadow.contains("split.v101 is in shadow: written"),
        "{shadow}"
    );
    assert_eq!(
        c.runner.judge.placed_read("split.v1", "ses_any"),
        "split.v101"
    );
    let row = rows(c, "split.v101").pop().unwrap();
    assert_eq!(
        (row.who.as_str(), row.via.as_str()),
        ("owner", "look.classifications")
    );
    assert!(c.confirm_list().unwrap().is_empty());
    // Making it act is his press: a card, nothing written.
    let live = say(
        c,
        json!({"do": "place", "version": "split.v101", "move_to": "live"}),
    );
    assert!(
        live.contains("is the owner's press: a card is in his DM"),
        "{live}"
    );
    assert_eq!(
        rows(c, "split.v101").len(),
        1,
        "nothing written before the press"
    );
    let listed = c.confirm_list().unwrap();
    assert_eq!(listed.len(), 1);
    assert!(
        listed[0]
            .reason
            .starts_with("Move split.v101 from shadow to live?"),
        "{}",
        listed[0].reason
    );
    // His press writes it.
    let q = listed[0].correlation_id.clone();
    c.confirm_action(&q, true, None, "cli").unwrap();
    let written = rows(c, "split.v101").pop().unwrap();
    assert_eq!(written.mode, "live");
    assert_eq!(written.question.as_deref(), Some(q.as_str()));
    // A version that acts now, moved anywhere, is his press.
    let off = say(
        c,
        json!({"do": "place", "version": "split.v101", "move_to": "off"}),
    );
    assert!(off.contains("owner's press"), "{off}");
    // Any move of a version the build has is his press: code names it, and what reads it may act whatever its mode.
    let built = say(
        c,
        json!({"do": "place", "version": "split.v1", "move_to": "off"}),
    );
    assert!(built.contains("owner's press"), "{built}");
    let classify = crate::judge::inbound::CLASSIFY_PACK;
    let loosened = say(
        c,
        json!({"do": "place", "version": classify, "move_to": "shadow"}),
    );
    assert!(loosened.contains("owner's press"), "{loosened}");
    // A canary takes a share; a move goes to one of four places.
    assert!(say(
        c,
        json!({"do": "place", "version": "split.v101", "move_to": "canary"})
    )
    .contains("share"));
    assert!(say(
        c,
        json!({"do": "place", "version": "split.v101", "move_to": "rolled_back"})
    )
    .starts_with("REFUSED"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_draft_in_or_out_of_the_place_of_a_version_that_acts_is_the_owners_card() {
    let jev = FakeJev::start().unwrap();
    let r = rig_on(texts(0), Some(&jev), |_| {});
    let c = &r.core;
    let classify = crate::judge::inbound::CLASSIFY_PACK;
    // A draft put in shadow in the place of a version that acts (classify is live) is his press, and so is taking it
    // off again once placed: the place would go back to the live root.
    let d = say(
        c,
        json!({"do": "update", "classification": "classify", "toml": text_as(classify, None, 101)}),
    );
    assert!(d.starts_with("Drafted classify.v101"), "{d}");
    assert!(c.move_needs_press("classify.v101", crate::judge::ladder::Rung::Shadow));
    assert!(
        !c.move_needs_press("classify.v101", crate::judge::ladder::Rung::Off),
        "it stands nowhere yet"
    );
    let displaced = say(
        c,
        json!({"do": "place", "version": "classify.v101", "move_to": "shadow"}),
    );
    assert!(displaced.contains("owner's press"), "{displaced}");
    let cards = c.confirm_list().unwrap();
    let card = cards
        .iter()
        .find(|q| {
            q.reason
                .starts_with("Move classify.v101 from off to shadow?")
        })
        .unwrap();
    c.confirm_action(&card.correlation_id, true, None, "cli")
        .unwrap();
    assert_eq!(
        c.runner.judge.placed_read(classify, "ses_any"),
        "classify.v101"
    );
    assert!(c.move_needs_press("classify.v101", crate::judge::ladder::Rung::Off));
}

/// A created classification's text: split.v1's words under a new id and question.
fn tone(version: u32) -> String {
    text_as("split.v1", Some("tone"), version).replace("[questions.split]", "[questions.tone]")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_created_classification_is_asked_in_shadow_and_removed_without_its_past() {
    let jev = FakeJev::start().unwrap();
    crate::tests_route_open::says(&jev, "sonnet", "high", 0.95);
    jev.script(
        "tone",
        Jev::Choice {
            option: "splits_by_area".into(),
            confidence: 0.91,
        },
    );
    let o = crate::tests_route_open::open(&jev, 2, |_| {});
    let c = &o.r.core;
    // Only on a point and state the build asks one at, never under the build's own name, and never acting.
    let gate = say(
        c,
        json!({"do": "create", "stage": "before_tool_call", "toml": tone(1)}),
    );
    assert!(
        gate.contains(
            "a classification created before_tool_call is asked where the build asks one there"
        ) && gate.contains("point = \"gate\" with state = \"security2\""),
        "{gate}"
    );
    let nowhere = say(
        c,
        json!({"do": "create", "stage": "at_bedtime", "toml": tone(1)}),
    );
    assert!(nowhere.contains("\"at_bedtime\" is no stage"), "{nowhere}");
    let own = say(
        c,
        json!({"do": "create", "stage": "after_user_message", "toml": text_as("split.v1", None, 1)}),
    );
    assert!(own.contains("the build's own classification"), "{own}");
    let acts = say(
        c,
        json!({"do": "create", "stage": "after_user_message", "toml": tone(1).replace("action = \"none\"", "action = \"notice\"")}),
    );
    assert!(acts.contains("REFUSED"), "{acts}");
    let made = say(
        c,
        json!({"do": "create", "stage": "after_user_message", "toml": tone(1)}),
    );
    assert!(
        made.starts_with("Created tone.v1 (rb_tone_1) after_user_message"),
        "{made}"
    );
    assert_eq!(created::read(&c.store).unwrap().len(), 1);
    let stages = say(c, json!({"stage": "after_user_message"}));
    assert!(
        stages.contains("- tone.v1 (rb_tone_1; created here; 1 stored versions): shadow"),
        "{stages}"
    );
    // It cannot be made to act.
    let live = say(
        c,
        json!({"do": "place", "version": "tone.v1", "move_to": "live"}),
    );
    assert!(live.contains("created here"), "{live}");

    // A message of the owner's asks it, in shadow, and its answer is recorded.
    let res = crate::tests_route::turn(
        c,
        None,
        "Look over the harbour charts and tell me what changed.",
        None,
    )
    .await;
    let t0 = Instant::now();
    let tone_rows = loop {
        let got: Vec<_> = crate::tests_judge::kinds(&c.store, "judge.call")
            .into_iter()
            .filter(|j| j.data["pack"] == "tone.v1")
            .collect();
        if !got.is_empty() {
            break got;
        }
        assert!(t0.elapsed() < Duration::from_secs(20), "tone.v1 was asked");
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert_eq!(tone_rows[0].data["mode"], "shadow");
    assert_eq!(tone_rows[0].turn_id.as_deref(), Some(res.turn_id.as_str()));
    let found = say(c, json!({"do": "search", "classification": "tone"}));
    assert!(
        found.contains("tone.v1 (rb_tone_1) after_user_message"),
        "{found}"
    );

    // A new version is asked from the next message on; removal retires it and keeps the past.
    let v2 = say(
        c,
        json!({"do": "update", "classification": "tone", "toml": tone(2)}),
    );
    assert!(v2.starts_with("Wrote tone.v2 (rb_tone_2)"), "{v2}");
    assert!(c.runner.judge.created().is_created("tone.v2"));
    assert!(!c.runner.judge.created().is_created("tone.v1"));
    let gone = say(c, json!({"do": "remove", "classification": "tone"}));
    assert!(gone.starts_with("Retired tone"), "{gone}");
    assert!(c
        .runner
        .judge
        .created()
        .at(theseus_judge::pack::Point::Inbound)
        .is_empty());
    let after = say(c, json!({"stage": "after_user_message"}));
    assert!(after.contains("retired: asked no more"), "{after}");
    assert_eq!(
        rubrics::read(&c.store, "tone").unwrap().rubrics.len(),
        2,
        "every version kept"
    );
    let still = say(c, json!({"do": "search", "classification": "tone"}));
    assert!(still.contains("tone.v1 (rb_tone_1)"), "{still}");
    assert!(say(c, json!({"do": "remove", "classification": "tone"})).contains("retired already"));
}

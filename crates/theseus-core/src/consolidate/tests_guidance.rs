//! The dream writes guidance (theseus-olt3h), through a whole core and a
//! scripted provider: a category five sessions hold gets its first guidance,
//! four get none, an answer over 400 characters is refused and never cut, the
//! night stops at `[memory] synth_limit_usd_per_day`, and the undo restores the
//! empty guidance.

use std::sync::Arc;

use theseus_ontology::{
    Category, CategoryId, MemberList, Membership, Ontology, Origin, Record, DREAM_GUIDANCE_MAX,
};
use theseus_protocol::{now_unix_ms, SessionKind};

use super::guidance::{INSTRUCTIONS, MARK, MAX_TOKENS, PER_NIGHT};
use crate::node::Node;
use crate::provider::FakeProvider;
use crate::routing::model::{OPUS, SONNET};
use crate::rpc::Parts;
use crate::session::{SessionRecord, TargetRef};
use crate::store::Store;
use crate::{Config, Core};

const ANSWER: &str = "The harbour survey logs tides at the north gauge every Monday.";

struct Rig {
    core: Arc<Core>,
    model: Arc<FakeProvider>,
    _dir: tempfile::TempDir,
}

fn rig(reply: &str, tweak: impl FnOnce(&mut Config)) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = Config::example();
    cfg.server.state_dir = dir.path().to_string_lossy().into_owned();
    cfg.tools.roots = vec![];
    tweak(&mut cfg);
    let store = Store::open(&dir.path().join("store")).unwrap();
    let model = Arc::new(FakeProvider {
        reply: reply.into(),
        ..FakeProvider::default()
    });
    let core = Core::build(Parts::for_tests(cfg, model.clone(), store)).unwrap();
    Rig {
        core,
        model,
        _dir: dir,
    }
}

fn id(s: &str) -> CategoryId {
    CategoryId::parse(s).unwrap()
}

/// A person's session that last used the live profile, with two messages.
fn session(core: &Core, sid: &str, title: &str, first: &str, last: &str, active: u64) {
    let mut rec = SessionRecord::new(SessionKind::Conversation, None);
    rec.session_id = sid.into();
    rec.title = Some(title.into());
    rec.last_active_ms = active;
    let (live, _) = core.live_profile();
    let t = core.runner.resolve_target(&live, None, None, None).unwrap();
    rec.last_target = Some(TargetRef {
        profile: t.profile,
        provider: t.provider,
        model: t.model,
    });
    core.store.put_session(sid, &rec).unwrap();
    for text in [first, last] {
        let n = Node::user(sid, None, "test", text);
        core.store.append(&[n.record().unwrap()]).unwrap();
    }
}

/// A category `name` a machine wrote, held by `n` sessions.
fn plant(core: &Core, slug: &str, by: &str, n: usize) {
    let category = format!("topic:{slug}");
    let mut records = vec![Record::Category(Category::new(id(&category), slug, by))];
    let at = now_unix_ms();
    for i in 0..n {
        let sid = format!("{slug}-{i}");
        session(
            core,
            &sid,
            &format!("{slug} session {i}"),
            &format!("first words of {slug} {i}"),
            &format!("last words of {slug} {i}"),
            at - i as u64,
        );
        records.push(Record::Members(MemberList {
            session: sid,
            kind: "topic".into(),
            members: vec![Membership {
                category: id(&category),
                origin: Origin::Jev,
                confidence: Some(0.9),
                as_of_ms: at,
            }],
        }));
    }
    if by.starts_with("jev") {
        core.ontology_machine_write(Origin::Jev, "j-0001", records)
            .unwrap();
    } else {
        core.runner
            .ontology
            .write(&core.store, records, Origin::Operator, |_| Ok(vec![]))
            .unwrap();
    }
}

fn snapshot(core: &Core) -> Arc<Ontology> {
    core.runner.ontology.snapshot(&core.store).unwrap()
}

fn asked(model: &FakeProvider) -> usize {
    model
        .requests()
        .iter()
        .filter(|r| r.system.iter().any(|b| b["text"] == INSTRUCTIONS))
        .count()
}

#[tokio::test]
async fn the_dream_writes_guidance_for_a_category_of_five() {
    let r = rig(ANSWER, |_| {});
    plant(&r.core, "harbour", "jev:j-0001", 5);
    let before = snapshot(&r.core);
    let done = r.core.dream_guidance(now_unix_ms()).await.unwrap();
    assert_eq!((done.written.len(), done.refused, done.waiting), (1, 0, 0));
    let write = done.written[0].clone();
    assert!(write.starts_with("dream-"), "{write}");
    let o = snapshot(&r.core);
    let g = o.guidance(&id("topic:harbour")).expect("guidance");
    assert_eq!(g.text, ANSWER);
    assert_eq!(g.added_by, format!("dream:{write}"));
    // The request names the category and each session's title and two messages.
    let request = r
        .model
        .requests()
        .into_iter()
        .find(|q| q.system.iter().any(|b| b["text"] == INSTRUCTIONS))
        .expect("the call");
    let content = request.messages[0]["content"][0]["text"].as_str().unwrap();
    assert!(content.contains("Category: harbour"), "{content}");
    assert!(content.contains("harbour session 0"), "{content}");
    assert!(
        content.contains("First: first words of harbour 0"),
        "{content}"
    );
    assert!(
        content.contains("Last: last words of harbour 4"),
        "{content}"
    );
    // The undo restores the empty guidance, one version on.
    r.core.ontology_undo(&write, "test", "test").unwrap();
    let back = snapshot(&r.core);
    assert!(back
        .guidance(&id("topic:harbour"))
        .is_none_or(|g| g.is_empty()));
    assert_ne!(*back, *before, "the guidance's version moved");
    // The spend is kept where a restart reads it back.
    let mark: super::guidance::DreamMark = r.core.store.get_meta(MARK).unwrap().unwrap();
    assert!(mark.spent_usd > 0.0, "{mark:?}");
}

#[tokio::test]
async fn four_sessions_get_none() {
    let r = rig(ANSWER, |_| {});
    plant(&r.core, "harbour", "jev:j-0001", 4);
    let done = r.core.dream_guidance(now_unix_ms()).await.unwrap();
    assert_eq!((done.written.len(), asked(&r.model)), (0, 0));
    assert!(snapshot(&r.core).guidance(&id("topic:harbour")).is_none());
}

#[tokio::test]
async fn guidance_over_400_characters_is_refused_not_cut() {
    let long = "x".repeat(DREAM_GUIDANCE_MAX + 1);
    let r = rig(&long, |_| {});
    plant(&r.core, "harbour", "jev:j-0001", 5);
    let done = r.core.dream_guidance(now_unix_ms()).await.unwrap();
    assert_eq!((done.written.len(), done.refused), (0, 1));
    assert_eq!(asked(&r.model), 1, "it was asked");
    assert!(snapshot(&r.core).guidance(&id("topic:harbour")).is_none());
    // The call was paid for, and counted.
    assert!(done.spent > 0);
}

/// Guidance cut off at its cap (theseus-050g2) is refused, never written;
/// the request asks with thinking on, under [`MAX_TOKENS`].
#[tokio::test]
async fn guidance_cut_off_at_its_cap_is_refused() {
    let r = rig(ANSWER, |_| {});
    *r.model.script.lock().unwrap() = [crate::provider::Scripted::Blocks {
        blocks: vec![serde_json::json!({"type": "text", "text": "The harbour survey logs"})],
        stop_reason: "max_tokens".into(),
    }]
    .into();
    plant(&r.core, "harbour", "jev:j-0001", 5);
    let done = r.core.dream_guidance(now_unix_ms()).await.unwrap();
    assert_eq!((done.written.len(), done.refused), (0, 1));
    assert!(snapshot(&r.core).guidance(&id("topic:harbour")).is_none());
    let request = r
        .model
        .requests()
        .into_iter()
        .find(|q| q.system.iter().any(|b| b["text"] == INSTRUCTIONS))
        .expect("the call");
    assert_eq!(
        request.thinking, None,
        "nothing is sent to turn thinking off: the model's own runs"
    );
    assert_eq!(request.max_tokens, MAX_TOKENS);
}

/// A profile whose model thinks whether asked or not (the current Opus) still waits,
/// counted, with nothing sent or reserved: the same categories are not
/// re-asked every night (theseus-ohiu8). Thinking being on since 2026-11-07
/// does not lift it — [`MAX_TOKENS`] is sized for Sonnet's thinking, not for
/// an always-thinking model's, and such a model is reachable only as a pin.
#[tokio::test]
async fn a_category_whose_model_always_thinks_waits_unasked() {
    // Pinned: a set key is the one way to put the dream on such a model.
    let r = rig(ANSWER, |c| {
        c.memory.synth_profile = Some("opus".into());
        c.model.live = "opus".into();
    });
    plant(&r.core, "harbour", "jev:j-0001", 5);
    let (live, _) = r.core.live_profile();
    let t = r
        .core
        .runner
        .resolve_target(&live, None, None, None)
        .unwrap();
    assert_eq!(t.model, OPUS);
    for night in 0..3 {
        let done = r.core.dream_guidance(now_unix_ms() + night).await.unwrap();
        assert_eq!(
            (done.written.len(), done.refused, done.waiting, done.spent),
            (0, 0, 1, 0),
            "night {night}"
        );
    }
    assert_eq!(asked(&r.model), 0, "no call over three nights");
    assert!(snapshot(&r.core).guidance(&id("topic:harbour")).is_none());
}

#[tokio::test]
async fn the_dream_stops_at_synth_limit() {
    let r = rig(ANSWER, |c| c.memory.synth_limit_usd_per_day = 0.0);
    plant(&r.core, "harbour", "jev:j-0001", 5);
    let done = r.core.dream_guidance(now_unix_ms()).await.unwrap();
    assert_eq!((done.written.len(), asked(&r.model)), (0, 0));
    assert!(done.stopped.is_some(), "{done:?}");
}

/// The operator's category, a category four hold, and a fourth category past
/// the night's three are left alone; the most held come first.
#[tokio::test]
async fn the_operators_categories_are_left_and_three_a_night_are_written() {
    let r = rig(ANSWER, |_| {});
    plant(&r.core, "alpha", "operator", 9);
    for (slug, n) in [("bravo", 5), ("charlie", 8), ("delta", 6), ("echo", 7)] {
        plant(&r.core, slug, "jev:j-0001", n);
    }
    let done = r.core.dream_guidance(now_unix_ms()).await.unwrap();
    assert_eq!(done.written.len(), PER_NIGHT);
    let o = snapshot(&r.core);
    for slug in ["charlie", "echo", "delta"] {
        assert!(
            o.guidance(&id(&format!("topic:{slug}"))).is_some(),
            "{slug}"
        );
    }
    for slug in ["alpha", "bravo"] {
        assert!(
            o.guidance(&id(&format!("topic:{slug}"))).is_none(),
            "{slug}"
        );
    }
    // The next night takes the next one.
    let next = r.core.dream_guidance(now_unix_ms() + 1).await.unwrap();
    assert_eq!(next.written.len(), 1);
    assert!(snapshot(&r.core).guidance(&id("topic:bravo")).is_some());
}

/// Sessions that last used different profiles make the category wait.
#[tokio::test]
async fn a_category_whose_sessions_last_used_two_profiles_waits() {
    let r = rig(ANSWER, |c| {
        c.memory.synth_profile = Some(crate::config::memory::SUMMARY_SESSION.into())
    });
    plant(&r.core, "harbour", "jev:j-0001", 5);
    let mut rec: SessionRecord = r.core.store.get_session("harbour-0").unwrap().unwrap();
    rec.last_target.as_mut().unwrap().profile = "another".into();
    r.core.store.put_session("harbour-0", &rec).unwrap();
    let done = r.core.dream_guidance(now_unix_ms()).await.unwrap();
    assert_eq!(
        (done.written.len(), done.waiting, asked(&r.model)),
        (0, 1, 0)
    );
}

/// A session whose person's text cannot be read is left out of the call, and
/// the category is still written for from the five that can (theseus-23wd8):
/// one unreadable session no longer makes the whole category wait.
#[tokio::test]
async fn the_dream_skips_an_unreadable_session() {
    let r = rig(ANSWER, |_| {});
    plant(&r.core, "harbour", "jev:j-0001", 5);
    // A sixth, the newest, that holds the category and has no message.
    let mut rec: SessionRecord = r.core.store.get_session("harbour-0").unwrap().unwrap();
    rec.session_id = "harbour-quiet".into();
    rec.title = Some("harbour session quiet".into());
    rec.last_active_ms = now_unix_ms() + 60_000;
    r.core.store.put_session("harbour-quiet", &rec).unwrap();
    r.core
        .ontology_machine_write(
            Origin::Jev,
            "j-0002",
            vec![Record::Members(MemberList {
                session: "harbour-quiet".into(),
                kind: "topic".into(),
                members: vec![Membership {
                    category: id("topic:harbour"),
                    origin: Origin::Jev,
                    confidence: Some(0.9),
                    as_of_ms: now_unix_ms(),
                }],
            })],
        )
        .unwrap();
    let done = r.core.dream_guidance(now_unix_ms()).await.unwrap();
    assert_eq!((done.written.len(), done.waiting), (1, 0), "{done:?}");
    let request = r
        .model
        .requests()
        .into_iter()
        .find(|q| q.system.iter().any(|b| b["text"] == INSTRUCTIONS))
        .expect("the call");
    let content = request.messages[0]["content"][0]["text"].as_str().unwrap();
    assert!(!content.contains("harbour session quiet"), "{content}");
    assert!(content.contains("[5] harbour session"), "{content}");
    assert!(!content.contains("[6]"), "{content}");
}

/// `[ontology] dream_guidance = false` is the dream's rollback: no call, and
/// nothing written.
#[tokio::test]
async fn dream_guidance_off_writes_nothing() {
    let r = rig(ANSWER, |c| c.ontology.dream_guidance = false);
    plant(&r.core, "harbour", "jev:j-0001", 5);
    let before = snapshot(&r.core);
    let last = r.core.store.last_position();
    let done = r.core.dream_guidance(now_unix_ms()).await.unwrap();
    assert_eq!(done, super::guidance::Dreamed::default());
    assert_eq!(asked(&r.model), 0);
    assert_eq!(*snapshot(&r.core), *before);
    assert_eq!(r.core.store.last_position(), last, "a record was written");
    assert!(r
        .core
        .store
        .get_meta::<super::guidance::DreamMark>(MARK)
        .unwrap()
        .is_none());
}

/// A category that waits says why: a model that thinks unasked names itself,
/// disagreeing profiles say so, and `waiting` stays the total (theseus-wdzmj).
/// (Planted revert: one reason for every cause.)
#[tokio::test]
async fn a_waiting_category_says_why() {
    // A set key pins, so the dream's own model (theseus-xdi65) is not in play.
    let r = rig(ANSWER, |c| {
        c.memory.synth_profile = Some("opus".into());
        c.model.live = "opus".into();
    });
    plant(&r.core, "harbour", "jev:j-0001", 5);
    let done = r.core.dream_guidance(now_unix_ms()).await.unwrap();
    assert_eq!(done.waiting, 1);
    let want: std::collections::BTreeMap<String, u64> =
        [(format!("{OPUS} thinks unasked"), 1)].into();
    assert_eq!(done.waits, want);

    let r = rig(ANSWER, |c| {
        c.memory.synth_profile = Some(crate::config::memory::SUMMARY_SESSION.into())
    });
    plant(&r.core, "harbour", "jev:j-0001", 5);
    let mut rec: SessionRecord = r.core.store.get_session("harbour-0").unwrap().unwrap();
    rec.last_target.as_mut().unwrap().profile = "another".into();
    r.core.store.put_session("harbour-0", &rec).unwrap();
    let done = r.core.dream_guidance(now_unix_ms()).await.unwrap();
    assert_eq!(done.waiting, 1);
    let want: std::collections::BTreeMap<String, u64> =
        [("sessions last used different profiles".to_string(), 1)].into();
    assert_eq!(done.waits, want);
}

/// The dream's model is route.v10's one named exception (theseus-xdi65): with
/// `[memory] synth_profile` unset it neither asks Jev nor follows the
/// sessions' profile, it runs the current Sonnet at high effort with thinking on. The
/// sessions last used `haiku` here, so a revert to "the sessions' profile"
/// (the key's old unset meaning) sends Haiku and fails this.
#[tokio::test]
async fn an_unset_synth_profile_dreams_on_sonnet_at_high_effort() {
    let r = rig(ANSWER, |c| c.model.live = "haiku".into());
    plant(&r.core, "harbour", "jev:j-0001", 5);
    let done = r.core.dream_guidance(now_unix_ms()).await.unwrap();
    assert_eq!((done.written.len(), done.waiting), (1, 0), "{done:?}");
    let sent: Vec<_> = r
        .model
        .requests()
        .into_iter()
        .filter(|q| q.system.iter().any(|b| b["text"] == INSTRUCTIONS))
        .collect();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].model, SONNET);
    assert_eq!(
        sent[0].output_config,
        Some(serde_json::json!({"effort": "high"}))
    );
    assert_eq!(
        sent[0].thinking, None,
        "thinking is on: nothing is sent to turn it off"
    );
    assert_eq!(sent[0].max_tokens, MAX_TOKENS);
}

/// **The cap leaves the answer room behind the thinking** (the owner,
/// 2026-11-07 17:33: "I think it's ok to turn thinking on and gently raise the
/// budget"). Three facts, because the cap alone says nothing:
///
/// 1. the call asks with thinking on, under [`MAX_TOKENS`], which is the
///    documented 2048 and not the 250 it was while thinking was off;
/// 2. the cap carries the answer's whole ceiling — `DREAM_GUIDANCE_MAX`
///    characters at the three-characters-a-token estimate this tree uses — and
///    a thinking allowance that is a multiple of the 250 that was once spent
///    entirely on thinking (theseus-050g2). Lowering the cap back toward 250
///    with thinking on fails here;
/// 3. an answer at that ceiling, behind a thinking block, is **written**, not
///    refused: thinking in the response does not cost the answer its place.
#[tokio::test]
async fn the_cap_leaves_the_answer_room_behind_the_thinking() {
    // 2. The documented number, and what it is made of.
    assert_eq!(MAX_TOKENS, 2_048);
    let ceiling = (DREAM_GUIDANCE_MAX as u32).div_ceil(3);
    assert_eq!(ceiling, 134, "400 characters at three a token");
    assert!(
        MAX_TOKENS >= ceiling + 4 * 250,
        "the answer's ceiling ({ceiling}) and a thinking allowance that is a \
         multiple of the 250 thinking once spent whole: {MAX_TOKENS}"
    );
    // 3. A ceiling-length answer behind a thinking block is written.
    let full = "x".repeat(DREAM_GUIDANCE_MAX);
    let r = rig(ANSWER, |_| {});
    *r.model.script.lock().unwrap() = [crate::provider::Scripted::Blocks {
        blocks: vec![
            serde_json::json!({"type": "thinking", "thinking": "weighing what the sessions settled"}),
            serde_json::json!({"type": "text", "text": full}),
        ],
        stop_reason: "end_turn".into(),
    }]
    .into();
    plant(&r.core, "harbour", "jev:j-0001", 5);
    let done = r.core.dream_guidance(now_unix_ms()).await.unwrap();
    assert_eq!((done.written.len(), done.refused), (1, 0), "{done:?}");
    let g = snapshot(&r.core)
        .guidance(&id("topic:harbour"))
        .expect("written")
        .clone();
    assert_eq!(g.text.chars().count(), DREAM_GUIDANCE_MAX);
    // 1. And the call that carried it asked with thinking on, under the cap.
    let sent = r
        .model
        .requests()
        .into_iter()
        .find(|q| q.system.iter().any(|b| b["text"] == INSTRUCTIONS))
        .expect("the dream's request");
    assert_eq!(sent.thinking, None);
    assert_eq!(sent.max_tokens, MAX_TOKENS);
}

/// A set key still pins the dream, whatever the exception says: the operator
/// can move it. (The sessions last used the live `sonnet` profile and the pin
/// is `haiku`, so the model sent is the pin's.)
#[tokio::test]
async fn a_set_synth_profile_still_pins_the_dream() {
    let r = rig(ANSWER, |c| c.memory.synth_profile = Some("haiku".into()));
    plant(&r.core, "harbour", "jev:j-0001", 5);
    let done = r.core.dream_guidance(now_unix_ms()).await.unwrap();
    assert_eq!(done.written.len(), 1, "{done:?}");
    let sent = r.model.requests();
    let model = &sent
        .iter()
        .find(|q| q.system.iter().any(|b| b["text"] == INSTRUCTIONS))
        .expect("the dream's request")
        .model;
    assert_eq!(model, "claude-haiku-5-5");
}

/// A pinned dream keeps the effort the exception exists to guarantee
/// (theseus-xdi65's second finding): pinning `[memory] synth_profile` moves
/// the model, not the writing's care, so a pin on a model that takes an
/// effort still sends `high`. Thinking is on there as on the unset path (the
/// request takes no thinking argument, so no path can turn it off); this test
/// reads the pin's model and effort, and
/// `an_unset_synth_profile_dreams_on_sonnet_at_high_effort` reads the thinking.
#[tokio::test]
async fn a_pinned_dream_still_writes_at_high_effort() {
    let r = rig(ANSWER, |c| c.memory.synth_profile = Some("sonnet".into()));
    plant(&r.core, "harbour", "jev:j-0001", 5);
    let done = r.core.dream_guidance(now_unix_ms()).await.unwrap();
    assert_eq!(done.written.len(), 1, "{done:?}");
    let sent: Vec<_> = r
        .model
        .requests()
        .into_iter()
        .filter(|q| q.system.iter().any(|b| b["text"] == INSTRUCTIONS))
        .collect();
    assert_eq!(sent.len(), 1, "the dream's one request");
    assert_eq!(sent[0].model, SONNET, "the pin's model");
    assert_eq!(
        sent[0].output_config,
        Some(serde_json::json!({"effort": "high"})),
        "the pin carries the effort"
    );
}

/// The dream's one named model thinks at `high`.
#[test]
fn the_dreams_effort_is_high() {
    assert_eq!(super::guidance::DREAM_EFFORT, crate::config::Effort::High);
}

#[tokio::test]
async fn shared_place_sessions_still_supply_dream_guidance() {
    let _clock = crate::test_support::pin_mid_period();
    let r = rig(ANSWER, |_| {});
    plant(&r.core, "harbour", "jev:j-0001", 5);
    for i in 0..5 {
        let sid = format!("harbour-{i}");
        r.core
            .outbox
            .bind_place(&format!("discord:channel:{}", 1000 + i), &sid)
            .unwrap();
        assert_eq!(
            r.core.runner.class_of(&sid),
            crate::places::PlaceClass::Shared
        );
    }
    let done = r.core.dream_guidance(now_unix_ms()).await.unwrap();
    assert_eq!(done.written.len(), 1);
}

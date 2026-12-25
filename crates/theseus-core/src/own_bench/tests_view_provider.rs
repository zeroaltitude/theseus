//! A turn built from a view is replayed on any provider's model (anything goes, 2026-11-22): `turn.replay`
//! of it to a profile on another provider sends it there, and a profile of its own provider replays it too.

use std::sync::Arc;

use theseus_protocol::own_bench::TurnReplayParams;

use super::tests::script;
use crate::provider::FakeProvider;
use crate::tests_recall::{session, turn, Rig};

/// A view rig whose `glm` profile has a provider of its own.
fn two_providers() -> (Rig, Arc<FakeProvider>) {
    let zai = Arc::new(FakeProvider::default());
    let z = zai.clone();
    let r = crate::tests_recall::rig_built(
        crate::config::MemoryMode::Off,
        |c| {
            c.serve_glm_as("claude-sonnet-5");
            c.catalog.insert(
                "claude-sonnet-5".into(),
                crate::catalog::CatalogRow {
                    input_per_mtok: Some(1.0),
                    output_per_mtok: Some(5.0),
                    ..Default::default()
                },
            );
        },
        move |p| {
            p.providers.insert("zai".into(), z);
        },
    );
    (r, zai)
}

/// Every request the model was sent, once none has come for a while (a view place's ladder writer calls
/// after a turn, in the background).
async fn settled(r: &Rig) -> usize {
    let mut seen = r.model.requests().len();
    for _ in 0..50 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        if r.model.requests().len() == seen {
            return seen;
        }
        seen = r.model.requests().len();
    }
    seen
}

#[tokio::test]
async fn a_view_turn_is_replayed_on_another_providers_model() {
    let (r, zai) = two_providers();
    script(
        &r,
        &["The kestrel relay listens on port 7714.", "Port 7714."],
    );
    let sid = session(&r.core, None, &[]);
    let t = turn(&r.core, &sid, "Which port does the kestrel relay use?")
        .await
        .turn_id;
    let p = |profile: &str| TurnReplayParams {
        session: sid.clone(),
        turn: t.clone(),
        profile: profile.into(),
        ..Default::default()
    };
    settled(&r).await;
    let other = r.core.turn_replay(p("glm"), "cli").await.unwrap();
    assert_eq!(other.profile, "glm");
    assert_eq!(other.turn, t);
    assert_eq!(zai.requests().len(), 1, "the other provider was sent it");
    let ok = r.core.turn_replay(p("haiku"), "cli").await.unwrap();
    assert_eq!(ok.profile, "haiku");
    assert!(!ok.replay.text.is_empty(), "the replay answered");
}

fn png_turn(core: &Arc<crate::Core>, sid: &str) -> crate::turn::TurnRequest {
    let rec: crate::session::SessionRecord = core.store.get_session(sid).unwrap().unwrap();
    let (live, _) = core.live_profile();
    let target = core.runner.resolve_target(&live, None, None, None).unwrap();
    let bytes = crate::attach::tests::png(8, 8, 0);
    crate::turn::TurnRequest {
        prompt: None,
        session: rec,
        input: Some("What is in this picture?".into()),
        target,
        sink: crate::bus::EventSink::new(core.bus.clone(), sid, None),
        author: "test".into(),
        attachments: vec![theseus_protocol::Attachment {
            name: "shot.png".into(),
            media_type: "image/png".into(),
            size: bytes.len() as u64,
            data: Some(crate::blobs::encode(&bytes)),
            ..Default::default()
        }],
        arrived: None,
        reply_to: None,
        surface: None,
        answer_at: None,
    }
}

/// Anything goes (2026-11-22): a turn with an attachment replays on a profile of another provider, the
/// attachment sent with it, as on one of its own.
#[tokio::test]
async fn an_attachment_replays_on_another_provider_like_any_other() {
    let (r, zai) = two_providers();
    script(&r, &["It is a screenshot.", "A picture."]);
    let sid = session(&r.core, None, &[]);
    let t = r
        .core
        .runner
        .run(png_turn(&r.core, &sid))
        .await
        .unwrap()
        .turn_id;
    let p = |profile: &str| TurnReplayParams {
        session: sid.clone(),
        turn: t.clone(),
        profile: profile.into(),
        ..Default::default()
    };
    let other = r.core.turn_replay(p("glm"), "cli").await.unwrap();
    assert_eq!(other.profile, "glm");
    assert_eq!(other.turn, t);
    let sent = zai.requests();
    assert_eq!(sent.len(), 1, "the other provider was sent the replay");
    assert!(
        serde_json::to_string(&sent[0].messages)
            .unwrap()
            .contains("\"image\""),
        "with its attachment"
    );
    let ok = r.core.turn_replay(p("haiku"), "cli").await.unwrap();
    assert_eq!(ok.replay.text, "A picture.");
}

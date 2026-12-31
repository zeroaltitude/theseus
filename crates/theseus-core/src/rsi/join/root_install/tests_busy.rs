//! The root helper's install is "the loop is installing" from its build on (issue 41, round 3): the pipeline's view
//! names it while a stand-in build is held, before any record of its stages exists.

use crate::rsi::join::tests_publish::PassYes as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use theseus_protocol::rsi::SelfPipelineParams;

use super::tests::rooted;
use super::Seams;
use crate::config::self_improve::SelfInstall;
use crate::rsi::join::install;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_view_names_the_root_helpers_build_while_it_runs() {
    let t = rooted(SelfInstall::Auto, None);
    let held = Arc::new((Mutex::new(true), Condvar::new()));
    let entered = Arc::new(AtomicBool::new(false));
    let (h, e) = (held.clone(), entered.clone());
    t.r.core.tools.root_install.stand_in(Seams {
        helper: t.helper.clone(),
        units: t.units.clone(),
        build: Arc::new(move |_, tree, _| {
            e.store(true, Ordering::SeqCst);
            let (lock, cv) = &*h;
            let mut still = lock.lock().unwrap();
            while *still {
                still = cv.wait(still).unwrap();
            }
            let out = tree.target.join("release");
            std::fs::create_dir_all(&out)?;
            for b in install::BINARIES {
                std::fs::write(out.join(b), format!("fake {b}"))?;
            }
            Ok(())
        }),
    });
    let core = t.r.core.clone();
    let seams = t.r.seams();
    t.r.seed(
        "trim-the-sails",
        crate::rsi::join::tests::PROVED,
        crate::rsi::join::tests::SONNET,
    );
    let pass = tokio::spawn(async move { core.self_join_pass_yes(&seams).await });
    for _ in 0..600 {
        if entered.load(Ordering::SeqCst) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(entered.load(Ordering::SeqCst), "the build began");
    assert_eq!(t.r.core.root_pending(), None, "no record of its stages yet");
    let v =
        t.r.core
            .self_pipeline(&SelfPipelineParams::default())
            .unwrap();
    assert_eq!(v.installing.len(), 1, "{v:?}");
    let why = v.installing[0].why.clone().unwrap();
    assert!(why.contains("through the root helper"), "{why}");
    {
        let (lock, cv) = &*held;
        *lock.lock().unwrap() = false;
        cv.notify_all();
    }
    pass.await.unwrap().unwrap();
}

/// The install's card is one of Theseus's own: it is in his direct messages at once, an open screen or none, and it may
/// be answered elsewhere too.
#[tokio::test]
async fn the_install_card_is_posted_at_once_with_a_screen_open() {
    let t = rooted(SelfInstall::Ask, Some(true));
    t.join().await;
    let core = &t.r.core;
    core.bind_places(vec![crate::places::BoundPlace {
        target: "discord:dm:42".into(),
        name: "DM @owner".into(),
        private: true,
        ..Default::default()
    }]);
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    (core.bus).watch_work("screen", tx, crate::push::WorkScope::default(), true);
    let card = t.cards().remove(0).correlation_id;
    assert_eq!(core.escalate_questions(theseus_protocol::now_unix_ms()), 1);
    let posts = core.outbox.open_for(crate::outbox::OPERATOR_TARGET);
    let body = (posts.iter().map(crate::outbox::body_of))
        .find(|b| b["kind"] == crate::needs_you::KIND)
        .unwrap();
    assert!(
        body["question"] == card.as_str() && body["press_alone"] == false,
        "{body}"
    );
}

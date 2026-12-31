//! Whether the root has it already (issue 160), over the contributor's rig and a stand-in judge.

use std::sync::Arc;

use serde_json::json;
use theseus_judge::fake::{FakeJev, FakeMode};
use theseus_protocol::rsi::SelfFileParams;
use theseus_protocol::tasks::TaskState;

use super::tests::Fake;
use super::{Seams, Tick};
use crate::judge::same_fault::PACK;
use crate::rsi::capacity::tests::Stand;
use crate::rsi::join::contribute::tests::{port_on, Port, ROOT};
use crate::rsi::join::tests::git;
use crate::rsi::join::tests_notify::main_moves;
use crate::rsi::join::tests_retry::{owner, retry, task};
use crate::rsi::tests_tree::fixture;
use crate::test_support::{jev_reads, judged_by};

struct Looks {
    p: Port,
    item: String,
    built: Arc<Fake>,
    _jev: FakeJev,
}

/// An item that waits for its build, and a judge that says yes where one of `yes` stands in what it is shown.
async fn looks(yes: &[&str], mode: Option<FakeMode>) -> Looks {
    let rules: Vec<_> = yes.iter().map(|w| (*w, "same", 0.95)).collect();
    let jev = jev_reads(&rules);
    jev.script("same", theseus_judge::fake::Scripted::Noul(0.05));
    if let Some(m) = mode {
        jev.set_mode(m);
    }
    let p = port_on(fixture(), |c| {
        judged_by(c, &jev);
        c.judge.packs.remove(PACK);
    })
    .await;
    crate::tests_judge::warm(&p.r.core);
    let filed = p.r.core.self_file(
        &SelfFileParams {
            finding: "The sails are not trimmed before the wind.".into(),
            title: Some("Trim the sails".into()),
            ..Default::default()
        },
        &owner(),
    );
    Looks {
        p,
        item: filed.unwrap().item,
        built: Arc::default(),
        _jev: jev,
    }
}

impl Looks {
    async fn tick(&self) -> Tick {
        let seams = Seams {
            builder: self.built.clone(),
            probe: Arc::new(Stand::default()),
            ..Seams::default()
        };
        self.p.r.core.pipeline_tick(&seams).await.unwrap()
    }

    /// A pull request of the root's.
    fn pull(&self, number: u64, state: &str, title: &str) {
        let up = &self.p.r.f.upstream;
        let commit = git(
            up,
            &["commit-tree", "main^{tree}", "-p", "main", "-m", title],
        );
        git(up, &["update-ref", "refs/heads/patch", &commit]);
        self.p.hub.st().pulls.push(json!({
            "root": ROOT, "number": number, "state": state, "title": title, "body": "", "merged": false,
            "html_url": format!("https://github.com/{ROOT}/pull/{number}"), "from": "ship:patch",
            "head": {"sha": commit, "label": "ship:patch"}, "base": {"ref": "main"},
        }));
    }

    async fn is_not_built(&self, why: &str) {
        let t = self.tick().await;
        assert!(
            t.started.is_empty() && self.built.starts.lock().unwrap().is_empty(),
            "{t:?}"
        );
        assert_eq!(task(&self.p.r, &self.item).state, TaskState::WaitingHuman);
        let told = self.p.told();
        assert!(
            told.contains("Not built: Trim the sails") && told.contains(why),
            "{told}"
        );
        assert!(
            told.contains(&format!("theseus self retry {}", self.item)),
            "{told}"
        );
        // Said once, and it stays so.
        self.tick().await;
        assert_eq!(self.p.told().matches("Not built").count(), 1);
    }
}

/// On the root's main in a commit that is not run yet: he is told which, and his retry builds it all the same.
#[tokio::test]
async fn a_fault_that_main_mended_is_not_built_a_second_time() {
    let l = looks(&["main moves"], None).await;
    let runs = l.p.r.upstream_main();
    git(&l.p.r.f.place.repo, &["fetch", "-q", "origin"]);
    *l.p.r.core.rsi.pipeline.running.lock().unwrap() = Some(runs);
    main_moves(&l.p.r);
    let now = l.p.r.upstream_main();
    l.is_not_built(&now[..12]).await;
    retry(&l.p.r, &l.item, &owner(), None).unwrap();
    let t = l.tick().await;
    assert_eq!(
        t.started,
        std::slice::from_ref(&l.item),
        "he knows, and wants it"
    );
}

/// In an open pull request, or in one that was closed unmerged.
#[tokio::test]
async fn a_fault_with_a_pull_request_is_not_built_a_second_time() {
    let l = looks(&["Set the sails right"], None).await;
    l.pull(3, "open", "Paint the hull");
    l.pull(4, "open", "Set the sails right");
    l.is_not_built("an open pull request looked like a fix for the same problem")
        .await;
    assert!(l.p.told().contains("/pull/4") && !l.p.told().contains("/pull/3"));
    let l = looks(&["Set the sails right"], None).await;
    l.pull(4, "closed", "Set the sails right");
    l.is_not_built("closed without being merged").await;
}

/// Something else at the root holds nothing up, and neither does a judge or a GitHub that does not answer.
#[tokio::test]
async fn what_nobody_can_say_is_built() {
    for (down, hub) in [(None, false), (Some(FakeMode::Down), false), (None, true)] {
        let l = looks(&["never"], down.clone()).await;
        l.pull(3, "open", "Paint the hull");
        l.p.hub.st().down = hub;
        let t = l.tick().await;
        assert_eq!(
            t.started,
            std::slice::from_ref(&l.item),
            "{down:?} {hub}: {t:?}"
        );
    }
}

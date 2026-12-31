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
use crate::rsi::join::contribute::book::{Book, Change, Opened, PullState, Shut};
use crate::rsi::join::contribute::offer::End;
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

    /// The text of the pull request `number`.
    fn body(&self, number: u64, text: &str) {
        let mut st = self.p.hub.st();
        let p = st.pulls.iter_mut().find(|p| p["number"] == number);
        p.unwrap()["body"] = json!(text);
    }

    /// The pull request `number` was closed at `at`, and Theseus's book says that it closed it itself then.
    fn closed_by_theseus(&self, number: u64, at: &str) {
        self.closed_at(number, at);
        let shut = Shut {
            url: format!("https://github.com/{ROOT}/pull/{number}"),
            closed: at.into(),
        };
        let c = Change {
            branch: format!("self/{number}"),
            shut: vec![shut],
            ..Change::default()
        };
        Book::update(&self.p.r.core.store, |b| b.changes.push(c)).unwrap();
    }

    fn closed_at(&self, number: u64, at: &str) {
        let mut st = self.p.hub.st();
        let p = st.pulls.iter_mut().find(|p| p["number"] == number);
        p.unwrap()["closed_at"] = json!(at);
    }

    /// The questions that wait for him.
    fn questions(&self) -> usize {
        self.p.r.core.confirm_list().unwrap().len()
    }

    fn asked(&self) -> Option<theseus_protocol::ConfirmRequest> {
        self.p.r.core.confirm_list().unwrap().pop()
    }

    /// He presses the numbered answer `n`, from 0.
    async fn answer(&self, n: usize) {
        let q = self.asked().expect("a question").correlation_id;
        let p = json!({"question_id": q, "option": theseus_protocol::work::ask::choice_id(n)});
        let who = crate::tests_m3::surface("web#1", crate::approval::Surface::Web);
        crate::tests_m3::rpc_as(&self.p.r.core, who, "work.answer", p)
            .await
            .unwrap();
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

/// In an open pull request.
#[tokio::test]
async fn a_fault_with_an_open_pull_request_is_not_built_a_second_time() {
    let l = looks(&["Set the sails right"], None).await;
    l.pull(3, "open", "Paint the hull");
    l.pull(4, "open", "Set the sails right");
    l.is_not_built("an open pull request looked like a fix")
        .await;
    assert!(l.p.told().contains("/pull/4") && !l.p.told().contains("/pull/3"));
}

/// KEY (build 318): a pull request that Theseus closed itself, to build it again or because it stopped, says nothing of whether the
/// fix is wanted: the item is built, and nobody is asked or told anything.
#[tokio::test]
async fn a_pull_request_that_theseus_closed_itself_sets_nothing_aside() {
    for phase in ["conflict", "gate", "push", "contribute"] {
        let l = looks(&["Set the sails right"], None).await;
        l.pull(4, "closed", "Set the sails right");
        let line = End::stopped(phase, phase == "conflict").line();
        l.body(4, &format!("The sails are set.\n\n---\n\n{line}"));
        l.closed_by_theseus(4, "2026-12-28T07:15:27Z");
        let t = l.tick().await;
        assert_eq!(t.started, std::slice::from_ref(&l.item), "{phase}: {t:?}");
        assert!(l.asked().is_none() && !l.p.told().contains("Not built"));
    }
}

/// Only what Theseus wrote down as it closed one says that it did. Its closing line can be written by anybody into a pull request of
/// theirs; one that was opened and closed again since is somebody's word; and that the book saw one closed, a person's closing
/// that it followed, says nothing of who did it. Each is asked about.
#[tokio::test]
async fn a_closing_that_theseus_did_not_write_down_is_a_persons() {
    let at = "2026-12-29T10:00:00Z";
    for how in ["a copied line", "closed again since", "followed"] {
        let l = looks(&["Set the sails right"], None).await;
        l.pull(4, "closed", "Set the sails right");
        let line = End::stopped("conflict", true).line();
        l.body(4, &format!("The sails are set.\n\n---\n\n{line}"));
        if how == "closed again since" {
            l.closed_by_theseus(4, "2026-12-28T07:15:27Z");
        }
        if how == "followed" {
            let pull = Opened {
                root: ROOT.into(),
                number: 4,
                url: format!("https://github.com/{ROOT}/pull/4"),
                state: PullState::Declined,
                closed: at.into(),
            };
            let c = Change {
                branch: "self/4".into(),
                pull: Some(pull),
                ..Change::default()
            };
            Book::update(&l.p.r.core.store, |b| b.changes.push(c)).unwrap();
        }
        l.closed_at(4, at);
        let t = l.tick().await;
        assert!(t.started.is_empty(), "{how}: {t:?}");
        assert!(l.asked().is_some(), "{how}: he is asked");
    }
}

/// One that a person closed unmerged is asked about: one question, with its two answers, about this ticket. Until he answers it is
/// held for him and not built, and he is not asked a second time; his yes builds it.
#[tokio::test]
async fn one_that_a_person_closed_is_asked_about_once_and_a_yes_builds_it() {
    let l = looks(&["Set the sails right"], None).await;
    l.pull(4, "closed", "Set the sails right");
    // A person's last word there is no line of Theseus's.
    l.body(4, "The sails are set.\n\nNot now, thank you.");
    let t = l.tick().await;
    assert!(t.started.is_empty(), "{t:?}");
    let q = l.asked().expect("he is asked");
    let labels: Vec<&str> = q.options.iter().map(|o| o.label.as_str()).collect();
    assert_eq!(labels, ["Build it anyway", "Drop it"]);
    assert_eq!(q.input["item"], l.item.as_str());
    let words = q.plain.as_ref().unwrap().detail.clone();
    assert!(
        words.contains("Trim the sails")
            && words.contains("/pull/4")
            && words.contains("not by Theseus"),
        "{words}"
    );
    assert_eq!(task(&l.p.r, &l.item).state, TaskState::Proposed);
    let held = crate::rsi::join::tests_retry::held(&l.p.r);
    assert!(held.len() == 1 && held[0].item == l.item, "{held:?}");
    let t = l.tick().await;
    assert!(t.started.is_empty() && l.questions() == 1, "asked once");
    l.answer(0).await;
    let t = l.tick().await;
    assert_eq!(t.started, std::slice::from_ref(&l.item));
    assert_eq!(l.questions(), 0);
}

/// His no drops it, as anything he drops; and a question about an item that went elsewhere is taken back.
#[tokio::test]
async fn his_no_drops_it_and_a_question_that_is_over_is_taken_back() {
    let l = looks(&["Set the sails right"], None).await;
    l.pull(4, "closed", "Set the sails right");
    l.tick().await;
    l.answer(1).await;
    let t = l.tick().await;
    assert!(t.started.is_empty(), "{t:?}");
    assert_eq!(task(&l.p.r, &l.item).state, TaskState::Abandoned);
    let l = looks(&["Set the sails right"], None).await;
    l.pull(4, "closed", "Set the sails right");
    l.tick().await;
    assert_eq!(l.questions(), 1);
    let p = theseus_protocol::rsi::SelfDropParams {
        item: l.item.clone(),
        ..Default::default()
    };
    l.p.r.core.self_drop(&p, &owner()).unwrap();
    l.tick().await;
    assert_eq!(l.questions(), 0, "nothing asks about what is gone");
}

/// At the update: what was set aside by itself for a closed pull request is in the order again and looked at anew, once; what he
/// set aside himself stays, and so does what an open one parked.
#[tokio::test]
async fn what_a_closed_pull_request_set_aside_is_back_in_the_order_after_the_update() {
    use crate::rsi::backlog::aside::{is_set_aside, LOOK_AGAIN};
    let l = looks(&["Set the sails right"], None).await;
    let core = &l.p.r.core;
    // As a build before 318 left it, in its words.
    let at = "https://github.com/shipyard/theseus/pull/4";
    let note = format!("a pull request for it was closed without being merged: {at}");
    assert!(core.self_at_root(&l.item, at, &note, vec![]).unwrap());
    let his = crate::rsi::join::tests_retry::item(&l.p.r);
    let p = theseus_protocol::rsi::SelfDropParams {
        item: his.clone(),
        set_aside: true,
        ..Default::default()
    };
    core.self_drop(&p, &owner()).unwrap();
    for _ in 0..2 {
        crate::once::run_all(core).unwrap();
    }
    let t = task(&l.p.r, &l.item);
    assert_eq!(t.state, TaskState::Proposed);
    let again = t.evidence.iter().filter(|e| e.identity == LOOK_AGAIN);
    assert_eq!(again.count(), 1, "once");
    assert!(is_set_aside(&task(&l.p.r, &his)), "his own word stands");
    // The root is asked again: Theseus had closed it, so it is built.
    l.pull(4, "closed", "Set the sails right");
    l.body(4, &format!("---\n\n{}", End::stopped("", true).line()));
    l.closed_by_theseus(4, "2026-12-28T07:15:27Z");
    let t = l.tick().await;
    assert_eq!(t.started, std::slice::from_ref(&l.item));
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

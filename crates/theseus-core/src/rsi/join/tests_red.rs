//! A change whose merge is red is Theseus's own to go on with (build 318, [`super::red`]): tried again by itself on a later main,
//! one at a time and with a pause between; given back to its builder with the red after several; and never his to answer.

use serde_json::json;
use theseus_protocol::rsi::SelfPipelineParams;
use theseus_protocol::tasks::TaskState;
use theseus_protocol::work::changes::{ChangeStage, ChangeWaits};

use super::red::{BY, MAINS, PAUSE_MS};
use super::tests::{git, rig, Rig, PROVED, SONNET};
use super::tests_publish::PassYes as _;
use super::tests_retry::{held, item, owner, retry, task};
use crate::fact::rsi_join::SelfJoinStopped;
use crate::rsi::backlog::{attempts, brief};
use theseus_protocol::rsi::SelfMode;

/// Main gets one commit with these `files`, and the clone hears of it.
fn move_main(r: &Rig, name: &str, files: &[(&str, &str)]) {
    let root = r.f.place.state.parent().unwrap().to_path_buf();
    let other = root.join(name);
    let (from, to) = (r.f.upstream.to_str().unwrap(), other.to_str().unwrap());
    git(&root, &["clone", "-q", from, to]);
    for (f, text) in files {
        std::fs::write(other.join(f), text).unwrap();
    }
    git(&other, &["add", "-A"]);
    git(&other, &["commit", "-q", "-m", name]);
    git(&other, &["push", "-q", "origin", "HEAD:refs/heads/main"]);
    git(&r.f.place.repo, &["fetch", "-q", "origin"]);
}

/// The branch of an item whose merge is red as long as main's gate looks for `broken.txt`.
fn seed_red(r: &Rig) -> (String, String) {
    let id = item(r);
    let mut files = PROVED.to_vec();
    files.push(("broken.txt", "red\n"));
    let (branch, _) = r.seed(&id, &files, SONNET);
    (id, branch)
}

fn joining(r: &Rig) -> Vec<theseus_protocol::rsi::SelfPipelineItem> {
    let p = SelfPipelineParams { week: false };
    r.core.self_pipeline(&p).unwrap().joining
}

fn now() -> u64 {
    theseus_protocol::now_unix_ms()
}

/// Red on one main and green on the next: it joins, and nothing about it was his to do in between.
#[tokio::test]
async fn a_red_merge_is_tried_again_by_itself_on_a_later_main() {
    let r = rig(SelfMode::Act);
    let (id, branch) = seed_red(&r);
    let main = r.upstream_main();
    let pass = r.core.self_join_pass_yes(&r.seams()).await.unwrap();
    assert_eq!(pass.stopped, [(branch.clone(), "gate".to_string())]);
    let n = &r.rows("self.join.stopped")[0]["numbers"];
    assert_eq!((&n["base"], &n["red"]), (&json!(main), &json!(1)), "{n}");
    // It stands with what is on its way, and says so; nothing is held for him.
    assert!(held(&r).is_empty());
    let on = joining(&r);
    let why = on[0].why.clone().unwrap_or_default();
    assert!(
        on.len() == 1
            && why.contains("tries it again by itself")
            && why.contains("nothing waits for you"),
        "{on:?}"
    );
    assert_eq!(task(&r, &id).state, TaskState::InProgress);
    // The list of the changes says the same: it is not being merged, and it does not wait on him.
    let row = (r
        .core
        .changes_as(None, now())
        .unwrap()
        .in_flight
        .into_iter())
    .find(|c| c.id == format!("self:{id}"))
    .expect("it is a change on its way");
    assert_eq!(
        (row.stage, row.waits, row.ask.as_deref()),
        (ChangeStage::Ready, Some(ChangeWaits::Change), None)
    );

    let again = |at: u64| r.core.self_red_again(&r.f.place, at);
    let later = now() + PAUSE_MS;
    assert_eq!(
        again(later).await.unwrap(),
        None,
        "the same main would say the same"
    );
    let gate = std::fs::read_to_string(r.f.place.repo.join("scripts/gate.sh")).unwrap();
    move_main(
        &r,
        "gate-mended",
        &[("scripts/gate.sh", &gate.replace("broken.txt", "never.txt"))],
    );
    assert_eq!(again(now()).await.unwrap(), None, "not at once");
    assert_eq!(again(later).await.unwrap(), Some(branch.clone()));
    assert_eq!(r.rows("self.join.reopened")[0]["by"], BY);
    assert_eq!(again(later).await.unwrap(), None, "once");

    let pass = r.core.self_join_pass_yes(&r.seams()).await.unwrap();
    assert_eq!(pass.joined.len(), 1, "{pass:?}");
    assert!(
        attempts::tries(&task(&r, &id), 0).is_empty(),
        "no try of it was used"
    );
}

/// Red on several mains it is the change's own: its builder has it again, with what the last gate said, and that is a try. No
/// ticket, no card, and nothing lets that head in once more.
#[tokio::test]
async fn red_on_several_mains_it_is_its_builders_again() {
    let r = rig(SelfMode::Act);
    let (id, branch) = seed_red(&r);
    for n in 1..=MAINS {
        let pass = r.core.self_join_pass_yes(&r.seams()).await.unwrap();
        assert_eq!(pass.stopped, [(branch.clone(), "gate".to_string())], "{n}");
        move_main(&r, &format!("main-{n}"), &[("tide.txt", &n.to_string())]);
        let next = r
            .core
            .self_red_again(&r.f.place, now() + PAUSE_MS)
            .await
            .unwrap();
        assert_eq!(next.is_some(), n < MAINS, "{n}");
    }
    let t = task(&r, &id);
    assert_eq!((t.state, &t.session), (TaskState::Proposed, &None));
    let tries = attempts::tries(&t, 0);
    assert!(
        tries.len() == 1 && tries[0].why.contains("main's gate on the merge is red"),
        "{tries:?}"
    );
    let told = brief::red_on_merge(&t).expect("its builder is told");
    assert!(
        told.contains(&format!("red on {MAINS} different mains"))
            && told.contains("this is the change's to mend"),
        "{told}"
    );
    let last = r.rows("self.join.stopped").pop().unwrap();
    assert_eq!(last["numbers"]["returned"], true, "{last}");
    assert!(held(&r).is_empty() && joining(&r).is_empty());
    let much_later = now() + 1_000 * PAUSE_MS;
    assert_eq!(
        r.core.self_red_again(&r.f.place, much_later).await.unwrap(),
        None
    );
}

/// His word while the last gate ran stands: an item he set aside meanwhile is not given back to a builder by the red that comes
/// after it, and its evidence is as he left it.
#[tokio::test]
async fn a_red_that_ends_after_he_set_the_item_aside_changes_nothing_of_it() {
    let r = rig(SelfMode::Act);
    let (id, branch) = seed_red(&r);
    let root = r.f.place.state.parent().unwrap().to_path_buf();
    let (at_gate, go_on) = (root.join("at-gate"), root.join("go-on"));
    let gate = std::fs::read_to_string(r.f.place.repo.join("scripts/gate.sh")).unwrap();
    let (first, rest) = gate.split_once('\n').unwrap();
    let held = format!(
        "{first}\ntouch '{}'; for i in $(seq 200); do [ -e '{}' ] && break; sleep 0.05; done\n{rest}",
        at_gate.display(),
        go_on.display()
    );
    for n in 1..MAINS {
        r.core.self_join_pass_yes(&r.seams()).await.unwrap();
        let text = n.to_string();
        let files = [
            ("tide.txt", text.as_str()),
            (
                "scripts/gate.sh",
                if n + 1 == MAINS { &held } else { &gate },
            ),
        ];
        move_main(&r, &format!("main-{n}"), &files);
        let next = r.core.self_red_again(&r.f.place, now() + PAUSE_MS).await;
        assert_eq!(next.unwrap(), Some(branch.clone()), "{n}");
    }
    let seams = r.seams();
    let pass = r.core.self_join_pass_yes(&seams);
    let word = async {
        for _ in 0..200 {
            if at_gate.exists() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(at_gate.exists(), "the last gate runs");
        let p = serde_json::from_value(json!({"item": id, "set_aside": true, "why": "not now"}));
        r.core.self_drop(&p.unwrap(), &owner()).unwrap();
        std::fs::write(&go_on, "").unwrap();
        task(&r, &id)
    };
    let (pass, his) = tokio::join!(pass, word);
    assert!(pass.unwrap().joined.is_empty());
    assert_eq!(his.state, TaskState::WaitingHuman);
    let t = task(&r, &id);
    assert_eq!((t.version, t.state), (his.version, his.state));
    assert_eq!(t.evidence.len(), his.evidence.len());
}

/// His own retry is a word of his: what was red before it counts no more.
#[tokio::test]
async fn the_owners_retry_counts_anew() {
    let r = rig(SelfMode::Act);
    let (id, _) = seed_red(&r);
    for n in 0..MAINS {
        r.core.self_join_pass_yes(&r.seams()).await.unwrap();
        let red = r.rows("self.join.stopped").pop().unwrap()["numbers"]["red"].clone();
        assert_eq!(red, 1, "{n}");
        assert!(retry(&r, &id, &owner(), None).unwrap().rechecked);
    }
    assert_eq!(task(&r, &id).state, TaskState::InProgress);
}

/// What gathered while a red held a change for him is let in one after the other, the longest first; one from before the main it was
/// red on was written down counts as red on an older one once main has a commit since; and one whose item went elsewhere ends.
#[tokio::test]
async fn what_gathered_is_let_in_one_at_a_time() {
    let r = rig(SelfMode::Act);
    let mut of = Vec::new();
    for _ in 0..3 {
        let (id, branch) = seed_red(&r);
        let built = r.rows("self.branch.built").pop().unwrap();
        // As a build before 318 left it.
        r.core.rec(None).record(&SelfJoinStopped {
            branch: branch.clone(),
            head: built["head"].as_str().unwrap().into(),
            phase: "gate".into(),
            why: "main's gate on the merge is red (exit 1); main is untouched".into(),
            numbers: json!({"held": true, "log": "gate.log", "secs": 5}),
        });
        of.push((id, branch));
    }
    let far = now() + PAUSE_MS;
    let again = |at: u64| r.core.self_red_again(&r.f.place, at);
    assert_eq!(again(far).await.unwrap(), None, "main has not moved since");
    tokio::time::sleep(std::time::Duration::from_millis(1_100)).await;
    move_main(&r, "main-moved", &[("tide.txt", "high")]);
    // The first went elsewhere meanwhile: he dropped it.
    let p = theseus_protocol::rsi::SelfDropParams {
        item: of[0].0.clone(),
        ..Default::default()
    };
    r.core.self_drop(&p, &owner()).unwrap();
    assert_eq!(
        again(far).await.unwrap(),
        Some(of[1].1.clone()),
        "the longest first"
    );
    assert_eq!(again(far).await.unwrap(), None, "and one at a time");
    let ended = r.rows("self.join.stopped").pop().unwrap();
    assert_eq!(
        (&ended["branch"], &ended["numbers"]["returned"]),
        (&json!(of[0].1), &json!(true))
    );
    // One that waits for an answer does not hold the rest back for ever.
    assert_eq!(
        again(far + 7 * 3_600_000).await.unwrap(),
        Some(of[2].1.clone())
    );
}

//! The road where the root is this install's own (issue 172), whole, over the same stand-in for GitHub and the same bare
//! repositories as a contributor's: nothing that writes before the yes, exactly the card after it, each place it can be
//! cut off, each way it is refused, and a revert. No request leaves the machine.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde_json::{json, Value};
use theseus_protocol::rsi::{SelfHaltParams, SelfResumeParams, SelfRevertParams};
use theseus_protocol::tasks::TaskState;
use theseus_protocol::ConfirmRequest;

use super::book::{PullState, Step};
use super::tests::{port_on, Port, ROOT};
use crate::approval::Answerer;
use crate::config::self_improve::SelfInstall;
use crate::rsi::join::tests::{git, PROVED, SONNET};
use crate::rsi::join::tests_notify::{conflicting, main_moves};
use crate::rsi::join::tests_publish::OWNER;
use crate::rsi::join::tests_retry::{item, owner, retry, task};
use crate::rsi::join::{Pass, Seams};
use crate::rsi::tests_tree::{fixture, fixture_with, hermetic};
use crate::{Config, Core};

/// A root of this install's own, whose key may write there.
async fn own(edit: impl FnOnce(&mut Config)) -> Port {
    own_on(fixture(), edit).await
}

async fn own_on(f: crate::rsi::tests_tree::Fixture, edit: impl FnOnce(&mut Config)) -> Port {
    let p = port_on(f, |c| {
        c.contribute.fork = Some(ROOT.into());
        edit(c);
    })
    .await;
    p.hub.st().writes.push(ROOT.into());
    p
}

impl Port {
    fn heads(&self) -> String {
        let all = ["for-each-ref", "--format=%(refname:short)", "refs/heads/"];
        git(&self.r.f.upstream, &all)
    }

    /// The one pull request.
    fn pull(&self) -> Value {
        let st = self.hub.st();
        assert_eq!(st.pulls.len(), 1, "{:?}", st.pulls);
        st.pulls[0].clone()
    }

    fn requests(&self, what: &str) -> usize {
        let st = self.hub.st();
        st.asked.iter().filter(|l| l.starts_with(what)).count()
    }

    async fn pass_with(&self, seams: &Seams) -> Pass {
        self.r.core.self_join_pass(seams).await.unwrap()
    }

    /// The first pass, his yes to its card, and what the card would send.
    async fn agreed(&self) -> (ConfirmRequest, String) {
        self.pass().await;
        let c = self.card("send");
        self.answer("send", true);
        let commit = c.input["what"]["sending"]["commit"].as_str().unwrap();
        (c.clone(), commit.to_string())
    }

    /// A pass that is halted as it comes to `phase`, and the loop going again after it.
    async fn halted_at(&self, phase: &'static str) -> Pass {
        let pass = self
            .pass_with(&halts(&self.r.core, phase, self.r.seams()))
            .await;
        go_on(&self.r.core);
        pass
    }

    /// The change as the book has it.
    fn change(&self) -> super::book::Change {
        self.book().changes[0].clone()
    }

    fn main_has(&self, path: &str) -> bool {
        let all = git(
            &self.r.f.upstream,
            &["ls-tree", "-r", "--name-only", "main"],
        );
        all.lines().any(|l| l == path)
    }
}

fn halts(core: &Arc<Core>, phase: &'static str, seams: Seams) -> Seams {
    let (core, once) = (core.clone(), AtomicBool::new(false));
    Seams {
        on_phase: Some(Arc::new(move |p: &str| {
            if p == phase && !once.swap(true, Ordering::SeqCst) {
                core.self_halt(&SelfHaltParams::default(), &Answerer::from("the CLI"))
                    .unwrap();
            }
        })),
        ..seams
    }
}

fn go_on(core: &Core) {
    core.self_resume(&SelfResumeParams::default(), &Answerer::from("the CLI"))
        .unwrap();
}

/// A `git` ahead of the real one that, at the next push of main, does `first` and then pushes, or pushes and says it
/// failed (`lost`), with the fetches after that failing too while its flag is there.
struct Between {
    flag: PathBuf,
    _dir: tempfile::TempDir,
}

fn between(p: &Port, first: &str, lost: bool) -> Between {
    use std::os::unix::fs::PermissionsExt;
    let dir = crate::scratch::tempdir();
    let bin = dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let flag = dir.path().join("flag");
    std::fs::write(&flag, "").unwrap();
    let base = std::env::var("PATH").unwrap();
    let real = std::process::Command::new("sh")
        .args(["-c", "command -v git"])
        .output()
        .unwrap();
    let real = String::from_utf8_lossy(&real.stdout).trim().to_string();
    let f = flag.display();
    let push = match lost {
        true => format!(
            "PATH='{base}' {real} \"$@\"; touch {f}.lost; echo 'the line went dead' >&2; exit 1"
        ),
        false => format!("rm -f {f}; {first}"),
    };
    let script = format!(
        "#!/bin/sh\nif [ -e {f} ]; then\n  for a in \"$@\"; do\n    case $a in\n      *:refs/heads/main) {push} ;;\n      \
         fetch) [ -e {f}.lost ] && {{ echo 'no line' >&2; exit 128; }} ;;\n    esac\n  done\nfi\nPATH='{base}' exec {real} \"$@\"\n"
    );
    let path = bin.join("git");
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut env = hermetic();
    env.push((
        "PATH".into(),
        OsString::from(format!("{}:{base}", bin.display())),
    ));
    p.r.core.tools.self_pr.set_env(env);
    Between { flag, _dir: dir }
}

/// Before the yes GitHub is read and never written, however many passes run; after it exactly the card's branch, title,
/// text and commit are there, main is moved to a signed merge of that commit, the pull request says so, and the branch
/// goes. One of each.
#[tokio::test]
async fn nothing_is_on_github_before_the_yes_and_exactly_the_card_after_it() {
    let p = own(|_| {}).await;
    let main = p.r.upstream_main();
    let (branch, head) = p.r.seed("trim-the-sails", PROVED, SONNET);
    for _ in 0..2 {
        let pass = p.pass().await;
        assert_eq!(pass.parked, [(branch.clone(), head.clone())], "{pass:?}");
        assert_eq!(p.cards().len(), 1);
    }
    assert_eq!(p.requests("GET"), p.hub.st().asked.len(), "it only looked");
    assert_eq!(
        (p.heads(), p.r.upstream_main()),
        ("main".into(), main.clone())
    );
    let read = p.r.rows("self.review.verdict")[0].clone();
    let c = p.card("send");
    let what = c.input["what"].clone();
    let (commit, at) = (
        what["sending"]["commit"].as_str().unwrap().to_string(),
        what["sending"]["branch"].as_str().unwrap().to_string(),
    );
    assert_eq!(
        read["public"],
        commit.as_str(),
        "the review read this very commit"
    );
    let body = what["body"].as_str().unwrap().to_string();
    for want in [
        "Yes publishes this change to main.",
        "a branch and a pull request on ship/yard",
        body.as_str(),
        at.as_str(),
        "Theseus <theseus@localhost>",
        "judged that it reveals nothing private about you, another person or an organization",
        "- Not merged: the gate was red on the merge with main. Main is as it was.",
        "(pull request #(its number)): Trim the sails before the wind.",
    ] {
        assert!(c.reason.contains(want), "{want}: {}", c.reason);
    }
    assert!(body.contains("The maintainer said yes to it."), "{body}");
    assert!(
        body.contains("The review: claude-fable-5-2 read the whole change and accepted it."),
        "{body}"
    );
    assert!(
        !body.contains("the stand-in accepts"),
        "its own words stay here: {body}"
    );
    p.answer("send", true);
    let pass = p.pass().await;
    let merge = p.r.upstream_main();
    assert_eq!(pass.joined, [(branch, merge.clone())], "{pass:?}");
    let up = &p.r.f.upstream;
    let parents = git(up, &["rev-list", "--parents", "-n", "1", &merge]);
    assert_eq!(parents, format!("{merge} {main} {commit}"));
    assert!(git(up, &["cat-file", "commit", &merge]).contains("gpgsig"));
    assert_eq!(
        git(up, &["log", "-1", "--format=%s", &merge]),
        format!("Merge {at} (pull request #7): Trim the sails before the wind.")
    );
    let opened = p
        .hub
        .st()
        .asked
        .iter()
        .find(|l| l.starts_with("POST"))
        .cloned();
    assert!(opened
        .unwrap()
        .contains(&serde_json::to_string(&body).unwrap()));
    assert_eq!((p.requests("POST"), p.requests("PATCH")), (1, 1));
    let pull = p.pull();
    assert_eq!(
        (&pull["merged"], &pull["state"]),
        (&json!(true), &json!("closed"))
    );
    assert_eq!(
        pull["body"].as_str().unwrap(),
        format!(
            "{body}\n\n---\n\nMerged into main as {}. The project's gate accepted the merge first.",
            &merge[..12]
        )
    );
    assert_eq!(p.heads(), "main", "its branch went");
    assert!(p.change().gone);
    let row = p.r.rows("self.joined")[0].clone();
    assert_eq!((&row["merge"], &row["head"]), (&json!(merge), &json!(head)));
    assert_eq!(row["numbers"]["pull"], pull["html_url"]);
    // It is over: GitHub is asked nothing more.
    let asked = p.hub.st().asked.len();
    p.pass().await;
    assert_eq!(p.hub.st().asked.len(), asked);
}

/// Cut off after the yes, at each step in turn, with a new Theseus after each: one branch, one pull request, one merge.
#[tokio::test]
async fn a_join_that_was_cut_off_goes_on_where_it_was() {
    let p = own(|_| {}).await;
    p.r.seed("trim-the-sails", PROVED, SONNET);
    p.agreed().await;
    // Before anything went.
    p.halted_at("push").await;
    assert_eq!(p.heads(), "main");
    // The branch is there, the pull request is not.
    p.hub.st().no_pulls = true;
    assert_eq!(p.pass().await.parked.len(), 1);
    assert_eq!((p.heads().lines().count(), p.hub.st().pulls.len()), (2, 0));
    assert!(
        p.told().contains("reads its issues with may not"),
        "{}",
        p.told()
    );
    p.pass().await;
    assert_eq!(p.told().matches("A fix waits").count(), 1, "told once");
    p.hub.st().no_pulls = false;
    // The pull request is there, and Theseus stopped before it wrote that down.
    p.halted_at("lock").await;
    assert_eq!(p.hub.st().pulls.len(), 1);
    super::book::Book::update(&p.r.core.store, |b| {
        b.changes[0].pull = None;
        b.changes[0].send = Step::Agreed;
    })
    .unwrap();
    // Under the merge, and under its gate.
    p.halted_at("merge").await;
    p.halted_at("sign").await;
    assert_eq!(p.pull()["state"], "open", "a halt is no refusal");
    let core = {
        let secrets = p.r.core.secrets.clone();
        p.r.restarted_with((*p.r.core.cfg).clone(), |q| q.secrets = secrets)
    };
    let pass = core.self_join_pass(&p.r.seams()).await.unwrap();
    assert_eq!(pass.joined.len(), 1, "{pass:?}");
    assert_eq!(
        (p.requests("POST"), p.heads()),
        (3, "main".into()),
        "refused twice, opened once"
    );
    assert_eq!(p.pull()["merged"], true);
    assert_eq!(p.r.rows("self.joined").len(), 1);
    assert!(p.cards().is_empty(), "he was asked once");
}

/// Main took the merge and the answer was lost, as when Theseus stops right there: the next pass finds that merge, writes
/// it with the gate it had, and makes no second one. Its install follows.
#[tokio::test]
async fn a_push_whose_answer_was_lost_is_found_and_not_made_again() {
    let p = own(|c| c.self_improve.install = SelfInstall::Auto).await;
    p.r.seed("trim-the-sails", PROVED, SONNET);
    p.agreed().await;
    let main = p.r.upstream_main();
    let line = between(&p, "", true);
    let pass = p.pass().await;
    assert!(pass.joined.is_empty(), "{pass:?}");
    let merge = p.r.upstream_main();
    assert_ne!(merge, main, "main took it");
    assert!(p.r.rows("self.joined").is_empty());
    let stops = p.r.rows("self.join.stopped");
    assert!(
        stops.iter().all(|s| s["numbers"]["held"] != true),
        "{stops:?}"
    );
    std::fs::remove_file(&line.flag).unwrap();
    // A new Theseus finds it, whose settings say another thing by now: he is not asked about what is done.
    let mut cfg = (*p.r.core.cfg).clone();
    cfg.self_improve.install = SelfInstall::Ask;
    let secrets = p.r.core.secrets.clone();
    let core = p.r.restarted_with(cfg, |q| q.secrets = secrets);
    let pass = core.self_join_pass(&p.r.seams()).await.unwrap();
    assert_eq!(p.r.upstream_main(), merge, "no second merge");
    assert_eq!(pass.joined.len(), 1, "{pass:?}");
    assert!(super::tests::cards(&core).is_empty());
    let row = p.r.rows("self.joined")[0].clone();
    assert_eq!(row["merge"], merge.as_str());
    assert!(row["gate"].as_str().unwrap().starts_with("green"), "{row}");
    assert_eq!(p.change().here, Step::Done, "its install was handed on");
    assert_eq!((p.heads(), p.requests("POST")), ("main".into(), 1));
}

/// A join that was written and cut off before its install is installed by the next pass, once.
#[tokio::test]
async fn an_install_that_was_cut_off_is_made() {
    let p = own(|c| c.self_improve.install = SelfInstall::Auto).await;
    p.r.seed("trim-the-sails", PROVED, SONNET);
    p.agreed().await;
    p.pass().await;
    super::book::Book::update(&p.r.core.store, |b| b.changes[0].here = Step::Agreed).unwrap();
    let built = || {
        std::fs::read_dir(p.r.f.place.targets())
            .unwrap()
            .flatten()
            .count()
    };
    let _ = std::fs::remove_dir_all(p.r.f.place.targets());
    std::fs::create_dir_all(p.r.f.place.targets()).unwrap();
    p.pass().await;
    assert_eq!((built(), p.change().here), (1, Step::Done));
    let joined = p.r.rows("self.joined").len();
    p.pass().await;
    assert_eq!((built(), p.r.rows("self.joined").len()), (1, joined));
}

/// A red gate on the merge: main is as it was, the pull request is closed with that reason in a fixed sentence, and the
/// branch goes. His retry opens the same pull request again, with no new card, and it joins.
#[tokio::test]
async fn one_that_is_refused_closes_its_pull_request_and_a_retry_opens_it_again() {
    let dir = crate::scratch::tempdir();
    let red = dir.path().join("red");
    // The merge's gate judges a tree with a main of its own; a branch's own gate is not run here.
    let gate = format!(
        "#!/bin/bash\nif [ -e {} ]; then echo 'gate: FAILED in clippy'; exit 1; fi\necho 'gate: ok'\n",
        red.display()
    );
    let p = own_on(fixture_with(&gate), |_| {}).await;
    let id = item(&p.r);
    p.r.seed(&id, PROVED, SONNET);
    p.agreed().await;
    let main = p.r.upstream_main();
    std::fs::write(&red, "").unwrap();
    let pass = p.pass().await;
    assert_eq!(pass.stopped.last().unwrap().1, "gate", "{pass:?}");
    assert_eq!(
        (p.r.upstream_main(), p.heads()),
        (main.clone(), "main".into())
    );
    let pull = p.pull();
    let text = pull["body"].as_str().unwrap().to_string();
    assert_eq!(pull["state"], "closed");
    assert!(
        text.ends_with("Not merged: the gate was red on the merge with main. Main is as it was."),
        "{text}"
    );
    assert!(!text.contains("clippy") && !text.contains('/'.to_string().repeat(2).as_str()));
    assert!(matches!(
        p.change().pull.unwrap().state,
        PullState::Declined
    ));
    // That it closed this one itself is written down, by this very closing.
    let shut = p.change().shut;
    assert_eq!(shut.len(), 1, "{shut:?}");
    assert_eq!(
        (json!(shut[0].url), json!(shut[0].closed)),
        (pull["html_url"].clone(), pull["closed_at"].clone())
    );
    p.pass().await;
    assert_eq!(p.r.upstream_main(), main, "it waits for his word");

    std::fs::remove_file(&red).unwrap();
    retry(&p.r, &id, &owner(), None).unwrap();
    let pass = p.pass().await;
    assert_eq!(pass.joined.len(), 1, "{pass:?}");
    assert!(p.cards().is_empty(), "his yes was for this commit");
    let pull = p.pull();
    assert_eq!(pull["merged"], true);
    let text = pull["body"].as_str().unwrap();
    assert!(
        text.contains("Merged into main as") && !text.contains("Not merged"),
        "{text}"
    );
    assert_eq!((p.requests("POST"), p.heads()), (1, "main".into()));
}

/// Something else changed the same place after his yes: the pull request says so, and the item is built again.
#[tokio::test]
async fn a_conflict_after_the_yes_closes_the_pull_request_with_its_reason() {
    let p = own(|_| {}).await;
    crate::rsi::join::tests_notify::item(&p.r, "tsk_sails", 0);
    p.r.seed("tsk_sails", &conflicting(), SONNET);
    p.agreed().await;
    main_moves(&p.r);
    p.pass().await;
    let pull = p.pull();
    let text = pull["body"].as_str().unwrap();
    assert!(
        text.contains("Not merged: something else changed the same place first"),
        "{text}"
    );
    assert!(!text.contains("same.txt"), "{text}");
    assert_eq!(
        (&pull["state"], p.heads()),
        (&json!("closed"), "main".into())
    );
    assert_eq!(task(&p.r, "tsk_sails").state, TaskState::Proposed);
}

/// Somebody closes the pull request while the gate runs: main is not moved, and nothing asks again. Their word stands on
/// it.
#[tokio::test]
async fn one_that_was_closed_by_hand_is_not_merged() {
    let p = own(|_| {}).await;
    p.r.seed("trim-the-sails", PROVED, SONNET);
    p.agreed().await;
    let main = p.r.upstream_main();
    let (hub, up) = (p.hub.state.clone(), p.r.f.upstream.clone());
    let seams = Seams {
        before_push: Some(Arc::new(move |_| {
            assert!(up.exists());
            hub.lock().unwrap().pulls[0]["state"] = json!("closed");
        })),
        ..p.r.seams()
    };
    let pass = p.pass_with(&seams).await;
    assert!(pass.joined.is_empty(), "{pass:?}");
    assert_eq!(
        (p.r.upstream_main(), p.heads()),
        (main.clone(), "main".into())
    );
    let text = p.pull()["body"].as_str().unwrap().to_string();
    assert!(!text.contains("Not merged"), "{text}");
    let asked = p.hub.st().asked.len();
    p.pass().await;
    assert_eq!((p.r.upstream_main(), p.hub.st().asked.len()), (main, asked));
}

/// He merges it himself while it waits: it is done, once, with nothing claimed of a gate and nothing installed.
#[tokio::test]
async fn one_that_was_merged_by_hand_is_done_and_not_merged_again() {
    let p = own(|c| c.self_improve.install = SelfInstall::Auto).await;
    let id = item(&p.r);
    p.r.seed(&id, PROVED, SONNET);
    let (_, commit) = p.agreed().await;
    p.halted_at("lock").await;
    let up = p.r.f.upstream.to_str().unwrap().to_string();
    let to = format!("{commit}:refs/heads/main");
    git(&p.r.f.place.repo, &["push", "-q", &up, &to]);
    let pass = p.pass().await;
    assert!(pass.joined.is_empty(), "{pass:?}");
    assert_eq!(p.r.upstream_main(), commit);
    assert_eq!(task(&p.r, &id).state, TaskState::Done);
    assert!(p.r.rows("self.joined").is_empty() && p.r.rows("self.installed").is_empty());
    p.pass().await;
    assert_eq!((p.r.upstream_main(), p.heads()), (commit, "main".into()));
}

/// He squashes it into main on GitHub's page while it waits: main holds the change and not the commit. Nothing is merged a
/// second time, and the pull request keeps GitHub's own word.
#[tokio::test]
async fn one_that_was_squashed_by_hand_is_done_too() {
    let p = own(|c| c.self_improve.install = SelfInstall::Auto).await;
    let id = item(&p.r);
    p.r.seed(&id, PROVED, SONNET);
    let (_, commit) = p.agreed().await;
    p.halted_at("lock").await;
    let repo = p.r.f.place.repo.clone();
    let tree = git(&repo, &["rev-parse", &format!("{commit}^{{tree}}")]);
    let squashed = [
        "commit-tree",
        &tree,
        "-p",
        "origin/main",
        "-m",
        "Trim the sails (#7)",
    ];
    let squashed = git(&repo, &squashed);
    let to = format!("{squashed}:refs/heads/main");
    git(
        &repo,
        &["push", "-q", p.r.f.upstream.to_str().unwrap(), &to],
    );
    {
        let mut st = p.hub.st();
        st.pulls[0]["state"] = json!("closed");
        st.pulls[0]["merged"] = json!(true);
        st.pulls[0]["merge_commit_sha"] = json!(squashed);
    }
    let pass = p.pass().await;
    assert!(pass.joined.is_empty(), "{pass:?}");
    p.pass().await;
    assert_eq!((p.r.upstream_main(), p.heads()), (squashed, "main".into()));
    assert_eq!(task(&p.r, &id).state, TaskState::Done);
    assert!(!p.pull()["body"]
        .as_str()
        .unwrap()
        .contains("Merged into main as"));
}

/// The same while the gate of its merge runs: that merge is thrown away, and nothing is built over his.
#[tokio::test]
async fn one_that_was_squashed_while_its_gate_ran_is_done_too() {
    let p = own(|c| c.self_improve.install = SelfInstall::Auto).await;
    let id = item(&p.r);
    p.r.seed(&id, PROVED, SONNET);
    let (_, commit) = p.agreed().await;
    let (hub, repo) = (p.hub.state.clone(), p.r.f.place.repo.clone());
    let up = p.r.f.upstream.to_str().unwrap().to_string();
    let seams = Seams {
        before_push: Some(Arc::new(move |_| {
            let tree = git(&repo, &["rev-parse", &format!("{commit}^{{tree}}")]);
            let squash = ["commit-tree", &tree, "-p", "origin/main", "-m", "by hand"];
            let squashed = git(&repo, &squash);
            git(
                &repo,
                &["push", "-q", &up, &format!("{squashed}:refs/heads/main")],
            );
            let mut st = hub.lock().unwrap();
            st.pulls[0]["state"] = json!("closed");
            st.pulls[0]["merged"] = json!(true);
            st.pulls[0]["merge_commit_sha"] = json!(squashed);
        })),
        ..p.r.seams()
    };
    let pass = p.pass_with(&seams).await;
    assert!(pass.joined.is_empty(), "{pass:?}");
    let subject = git(&p.r.f.upstream, &["log", "-1", "--format=%s", "main"]);
    assert_eq!((subject.as_str(), p.heads().as_str()), ("by hand", "main"));
    assert_eq!(task(&p.r, &id).state, TaskState::Done);
    assert!(p.r.rows("self.joined").is_empty());
}

/// He closes the pull request again after a retry had opened it: that is a no, and the retry of before is no yes to it.
#[tokio::test]
async fn a_retry_opens_it_again_once_and_not_against_a_later_no() {
    let p = own(|_| {}).await;
    let id = item(&p.r);
    p.r.seed(&id, PROVED, SONNET);
    p.agreed().await;
    p.halted_at("lock").await;
    let close = |when: &str| {
        let mut st = p.hub.st();
        st.pulls[0]["state"] = json!("closed");
        st.pulls[0]["closed_at"] = json!(when);
    };
    close("the first time");
    p.pass().await;
    assert_eq!(p.heads(), "main", "held, and cleared away");
    retry(&p.r, &id, &owner(), None).unwrap();
    p.halted_at("lock").await;
    assert_eq!(p.pull()["state"], "open", "his retry opened it");
    close("the second time");
    let main = p.r.upstream_main();
    p.pass().await;
    assert_eq!((p.r.upstream_main(), p.heads()), (main, "main".into()));
    assert_eq!(
        (p.pull()["state"].clone(), p.requests("POST")),
        (json!("closed"), 1)
    );
}

/// GitHub opens it again at his retry, and the answer is lost; before Theseus asks again he closes it. That closing is
/// another than the one he lifted, and stands.
#[tokio::test]
async fn a_lost_answer_does_not_open_what_he_closed_since() {
    let p = own(|_| {}).await;
    let id = item(&p.r);
    p.r.seed(&id, PROVED, SONNET);
    p.agreed().await;
    p.halted_at("lock").await;
    p.hub.st().pulls[0]["state"] = json!("closed");
    p.hub.st().pulls[0]["closed_at"] = json!("the first time");
    p.pass().await;
    retry(&p.r, &id, &owner(), None).unwrap();
    p.hub.st().lose_patch = true;
    assert_eq!(
        p.pass().await.parked.len(),
        1,
        "it is not known how it went"
    );
    assert_eq!(p.pull()["state"], "open", "it was opened");
    p.hub.st().pulls[0]["state"] = json!("closed");
    p.hub.st().pulls[0]["closed_at"] = json!("the second time");
    let main = p.r.upstream_main();
    p.pass().await;
    assert_eq!((p.r.upstream_main(), p.heads()), (main, "main".into()));
    assert_eq!(p.pull()["state"], "closed");
}

/// GitHub will not open it again, a new one takes its place, and that answer is lost. He closes the new one meanwhile: no
/// third is opened, and nothing is merged.
#[tokio::test]
async fn a_replacement_that_he_closed_is_not_replaced_again() {
    let p = own(|_| {}).await;
    let id = item(&p.r);
    p.r.seed(&id, PROVED, SONNET);
    p.agreed().await;
    p.halted_at("lock").await;
    {
        let mut st = p.hub.st();
        st.pulls[0]["state"] = json!("closed");
        st.pulls[0]["closed_at"] = json!("the first time");
        st.pulls[0]["locked"] = json!(true);
    }
    p.pass().await;
    retry(&p.r, &id, &owner(), None).unwrap();
    p.hub.st().lose_post = true;
    assert_eq!(p.pass().await.parked.len(), 1);
    assert_eq!(p.hub.st().pulls.len(), 2, "a new one was opened");
    {
        let mut st = p.hub.st();
        st.pulls[1]["state"] = json!("closed");
        st.pulls[1]["closed_at"] = json!("the second time");
    }
    let main = p.r.upstream_main();
    p.pass().await;
    assert_eq!((p.r.upstream_main(), p.hub.st().pulls.len()), (main, 2));
}

/// A setting of git's that leads the address on to another would send a fix there: it is said, and nothing goes. The alias
/// itself is no trouble; that what it stands for is led on is, here to a folder with a space in its name.
#[tokio::test]
async fn an_address_that_git_leads_on_to_another_sends_nothing() {
    let p = own(|_| {}).await;
    let repo = p.r.f.place.repo.clone();
    let url = git(&repo, &["remote", "get-url", "origin"]);
    let other = p.r.f.upstream.parent().unwrap().join("other place.git");
    git(&repo, &["config", &format!("url.{url}.insteadOf"), "yard:"]);
    git(&repo, &["remote", "set-url", "origin", "yard:"]);
    p.r.seed("trim-the-sails", PROVED, SONNET);
    p.pass().await;
    assert_eq!(p.cards().len(), 1, "an alias is one place");
    let on = format!("url.{}.insteadOf", other.display());
    git(&repo, &["config", &on, &url]);
    p.answer("send", true);
    p.pass().await;
    let stops = p.r.rows("self.join.stopped");
    let said = |s: &&Value| s["why"].as_str().unwrap().contains("is not one place");
    assert_eq!(stops.iter().filter(said).count(), 1, "{stops:?}");
    assert_eq!((p.heads().as_str(), other.exists()), ("main", false));
}

/// The same when it comes to count only while the gate runs, as a setting for one branch of the clone does when that branch is
/// taken out: main is not pushed anywhere.
#[tokio::test]
async fn an_address_led_on_while_the_gate_ran_moves_no_main() {
    let p = own(|_| {}).await;
    let repo = p.r.f.place.repo.clone();
    let url = git(&repo, &["remote", "get-url", "origin"]);
    let other = p.r.f.upstream.parent().unwrap().join("other.git");
    let up = p.r.f.upstream.to_str().unwrap();
    git(
        repo.parent().unwrap(),
        &["clone", "-q", "--bare", up, other.to_str().unwrap()],
    );
    p.r.seed("trim-the-sails", PROVED, SONNET);
    p.agreed().await;
    let on = format!("url.file://{}.insteadOf", other.display());
    let seams = Seams {
        before_push: Some(Arc::new(move |_| {
            git(&repo, &["config", &on, &url]);
        })),
        ..p.r.seams()
    };
    let main = p.r.upstream_main();
    let pass = p.pass_with(&seams).await;
    assert!(pass.joined.is_empty(), "{pass:?}");
    let stops = p.r.rows("self.join.stopped");
    let why = stops.last().unwrap()["why"].as_str().unwrap();
    assert!(why.contains("is not one place"), "{why}");
    assert_eq!(p.r.upstream_main(), main);
    assert_eq!(git(&other, &["rev-parse", "main"]), main, "nor there");
}

/// The clone was led to another place since a change was joined, and that place holds the change too: taking it back asks
/// nobody, so it waits, and neither place is touched.
#[tokio::test]
async fn an_undo_goes_where_the_change_went_or_waits() {
    let p = own(|_| {}).await;
    p.r.seed("trim-the-sails", PROVED, SONNET);
    p.agreed().await;
    p.pass().await;
    let merge = p.r.upstream_main();
    let repo = p.r.f.place.repo.clone();
    let url = git(&repo, &["remote", "get-url", "origin"]);
    let other = p.r.f.upstream.parent().unwrap().join("other.git");
    let up = p.r.f.upstream.to_str().unwrap();
    git(
        repo.parent().unwrap(),
        &["clone", "-q", "--bare", up, other.to_str().unwrap()],
    );
    let heads = git(
        &other,
        &["for-each-ref", "--format=%(refname) %(objectname)"],
    );
    git(
        &repo,
        &["remote", "set-url", "origin", other.to_str().unwrap()],
    );
    let what = SelfRevertParams {
        merge: merge.clone(),
        ..Default::default()
    };
    let core = p.r.core.clone();
    let seams = undo_seams(&p);
    let said = core.self_revert(&what, &owner(), &seams).await.unwrap_err();
    assert!(
        format!("{said:#}").contains("joined to another place"),
        "{said:#}"
    );
    assert_eq!(p.r.upstream_main(), merge);
    let now = git(
        &other,
        &["for-each-ref", "--format=%(refname) %(objectname)"],
    );
    assert_eq!(now, heads);
    assert_eq!(p.hub.st().pulls.len(), 1);
    // Led back, but by another address of his, which no card has shown: that is not made public either.
    git(&repo, &["remote", "set-url", "origin", &url]);
    let (_, his) = p.r.f.place.identity();
    git(&repo, &["config", "user.email", "work@example.invalid"]);
    let said = core.self_revert(&what, &owner(), &seams).await.unwrap_err();
    assert!(format!("{said:#}").contains("his card"), "{said:#}");
    assert_eq!((p.r.upstream_main(), p.heads().as_str()), (merge, "main"));
    git(&repo, &["config", "user.email", &his]);
    core.self_revert(&what, &owner(), &seams).await.unwrap();
    assert!(!p.main_has("fix.txt"));
}

/// The clone is led to a private copy of the root while an undo is under way: what only that copy holds is under no commit
/// that goes to the root.
#[tokio::test]
async fn an_undo_is_not_made_on_another_places_main() {
    let p = own(|_| {}).await;
    p.r.seed("trim-the-sails", PROVED, SONNET);
    p.agreed().await;
    p.pass().await;
    let merge = p.r.upstream_main();
    let repo = p.r.f.place.repo.clone();
    let l = super::road::Road::of(&p.r.core.cfg, &p.r.f.place, "origin")
        .unwrap()
        .unwrap();
    let was = super::road::address(&p.r.f.place, "origin").unwrap();
    assert_eq!(l.own.as_deref(), Some(was.as_str()));
    let other = p.r.f.upstream.parent().unwrap().join("other.git");
    let up = p.r.f.upstream.to_str().unwrap();
    git(
        repo.parent().unwrap(),
        &["clone", "-q", "--bare", up, other.to_str().unwrap()],
    );
    let (at, to) = (repo.clone(), other.display().to_string());
    // As GitHub is asked about the root, before main is fetched.
    p.hub.st().at_repo = Some(Arc::new(move || {
        git(&at, &["remote", "set-url", "origin", &to]);
    }));
    let what = SelfRevertParams {
        merge: merge.clone(),
        ..Default::default()
    };
    let core = p.r.core.clone();
    let said = core
        .self_revert(&what, &owner(), &undo_seams(&p))
        .await
        .unwrap_err();
    assert!(format!("{said:#}").contains("led to another"), "{said:#}");
    assert_eq!((p.r.upstream_main(), p.heads().as_str()), (merge, "main"));
}

/// A change that changed back what it changed has nothing to send: it goes back to its builder, and the next one goes on.
#[tokio::test]
async fn a_change_of_nothing_goes_back_and_holds_no_other_up() {
    let p = own(|_| {}).await;
    let id = item(&p.r);
    // Two commits on its branch, the second taking the first back.
    p.r.seed(&id, &[("README.md", "another word\n")], SONNET);
    let repo = p.r.f.place.repo.clone();
    let branch = format!("self/20261014-{id}");
    let tree = git(&repo, &["rev-parse", "origin/main^{tree}"]);
    let empty = git(
        &repo,
        &["commit-tree", &tree, "-p", &branch, "-m", "self: back"],
    );
    git(
        &repo,
        &["update-ref", &format!("refs/heads/{branch}"), &empty],
    );
    let last = p.r.rows("self.branch.built").pop().unwrap();
    p.r.core
        .rec(None)
        .record(&crate::fact::rsi_pr::SelfBranchBuilt {
            lines: None,
            item: &id,
            issue: "theseus-sail1",
            branch: &branch,
            head: Some(&empty),
            gate: "green",
            report: last["report"].as_str(),
            cost_usd: 0.5,
            stopped_at: None,
            why: "Trim the sails before the wind.",
            numbers: Value::Null,
        });
    p.r.seed(
        "coil-the-ropes",
        &[
            ("coil.txt", "coiled\n"),
            ("tests/coil.sh", "test -f coil.txt\n"),
        ],
        SONNET,
    );
    for _ in 0..3 {
        p.pass().await;
    }
    let of_empty = |v: &Value| v["head"] == empty.as_str();
    let verdicts = p.r.rows("self.review.verdict");
    let said: Vec<&Value> = verdicts.iter().filter(|v| of_empty(v)).collect();
    assert_eq!(said.len(), 1, "{verdicts:?}");
    let reviewed = verdicts
        .iter()
        .any(|v| v["branch"] == "self/20261014-coil-the-ropes");
    assert!(reviewed, "the next one is not held up: {verdicts:?}");
}

/// The clone's address names another repository after his yes, with a pull request of its own under the same number: that
/// one is not touched, nothing goes there without a new yes, and he is told what was left where it was.
#[tokio::test]
async fn a_yes_is_for_one_repository_and_no_other_is_written_to() {
    let p = own(|_| {}).await;
    p.r.seed("trim-the-sails", PROVED, SONNET);
    p.agreed().await;
    p.halted_at("lock").await;
    let hub = p.r.f.upstream.parent().unwrap().join("hub");
    let other = hub.join("ship/dock.git");
    git(
        &hub,
        &[
            "clone",
            "-q",
            "--bare",
            p.r.f.upstream.to_str().unwrap(),
            other.to_str().unwrap(),
        ],
    );
    git(
        &other,
        &["update-ref", "refs/heads/work", "refs/heads/main"],
    );
    let left = git(
        &other,
        &["for-each-ref", "--format=%(refname)", "refs/heads/self/"],
    );
    git(&other, &["update-ref", "-d", &left]);
    let theirs = json!({"root": "ship/dock", "from": "ship:work", "number": 7, "state": "open", "merged": false,
                        "html_url": "https://github.com/ship/dock/pull/7", "title": "Somebody's", "body": "somebody's",
                        "head": {"sha": "0", "label": "ship:work"}, "base": {"ref": "main"}});
    {
        let mut st = p.hub.st();
        st.pulls.push(theirs);
        st.writes.push("ship/dock".into());
    }
    let url = format!("file://{}/ship/dock.git", hub.display());
    git(&p.r.f.place.repo, &["remote", "set-url", "origin", &url]);
    let (before, writes) = (
        p.r.upstream_main(),
        p.requests("PATCH") + p.requests("POST"),
    );
    p.pass().await;
    assert_eq!(p.hub.st().pulls[1]["body"], "somebody's");
    assert_eq!(
        p.requests("PATCH") + p.requests("POST"),
        writes,
        "nothing is written anywhere"
    );
    assert_eq!(p.r.upstream_main(), before);
    assert_eq!(git(&other, &["rev-parse", "main"]), before);
    let c = p.card("send");
    assert!(c.reason.contains("on ship/dock"), "{}", c.reason);
    assert!(
        p.told().contains("https://github.com/ship/yard/pull/7"),
        "{}",
        p.told()
    );
    // His yes to that one goes there, under a number of its own.
    p.answer("send", true);
    let pass = p.pass().await;
    assert_eq!(pass.joined.len(), 1, "{pass:?}");
    assert_eq!(git(&other, &["rev-parse", "main"]), pass.joined[0].1);
    assert_eq!(p.r.upstream_main(), before, "and nothing more to the first");
    let st = p.hub.st();
    assert_eq!((st.pulls.len(), &st.pulls[2]["number"]), (3, &json!(8)));
    assert_eq!(st.pulls[1]["body"], "somebody's");
}

/// A hand moves main after the last look and before the push arrives: GitHub refuses the push, and what is there then is
/// read again. Main is never forced and nothing is built over unseen.
#[tokio::test]
async fn main_moved_in_the_last_moment_refuses_the_push() {
    let p = own(|_| {}).await;
    p.r.seed("trim-the-sails", PROVED, SONNET);
    let (_, commit) = p.agreed().await;
    let first = format!(
        "git -C {} push -q {} {commit}:refs/heads/main",
        p.r.f.place.repo.display(),
        p.r.f.upstream.display()
    );
    let _line = between(&p, &first, false);
    let pass = p.pass().await;
    assert!(pass.joined.is_empty(), "{pass:?}");
    assert_eq!(p.r.upstream_main(), commit, "his push stands");
    assert!(p.r.rows("self.joined").is_empty());
}

/// One that was put up before Jev was asked, and whose branch is gone since, is not put up again before he has cleared it.
#[tokio::test]
async fn what_an_older_theseus_put_up_is_judged_before_it_goes_up_again() {
    use crate::judge::private::{Said, Silent};
    let p = own(|_| {}).await;
    p.r.seed("trim-the-sails", PROVED, SONNET);
    p.agreed().await;
    p.halted_at("lock").await;
    let at = p.pull()["from"]
        .as_str()
        .unwrap()
        .split_once(':')
        .unwrap()
        .1
        .to_string();
    git(
        &p.r.f.upstream,
        &["update-ref", "-d", &format!("refs/heads/{at}")],
    );
    p.hub.st().pulls.clear();
    let core = &p.r.core;
    super::book::Book::update(&core.store, |b| {
        b.changes[0].pull = None;
        assert_eq!(b.changes[0].send, Step::Done);
    })
    .unwrap();
    core.store
        .put_meta("self.contribute.judged", &json!({}))
        .unwrap();
    core.runner
        .judge
        .private_with(Some(Arc::new(|_| Err(Silent::Unreached))));
    p.pass().await;
    assert!(p.heads() == "main" && p.hub.st().pulls.is_empty());
    assert!(p.r.rows("self.joined").is_empty());
    core.runner
        .judge
        .private_with(Some(Arc::new(|_| Ok(Said::Clear))));
    p.pass().await;
    assert!(!p.hub.st().pulls.is_empty(), "it goes on once he has");
}

/// What holds the owner's own goes back to its builder before a review is paid for, with the kind and never the words;
/// nothing is asked and nothing is sent.
#[tokio::test]
async fn a_private_word_goes_back_to_the_builder_before_the_review() {
    let p = own(|_| {}).await;
    let id = item(&p.r);
    let own = format!("# seen in channel {OWNER}\n");
    let mut files = PROVED.to_vec();
    files.push(("notes.txt", own.as_str()));
    p.r.seed(&id, &files, SONNET);
    let pass = p.pass().await;
    assert_eq!(pass.reviewed.last().unwrap().1, "reject", "{pass:?}");
    let v = p.r.rows("self.review.verdict");
    assert_eq!(v.len(), 1);
    assert_eq!(
        (&v[0]["planted_revert"], &v[0]["cost_usd"]),
        (&json!("not-run"), &Value::Null)
    );
    let why = v[0]["reasons"][0].as_str().unwrap();
    assert!(
        why.contains("in what is added to notes.txt") && why.contains("not the review of the code"),
        "{why}"
    );
    assert!(!why.contains(&OWNER.to_string()));
    assert_eq!(task(&p.r, &id).state, TaskState::Proposed);
    p.pass().await;
    assert!(p.cards().is_empty() && p.hub.st().pulls.is_empty() && p.heads() == "main");
    assert_eq!(
        p.r.rows("self.review.verdict").len(),
        1,
        "that head is done with"
    );
}

/// A key that may not write there: nothing is asked of him but the key, once; then it goes on by itself.
#[tokio::test]
async fn a_key_that_may_not_write_is_said_before_he_is_asked() {
    let p = own(|_| {}).await;
    p.hub.st().writes.clear();
    p.r.seed("trim-the-sails", PROVED, SONNET);
    for _ in 0..2 {
        assert_eq!(p.pass().await.parked.len(), 1);
    }
    assert!(p.cards().is_empty());
    let told = p.told();
    assert_eq!(
        told.matches("reads its issues with may not").count(),
        1,
        "{told}"
    );
    p.hub.st().writes.push(ROOT.into());
    p.pass().await;
    assert_eq!(p.cards().len(), 1);
}

/// His yes is for what its card named. What it installs afterwards changed meanwhile, with the pull request up already:
/// that is taken down, a new card asks, and after that yes the same pull request goes on.
#[tokio::test]
async fn a_yes_on_other_terms_is_asked_again() {
    let p = own(|_| {}).await;
    p.r.seed("trim-the-sails", PROVED, SONNET);
    p.agreed().await;
    p.halted_at("lock").await;
    assert_eq!(p.pull()["state"], "open");
    let mut cfg = (*p.r.core.cfg).clone();
    cfg.self_improve.install = SelfInstall::Auto;
    let secrets = p.r.core.secrets.clone();
    let core = p.r.restarted_with(cfg, |q| q.secrets = secrets);
    let main = p.r.upstream_main();
    core.self_join_pass(&p.r.seams()).await.unwrap();
    assert_eq!((p.r.upstream_main(), p.heads()), (main, "main".into()));
    let text = p.pull()["body"].as_str().unwrap().to_string();
    assert!(text.contains("the maintainer is asked again"), "{text}");
    let again = super::tests::cards(&core);
    assert_eq!(again.len(), 1);
    assert!(
        again[0].reason.contains("AND installs it"),
        "{}",
        again[0].reason
    );
    core.confirm_action(&again[0].correlation_id, true, None, "cli")
        .unwrap();
    let pass = core.self_join_pass(&p.r.seams()).await.unwrap();
    assert_eq!(pass.joined.len(), 1, "{pass:?}");
    assert_eq!(
        (p.requests("POST"), p.pull()["merged"].clone()),
        (1, json!(true))
    );
}

/// A card that was asked when Theseus stopped, before the book had it, is that card still.
#[tokio::test]
async fn a_card_that_was_not_written_down_is_not_asked_twice() {
    let p = own(|_| {}).await;
    p.r.seed("trim-the-sails", PROVED, SONNET);
    p.pass().await;
    let q = p.card("send").correlation_id;
    let forget = || super::book::Book::update(&p.r.core.store, |b| b.changes.clear()).unwrap();
    forget();
    p.pass().await;
    assert_eq!(p.card("send").correlation_id, q);
    // Answered meanwhile, and still not written down.
    p.answer("send", true);
    forget();
    assert_eq!(p.pass().await.joined.len(), 1);
}

/// While one of those still waits, its yes counts only as his press too, and it is posted for that at once.
#[tokio::test]
async fn an_old_guarded_card_is_posted_at_once_and_names_no_terminal() {
    let p = own(|_| {}).await;
    let (branch, head) = p.r.seed("trim-the-sails", PROVED, SONNET);
    let core = &p.r.core;
    core.contribute_plan_old(&branch, &head, "The gate: scripts/gate.sh");
    core.bind_places(vec![crate::places::BoundPlace {
        target: "discord:dm:42".into(),
        name: "DM @owner".into(),
        private: true,
        ..Default::default()
    }]);
    // An open screen holds no card of its own back.
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    (core.bus).watch_work("screen", tx, crate::push::WorkScope::default(), true);
    assert_eq!(core.escalate_questions(theseus_protocol::now_unix_ms()), 1);
    let posts = core.outbox.open_for(crate::outbox::OPERATOR_TARGET);
    let body = (posts.iter().map(crate::outbox::body_of))
        .find(|b| b["kind"] == crate::needs_you::KIND)
        .unwrap();
    assert!(
        body["press_alone"] == true && !body.to_string().contains("theseus answer"),
        "{body}"
    );
}

/// A card of the kind that was asked before this road is ended, and the change is asked about anew.
#[tokio::test]
async fn an_old_card_is_ended_and_a_new_one_asks() {
    let p = own(|_| {}).await;
    let (branch, head) = p.r.seed("trim-the-sails", PROVED, SONNET);
    let old = p.r.core.contribute_plan_old(&branch, &head, "");
    assert_eq!(
        p.r.core.confirm_list().unwrap().len(),
        1,
        "it is shown until then"
    );
    p.pass().await;
    let now = p.card("send");
    assert_ne!(now.correlation_id, old);
    assert_eq!(p.r.core.confirm_list().unwrap().len(), 1, "one card");
    let held = p.r.rows("self.join.stopped");
    assert!(
        held.iter().all(|s| s["numbers"]["held"] != true),
        "{held:?}"
    );
}

fn undo_seams(p: &Port) -> crate::rsi::revert::Seams {
    crate::rsi::revert::Seams {
        installer: p.r.seams().installer,
        lock_every: std::time::Duration::from_millis(50),
        lock_wait: std::time::Duration::from_secs(60),
        ..Default::default()
    }
}

/// A revert goes the same road, on his word and with no card: one commit, a branch, a pull request, a signed merge, and
/// the branch goes. While GitHub does not answer it waits, he is told once, and it goes on by itself.
#[tokio::test]
async fn a_revert_goes_the_same_road_and_waits_for_github() {
    let p = own(|_| {}).await;
    p.r.seed("trim-the-sails", PROVED, SONNET);
    p.agreed().await;
    p.pass().await;
    let merge = p.r.upstream_main();
    assert!(p.main_has("fix.txt"));
    let core = p.r.core.clone();
    let what = SelfRevertParams {
        merge: merge.clone(),
        ..Default::default()
    };
    p.hub.st().down = true;
    let said = core
        .self_revert(&what, &owner(), &undo_seams(&p))
        .await
        .unwrap_err();
    assert!(
        format!("{said:#}").contains("goes on by itself"),
        "{said:#}"
    );
    assert_eq!(p.r.upstream_main(), merge, "main moves by that road alone");
    let mut known = crate::rsi::revert::known::Known::new();
    let seams = undo_seams(&p);
    core.self_revert_pass(&seams, &mut known).await.unwrap();
    assert_eq!(
        p.told().matches("has not taken back its change").count(),
        1,
        "{}",
        p.told()
    );
    p.hub.st().down = false;
    let pass = core.self_revert_pass(&seams, &mut known).await.unwrap();
    assert_eq!(pass.reverted.len(), 1, "{pass:?}");
    assert!(!p.main_has("fix.txt"));
    let now = p.r.upstream_main();
    let row = p.r.rows("self.vetoed")[0].clone();
    assert_eq!(
        (&row["merge"], &row["revert"]),
        (&json!(merge), &json!(now))
    );
    let up = &p.r.f.upstream;
    assert!(git(up, &["cat-file", "commit", &now]).contains("gpgsig"));
    let subject = git(up, &["log", "-1", "--format=%s", &now]);
    assert!(
        subject.starts_with("Merge self/")
            && subject.ends_with("(pull request #8): Take back: Trim the sails before the wind."),
        "{subject}"
    );
    {
        let st = p.hub.st();
        assert_eq!(st.pulls.len(), 2);
        let text = st.pulls[1]["body"].as_str().unwrap();
        assert!(text.contains("on the maintainer's word"), "{text}");
        assert!(
            !text.contains("20261014"),
            "no name of the loop's own: {text}"
        );
    }
    // The next pass of the join clears it away.
    p.pass().await;
    assert_eq!(p.heads(), "main");
    let undo = p.hub.st().pulls[1].clone();
    assert_eq!(undo["merged"], true);
    assert!(undo["body"]
        .as_str()
        .unwrap()
        .contains("Merged into main as"));
    assert!(p.cards().is_empty(), "nobody is asked for a revert");
    let again = core
        .self_revert(&what, &owner(), &undo_seams(&p))
        .await
        .unwrap();
    assert!(!again.changed && again.revert == now);
}

/// His word lifts one closing of an undo's pull request. GitHub is silent then; meanwhile he opens it himself on the page and
/// closes it again: that stands, and main keeps the change.
#[tokio::test]
async fn an_undo_that_he_closed_since_his_word_is_not_opened_again() {
    let dir = crate::scratch::tempdir();
    let red = dir.path().join("red");
    let gate = format!(
        "#!/bin/bash\nif [ -e {} ]; then echo 'gate: FAILED in clippy'; exit 1; fi\necho 'gate: ok'\n",
        red.display()
    );
    let p = own_on(fixture_with(&gate), |_| {}).await;
    p.r.seed("trim-the-sails", PROVED, SONNET);
    p.agreed().await;
    p.pass().await;
    let merge = p.r.upstream_main();
    let what = SelfRevertParams {
        merge: merge.clone(),
        ..Default::default()
    };
    let core = p.r.core.clone();
    std::fs::write(&red, "").unwrap();
    let seams = undo_seams(&p);
    core.self_revert(&what, &owner(), &seams).await.unwrap_err();
    std::fs::remove_file(&red).unwrap();
    assert_eq!(p.hub.st().pulls[1]["state"], "closed");
    p.hub.st().down = true;
    core.self_revert(&what, &owner(), &seams).await.unwrap_err();
    {
        let mut st = p.hub.st();
        st.down = false;
        st.pulls[1]["closed_at"] = json!("since his word");
    }
    let mut known = crate::rsi::revert::known::Known::new();
    let pass = core
        .self_revert_pass(&undo_seams(&p), &mut known)
        .await
        .unwrap();
    assert!(pass.reverted.is_empty(), "{pass:?}");
    assert_eq!(p.r.upstream_main(), merge);
    assert_eq!(p.hub.st().pulls[1]["state"], "closed");
    // His word after that is about that closing.
    let done = core.self_revert(&what, &owner(), &seams).await.unwrap();
    assert_eq!(
        (done.revert, p.main_has("fix.txt")),
        (p.r.upstream_main(), false)
    );
    assert_eq!(p.hub.st().pulls.len(), 2);
}

/// He merges the undo's pull request himself while its gate runs, squashed: it is taken back, once. Nothing is claimed of a
/// gate on it, and nothing is installed that none judged.
#[tokio::test]
async fn an_undo_merged_by_hand_is_done_and_claims_nothing() {
    let p = own(|c| c.self_improve.install = SelfInstall::Auto).await;
    p.r.seed("trim-the-sails", PROVED, SONNET);
    p.agreed().await;
    p.pass().await;
    let merge = p.r.upstream_main();
    let (hub, repo) = (p.hub.state.clone(), p.r.f.place.repo.clone());
    let (up, once) = (
        p.r.f.upstream.to_str().unwrap().to_string(),
        AtomicBool::new(false),
    );
    let seams = crate::rsi::revert::Seams {
        on_phase: Some(Arc::new(move |phase: &str| {
            if phase != "push" || once.swap(true, Ordering::SeqCst) {
                return;
            }
            let sha = hub.lock().unwrap().pulls[1]["head"]["sha"]
                .as_str()
                .unwrap()
                .to_string();
            let tree = git(&repo, &["rev-parse", &format!("{sha}^{{tree}}")]);
            let squashed = git(
                &repo,
                &["commit-tree", &tree, "-p", "origin/main", "-m", "back"],
            );
            git(
                &repo,
                &["push", "-q", &up, &format!("{squashed}:refs/heads/main")],
            );
            let mut st = hub.lock().unwrap();
            st.pulls[1]["state"] = json!("closed");
            st.pulls[1]["merged"] = json!(true);
            st.pulls[1]["merge_commit_sha"] = json!(squashed);
        })),
        ..undo_seams(&p)
    };
    let what = SelfRevertParams {
        merge,
        ..Default::default()
    };
    let _ = std::fs::remove_dir_all(p.r.f.place.targets());
    let done = p.r.core.self_revert(&what, &owner(), &seams).await.unwrap();
    assert_eq!(
        done.revert,
        p.r.upstream_main(),
        "his commit, and no other after it"
    );
    assert!(!p.main_has("fix.txt"));
    let built = std::fs::read_dir(p.r.f.place.targets()).map_or(0, |d| {
        d.flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("install-"))
            .count()
    });
    assert_eq!(built, 0, "nothing is installed");
    let text = p.hub.st().pulls[1]["body"].as_str().unwrap().to_string();
    assert!(!text.contains("gate accepted"), "{text}");
    assert_eq!(p.heads(), "main");
}

/// An undo that was refused is his: its pull request is closed. His word again lifts that for good, opens the same one again,
/// and no pass of the join closes it under it.
#[tokio::test]
async fn an_undo_that_was_refused_goes_on_at_his_word() {
    let dir = crate::scratch::tempdir();
    let red = dir.path().join("red");
    let gate = format!(
        "#!/bin/bash\nif [ -e {} ]; then echo 'gate: FAILED in clippy'; exit 1; fi\necho 'gate: ok'\n",
        red.display()
    );
    let p = own_on(fixture_with(&gate), |c| {
        c.self_improve.install = SelfInstall::Auto
    })
    .await;
    p.r.seed("trim-the-sails", PROVED, SONNET);
    p.agreed().await;
    p.pass().await;
    let merge = p.r.upstream_main();
    let what = SelfRevertParams {
        merge: merge.clone(),
        ..Default::default()
    };
    let core = p.r.core.clone();
    std::fs::write(&red, "").unwrap();
    core.self_revert(&what, &owner(), &undo_seams(&p))
        .await
        .unwrap_err();
    p.pass().await;
    assert_eq!(
        (p.hub.st().pulls[1]["state"].clone(), p.heads()),
        (json!("closed"), "main".into())
    );
    std::fs::remove_file(&red).unwrap();
    // Cut off as it comes to its gate, with a pass of the join after it: it stays open.
    p.hub.st().down = true;
    core.self_revert(&what, &owner(), &undo_seams(&p))
        .await
        .unwrap_err();
    p.hub.st().down = false;
    p.pass().await;
    let mut known = crate::rsi::revert::known::Known::new();
    let pass = core
        .self_revert_pass(&undo_seams(&p), &mut known)
        .await
        .unwrap();
    assert_eq!(pass.reverted.len(), 1, "{pass:?}");
    assert!(!p.main_has("fix.txt"));
    assert_eq!((p.hub.st().pulls.len(), p.heads()), (2, "main".into()));
    let undo = p
        .book()
        .changes
        .iter()
        .find(|c| c.undo.is_some())
        .cloned()
        .unwrap();
    assert_eq!(
        (undo.here, undo.gone),
        (Step::Done, true),
        "installed, and cleared away"
    );
}

/// His press stood for a signer's while main's list named this clone's key. The list that main holds when it is merged decides, and
/// what that other commit did beside is nothing to it.
#[tokio::test]
async fn a_yes_to_a_guarded_part_ends_with_the_key_that_gave_it() {
    const KEY: &str = "0123456789ABCDEF0123456789ABCDEF01234567";
    for listed in [true, false] {
        let p = own(|_| {}).await;
        let repo = p.r.f.place.repo.clone();
        git(&repo, &["config", "user.signingkey", KEY]);
        let lists = |key: &str| {
            std::fs::write(
                repo.join("scripts/keel-signers"),
                format!("signer gpg {key}\n"),
            )
            .unwrap();
            std::fs::write(repo.join("other.txt"), key).unwrap();
            git(&repo, &["add", "-A"]);
            git(&repo, &["commit", "-q", "-m", "who signs"]);
            git(&repo, &["push", "-q", "origin", "HEAD:main"]);
        };
        lists(KEY);
        let mut files = PROVED.to_vec();
        files.push(("crates/theseus-core/src/policy.rs", "// looser\n"));
        p.r.seed("open-the-gate", &files, SONNET);
        p.agreed().await;
        lists(if listed {
            "0123456789ABCDEF0123456789ABCDEF01234567 # still"
        } else {
            "76543210FEDCBA9876543210FEDCBA9876543210"
        });
        let main = p.r.upstream_main();
        let pass = p.pass().await;
        assert_eq!(pass.joined.len(), usize::from(listed), "{pass:?}");
        assert_eq!(p.r.upstream_main() == main, !listed);
        assert_eq!(
            p.told().contains("list of signers"),
            !listed,
            "{}",
            p.told()
        );
    }
}

/// KEY: a change that waits for his yes is one entry on every list: the changes say that it waits on him and name the very question
/// that the one list of what waits holds; once he answered it waits on him no more.
#[tokio::test]
async fn a_change_that_waits_for_his_yes_is_one_entry_that_he_can_answer() {
    let p = own(|_| {}).await;
    p.r.seed("trim-the-sails", PROVED, SONNET);
    p.pass().await;
    let q = p.card("send").correlation_id;
    let core = &p.r.core;
    let needs = || {
        let p = theseus_protocol::TaskListParams {
            needs: true,
            bare: true,
            ..Default::default()
        };
        let all = core.task_list(p).unwrap().needs.unwrap();
        all.into_keys().collect::<Vec<_>>()
    };
    let asks = || {
        let all = core
            .changes_as(None, theseus_protocol::now_unix_ms())
            .unwrap();
        (all.in_flight.into_iter())
            .filter_map(|c| c.ask)
            .collect::<Vec<_>>()
    };
    assert_eq!(needs(), std::slice::from_ref(&q));
    assert_eq!(asks(), [q]);
    p.answer("send", true);
    assert!(needs().is_empty() && asks().is_empty());
}

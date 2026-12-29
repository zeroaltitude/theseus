//! Contributing through the whole core (issue 160), over the join's own rig: the root is its bare upstream, the fork a
//! bare clone of it, and GitHub a stand-in on a loopback port. No request leaves the machine.

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::json;
use theseus_protocol::grants::GrantAnswer;
use theseus_protocol::rsi::{SelfMode, SelfRevertParams};
use theseus_protocol::ConfirmRequest;

use super::book::{Book, PullState, Step};
use super::card::{Ask, ACK};
use super::fake::{Fake, KEY};
use crate::approval::Answerer;
use crate::config::contribute::Choice;
use crate::config::self_improve::SelfInstall;
use crate::rsi::join::tests::{git, rig_on, Rig, PROVED, SONNET};
use crate::rsi::join::tests_publish::{owner_in_dm, OWNER};
use crate::rsi::join::Pass;
use crate::rsi::tests_tree::fixture;
use crate::secrets::{Secret, SecretBoard};
use crate::{Config, Core};

pub(in crate::rsi) const ROOT: &str = "ship/yard";
const FORK: &str = "sailor/yard";
const PLANTED: &str = "zq9-planted-secret-value-4471";

pub(in crate::rsi) struct Port {
    pub(in crate::rsi) r: Rig,
    pub(in crate::rsi) hub: Fake,
    fork: PathBuf,
}

/// The rig with a root that is somebody else's, a fork, and the stand-in; `edit` last.
async fn port(edit: impl FnOnce(&mut Config)) -> Port {
    port_on(fixture(), edit).await
}

/// [`port`] over a fixture the test made.
pub(in crate::rsi) async fn port_on(
    f: crate::rsi::tests_tree::Fixture,
    edit: impl FnOnce(&mut Config),
) -> Port {
    let hub_dir = f.upstream.parent().unwrap().join("hub");
    for o in ["ship", "sailor"] {
        std::fs::create_dir_all(hub_dir.join(o)).unwrap();
    }
    std::os::unix::fs::symlink(&f.upstream, hub_dir.join("ship/yard.git")).unwrap();
    let fork = hub_dir.join("sailor/yard.git");
    let up = f.upstream.to_str().unwrap().to_string();
    git(
        &hub_dir,
        &["clone", "-q", "--bare", &up, fork.to_str().unwrap()],
    );
    let hub = Fake::start(&hub_dir).await;
    hub.st().forks.push((FORK.into(), ROOT.into()));
    let url = hub.url.clone();
    let r = rig_on(
        f,
        SelfMode::Act,
        |c| {
            c.contribute.root = Some(ROOT.into());
            c.contribute.fork = Some(FORK.into());
            c.contribute.endpoint = Some(url);
            c.contribute.git_base = Some(format!("file://{}", hub_dir.display()));
            edit(c);
        },
        |p| {
            // A root of its own takes the key the loop reads its issues with; a contributor's is kept apart.
            let theirs = !p.cfg.contribute.joins_the_root();
            let hub = if theirs {
                "github_contribute"
            } else {
                "github_token"
            };
            let mut held = vec![
                (hub, KEY),
                ("planted", PLANTED),
                // For the stand-in model's own turns.
                ("anthropic_api_key", "sk-stand-in"),
            ];
            // A stand-in judge on this machine is asked, and no other.
            if p.cfg.judge.api_base.contains("127.0.0.1") {
                held.push(("jev_api_key", "jev-test-key-0123456789"));
            }
            let names = held.iter().map(|(n, _)| (*n).to_string());
            let board = SecretBoard::new(names, std::time::Instant::now());
            if theirs {
                board.keep_apart(hub, Default::default());
            }
            for (name, value) in held {
                board.hold(name, Secret::new(value.into()));
            }
            p.scrubber = Arc::new(crate::scrub::Scrubber::from_board(board.clone()));
            p.secrets = board;
        },
    );
    let url = format!(
        "file://{}/ship/yard.git",
        fork.parent().unwrap().parent().unwrap().display()
    );
    git(&r.f.place.repo, &["remote", "set-url", "origin", &url]);
    Port { r, hub, fork }
}

impl Port {
    pub(super) async fn pass(&self) -> Pass {
        self.r.core.self_join_pass(&self.r.seams()).await.unwrap()
    }

    pub(in crate::rsi) fn cards(&self) -> Vec<ConfirmRequest> {
        cards(&self.r.core)
    }

    /// The one card that asks `what`.
    pub(super) fn card(&self, what: &str) -> ConfirmRequest {
        let all = self.cards();
        let found: Vec<_> = all
            .iter()
            .filter(|c| c.input["what"]["ask"] == what)
            .collect();
        assert_eq!(
            found.len(),
            1,
            "{what}: {:?}",
            all.iter().map(|c| &c.reason).collect::<Vec<_>>()
        );
        found[0].clone()
    }

    pub(super) fn answer(&self, what: &str, yes: bool) {
        let c = self.card(what);
        let core = &self.r.core;
        match yes {
            true => crate::rsi::join::tests_publish::owner_presses(core, &c.correlation_id),
            false => core.confirm_action(&c.correlation_id, false, None, owner_in_dm()),
        }
        .unwrap();
    }

    fn fork_branches(&self) -> Vec<String> {
        let all = git(
            &self.fork,
            &["for-each-ref", "--format=%(refname:short)", "refs/heads/"],
        );
        all.lines()
            .filter(|b| *b != "main")
            .map(str::to_string)
            .collect()
    }

    pub(super) fn book(&self) -> Book {
        Book::read(&self.r.core.store).unwrap()
    }

    /// The newest build handed on is what runs from here: a restart onto it, as its new daemon finds itself.
    fn runs_the_build(&self) -> String {
        let built = self.r.rows("self.contributed").into_iter();
        let built = built
            .filter_map(|r| r["merge"].as_str().map(str::to_string))
            .next_back()
            .unwrap();
        *self.r.core.rsi.pipeline.running.lock().unwrap() = Some(built.clone());
        assert_eq!(
            self.r.core.self_installed_as(&built).unwrap(),
            Some(built.clone())
        );
        built
    }

    /// Every note so far, each in a person's words (issue 163).
    pub(in crate::rsi) fn told(&self) -> String {
        for post in self.r.posts() {
            assert_eq!(crate::owner_note::jargon(&post), None, "{post}");
        }
        self.r.posts().join("\n---\n")
    }
}

pub(super) fn cards(core: &Core) -> Vec<ConfirmRequest> {
    let all = core.confirm_list().unwrap();
    all.into_iter().filter(|c| c.tool == ACK).collect()
}

/// Everything the loop wrote down: rows, posts, META, and the clone's own config.
fn written(p: &Port) -> String {
    let store = p.r.f.place.state.join("store");
    let mut all = String::new();
    let mut todo = vec![
        store,
        p.r.f.place.repo.join(".git/config"),
        p.r.f.place.root(),
    ];
    while let Some(at) = todo.pop() {
        match std::fs::read_dir(&at) {
            Ok(d) => todo.extend(d.flatten().map(|e| e.path())),
            Err(_) => all.push_str(&String::from_utf8_lossy(
                &std::fs::read(&at).unwrap_or_default(),
            )),
        }
    }
    all
}

/// Nothing leaves before the yes; then exactly the card's title, text and commit do, once, and nothing touches the
/// root's main. The key is in no file.
#[tokio::test]
async fn what_the_card_shows_is_what_is_sent_and_nothing_else() {
    let p = port(|_| {}).await;
    let main = p.r.upstream_main();
    let (branch, head) = p.r.seed("trim-the-sails", PROVED, SONNET);
    let first = p.pass().await;
    assert_eq!(first.reviewed, [(branch.clone(), "accept".to_string())]);
    assert_eq!(first.parked, [(branch.clone(), head.clone())]);
    assert!(p.fork_branches().is_empty() && p.hub.st().pulls.is_empty());

    let c = p.card("send");
    assert_eq!(
        c.grant_offer.as_ref().unwrap().button(),
        "Approve, and always from now on"
    );
    let (title, text) = (
        c.input["what"]["sending"]["title"]
            .as_str()
            .unwrap()
            .to_string(),
        c.input["what"]["sending"]["text"]
            .as_str()
            .unwrap()
            .to_string(),
    );
    assert_eq!(title, "Trim the sails before the wind.");
    for want in [
        "Propose this fix to ship/yard?",
        "where anyone can read it",
        &title,
        c.input["what"]["body"].as_str().unwrap(),
        "4242+sailor@users.noreply.github.com",
        "+",
    ] {
        assert!(c.reason.contains(want), "{want}: {}", c.reason);
    }
    // A second pass asks nothing again and sends nothing.
    p.pass().await;
    assert_eq!(p.cards().len(), 2, "the send's card and the use's");

    p.answer("send", true);
    p.answer("use", false);
    let done = p.pass().await;
    assert!(done.parked.is_empty(), "{done:?}");
    let [at] = p.fork_branches().try_into().unwrap();
    let sent = git(&p.fork, &["rev-parse", &at]);
    assert_eq!(c.input["what"]["sending"]["commit"], sent.as_str());
    assert_eq!(
        git(&p.fork, &["log", "--format=%an <%ae>", "-1", &at]),
        "sailor <4242+sailor@users.noreply.github.com>"
    );
    assert_eq!(
        git(&p.fork, &["log", "--format=%B", "-1", &at]),
        format!("{title}\n\n{text}")
    );
    assert_eq!(
        git(&p.fork, &["rev-list", "--count", &format!("main..{at}")]),
        "1",
        "one commit, made for sending"
    );
    assert_eq!(
        git(&p.fork, &["rev-parse", &format!("{at}^{{tree}}")]),
        git(
            &p.r.f.place.repo,
            &["rev-parse", &format!("{head}^{{tree}}")]
        )
    );
    {
        let st = p.hub.st();
        assert_eq!(st.pulls.len(), 1);
        assert_eq!(
            (&st.pulls[0]["title"], &st.pulls[0]["body"]),
            (&json!(title), &c.input["what"]["body"])
        );
        assert_eq!(st.pulls[0]["from"], format!("sailor:{at}"));
    }
    assert_eq!(
        p.r.upstream_main(),
        main,
        "the root's main is not ours to move"
    );
    assert!(
        p.told().contains("https://github.com/ship/yard/pull/7"),
        "{}",
        p.told()
    );

    // It is over: no further pass reviews, asks or sends (the first asks how the pull request stands, once an hour).
    p.pass().await;
    let asked = p.hub.st().asked.len();
    let after = p.pass().await;
    assert!(
        after.reviewed.is_empty() && after.parked.is_empty() && after.stopped.is_empty(),
        "{after:?}"
    );
    assert_eq!(p.hub.st().asked.len(), asked);
    let rows = p.r.rows("self.contributed");
    assert_eq!(rows.last().unwrap()["done"], true);
    assert!(rows.iter().all(|r| r["merge"].is_null()));
    assert!(p.r.rows("self.joined").is_empty());
    assert!(
        !written(&p).contains(KEY),
        "the key is in no file of the loop's"
    );
}

/// A no to one question is no answer to the other, and neither is asked again.
#[tokio::test]
async fn a_no_sends_nothing_and_is_not_asked_again() {
    let p = port(|c| c.self_improve.install = SelfInstall::Off).await;
    p.r.seed("trim-the-sails", PROVED, SONNET);
    p.pass().await;
    assert_eq!(
        p.cards().len(),
        1,
        "[self] install is off: only the send is asked"
    );
    p.answer("send", false);
    p.pass().await;
    assert!(p.cards().is_empty() && p.fork_branches().is_empty() && p.hub.st().pulls.is_empty());
    assert_eq!(p.book().changes[0].send, Step::No);
}

/// What holds the person's own id, or a run of their own words, is held with or without a standing yes, and nothing
/// that is said of it repeats it.
#[tokio::test]
async fn a_change_that_holds_the_persons_own_is_never_sent() {
    let p = port(|c| {
        c.contribute.keep = Choice::Yes;
        c.contribute.propose = Choice::Yes;
        c.self_improve.install = SelfInstall::Off;
    })
    .await;
    let own = format!("# seen in channel {OWNER}\n");
    let mut files = PROVED.to_vec();
    files.push(("notes.txt", own.as_str()));
    p.r.seed("trim-the-sails", &files, SONNET);
    p.pass().await;
    assert!(p.fork_branches().is_empty() && p.hub.st().pulls.is_empty() && p.cards().is_empty());
    let Step::Stopped(why) = p.book().changes[0].send.clone() else {
        panic!("{:?}", p.book());
    };
    assert_eq!(
        why,
        "it holds something of yours: your id, in the change's added lines"
    );
    let said = format!("{}{:?}", p.told(), p.r.rows("self.join.stopped"));
    assert!(
        said.contains("your id") && !said.contains(&OWNER.to_string()),
        "{said}"
    );
}

/// A planted key is held by the scrubber, and is in nothing that is said.
#[tokio::test]
async fn a_change_that_holds_a_secret_is_never_sent() {
    let p = port(|c| c.self_improve.install = SelfInstall::Off).await;
    let secret = PLANTED;
    let own = format!("key = \"{secret}\"\n");
    let mut files = PROVED.to_vec();
    files.push(("notes.txt", own.as_str()));
    p.r.seed("trim-the-sails", &files, SONNET);
    p.pass().await;
    assert!(p.fork_branches().is_empty() && p.cards().is_empty());
    let said = format!(
        "{}{:?}{:?}",
        p.told(),
        p.r.rows("self.join.stopped"),
        p.book()
    );
    assert!(
        said.contains("Nothing was sent") && !said.contains(secret),
        "{said}"
    );
}

/// The guarded parts are the project's: never proposed. Here they may be used, by the owner's own press alone.
#[tokio::test]
async fn a_guarded_part_is_not_proposed_and_is_used_only_by_his_press() {
    let p = port(|c| {
        c.contribute.keep = Choice::Yes;
        c.contribute.propose = Choice::Yes;
        c.self_improve.install = SelfInstall::Auto;
    })
    .await;
    let mut files = PROVED.to_vec();
    files.push(("scripts/shape.sh", "exit 0\n"));
    p.r.seed("trim-the-sails", &files, SONNET);
    p.pass().await;
    assert!(p.fork_branches().is_empty() && p.hub.st().pulls.is_empty());
    let c = p.card("use");
    assert!(c.reason.contains("scripts/shape.sh"), "{}", c.reason);
    let core = &p.r.core;
    let e = core
        .confirm_action(&c.correlation_id, true, None, "cli")
        .unwrap_err();
    assert!(format!("{e:#}").contains("only your own press"), "{e:#}");
    p.answer("use", true);
    p.pass().await;
    assert!(p.book().changes[0].built.is_some());
}

/// Ending a standing yes while another takes its slot: the end waits for the slot, finds its own gone, and says so; the
/// new one stands.
#[tokio::test]
async fn ending_a_standing_yes_never_clears_its_replacement() {
    let p = port(|c| c.self_improve.install = SelfInstall::Off).await;
    let core = &p.r.core;
    let put = |id: &str| {
        let a = super::book::Always {
            id: id.into(),
            root: "ship/yard".into(),
            ..Default::default()
        };
        core.store.append(&[a.row().unwrap()]).unwrap();
    };
    put("grt_a");
    let slot = super::card::standing();
    let ender = {
        let core = core.clone();
        std::thread::spawn(move || core.grant_end("grt_a", "the owner"))
    };
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert!(!ender.is_finished(), "it waits for the slot");
    put("grt_b");
    drop(slot);
    assert!(ender.join().unwrap().is_none());
    let left = super::book::Always::all(&core.store).unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].id, "grt_b");
    assert!(crate::test_support::rows(core, "grant.ended").is_empty());
}

/// "Always" on the card: the next change goes with no card, because its review read the very text that is public. It
/// is listed, and ended.
#[tokio::test]
async fn always_covers_the_next_change_until_it_is_ended() {
    let p = port(|c| c.self_improve.install = SelfInstall::Off).await;
    let core = p.r.core.clone();
    p.r.seed("trim-the-sails", PROVED, SONNET);
    p.pass().await;
    let c = p.card("send");
    let wrong = GrantAnswer {
        pattern: "sailor/yard to somebody/else".into(),
    };
    assert!(core
        .confirm_granting(&c.correlation_id, None, owner_in_dm(), &wrong)
        .is_err());
    let g = GrantAnswer {
        pattern: c.grant_offer.unwrap().pattern,
    };
    core.confirm_granting(&c.correlation_id, None, owner_in_dm(), &g)
        .unwrap();
    p.pass().await;
    assert_eq!(p.hub.st().pulls.len(), 1);

    p.r.seed(
        "coil-the-ropes",
        &[
            ("fix.sh", "echo coiled\n"),
            ("tests/coil.sh", "[ \"$(bash fix.sh)\" = coiled ]\n"),
        ],
        SONNET,
    );
    p.pass().await;
    assert!(p.cards().is_empty(), "no card");
    assert_eq!(p.hub.st().pulls.len(), 2);
    assert!(
        p.told().matches("It is proposed to ship/yard").count() == 2,
        "told each time"
    );

    let listed = core.grants_list().grants;
    assert_eq!(listed.len(), 1);
    assert!(listed[0].words.contains("with no card") && listed[0].until_ms == 0);
    assert!(core.contribute_end_always("grt_other").is_none());
    assert!(core.contribute_end_always(&listed[0].id).is_some());
    assert!(core.grants_list().grants.is_empty());
    p.r.seed(
        "oil-the-winch",
        &[
            ("oil.sh", "echo oiled\n"),
            ("tests/oil.sh", "[ \"$(bash oil.sh)\" = oiled ]\n"),
        ],
        SONNET,
    );
    p.pass().await;
    assert_eq!(
        (p.cards().len(), p.hub.st().pulls.len()),
        (1, 2),
        "it asks again"
    );
}

/// A second change agreed to under "always" and cut off on its way: its branch is up where `half`, and its pull request
/// too where `whole`.
async fn cut_off_under_always(half: bool, whole: bool) -> Port {
    let p = port(|c| c.self_improve.install = SelfInstall::Off).await;
    let core = p.r.core.clone();
    p.r.seed("trim-the-sails", PROVED, SONNET);
    p.pass().await;
    let c = p.card("send");
    let g = GrantAnswer {
        pattern: c.grant_offer.unwrap().pattern,
    };
    core.confirm_granting(&c.correlation_id, None, owner_in_dm(), &g)
        .unwrap();
    p.pass().await;
    assert_eq!(p.hub.st().pulls.len(), 1);
    let two = [
        ("fix.sh", "echo coiled\n"),
        ("tests/coil.sh", "[ \"$(bash fix.sh)\" = coiled ]\n"),
    ];
    p.r.seed("coil-the-ropes", &two, SONNET);
    p.hub.st().fail_post = half && !whole;
    p.hub.st().lose_post = whole;
    p.pass().await;
    assert!(p.cards().is_empty(), "no card: it went by the standing yes");
    p
}

fn end_the_yes(core: &Core) {
    let id = core.grants_list().grants[0].id.clone();
    core.grant_end(&id, "the owner").unwrap();
}

/// He ends his standing yes while a change agreed to under it is not sent yet: nothing of it goes out, what was up of it is
/// taken away, and he is asked. His own yes to that card then sends it.
#[tokio::test]
async fn what_an_ended_yes_had_agreed_to_is_asked_again() {
    let p = cut_off_under_always(true, false).await;
    assert_eq!((p.fork_branches().len(), p.hub.st().pulls.len()), (2, 1));
    assert_eq!(p.book().changes[1].send, Step::Agreed);
    end_the_yes(&p.r.core);
    p.pass().await;
    assert_eq!(
        (p.fork_branches().len(), p.hub.st().pulls.len()),
        (1, 1),
        "{}",
        p.told()
    );
    p.card("send");
    p.answer("send", true);
    p.pass().await;
    assert_eq!((p.fork_branches().len(), p.hub.st().pulls.len()), (2, 2));
}

/// The card that ends such a yes says what follows: what was agreed to and is not out asks again, his own press stands, and
/// settings that say the same yes go on.
#[tokio::test]
async fn the_card_that_ends_a_standing_yes_says_what_follows() {
    for settings in [false, true] {
        let p = port(|c| {
            if settings {
                (c.contribute.keep, c.contribute.propose) = (Choice::Yes, Choice::Yes);
            }
        })
        .await;
        let core = &p.r.core;
        let yes = super::book::Always {
            id: "grt_1".into(),
            root: ROOT.into(),
            ..Default::default()
        };
        core.store.append(&[yes.row().unwrap()]).unwrap();
        let end = crate::owner_acts::grant::END;
        let body = (end.look)(core, &json!({"id": "grt_1"})).unwrap().body;
        for want in [
            "so does what was already agreed to under it and has not gone out",
            "What you approved yourself, on its own card, still goes",
            "being sent at that very moment is not stopped",
            "unless another permission, your settings included, still covers it",
            "tries to remove a branch still waiting for its pull request; one that somebody else has added to is left \
             alone",
        ] {
            assert!(body.contains(want), "{want}: {body}");
        }
        assert_eq!(body.contains("Your settings"), settings, "{body}");
        // A yes to answers alone puts no branch up, and its card speaks of none.
        let answers = super::book::Always {
            id: "grt_2".into(),
            root: ROOT.into(),
            answers: true,
            ..Default::default()
        };
        core.store.append(&[answers.row().unwrap()]).unwrap();
        let body = (end.look)(core, &json!({"id": "grt_2"})).unwrap().body;
        assert!(!body.contains("branch"), "{body}");
    }
}

/// A branch that somebody went on with since is theirs: it stays when the yes ends, and he is asked all the same.
#[tokio::test]
async fn a_branch_that_moved_stays_when_the_yes_ends() {
    let p = cut_off_under_always(true, false).await;
    let Some(Ask::Send { sending, .. }) = p.book().changes[1].agreed.clone() else {
        panic!("no sending was agreed to");
    };
    let at = format!("refs/heads/{}", sending.branch);
    let tree = format!("{at}^{{tree}}");
    let made = git(&p.fork, &["commit-tree", &tree, "-p", &at, "-m", "mine"]);
    git(&p.fork, &["update-ref", &at, made.trim()]);
    end_the_yes(&p.r.core);
    p.pass().await;
    p.card("send");
    assert_eq!((p.fork_branches().len(), p.hub.st().pulls.len()), (2, 1));
    assert_eq!(git(&p.fork, &["rev-parse", &at]).trim(), made.trim());
}

/// What went out while the yes stood, and whose answer alone was lost, is followed and not asked about.
#[tokio::test]
async fn what_was_out_before_the_yes_ended_stays() {
    let p = cut_off_under_always(true, true).await;
    assert_eq!(p.hub.st().pulls.len(), 2);
    assert_eq!(p.book().changes[1].send, Step::Agreed);
    end_the_yes(&p.r.core);
    p.pass().await;
    assert!(p.cards().is_empty());
    assert_eq!((p.fork_branches().len(), p.hub.st().pulls.len()), (2, 2));
    assert_eq!(p.book().changes[1].send, Step::Done);
}

/// A branch handed to him because GitHub would not open its pull request is sent, not waiting: it stays when the yes ends.
#[tokio::test]
async fn a_branch_left_for_him_to_propose_stays_when_the_yes_ends() {
    let p = port(|c| c.self_improve.install = SelfInstall::Off).await;
    let yes = super::book::Always {
        id: "grt_1".into(),
        login: "sailor".into(),
        root: ROOT.into(),
        fork: FORK.into(),
        propose: true,
        answers: false,
    };
    p.r.core.store.append(&[yes.row().unwrap()]).unwrap();
    p.r.seed("trim-the-sails", PROVED, SONNET);
    p.hub.st().no_pulls = true;
    p.pass().await;
    assert!(p.cards().is_empty());
    assert_eq!(p.book().changes[0].send, Step::Done);
    end_the_yes(&p.r.core);
    p.pass().await;
    assert!(p.cards().is_empty());
    assert_eq!((p.fork_branches().len(), p.hub.st().pulls.len()), (1, 0));
}

/// His own press on the very card is not the standing yes: that one ended, what he pressed for still goes.
#[tokio::test]
async fn his_own_press_outlives_the_yes_given_with_it() {
    let p = port(|c| c.self_improve.install = SelfInstall::Off).await;
    p.r.seed("trim-the-sails", PROVED, SONNET);
    p.pass().await;
    let c = p.card("send");
    let g = GrantAnswer {
        pattern: c.grant_offer.unwrap().pattern,
    };
    p.r.core
        .confirm_granting(&c.correlation_id, None, owner_in_dm(), &g)
        .unwrap();
    p.hub.st().fail_post = true;
    p.pass().await;
    assert_eq!(p.book().changes[0].send, Step::Agreed);
    end_the_yes(&p.r.core);
    p.pass().await;
    assert!(p.cards().is_empty());
    assert_eq!(p.hub.st().pulls.len(), 1);
}

/// The yes ends while the pass that rests on it is on its way: asked right before each thing that goes out, nothing more
/// does, and the next pass takes what is up away and asks him.
#[tokio::test]
async fn a_yes_that_ends_during_the_pass_stops_it() {
    for branch_is_up in [false, true] {
        let p = port(|c| c.self_improve.install = SelfInstall::Off).await;
        let core = p.r.core.clone();
        let yes = super::book::Always {
            id: "grt_1".into(),
            login: "sailor".into(),
            root: ROOT.into(),
            fork: FORK.into(),
            propose: true,
            answers: false,
        };
        core.store.append(&[yes.row().unwrap()]).unwrap();
        let ends = {
            let core = core.clone();
            move || drop(core.grant_end("grt_1", "the owner"))
        };
        let ender = match branch_is_up {
            // As GitHub is asked what there is, before the branch goes.
            false => {
                let pulls = format!("GET /repos/{ROOT}/pulls");
                p.hub.st().at = Some((pulls, Arc::new(ends)));
                None
            }
            // Between the branch and its pull request: the fork holds the push until the yes has ended.
            true => {
                let (hook, dir) = (p.fork.join("hooks/post-receive"), p.fork.clone());
                std::fs::create_dir_all(p.fork.join("hooks")).unwrap();
                let wait = "#!/bin/sh\ntouch came\nwhile [ ! -e go ]; do sleep 0.05; done\n";
                std::fs::write(&hook, wait).unwrap();
                let run = std::os::unix::fs::PermissionsExt::from_mode(0o755);
                std::fs::set_permissions(&hook, run).unwrap();
                Some(std::thread::spawn(move || {
                    while !dir.join("came").exists() {
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                    ends();
                    std::fs::write(dir.join("go"), "").unwrap();
                }))
            }
        };
        p.r.seed("trim-the-sails", PROVED, SONNET);
        p.pass().await;
        if let Some(e) = ender {
            e.join().unwrap();
        }
        assert!(core.grants_list().grants.is_empty());
        let there = (p.fork_branches().len(), p.hub.st().pulls.len());
        assert_eq!(there, (usize::from(branch_is_up), 0), "{}", p.told());
        p.pass().await;
        assert!(p.fork_branches().is_empty() && p.hub.st().pulls.is_empty());
        p.card("send");
    }
}

/// An agent's process never says yes, by either button.
#[tokio::test]
async fn an_agents_process_is_not_the_owner() {
    let p = port(|_| {}).await;
    p.r.seed("trim-the-sails", PROVED, SONNET);
    p.pass().await;
    let c = p.card("send");
    let agent = || Answerer {
        agent: Some("claude".into()),
        ..owner_in_dm()
    };
    let g = GrantAnswer {
        pattern: c.grant_offer.clone().unwrap().pattern,
    };
    let core = &p.r.core;
    assert!(core
        .confirm_action(&c.correlation_id, true, None, agent())
        .is_err());
    assert!(core
        .confirm_granting(&c.correlation_id, None, agent(), &g)
        .is_err());
    p.pass().await;
    assert!(p.fork_branches().is_empty() && core.grants_list().grants.is_empty());
}

/// Used here: the root's main of now with every change in use, built and installed, with nothing pushed; across a
/// restart, while the send's card still waits; and taken out again.
#[tokio::test]
async fn used_here_is_the_root_with_every_change_in_use() {
    let p = port(|_| {}).await;
    let main = p.r.upstream_main();
    let repo = p.r.f.place.repo.clone();
    let (_, one) = p.r.seed("trim-the-sails", PROVED, SONNET);
    p.pass().await;
    p.answer("use", true);
    let waits = p.pass().await;
    assert_eq!(waits.parked.len(), 1, "the send still waits");
    let used = p.book().changes[0].built.clone().unwrap();
    assert_eq!(p.book().changes[0].used, None, "built is not yet run");
    let row = p.r.rows("self.contributed").last().unwrap().clone();
    assert_eq!(
        (row["merge"].as_str(), &row["done"]),
        (Some(used.as_str()), &json!(false))
    );
    assert_eq!(row["numbers"]["heads"], json!([one]));

    // Nothing more is built while it waits to run: another pass finds it handed on.
    // The new daemon, built of that commit, knows it for its own and says so once.
    assert_eq!(p.runs_the_build(), used);
    assert!(
        p.told().contains("installed and in use here"),
        "{}",
        p.told()
    );
    assert_eq!(p.book().changes[0].used.as_ref(), Some(&used));

    p.answer("send", false);
    p.pass().await;
    let two = [
        ("fix.sh", "echo coiled\n"),
        ("tests/coil.sh", "[ \"$(bash fix.sh)\" = coiled ]\n"),
    ];
    let (_, second) = p.r.seed("coil-the-ropes", &two, SONNET);
    p.pass().await;
    p.answer("use", true);
    p.pass().await;
    let both = p.runs_the_build();
    assert_eq!(p.book().changes[1].built.as_ref(), Some(&both));
    assert_eq!(
        p.book().changes[0].used.as_ref(),
        Some(&both),
        "it runs in this one too"
    );
    for head in [&one, &second, &main] {
        git(&repo, &["merge-base", "--is-ancestor", head, &both]);
    }
    assert_eq!(p.r.upstream_main(), main);
    assert!(p.r.rows("self.joined").is_empty() && p.fork_branches().is_empty());

    // Taken out: built again without it.
    let seams = crate::rsi::revert::Seams {
        installer: p.r.seams().installer,
        ..Default::default()
    };
    let what = SelfRevertParams {
        merge: used[..12].into(),
        ..Default::default()
    };
    let back =
        p.r.core
            .self_revert(&what, &owner_in_dm(), &seams)
            .await
            .unwrap();
    assert!(back.changed);
    let has = |head: &str| {
        git(
            &repo,
            &["rev-list", "--count", head, &format!("^{}", back.revert)],
        ) == "0"
    };
    assert!(!has(&one) && has(&second));
    assert_eq!(p.r.upstream_main(), main);
    // And the newest, by the build that brought it in, though both have run in that one.
    let what = SelfRevertParams {
        merge: both,
        ..Default::default()
    };
    let back =
        p.r.core
            .self_revert(&what, &owner_in_dm(), &seams)
            .await
            .unwrap();
    assert_eq!(back.revert, main, "the root's main alone");
    // It runs, and is said as what it is: nothing new, and nothing to take back.
    assert_eq!(p.runs_the_build(), main);
    let row = p.r.rows("self.contributed").last().unwrap().clone();
    assert!(row["undo"].is_null() && row["what"].as_str().unwrap().contains("its own copy of"));
    p.told();
    let said = p.r.posts().last().unwrap().clone();
    assert!(
        said.contains("Theseus runs without your own copy of"),
        "{said}"
    );
    assert!(
        !said.contains("revert") && !said.contains("in use here"),
        "{said}"
    );
    let row = p.r.rows("self.installed").last().unwrap().clone();
    assert!(
        row["undo"].is_null()
            && row["what"]
                .as_str()
                .unwrap()
                .contains("without its copy of self branch")
    );
}

/// A build that nothing took is made again, twice at most, and then said.
#[tokio::test]
async fn a_build_whose_install_does_not_take_is_said_and_ends() {
    let p = port(|c| {
        c.contribute.keep = Choice::No;
        c.contribute.propose = Choice::No;
        c.self_improve.install = SelfInstall::Auto;
    })
    .await;
    p.r.seed("trim-the-sails", PROVED, SONNET);
    for _ in 0..3 {
        assert_eq!(p.pass().await.parked.len(), 1);
        assert!(!p.book().changes[0].ended);
    }
    p.pass().await;
    let c = p.book().changes[0].clone();
    assert!(c.ended && !c.in_line(), "{c:?}");
    assert_eq!(
        p.told().matches("its install did not take").count(),
        1,
        "{}",
        p.told()
    );
}

/// A build that his halt ended while it waited for its turn (issue 171) is made again each time: it did not fail.
#[tokio::test]
async fn a_build_that_a_halt_ended_is_made_again() {
    let p = port(|c| {
        c.contribute.keep = Choice::No;
        c.contribute.propose = Choice::No;
        c.self_improve.install = SelfInstall::Auto;
    })
    .await;
    p.r.seed("trim-the-sails", PROVED, SONNET);
    for _ in 0..5 {
        p.pass().await;
        let c = p.book().changes[0].clone();
        assert_eq!((c.ended, c.tries), (false, 0), "{c:?}");
        let built = c.built.expect("handed on");
        p.r.core
            .root_row("halted", &built, "halted", "", serde_json::Value::Null);
    }
    assert!(!p.told().contains("did not take"), "{}", p.told());
}

/// How a pull request ends: accepted is told, and the root's own copy takes the change's place; declined asks whether
/// to go on using it, and a no lets it go.
#[tokio::test]
async fn how_a_proposal_ends_is_told_and_acted_on() {
    let p = port(|c| {
        c.contribute.keep = Choice::Yes;
        c.contribute.propose = Choice::Yes;
        c.self_improve.install = SelfInstall::Auto;
    })
    .await;
    let core: Arc<Core> = p.r.core.clone();
    p.r.seed("trim-the-sails", PROVED, SONNET);
    p.pass().await;
    p.runs_the_build();
    p.pass().await;
    let two = [
        ("fix.sh", "echo coiled\n"),
        ("tests/coil.sh", "[ \"$(bash fix.sh)\" = coiled ]\n"),
    ];
    p.r.seed("coil-the-ropes", &two, SONNET);
    p.pass().await;
    p.runs_the_build();
    p.pass().await;
    assert_eq!(p.hub.st().pulls.len(), 2, "{:?} {}", p.book(), p.told());
    // The root takes the first as a commit of its own, and declines the second.
    let repo = p.r.f.place.repo.clone();
    let tree = git(
        &repo,
        &[
            "rev-parse",
            &format!("{}^{{tree}}", p.book().changes[0].head),
        ],
    );
    let taken = git(
        &repo,
        &[
            "commit-tree",
            &tree,
            "-p",
            "origin/main",
            "-m",
            "Trim the sails",
        ],
    );
    let up = p.r.f.upstream.to_str().unwrap();
    git(
        &repo,
        &["push", "-q", up, &format!("{taken}:refs/heads/main")],
    );
    {
        let mut st = p.hub.st();
        st.pulls[0]["state"] = json!("closed");
        st.pulls[0]["merged"] = json!(true);
        st.pulls[0]["merge_commit_sha"] = json!(taken);
        st.pulls[1]["state"] = json!("closed");
    }
    let later = p.book().asked_ms + 60 * 60 * 1000;
    core.contribute_follow(later - 1, &p.r.seams())
        .await
        .unwrap();
    assert!(p.cards().is_empty(), "not yet an hour");
    core.contribute_follow(later, &p.r.seams()).await.unwrap();
    let states: Vec<PullState> = p
        .book()
        .changes
        .iter()
        .map(|c| c.pull.clone().unwrap().state)
        .collect();
    assert_eq!(
        states,
        [PullState::Accepted(taken.clone()), PullState::Declined]
    );
    assert!(p.told().contains("Your fix is in the shared Theseus"));
    p.answer("keep", false);
    core.contribute_follow(later + 1, &p.r.seams())
        .await
        .unwrap();
    assert!(p.book().changes[1].out);

    // The next line is the root's main with neither of them merged in.
    let three = [
        ("oil.sh", "echo oiled\n"),
        ("tests/oil.sh", "[ \"$(bash oil.sh)\" = oiled ]\n"),
    ];
    let (_, third) = p.r.seed("oil-the-winch", &three, SONNET);
    p.pass().await;
    let row =
        p.r.rows("self.contributed")
            .into_iter()
            .rfind(|r| r["merge"].is_string())
            .unwrap();
    assert_eq!(row["numbers"]["heads"], json!([third]));
    assert_eq!(row["numbers"]["base"], taken.as_str());
}

/// A key that may not open a pull request leaves the last press to the person; a GitHub that does not answer is asked
/// again, and nothing is made twice.
#[tokio::test]
async fn a_narrow_key_and_a_silent_github() {
    let p = port(|c| c.self_improve.install = SelfInstall::Off).await;
    p.r.seed("trim-the-sails", PROVED, SONNET);
    p.pass().await;
    p.answer("send", true);
    p.hub.st().down = true;
    assert_eq!(p.pass().await.parked.len(), 1);
    assert!(p.fork_branches().is_empty());
    {
        let mut st = p.hub.st();
        st.down = false;
        st.no_pulls = true;
        st.scopes = None;
    }
    p.pass().await;
    assert_eq!(p.fork_branches().len(), 1);
    assert!(
        p.told()
            .contains("https://github.com/ship/yard/compare/main...sailor:theseus/"),
        "{}",
        p.told()
    );
    p.pass().await;
    assert_eq!(p.fork_branches().len(), 1);
}

/// A fork that is the root is the root's own install: the one card for all of it, and no question of a fork's.
#[tokio::test]
async fn a_fork_that_is_the_root_joins_as_ever() {
    let p = port(|c| c.contribute.fork = Some(ROOT.into())).await;
    p.hub.st().writes.push(ROOT.into());
    p.r.seed("trim-the-sails", PROVED, SONNET);
    p.pass().await;
    assert_eq!(p.cards().len(), 1);
    assert_eq!(
        crate::rsi::join::tests_publish::cards(&p.r.core).len(),
        1,
        "the one card, as ever"
    );
    let c = p.card("send");
    assert!(c.input["what"]["joins"].is_object() && c.grant_offer.is_none());
    let wrote = |l: &&String| !l.starts_with("GET ");
    assert!(p.hub.st().asked.iter().find(wrote).is_none());
}

/// The clone the setup marks never pushes a main, whatever asks it to.
#[tokio::test]
async fn a_marked_clone_pushes_no_main() {
    let p = port(|_| {}).await;
    let place = &p.r.f.place;
    let base = git(&place.repo, &["rev-parse", "origin/main"]);
    git(
        &place.repo,
        &["config", crate::rsi::join::git::NO_MAIN_KEY, "never"],
    );
    let judged = crate::owner_proof::door::judged(place, &base, &base, None, None)
        .unwrap()
        .unwrap();
    let e = crate::owner_proof::door::push_main(place, ("origin", "origin"), &judged).unwrap_err();
    assert!(
        format!("{e:#}").contains("the root's main is not pushed from it"),
        "{e:#}"
    );
}

/// Only report: nothing is built, one fault at a time is offered, and what is sent is the card's own text.
#[tokio::test]
async fn only_report_offers_one_fault_and_sends_the_cards_text() {
    let p = port(|c| {
        c.contribute.fork = None;
        c.contribute.only_report = true;
        c.self_improve.repo = None;
    })
    .await;
    let meta = |cause: &str, source: &str, rank: u32| {
        json!({"cause": cause, "source": source, "count": 3, "usd": 0.1, "person": true, "task_failed": true,
               "work": 1, "last_ms": 1_790_000_000_000_u64, "rank": rank})
    };
    let state = json!({"items": {"tsk_a": meta("turn.failed:kernel", "turn.failed", 2),
                                 "tsk_b": meta("a thing I said", "person", 1)}});
    p.r.core.store.put_meta("self.backlog", &state).unwrap();
    p.pass().await;
    let c = p.card("report");
    assert!(c.reason.contains("turn.failed:kernel"), "{}", c.reason);
    p.answer("report", true);
    p.pass().await;
    {
        let st = p.hub.st();
        assert_eq!(st.issues.len(), 1);
        assert_eq!(st.issues[0]["title"], c.input["what"]["title"]);
        assert_eq!(st.issues[0]["body"], c.input["what"]["text"]);
    }
    p.pass().await;
    assert!(
        p.cards().is_empty(),
        "a finding in somebody's words is not reported"
    );
}

/// A yes is for the steps and the places its card named. One cut short before it was carried out is carried out as it
/// was, or asked again where the settings now say more.
#[tokio::test]
async fn a_yes_to_the_fork_is_no_yes_to_a_pull_request() {
    let p = port(|c| {
        c.contribute.propose = Choice::No;
        c.self_improve.install = SelfInstall::Off;
    })
    .await;
    p.r.seed("trim-the-sails", PROVED, SONNET);
    p.pass().await;
    let c = p.card("send");
    assert!(
        c.reason.starts_with(&format!(
            "{}\n\nKeep this fix on your fork sailor/yard?",
            crate::rsi::what_why::NONE
        )),
        "{}",
        c.reason
    );
    assert_eq!(c.grant_offer.clone().unwrap().pattern, "sailor/yard");
    p.answer("send", true);
    // Theseus stops between the yes and the push, as the book then stands.
    let agreed = serde_json::from_value(c.input["what"].clone()).unwrap();
    Book::update(&p.r.core.store, |b| {
        b.changes[0].send = Step::Agreed;
        b.changes[0].agreed = Some(agreed);
    })
    .unwrap();
    let mut cfg = (*p.r.core.cfg).clone();
    cfg.contribute.propose = Choice::Ask;
    let core =
        p.r.restarted_with(cfg, |q| q.secrets = p.r.core.secrets.clone());
    core.self_join_pass(&p.r.seams()).await.unwrap();
    assert!(p.hub.st().pulls.is_empty() && p.fork_branches().is_empty());
    let again = cards(&core);
    assert_eq!(again.len(), 1);
    assert!(again[0]
        .reason
        .contains("\n\nPropose this fix to ship/yard?"));
}

/// The project says by now that it does not take such a change: nothing goes out, whether he was asked, had said yes, or was cut off in
/// the middle, and although the clone's own remote is behind. The list is the root's own.
#[tokio::test]
async fn what_the_project_does_not_take_any_more_is_not_sent() {
    for at in ["asked", "yes", "agreed", "half", "up"] {
        let p = port(|c| c.self_improve.install = SelfInstall::Off).await;
        p.r.seed("trim-the-sails", PROVED, SONNET);
        p.pass().await;
        let c = p.card("send");
        if at != "asked" {
            p.answer("send", true);
        }
        if at == "up" || at == "half" {
            // Its branch is there, and with "up" its pull request too, whose answer was lost.
            p.hub.st().lose_post = at == "up";
            p.hub.st().fail_post = at == "half";
            p.pass().await;
            let up = (p.fork_branches().len(), p.hub.st().pulls.len());
            assert_eq!(up, (1, usize::from(at == "up")));
            assert_ne!(p.book().changes[0].send, Step::Done);
        }
        if at == "agreed" {
            let agreed = serde_json::from_value(c.input["what"].clone()).unwrap();
            Book::update(&p.r.core.store, |b| {
                b.changes[0].send = Step::Agreed;
                b.changes[0].agreed = Some(agreed);
            })
            .unwrap();
        }
        root_says_no(&p);
        p.pass().await;
        if at == "up" {
            // He agreed to it, and it is there: it stays, and is followed.
            let c = p.book().changes[0].clone();
            assert_eq!((p.fork_branches().len(), c.send), (1, Step::Done));
            assert_eq!(c.pull.unwrap().state, PullState::Open);
            assert!(p.told().contains("It is proposed to"), "{}", p.told());
            continue;
        }
        assert!(p.fork_branches().is_empty(), "{at}");
        assert_eq!(
            p.told().contains("is taken away again"),
            ["agreed", "half"].contains(&at),
            "{at}: {}",
            p.told()
        );
        assert!(
            p.told().contains("the yard is closed"),
            "{at}: {}",
            p.told()
        );
        assert!(
            p.cards().iter().all(|c| c.input["what"]["ask"] != "send"),
            "{at}"
        );
    }
}

/// The same of a fix that is only kept on the fork: the yes to it was cut off before anything went, and nothing goes now; one that was there
/// already stays.
#[tokio::test]
async fn what_was_not_up_yet_does_not_go_up_once_the_project_says_no() {
    for there in [false, true] {
        let p = port(|c| {
            c.contribute.propose = Choice::No;
            c.self_improve.install = SelfInstall::Off;
        })
        .await;
        p.r.seed("trim-the-sails", PROVED, SONNET);
        p.pass().await;
        let c = p.card("send");
        p.answer("send", true);
        if there {
            // The push was made, and a stop came before that was written.
            let of = |k: &str| c.input["what"]["sending"][k].as_str().unwrap().to_string();
            let to = format!("{}:refs/heads/{}", of("commit"), of("branch"));
            let fork = p.fork.to_str().unwrap();
            git(&p.r.f.place.repo, &["push", "-q", fork, &to]);
        }
        let agreed = serde_json::from_value(c.input["what"].clone()).unwrap();
        Book::update(&p.r.core.store, |b| {
            b.changes[0].send = Step::Agreed;
            b.changes[0].agreed = Some(agreed);
        })
        .unwrap();
        root_says_no(&p);
        p.pass().await;
        assert_eq!(p.fork_branches().len(), usize::from(there), "{}", p.told());
        let sent = p.book().changes[0].send == Step::Done;
        assert_eq!(sent, there, "{}", p.told());
    }
}

/// The root's list takes nothing at all from now on, while the clone follows a copy from before.
fn root_says_no(p: &Port) {
    let repo = &p.r.f.place.repo;
    let behind = p.r.f.upstream.parent().unwrap().join("behind.git");
    let (up, copy) = (p.r.f.upstream.to_str().unwrap(), behind.to_str().unwrap());
    git(repo, &["clone", "-q", "--bare", up, copy]);
    git(repo, &["remote", "set-url", "origin", copy]);
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("root");
    git(repo, &["clone", "-q", up, work.to_str().unwrap()]);
    let list = "x\n```toml\n[[never]]\npaths = [\"**\"]\nwhy = \"the yard is closed\"\n```\n";
    std::fs::write(work.join("CONTRIBUTING.md"), list).unwrap();
    git(&work, &["add", "-A"]);
    git(&work, &["commit", "-q", "-m", "closed"]);
    git(&work, &["push", "-q", "origin", "HEAD:main"]);
}

/// A yes cut short, and a review since that answers for a changed test: the card is asked again, with the answer, and
/// nothing goes out on the old one.
#[tokio::test]
async fn a_yes_stands_for_the_answers_its_card_showed() {
    let p = port(|c| c.self_improve.install = SelfInstall::Off).await;
    let (branch, head) = p.r.seed("trim-the-sails", PROVED, SONNET);
    p.pass().await;
    let agreed = serde_json::from_value(p.card("send").input["what"].clone()).unwrap();
    p.answer("send", true);
    // Theseus stops between the yes and the push, as the book then stands.
    Book::update(&p.r.core.store, |b| {
        b.changes[0].send = Step::Agreed;
        b.changes[0].agreed = Some(agreed);
    })
    .unwrap();
    let row = p.r.rows("self.review.verdict").pop().unwrap();
    let text = |k: &str| row[k].as_str().unwrap().to_string();
    let again = crate::fact::rsi_join::SelfReviewVerdict {
        lines: None,
        item: text("item"),
        branch,
        head,
        reviewer: text("reviewer"),
        model: text("model"),
        asked: text("asked"),
        verdict: "accept".into(),
        planted_revert: "failed".into(),
        proof_check: None,
        tests: vec![crate::fact::rsi_join::TestSaid {
            test: "`the_jib_holds` in sails.rs, changed".into(),
            right: true,
            why: "the_boom_holds checks it now".into(),
        }],
        reasons: vec![],
        cost_usd: 0.1,
        public: None,
    };
    p.r.core.rec(None).record(&again);
    p.pass().await;
    assert!(p.hub.st().pulls.is_empty() && p.fork_branches().is_empty());
    let card = p.card("send").reason;
    assert!(card.contains("the_boom_holds checks it now"), "{card}");
    p.answer("send", true);
    p.pass().await;
    let sent = p.hub.st().pulls[0].to_string();
    assert!(
        sent.contains("the_jib_holds") && !sent.contains("the_boom_holds"),
        "{sent}"
    );
}

/// His no is read without the key and without GitHub, so a key he took back never leaves a change in the way.
#[tokio::test]
async fn a_no_is_taken_with_no_key() {
    let p = port(|c| c.self_improve.install = SelfInstall::Off).await;
    p.r.seed("trim-the-sails", PROVED, SONNET);
    p.pass().await;
    p.answer("send", false);
    p.hub.st().down = true;
    p.pass().await;
    assert!(p.book().changes[0].ended);
}

/// A fix in use that no longer fits the root stops the next build: what runs stays, and the person says whether it goes.
#[tokio::test]
async fn an_older_fix_that_no_longer_fits_is_never_dropped_by_itself() {
    let p = port(|c| {
        c.contribute.keep = Choice::No;
        c.contribute.propose = Choice::No;
        c.self_improve.install = SelfInstall::Auto;
    })
    .await;
    p.r.seed("trim-the-sails", PROVED, SONNET);
    p.pass().await;
    let first = p.runs_the_build();
    p.pass().await;
    // The root's main takes another way with the same file.
    let repo = p.r.f.place.repo.clone();
    let wt = repo.parent().unwrap().join("theirs");
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            wt.to_str().unwrap(),
            "origin/main",
        ],
    );
    std::fs::write(wt.join("fix.txt"), "another way\n").unwrap();
    git(&wt, &["add", "-A"]);
    git(&wt, &["commit", "-q", "-m", "theirs"]);
    git(
        &wt,
        &[
            "push",
            "-q",
            p.r.f.upstream.to_str().unwrap(),
            "HEAD:refs/heads/main",
        ],
    );
    p.r.seed(
        "coil-the-ropes",
        &[
            ("coil.txt", "coiled\n"),
            ("tests/coil.sh", "test -f coil.txt\n"),
        ],
        SONNET,
    );
    for _ in 0..2 {
        p.pass().await;
    }
    let b = p.book();
    assert!(
        b.changes[0].in_line() && b.changes[1].built.is_none(),
        "{b:?}"
    );
    let told = p.told();
    assert_eq!(
        told.matches("no longer fits the shared Theseus").count(),
        1,
        "told once: {told}"
    );
    assert!(
        told.contains(&format!(
            "take that one out: `theseus self revert {}`",
            &first[..12]
        )),
        "{told}"
    );
    let seams = crate::rsi::revert::Seams {
        installer: p.r.seams().installer,
        ..Default::default()
    };
    let what = SelfRevertParams {
        merge: first,
        ..Default::default()
    };
    p.r.core
        .self_revert(&what, &owner_in_dm(), &seams)
        .await
        .unwrap();
    p.pass().await;
    assert!(p.book().changes[1].built.is_some());
}

/// A private commit under the change never goes along: the root's main is read from the root, whatever the checkout calls
/// its origin and whatever its config rewrites, and a checkout that stands elsewhere sends nothing.
#[tokio::test]
async fn a_private_main_under_the_change_does_not_go_along_unseen() {
    let p = port(|c| c.self_improve.install = SelfInstall::Off).await;
    let repo = p.r.f.place.repo.clone();
    let root = git(&repo, &["rev-parse", "origin/main"]);
    // The checkout's origin becomes a mirror that is one private commit ahead.
    let mirror = repo.parent().unwrap().join("mirror.git");
    let up = p.r.f.upstream.to_str().unwrap();
    git(
        repo.parent().unwrap(),
        &["clone", "-q", "--bare", up, mirror.to_str().unwrap()],
    );
    let wt = repo.parent().unwrap().join("ours");
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            wt.to_str().unwrap(),
            "origin/main",
        ],
    );
    std::fs::write(wt.join("ours.txt"), "only for us\n").unwrap();
    git(&wt, &["add", "-A"]);
    git(&wt, &["commit", "-q", "-m", "a private commit"]);
    git(
        &wt,
        &[
            "push",
            "-q",
            mirror.to_str().unwrap(),
            "HEAD:refs/heads/main",
        ],
    );
    git(
        &repo,
        &["remote", "set-url", "origin", mirror.to_str().unwrap()],
    );
    git(&repo, &["fetch", "-q", "origin"]);
    p.r.seed("trim-the-sails", PROVED, SONNET);
    for _ in 0..2 {
        p.pass().await;
    }
    assert!(p.cards().is_empty() && p.fork_branches().is_empty());
    let stops = p.r.rows("self.join.stopped");
    let why = |r: &&serde_json::Value| r["why"].as_str().unwrap().contains("not on ship/yard's");
    assert_eq!(stops.iter().filter(why).count(), 1, "said once: {stops:?}");

    // The same by a rewrite of the root's own address: it is not followed.
    let url = super::github::git_url(p.r.core.cfg.contribute.git_base.as_deref(), ROOT);
    let rewrite = format!("url.file://{}.insteadOf", mirror.display());
    git(&repo, &["config", &rewrite, &url]);
    assert_ne!(
        git(&repo, &["ls-remote", &url, "refs/heads/main"])
            .split_whitespace()
            .next(),
        Some(root.as_str())
    );
    assert_eq!(super::sending::root_main(&p.r.f.place, &url).unwrap(), root);
}

/// A report whose sending was cut is not sent a second time by itself.
#[tokio::test]
async fn a_report_that_was_cut_is_not_sent_twice() {
    let p = port(|c| {
        c.contribute.fork = None;
        c.contribute.only_report = true;
    })
    .await;
    let cut =
        json!({"item": "tsk_a", "cause": "turn.failed:kernel", "step": "agreed", "url": null});
    let cut = serde_json::from_value(cut).unwrap();
    Book::update(&p.r.core.store, |b| b.reports.push(cut)).unwrap();
    p.pass().await;
    assert!(p.hub.st().issues.is_empty());
    assert!(
        p.told().contains("It is not sent again by itself"),
        "{}",
        p.told()
    );
    assert!(p.book().reports[0].step.settled());
}

/// The loop's own conversations hold the change, so their words are what is sent; what somebody wrote into one is not, nor is
/// anything in a fork the owner made of one, which carries the loop's principal all the same.
#[tokio::test]
async fn a_word_written_into_the_loops_conversation_is_the_persons_own() {
    let p = port(|_| {}).await;
    let core = &p.r.core;
    let selfs = theseus_kernel::Authority {
        principal: crate::rsi::SELF_PRINCIPAL.into(),
        ..Default::default()
    };
    let opened = core.open_session_as(Default::default(), selfs, None);
    let s = opened.unwrap().session_id;
    let says = |text: &str| crate::node::Node::user(&s, None, "somebody", text);
    let (brief, his) = (says("the loop's brief"), says("the lamp my aunt sold"));
    let mut records = vec![brief.record().unwrap(), his.record().unwrap()];
    let mark = crate::exchange::OwnerMark {
        node: his.id,
        ..crate::view_gate::test_mark(&core.runner, &s, true)
    };
    records.push(crate::exchange::mark_record(&mark).unwrap());
    core.store.append(&records).unwrap();
    assert_eq!(
        core.persons_words_in(&s).unwrap(),
        ["the lamp my aunt sold"]
    );
    core.store
        .with_session(&s, |mut rec| {
            rec.forked_from = Some(Box::new(theseus_protocol::ForkOrigin {
                session: "ses_builder".into(),
                node: "nod_x".into(),
                position: 1,
                compilation: None,
                at_ms: 1,
            }));
            let r = theseus_store::NewRecord::json(theseus_store::kinds::SESSION, Some(&s), &rec)?;
            core.store.append(&[r]).map(|_| ())
        })
        .unwrap();
    assert_eq!(
        core.persons_words_in(&s).unwrap().len(),
        2,
        "a fork is its maker's"
    );
}

/// What came with a message is the person's own as much as the message: its text is in what a change is held against.
#[tokio::test]
async fn a_text_that_came_with_a_message_is_the_persons_own_too() {
    let p = port(|_| {}).await;
    let text = "two adults to the island on the ninth of May".to_string();
    let said = crate::node::Body::UserMessage {
        text: "see this".into(),
        attachments: vec![crate::node::Attachment {
            name: "list.txt".into(),
            media_type: "text/plain".into(),
            size: 44,
            content: crate::node::AttachmentContent::Text { text, cut: false },
        }],
        parts: vec![],
    };
    let n = crate::node::Node::harness_body("msg", "ses_x", "a person", said);
    let all = p.r.core.said_in(&n).unwrap().join(" ");
    assert!(
        all.contains("see this") && all.contains("on the ninth of May"),
        "{all}"
    );
}

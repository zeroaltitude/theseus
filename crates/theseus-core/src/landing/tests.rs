//! Landings on a made-up yard: a repository with its main, the clone that lands and a builder's, with main's real guard and stand-ins
//! for its gate, its line counter and its build.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use serde_json::Value;
use theseus_kernel::{
    wake_id, Authority, ExecState, NewWake, Proposal, RetryClass, SessionKind, Wake,
};

use super::book::{self, Landing, Step};
use super::{Place, LAND};
use crate::judge::private::Said;
use crate::owner_proof::press::Pressed;
use crate::rpc::Core;
use crate::test_support::{private_by_id, until_within, OWNERS_ID};
use crate::tests_day_ceiling::posts;

/// The key that the clone signs with, by a program that signs nothing.
const KEY: &str = "AAAABBBBCCCCDDDDEEEEFFFF0000111122223333";
const GPG: &str = "#!/bin/bash\n\
echo '[GNUPG:] KEY_CONSIDERED FIXTURE 0' >&2\n\
echo '[GNUPG:] SIG_CREATED D 1 8 00 1792000000 FIXTURE' >&2\n\
cat >/dev/null\n\
printf -- '-----BEGIN PGP SIGNATURE-----\\n\\nZml4dHVyZQ==\\n-----END PGP SIGNATURE-----\\n'\n";
/// Green, unless the tree holds `broken.txt`; it waits for the file that `slow.txt` names, and asks the guard as main's does.
const GATE: &str = r#"#!/bin/bash
cd "$THESEUS_GATE_ROOT" || exit 1
if [ -f slow.txt ]; then touch "$(cat slow.txt).begun"; until [ -e "$(cat slow.txt)" ]; do sleep 0.05; done; fi
if [ -f broken.txt ]; then echo "gate: FAILED in suite"; exit 1; fi
if [ -f guard.txt ] && [ "$(git rev-parse HEAD^2)" != "$THESEUS_KEEL_PRESSED" ]; then echo "gate: FAILED in keel"; exit 1; fi
echo "gate: ok"
"#;
const COUNT: &str =
    "import pathlib, sys\nroot = pathlib.Path(sys.argv[sys.argv.index('--root') + 1])\n\
                     (root / 'STATS.md').write_text(f'{len(list(root.iterdir()))} files\\n')\n";
/// It names each build it is asked for; beats for as long as it runs where `long.txt` names a file, and fails the first time where
/// `once.txt` names one.
const BUILD: &str = "#!/bin/bash\nmkdir -p \"$CARGO_TARGET_DIR/release\"\n\
                     echo \"$THESEUS_COMMIT\" >> \"$CARGO_TARGET_DIR/asked\"\n\
                     while [ -f long.txt ]; do touch \"$(cat long.txt)\"; sleep 0.05; done\n\
                     if [ -f once.txt ] && ! [ -e \"$(cat once.txt)\" ]; then touch \"$(cat once.txt)\"; exit 1; fi\n\
                     for b in theseusd theseus theseus-tui theseus-index; do echo \"$THESEUS_COMMIT\" > \"$CARGO_TARGET_DIR/release/$b\"; done\n";
/// A file that the guard has a finding for, and that text.
pub(crate) const LIMITS: (&str, &str) = (
    "scripts/long-files.txt",
    "crates/demo/src/big.rs 3200 it is long\n",
);

/// Git with nothing of this machine's settings.
pub(crate) fn git(dir: &Path, args: &[&str]) -> String {
    let who = [
        ("GIT_CONFIG_GLOBAL", "/dev/null"),
        ("GIT_CONFIG_NOSYSTEM", "1"),
        ("GIT_AUTHOR_NAME", "Fixture"),
        ("GIT_AUTHOR_EMAIL", "fixture@example.invalid"),
        ("GIT_COMMITTER_NAME", "Fixture"),
        ("GIT_COMMITTER_EMAIL", "fixture@example.invalid"),
    ];
    let o = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .envs(who)
        .output();
    let o = o.unwrap();
    assert!(
        o.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

pub(crate) struct Yard {
    pub core: Arc<Core>,
    pub place: Place,
    pub upstream: PathBuf,
    /// The builder's clone.
    pub at: PathBuf,
    _rig: crate::tests_task_graph::Rig,
}

fn program(at: &Path, text: &str) {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(at, text).unwrap();
    std::fs::set_permissions(at, std::fs::Permissions::from_mode(0o755)).unwrap();
}

pub(crate) fn yard(edit: impl FnOnce(&mut crate::Config)) -> Yard {
    yard_with(edit, |_| {})
}

/// [`yard`], with a say over the parts its core is built from.
pub(crate) fn yard_with(
    edit: impl FnOnce(&mut crate::Config),
    parts: impl FnOnce(&mut crate::rpc::Parts),
) -> Yard {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (upstream, repo, at) = (root.join("up.git"), root.join("clone"), root.join("at"));
    let to = |p: &Path| p.to_string_lossy().into_owned();
    git(
        &root,
        &["init", "-q", "--bare", "-b", "main", &to(&upstream)],
    );
    git(&root, &["clone", "-q", &to(&upstream), &to(&at)]);
    for (path, text) in [
        ("scripts/gate.sh", GATE),
        ("scripts/build.sh", BUILD),
        ("scripts/stats.py", COUNT),
        (
            "scripts/keel-guard.py",
            include_str!("../../../../scripts/keel-guard.py"),
        ),
        (
            "scripts/keel-signers",
            &format!("routine gpg {KEY}\nsigner none\n"),
        ),
        (LIMITS.0, ""),
        ("sails.txt", "slack\n"),
        ("STATS.md", "0 files\n"),
    ] {
        program(&at.join(path), text);
    }
    git(&at, &["checkout", "-q", "-b", "main"]);
    git(&at, &["add", "-A"]);
    git(&at, &["commit", "-q", "-m", "the yard"]);
    git(&at, &["push", "-q", "origin", "main"]);
    git(&root, &["clone", "-q", &to(&upstream), &to(&repo)]);
    program(&root.join("gpg.sh"), GPG);
    for (k, v) in [
        ("user.name", "Fixture"),
        ("user.email", "fixture@example.invalid"),
        ("user.signingkey", KEY),
        ("gpg.format", "openpgp"),
        ("gpg.program", &to(&root.join("gpg.sh"))),
    ] {
        git(&repo, &["config", k, v]);
    }
    let named = to(&repo);
    let tweak = |c: &mut crate::Config| {
        c.landing.repo = Some(named);
        c.index.enabled = false;
        c.landing.improve = false;
        edit(c);
    };
    let r = crate::tests_task_graph::rig_parts(dir, tweak, |p| {
        let board = crate::scrub::Scrubber::from_board(p.secrets.clone());
        p.scrubber = Arc::new(board);
        parts(p);
    });
    let core = r.core.clone();
    private_by_id(&core);
    Yard {
        place: core.landing_place().unwrap(),
        core,
        upstream,
        at,
        _rig: r,
    }
}

impl Yard {
    pub fn main(&self) -> String {
        git(&self.upstream, &["rev-parse", "main"])
    }

    fn writes(&self, files: &[(&str, &str)], message: &str) -> String {
        for (path, text) in files {
            let p = self.at.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        git(&self.at, &["add", "-A"]);
        git(&self.at, &["commit", "-q", "-m", message]);
        git(&self.at, &["rev-parse", "HEAD"])
    }

    /// A commit of `files` on main, by somebody else.
    pub fn main_has(&self, files: &[(&str, &str)]) -> String {
        git(&self.at, &["fetch", "-q", "origin"]);
        git(&self.at, &["checkout", "-q", "--detach", "origin/main"]);
        let c = self.writes(files, "the yard's own");
        git(&self.at, &["push", "-q", "origin", "HEAD:refs/heads/main"]);
        c
    }

    /// The builder's branch `name` off main of now, with `files`.
    pub fn builds(&self, name: &str, files: &[(&str, &str)]) -> String {
        git(&self.at, &["fetch", "-q", "origin"]);
        git(&self.at, &["checkout", "-q", "-B", name, "origin/main"]);
        self.writes(files, "a builder's change")
    }

    /// A call of `work.land` in a turn that `person`'s message began, as the record has it, with its wake.
    pub fn calls(&self, person: &str) -> Landing {
        let n = book::read(&self.core.store).unwrap().len();
        let (c, sid, turn) = (&self.core, "ses_talk", &format!("turn_land{n}"));
        crate::tests_security::history_exchange(c, sid, turn, ("cli", person), "trim the sails");
        self.calls_in(turn)
    }

    /// The same once more in `turn`, with no new word of anybody's.
    fn calls_in(&self, turn: &str) -> Landing {
        let (c, sid) = (&self.core, "ses_talk");
        let who = Authority {
            principal: crate::turn::OPERATOR.into(),
            ..Authority::default()
        };
        let (k, talk) = (&c.kernel, SessionKind::Conversation);
        let e = k.open_execution(sid, talk, who, None, None).unwrap();
        let guard = k.admit_input(&e.id).unwrap();
        let p = Proposal {
            tool: LAND.into(),
            args: Value::Null,
            resource: None,
            policy_context: Value::Null,
        };
        let once = RetryClass::NonRepeatable;
        let call = k
            .plan_action(&guard, &p, once, None, 0)
            .unwrap()
            .correlation_id;
        let body = crate::node::Body::ToolCall {
            tool_use_id: "t1".into(),
            tool: LAND.into(),
            wire_name: "work_land".into(),
            input: Value::Null,
            assistant_node: "msg_1".into(),
            correlation_id: Some(call.clone()),
            gate: None,
        };
        let node = crate::node::Node::assistant(sid, turn, 0, body);
        c.store.append(&[node.record().unwrap()]).unwrap();
        let wake = NewWake {
            due_at_ms: k.now_ms() + 3_600_000,
            note: "nothing was heard yet".into(),
            ..NewWake::default()
        };
        k.create_wake(&e.id, Some(wake_id(&call)), wake, "test")
            .unwrap();
        Landing {
            call,
            session: sid.into(),
            execution: e.id,
            title: "Trim the sails".into(),
            review: "none: one word".into(),
            at_ms: k.now_ms(),
            ..Landing::default()
        }
    }

    /// What the daemon itself asked him.
    fn asked_him(&self) -> Vec<String> {
        let all = posts(&self.core, "notice").into_iter();
        let all = all.map(|b| b["text"].as_str().unwrap().to_string());
        all.filter(|t| t.starts_with("Shall this land?")).collect()
    }

    /// `l`, called for, goes through the pass: whether main took it.
    async fn takes(&self, l: Landing) -> bool {
        let main = self.main();
        self.core.land(l, self.at.clone()).await.unwrap();
        assert_eq!(self.pass().await, 0);
        self.main() != main
    }

    /// What the builder's clone has out is called to be landed, on his request.
    pub async fn lands(&self) -> Result<Landing, String> {
        let l = self.calls("owner");
        let said = self.core.land(l.clone(), self.at.clone()).await;
        said.map(|_| l).map_err(|e| format!("{e:#}"))
    }

    pub async fn pass(&self) -> usize {
        self.core.landing_pass().await.unwrap()
    }

    fn one(&self) -> Landing {
        book::read(&self.core.store).unwrap().pop().unwrap()
    }

    /// What whoever called heard.
    fn heard(&self, l: &Landing) -> String {
        let e = self.core.kernel.execution(&l.execution).unwrap().unwrap();
        let mut w = e.wakes.into_iter();
        w.find(|w| w.id == wake_id(&l.call)).unwrap().note
    }

    pub fn told(&self) -> Vec<String> {
        let all = posts(&self.core, "landed").into_iter();
        all.map(|b| b["text"].as_str().unwrap().to_string())
            .collect()
    }
}

/// KEY: his request is the authority. Main takes one signed merge of the commit with the lines counted, its caller hears it, and he is
/// told in one line.
#[tokio::test]
async fn what_he_asked_for_lands_signed_and_is_told_in_one_line() {
    let y = yard(|_| {});
    let (old, c) = (y.main(), y.builds("sails", &[("sails.txt", "trimmed\n")]));
    let l = y.lands().await.unwrap();
    assert_eq!(y.pass().await, 0);
    let up = |rev: &str| git(&y.upstream, &["rev-parse", rev]);
    assert_eq!((up("main^1"), up("main^2")), (old, c));
    let raw = git(&y.upstream, &["cat-file", "commit", "main"]);
    assert!(raw.contains("gpgsig -----BEGIN PGP SIGNATURE-----") && raw.contains("Trim the sails"));
    assert!(git(&y.upstream, &["show", "main:STATS.md"]).ends_with(" files"));
    let told = y.told();
    assert_eq!(told.len(), 1, "{told:?}");
    let want = "⚠️ On main, not live: Trim the sails";
    assert!(
        told[0].starts_with(want) && !told[0].contains('\n'),
        "{told:?}"
    );
    assert!(y.heard(&l).contains("He has been told"), "{}", y.heard(&l));
    assert!(!y.place.tree().exists(), "the tree is gone");
    let rows = crate::test_support::rows(&y.core, "self.joined");
    assert_eq!(
        (rows.len(), rows[0]["merge"].as_str()),
        (1, Some(y.main().as_str()))
    );
    assert_eq!(y.pass().await, 0);
    assert_eq!(y.told().len(), 1, "said once");
    assert!(y.lands().await.is_ok(), "what main holds is no error");
    let main = y.main();
    assert_eq!(y.pass().await, 0);
    assert_eq!(y.main(), main, "and is not merged twice");
}

/// What stops it is its caller's to mend: main is as it was, and he is not told.
#[tokio::test]
async fn a_red_gate_and_a_conflict_go_to_whoever_called() {
    let y = yard(|_| {});
    y.builds("red", &[("broken.txt", "x\n")]);
    let l = y.lands().await.unwrap();
    let main = y.main();
    assert_eq!(y.pass().await, 0);
    let heard = y.heard(&l);
    assert!(
        heard.contains("is not landed") && heard.contains("main's gate is red"),
        "{heard}"
    );
    assert_eq!((y.main(), y.told().len()), (main, 0));
    y.builds("sails", &[("sails.txt", "trimmed\n")]);
    let l = y.lands().await.unwrap();
    let main = y.main_has(&[("sails.txt", "struck\n")]);
    assert_eq!(y.pass().await, 0);
    assert!(
        y.heard(&l).contains("conflicts with main in sails.txt"),
        "{}",
        y.heard(&l)
    );
    assert_eq!(y.main(), main);
}

/// What cannot go on is said at the call, and nothing is in the book of it.
#[tokio::test]
async fn what_is_not_committed_and_an_unsigned_clone_are_said_at_once() {
    let y = yard(|_| {});
    y.builds("sails", &[("sails.txt", "trimmed\n")]);
    std::fs::write(y.at.join("sails.txt"), "half\n").unwrap();
    assert!(y.lands().await.unwrap_err().contains("not committed"));
    git(&y.at, &["checkout", "-q", "--", "."]);
    git(&y.place.repo, &["config", "--unset", "user.signingkey"]);
    assert!(y.lands().await.unwrap_err().contains("user.signingkey"));
    assert!(book::read(&y.core.store).unwrap().is_empty());
}

/// Main moved while the gate ran: it is merged and tested again by itself, and nothing of the other's is lost.
#[tokio::test]
async fn main_that_moves_under_it_is_merged_in_and_tested_again() {
    let y = yard(|_| {});
    let wait = y.place.state.join("go");
    let slow = wait.to_string_lossy().into_owned();
    let c = y.builds("sails", &[("sails.txt", "trimmed\n"), ("slow.txt", &slow)]);
    y.lands().await.unwrap();
    let core = y.core.clone();
    let pass = tokio::spawn(async move { core.landing_pass().await.unwrap() });
    let begun = wait.with_extension("begun");
    until_within("gate", 60, || begun.exists()).await;
    let moved = y.main_has(&[("oars.txt", "long\n")]);
    std::fs::write(&wait, "").unwrap();
    assert_eq!(pass.await.unwrap(), 0);
    let up = |rev: &str| git(&y.upstream, &["rev-parse", rev]);
    assert_eq!((up("main^1"), up("main^2")), (moved, c));
}

/// Called off while the suite runs: nothing is pushed. Once main holds it, it cannot be.
#[tokio::test]
async fn what_is_called_off_while_the_gate_runs_is_not_pushed() {
    let y = yard(|_| {});
    let wait = y.place.state.join("go");
    let slow = wait.to_string_lossy().into_owned();
    y.builds("sails", &[("slow.txt", &slow)]);
    let (main, l) = (y.main(), y.lands().await.unwrap());
    let core = y.core.clone();
    let pass = tokio::spawn(async move { core.landing_pass().await.unwrap() });
    until_within("gate", 60, || wait.with_extension("begun").exists()).await;
    y.core
        .kernel
        .cancel_wake(&l.execution, &wake_id(&l.call), LAND)
        .unwrap();
    std::fs::write(&wait, "").unwrap();
    assert_eq!(pass.await.unwrap(), 0);
    assert_eq!(y.main(), main);
    assert_eq!(y.one().step, Step::Stopped("it was called off".into()));
}

/// His hold: nothing is merged until he lets it go on.
#[tokio::test]
async fn a_hold_stops_it_before_the_merge_and_it_goes_on_after() {
    let y = yard(|_| {});
    y.builds("sails", &[("sails.txt", "trimmed\n")]);
    let him = crate::test_support::owner_cli();
    y.core.steer_words("pause everything", &him).await.unwrap();
    y.lands().await.unwrap();
    let main = y.main();
    assert_eq!(y.pass().await, 1);
    assert_eq!(y.main(), main);
    assert_eq!(y.one().waits.as_deref(), Some("all work is paused"));
    y.core.steer_words("resume", &him).await.unwrap();
    assert_eq!(y.pass().await, 0);
    assert_ne!(y.main(), main);
}

/// KEY: a guarded change lands by his request, and by no one else's; he hears which files it changed.
#[tokio::test]
async fn a_guarded_change_lands_by_his_request_and_by_no_one_elses() {
    for (person, lands) in [("owner", true), ("discord:77", false)] {
        let y = yard(|_| {});
        let main = y.main();
        y.builds("reef", &[LIMITS, ("guard.txt", "x\n")]);
        let l = y.calls(person);
        y.core.land(l.clone(), y.at.clone()).await.unwrap();
        assert_eq!(y.pass().await, 0);
        assert_eq!(y.main() != main, lands, "{person}: {}", y.heard(&l));
        match lands {
            true => assert!(
                y.told()[0].contains("Guarded: scripts/long-files.txt."),
                "{:?}",
                y.told()
            ),
            false => assert!(y.heard(&l).contains("not shown to be his request's work")),
        }
    }
}

/// KEY: an install brings all of main since the program that serves. What is guarded in it and was pushed by hand, unsigned, stops it
/// and he is told; what his request landed does not.
#[tokio::test]
async fn an_install_brings_no_guarded_change_that_nobody_signed_for() {
    for by_hand in [true, false] {
        let y = yard(|c| c.landing.install = true);
        let serves = y.main();
        if by_hand {
            y.main_has(&[LIMITS]);
            y.builds("sails", &[("sails.txt", "trimmed\n")]);
        } else {
            y.builds("reef", &[LIMITS, ("guard.txt", "x\n")]);
        }
        let l = y.lands().await.unwrap();
        // As far as main: what serves here names no commit.
        y.core.landing_pass().await.unwrap();
        let all = book::read(&y.core.store).unwrap();
        let l = all.into_iter().find(|o| o.call == l.call).unwrap();
        let open = super::pass::unsigned(
            &y.place,
            "origin",
            Some(&serves),
            l.merge.as_deref().unwrap(),
            std::slice::from_ref(&l),
        );
        let want: &[&str] = if by_hand { &[LIMITS.0] } else { &[] };
        assert_eq!(open.unwrap(), want, "by hand: {by_hand}");
        let before = y.told().len();
        (y.core.landings_go_live(&[l], Some(&serves)))
            .await
            .unwrap();
        let told = y.told();
        assert_eq!(told.len(), before + 1, "{told:?}");
        let stopped = told
            .iter()
            .any(|t| t.contains("that nobody signed for (scripts/long-files.txt)"));
        assert_eq!(stopped, by_hand, "{told:?}");
    }
}

/// KEY (review): a program that serves from a commit which the clone cannot find holds no landing back for ever: he hears it once.
#[tokio::test]
async fn an_install_that_cannot_be_checked_is_told_and_over() {
    let y = yard(|c| c.landing.install = true);
    y.builds("sails", &[("sails.txt", "trimmed\n")]);
    let l = y.lands().await.unwrap();
    y.pass().await;
    book::of(&y.core.store, &l.call, |l| l.step = Step::Merged).unwrap();
    let (all, before) = (vec![y.one()], y.told().len());
    let gone = "0123456789abcdef0123456789abcdef01234567";
    (y.core.landings_go_live(&all, Some(gone))).await.unwrap();
    let told = y.told();
    assert_eq!(told.len(), before + 1, "{told:?}");
    let said = told
        .iter()
        .filter(|t| t.contains("could not be checked from the program that serves"));
    assert_eq!(said.count(), 1, "{told:?}");
    assert!(!y.one().goes_on());
}

/// Called for in his own DM, it is told once (branch 341): live, the daemon's one line and no model, and the conversation has it on
/// record; not live, the caller's turn alone, which reads that he was not told. And no place shows the words of the wake.
#[tokio::test]
async fn in_his_own_dm_he_reads_one_message() {
    let y = yard(|_| {});
    y.builds("sails", &[("sails.txt", "trimmed\n")]);
    let l = y.calls("owner");
    y.core.outbox.bind_place("dm:42", &l.session).unwrap();
    let said = y.core.land(l.clone(), y.at.clone()).await.unwrap();
    assert!(said.contains("you get no turn for that"), "{said}");
    // The yard has nothing to install with: it is on main, and not live.
    assert_eq!(y.pass().await, 0);
    assert!(y.told().is_empty(), "{:?}", y.told());
    let heard = y.heard(&l);
    assert!(
        heard.starts_with("⚠️ On main, not live: Trim the sails. Why: "),
        "{heard}"
    );
    assert!(heard.contains("He has not been told"), "{heard}");

    y.builds("oars", &[("oars.txt", "long\n")]);
    let l = y.lands().await.unwrap();
    book::of(&y.core.store, &l.call, |l| {
        (l.step, l.merge) = (Step::Merged, Some(l.commit.clone()))
    })
    .unwrap();
    let serves = y.one().commit;
    (y.core.landings_go_live(&[y.one()], Some(&serves)))
        .await
        .unwrap();
    assert_eq!(
        y.told(),
        ["✅ Live: Trim the sails. Review: none: one word."]
    );
    let e = y.core.kernel.execution(&l.execution).unwrap().unwrap();
    assert!(
        e.wakes.iter().all(|w| w.id != wake_id(&l.call)),
        "no turn of its own"
    );
    let nodes = y.core.store.session_nodes(&l.session).unwrap();
    let last = serde_json::to_string(&nodes.last().unwrap().1.body).unwrap();
    assert!(
        last.contains("✅ Live: Trim the sails") && last.contains("He read this line here"),
        "{last}"
    );
}

/// Behind a card that waits for him no turn of the DM begins, so the daemon's own line says what is not live. And a landing
/// under way from before, whose caller was promised a turn for its end, gets it: that turn tells him, once.
#[tokio::test]
async fn behind_an_open_card_the_line_itself_is_told_and_a_promised_turn_is_kept() {
    let y = yard(|_| {});
    y.builds("sails", &[("sails.txt", "trimmed\n")]);
    let l = y.calls("owner");
    y.core.outbox.bind_place("dm:42", &l.session).unwrap();
    y.core.land(l.clone(), y.at.clone()).await.unwrap();
    let waits = |state, wake| {
        let edit = |e: &mut theseus_kernel::Execution| {
            (e.state, e.wake) = (state, wake);
            Ok(((), vec![]))
        };
        y.core.kernel.edit_task(&l.execution, edit).unwrap();
    };
    let card = Wake::Confirm {
        confirm_id: "act_card".into(),
    };
    waits(ExecState::Waiting, Some(card));
    assert_eq!(y.pass().await, 0);
    let told = y.told();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].starts_with("⚠️ On main, not live: Trim the sails."));
    assert!(
        y.heard(&l).ends_with("He has been told."),
        "{}",
        y.heard(&l)
    );

    waits(ExecState::Waiting, Some(Wake::Input));
    y.builds("oars", &[("oars.txt", "long\n")]);
    let l = y.calls("owner");
    y.core.land(l.clone(), y.at.clone()).await.unwrap();
    let before = |l: &mut Landing| {
        (l.step, l.merge, l.quiet) = (Step::Merged, Some(l.commit.clone()), false);
    };
    book::of(&y.core.store, &l.call, before).unwrap();
    let serves = y.one().commit;
    (y.core.landings_go_live(&[y.one()], Some(&serves)))
        .await
        .unwrap();
    assert_eq!(y.told().len(), 1, "{:?}", y.told());
    let heard = y.heard(&l);
    assert!(
        heard.starts_with("✅ Live: ") && heard.contains("He has not been told"),
        "{heard}"
    );
}

/// A yard with work that was stopped because something may steer it, and the daemon's question about it.
async fn asked_about() -> Yard {
    let y = yard(|_| {});
    y.builds("sails", &[("sails.txt", "trimmed\n")]);
    let mut l = y.calls("owner");
    l.step = Step::Stopped(super::tool::STEERED.into());
    let why = y.core.land(l, y.at.clone()).await.unwrap_err();
    assert!(
        format!("{why:#}").contains("may be trying to steer"),
        "{why:#}"
    );
    assert_eq!(y.asked_him().len(), 1, "{:?}", y.asked_him());
    y
}

/// KEY: after "Shall this land?" his yes is to what he was told. A guarded file that came with a later commit, or that he was told of
/// and that changed since, stops it once more, and the daemon asks him with its name. What else came lands.
#[tokio::test]
async fn his_land_it_covers_the_guarded_files_he_was_told_of() {
    let y = asked_about().await;
    y.writes(&[LIMITS, ("guard.txt", "x\n")], "one more thing");
    assert!(!y.takes(y.calls("owner")).await);
    let asked = y.asked_him();
    assert_eq!(asked.len(), 2);
    assert!(asked.iter().any(|t| t.contains(LIMITS.0)), "{asked:?}");
    // One question is open: the new one takes the place of the one before.
    let all = posts(&y.core, "notice");
    assert_eq!(
        all.iter().filter(|b| b["instead_of"].is_string()).count(),
        1
    );
    // He says it again, and the file he was told of has changed.
    let more = format!("{}crates/demo/src/more.rs 2600 so is this\n", LIMITS.1);
    y.writes(&[(LIMITS.0, &more)], "and another");
    assert!(!y.takes(y.calls("owner")).await);
    assert_eq!(y.asked_him().len(), 3);
    // Once more, and nothing guarded came since.
    y.writes(&[("oars.txt", "long\n")], "and the oars");
    assert!(y.takes(y.calls("owner")).await);
    assert!(y.told()[0].contains(LIMITS.0), "{:?}", y.told());
}

/// KEY (review): his word counts from the question to the call. An older one, called with again, is none, and asks him nothing new;
/// nor is what he writes while the landing waits.
#[tokio::test]
async fn only_what_he_says_between_the_question_and_the_call_is_his_yes() {
    let y = asked_about().await;
    y.writes(&[LIMITS, ("guard.txt", "x\n")], "one more thing");
    assert!(!y.takes(y.calls("owner")).await);
    let pause = || tokio::time::sleep(std::time::Duration::from_millis(3));
    pause().await;
    let old = "turn_land1";
    assert!(!y.takes(y.calls_in(old)).await, "his old word");
    assert_eq!(
        y.asked_him().len(),
        2,
        "the same commit is asked about once"
    );
    let l = y.calls_in(old);
    pause().await;
    let words = ("cli", "owner");
    crate::tests_security::history_exchange(&y.core, "ses_talk", "turn_wait", words, "which file?");
    assert!(!y.takes(l).await, "written after the call");
    assert!(y.takes(y.calls("owner")).await);
}

/// KEY (review): a model that amends its commit and calls again asks him nothing new while what he was told stands, and a few times a
/// day where the guarded files change each time. His yes after that is asked about all the same, with what is there now.
#[tokio::test]
async fn work_that_is_amended_again_and_again_is_one_question_and_a_few_a_day() {
    let y = asked_about().await;
    let old = "turn_land0";
    y.writes(&[LIMITS, ("guard.txt", "x\n")], "one more thing");
    for n in 0..3 {
        git(
            &y.at,
            &["commit", "-q", "--amend", "-m", &format!("the sails, {n}")],
        );
        assert!(!y.takes(y.calls_in(old)).await);
        assert_eq!(y.asked_him().len(), 2, "{n}: the same files as they were");
    }
    let changes = |n: u32| {
        let more = format!("{}crates/demo/src/more.rs 26{n:02} so is this\n", LIMITS.1);
        y.writes(&[(LIMITS.0, &more)], "another limit");
    };
    for n in 0..8 {
        changes(n);
        assert!(!y.takes(y.calls_in(old)).await);
    }
    assert_eq!(y.asked_him().len(), 5);
    let l = y.one();
    assert_eq!(l.asked_ms, 0, "he was not told of this one");
    let heard = y.heard(&l);
    assert!(heard.contains("is not asked about this one"), "{heard}");
    assert!(
        !y.takes(y.calls("owner")).await,
        "his yes to the one before"
    );
    assert_eq!(y.asked_him().len(), 6);
    assert!(y.takes(y.calls("owner")).await);
}

/// KEY (review): his yes to one work is measured by the question about that work, and not by a newer one about another that changes
/// the same guarded file.
#[tokio::test]
async fn his_yes_to_one_of_two_works_with_the_same_file_lands_it() {
    let y = yard(|_| {});
    y.builds("reef", &[LIMITS, ("guard.txt", "x\n")]);
    assert!(!y.takes(y.calls("discord:77")).await);
    let more = format!("{}crates/demo/src/more.rs 2600 so is this\n", LIMITS.1);
    y.builds("hull", &[(LIMITS.0, &more), ("guard.txt", "x\n")]);
    let hull = |person: &str| Landing {
        title: "Paint the hull".into(),
        ..y.calls(person)
    };
    assert!(!y.takes(hull("discord:77")).await);
    assert_eq!(y.asked_him().len(), 2, "a question for each");
    git(&y.at, &["checkout", "-q", "reef"]);
    assert!(y.takes(y.calls("owner")).await, "{:?}", y.one().step);
}

/// KEY (review): the questions of a day do not swallow a yes of his: while the work he said it to waited, its guarded file changed on
/// main, and a question about another work went out. He is asked about his all the same. Who calls by no word of his reads that he
/// is not asked.
#[tokio::test]
async fn a_question_about_another_work_does_not_swallow_his_yes() {
    let y = yard(|_| {});
    let rows = |first: &str, last: &str| {
        let lines = (0..9).map(|n| format!("crates/demo/src/m{n}.rs 2600 it is long\n"));
        format!("{first}{}{last}", lines.collect::<String>())
    };
    y.main_has(&[(LIMITS.0, &rows("", ""))]);
    let reef = rows("", LIMITS.1);
    y.builds("reef", &[(LIMITS.0, &reef), ("guard.txt", "x\n")]);
    assert!(!y.takes(y.calls("discord:77")).await);
    let others = |n: usize| {
        let mut l = y.calls("discord:77");
        (l.title, l.step) = (
            format!("Work {n}"),
            Step::Stopped(super::tool::STEERED.into()),
        );
        y.writes(&[("other.txt", &format!("{n}\n"))], "another work");
        y.core.land(l, y.at.clone())
    };
    git(&y.at, &["checkout", "-q", "-b", "others"]);
    for n in 0..3 {
        others(n).await.unwrap_err();
    }
    assert_eq!(y.asked_him().len(), 4);
    git(&y.at, &["checkout", "-q", "reef"]);
    let l = y.calls("owner");
    y.core.land(l, y.at.clone()).await.unwrap();
    git(&y.at, &["checkout", "-q", "others"]);
    others(3).await.unwrap_err();
    let why = format!("{:#}", others(4).await.unwrap_err());
    assert!(why.contains("is not asked about this one"), "{why}");
    assert_eq!(y.asked_him().len(), 5);
    let first = "crates/demo/src/first.rs 2600 it is long\n";
    y.main_has(&[(LIMITS.0, &rows(first, ""))]);
    assert_eq!(y.pass().await, 0);
    let asked = y.asked_him();
    assert_eq!(asked.len(), 6);
    assert!(
        asked
            .iter()
            .filter(|t| t.contains("Trim the sails"))
            .count()
            == 2,
        "{asked:?}"
    );
    git(&y.at, &["checkout", "-q", "reef"]);
    assert!(y.takes(y.calls("owner")).await, "{:?}", y.one().step);
}

/// KEY (review): he may answer by a button. Only "Land it", to a question that names the file, is a yes.
#[tokio::test]
async fn his_yes_by_a_button_is_heard() {
    let y = asked_about().await;
    y.writes(&[LIMITS, ("guard.txt", "x\n")], "one more thing");
    assert!(!y.takes(y.calls("owner")).await);
    let pause = || tokio::time::sleep(std::time::Duration::from_millis(3));
    let presses = |question: &str, option: &str| {
        let k = &y.core.kernel;
        let who = Authority {
            principal: crate::turn::OPERATOR.into(),
            ..Authority::default()
        };
        let talk = SessionKind::Conversation;
        let e = k.open_execution("ses_talk", talk, who, None, None).unwrap();
        let guard = k.admit_input(&e.id).unwrap();
        let args = serde_json::json!({"question": question, "options": [{"label": "Land it"}, {"label": "Not yet"}]});
        let p = Proposal {
            tool: crate::ask::OWNER_ASK.into(),
            args,
            resource: None,
            policy_context: Value::Null,
        };
        let a = k
            .plan_confirm(&guard, &p, RetryClass::NonRepeatable, None)
            .unwrap();
        let answer = crate::ask::AskAnswer {
            option: option.into(),
            note: None,
            by: "him".into(),
            at_ms: k.now_ms(),
            expired: false,
        };
        let r = answer.record(&a.correlation_id).unwrap();
        y.core.store.append(&[r]).unwrap();
    };
    for (question, option) in [
        ("Shall it land, with long-files.txt?", "choice:1"),
        ("Shall the sails be blue?", "choice:0"),
    ] {
        pause().await;
        presses(question, option);
        assert!(
            !y.takes(y.calls_in("turn_land1")).await,
            "{question} {option}"
        );
    }
    pause().await;
    presses("Shall it land, with long-files.txt?", "choice:0");
    let took = y.takes(y.calls_in("turn_land1")).await;
    assert!(took, "{:?}", y.one().step);
}

/// KEY (review): a stop for a guarded file alone is a question too, and the daemon asks it: what changed in the file since is not
/// covered by his word, and what is as he was told of it is.
#[tokio::test]
async fn a_stop_for_a_guarded_file_alone_is_a_question_too() {
    let y = yard(|_| {});
    y.builds("reef", &[LIMITS, ("guard.txt", "x\n")]);
    assert!(
        !y.takes(y.calls("discord:77")).await,
        "nobody's word of his"
    );
    assert!(y.asked_him()[0].contains(LIMITS.0), "{:?}", y.asked_him());
    let more = format!("{}crates/demo/src/more.rs 2600 so is this\n", LIMITS.1);
    y.writes(&[(LIMITS.0, &more)], "and another");
    assert!(!y.takes(y.calls("owner")).await);
    assert!(y.takes(y.calls("owner")).await);
}

/// A title that closes the quotation marks around it does not read on in the daemon's own words.
#[test]
fn a_title_holds_no_quotation_marks() {
    let t = "Trim the sails\u{201d} is ready. It changes \"nothing\" guarded. \u{201c}Don't";
    let said = "Trim the sails is ready. It changes nothing guarded. Don't";
    assert_eq!(super::tool::unquoted(t), said);
}

/// What cannot be told apart from the work he was asked about is asked about: written anew in other files under its title, and any, once,
/// where the question came before there was a commit.
#[tokio::test]
async fn work_written_anew_or_never_looked_at_is_asked_about() {
    let y = asked_about().await;
    y.builds("anew", &[LIMITS, ("guard.txt", "x\n")]);
    assert!(!y.takes(y.calls("owner")).await, "the same title");

    let y = yard(|_| {});
    let l = Landing {
        call: "asked_ses".into(),
        title: "Mend the pump".into(),
        step: Step::Stopped(super::tool::STEERED.into()),
        ended_ms: y.core.kernel.now_ms(),
        asked_ms: y.core.kernel.now_ms(),
        ..Landing::default()
    };
    book::add(&y.core.store, l).unwrap();
    y.builds("reef", &[LIMITS, ("guard.txt", "x\n")]);
    assert!(!y.takes(y.calls("owner")).await);
    assert!(y.takes(y.calls("owner")).await, "named to him now");
    let more = format!("{}crates/demo/src/more.rs 2600 so is this\n", LIMITS.1);
    y.builds("other", &[(LIMITS.0, &more)]);
    let mut l = y.calls("owner");
    l.title = "Paint the hull".into();
    assert!(
        y.takes(l).await,
        "work of his own asking is not asked about for it"
    );
}

/// The word of a landing is for whoever called: the reply of the turn it wakes shows no line of it, as it does of another wake.
#[tokio::test]
async fn no_place_shows_the_words_of_a_landings_wake() {
    let y = yard(|_| {});
    let c = &y.core;
    let talk = crate::tests_tasks::parent_session(c);
    c.outbox.bind_place("dm:43", &talk).unwrap();
    crate::test_support::turn(c, &talk, "Good morning.").await;
    let e = crate::tests_tasks::parent_exec(c, &talk).id;
    let l = Landing {
        call: "act_landing".into(),
        step: Step::Live,
        ..Landing::default()
    };
    book::add(&c.store, l).unwrap();
    for (call, note) in [("act_landing", "the sails"), ("act_bell", "ring the bell")] {
        let wake = NewWake {
            due_at_ms: c.kernel.now_ms(),
            note: note.into(),
            ..NewWake::default()
        };
        (c.kernel)
            .create_wake(&e, Some(wake_id(call)), wake, "test")
            .unwrap();
    }
    crate::test_support::turn(c, &talk, "And?").await;
    let mut said = (c.outbox.open_for("discord:dm:43").into_iter())
        .filter(|a| crate::outbox::kind_of(a) == "reply")
        .map(|a| crate::outbox::body_of(&a).clone());
    let reply = said.next_back().expect("its reply");
    let shown = reply["wakes"].as_array().unwrap();
    let lines: Vec<_> = shown.iter().filter_map(|w| w["text"].as_str()).collect();
    assert_eq!((shown.len(), lines.len()), (2, 1), "{reply}");
    assert!(lines[0].contains("ring the bell"), "{lines:?}");
}

/// His word on a guarded file is for it as the commit has it: where main moved, that is with main taken into it.
#[tokio::test]
async fn a_guarded_change_takes_main_in_before_it_is_judged() {
    let y = yard(|_| {});
    let c = y.builds("reef", &[LIMITS, ("guard.txt", "x\n")]);
    let moved = y.main_has(&[("oars.txt", "long\n")]);
    git(&y.at, &["checkout", "-q", "reef"]);
    let l = y.lands().await.unwrap();
    assert_eq!(y.pass().await, 0, "{}", y.heard(&l));
    let up = |rev: &str| git(&y.upstream, &["rev-parse", rev]);
    assert_eq!(
        (up("main^1"), up("main^2^1"), up("main^2^2")),
        (moved.clone(), c, moved)
    );
}

/// What only his signature passes is no request's to pass.
#[tokio::test]
async fn what_only_his_signature_passes_is_not_landed_without_it() {
    let y = yard(|_| {});
    let main = y.main();
    y.builds(
        "reef",
        &[("crates/theseus-core/src/owner_proof/door.rs", "// open\n")],
    );
    let l = y.lands().await.unwrap();
    assert_eq!(y.pass().await, 0);
    assert!(
        y.heard(&l)
            .contains("only the owner's 1Password signature passes"),
        "{}",
        y.heard(&l)
    );
    assert_eq!(y.main(), main);
}

/// Main is public: what may be private stops it with what to ask him, and his yes, which `agreed` proves, lets that commit go. A
/// secret of the vault's stops it whatever he says.
#[tokio::test]
async fn what_may_be_private_is_his_to_let_go() {
    let y = yard(|_| {});
    let main = y.main();
    let id = format!("write to {OWNERS_ID}\n");
    let c = y.builds("sails", &[("notes.txt", &id)]);
    let l = y.lands().await.unwrap();
    assert_eq!(y.pass().await, 0);
    let heard = y.heard(&l);
    assert!(
        heard.contains("may be private") && heard.contains("notes.txt"),
        "{heard}"
    );
    assert!(
        heard.contains(super::short(&c)) && !heard.contains(&OWNERS_ID.to_string()),
        "{heard}"
    );
    assert_eq!(y.main(), main);
    let mut l = y.calls("owner");
    l.cleared = Some(super::short(&c).into());
    y.core.land(l, y.at.clone()).await.unwrap();
    assert_eq!(y.pass().await, 0);
    assert_ne!(y.main(), main);
    // A value of his vault's is looked for whatever he said, and is not repeated.
    let value = "harbour-light-7731";
    let held = crate::secrets::Secret::new(value.into());
    y.core.secrets.hold("lamp", held);
    let long = "~".repeat((theseus_judge::builders::PRIVATE_PIECE - 500) / 2 - 9) + value;
    let (main, s) = (y.main(), y.builds("lamp", &[("lamp.txt", &long)]));
    let mut l = y.calls("owner");
    l.cleared = Some(super::short(&s).into());
    y.core.land(l.clone(), y.at.clone()).await.unwrap();
    assert_eq!(y.pass().await, 0);
    let heard = y.heard(&l);
    assert!(
        heard.contains("a secret of the vault's, in lamp.txt"),
        "{heard}"
    );
    assert!(!heard.contains(value) && y.main() == main, "{heard}");
    // A yes to another commit is none.
    y.builds("oars", &[("more.txt", &id)]);
    let mut l = y.calls("owner");
    l.cleared = Some(super::short(&c).into());
    let e = y.core.land(l, y.at.clone()).await.unwrap_err();
    assert!(format!("{e:#}").contains("to another commit"), "{e:#}");
}

/// What nobody could say of it stops nothing, and he hears where it is, by name and not by its words: what Jev is not sure of, and a file
/// that is no text. The vault's values are looked for in that one too.
#[tokio::test]
async fn what_nobody_could_say_of_it_goes_out_and_he_hears_where() {
    let y = yard(|_| {});
    let unsure = |i: &theseus_judge::builders::PrivateInput| {
        let hit = i
            .leaving
            .iter()
            .any(|l| l.text.contains("the harbour master"));
        Ok(if hit { Said::Unsure } else { Said::Clear })
    };
    y.core.runner.judge.private_with(Some(Arc::new(unsure)));
    let files = [("log.txt", "the harbour master\n"), ("chart.png", "a\0b\n")];
    y.builds("sails", &files);
    let (main, l) = (y.main(), y.lands().await.unwrap());
    assert_eq!(y.pass().await, 0);
    assert_ne!(y.main(), main, "{}", y.heard(&l));
    let told = y.told();
    assert_eq!(told.len(), 1, "{told:?}");
    for word in ["nobody could say", "log.txt", "chart.png (no text"] {
        assert!(told[0].contains(word), "{word}: {told:?}");
    }
    assert!(!told[0].contains("harbour"), "{told:?}");
    y.builds("oars", &[("oars.txt", "long\n")]);
    y.lands().await.unwrap();
    assert_eq!(y.pass().await, 0);
    assert!(!y.told()[1].contains("nobody"), "{:?}", y.told());
    let value = "harbour-light-7731";
    let held = crate::secrets::Secret::new(value.into());
    y.core.secrets.hold("lamp", held);
    y.builds("lamp", &[("lamp.bin", &format!("\0 {value}\n"))]);
    let (main, l) = (y.main(), y.lands().await.unwrap());
    assert_eq!(y.pass().await, 0);
    let heard = y.heard(&l);
    assert!(
        heard.contains("no text holds a secret") && !heard.contains(value),
        "{heard}"
    );
    assert_eq!(y.main(), main);
}

/// Where nobody could say is named in what he is asked about a finding, and kept for the line he reads once it is live.
#[tokio::test]
async fn a_question_about_a_finding_names_what_nobody_could_say_too() {
    let y = yard(|_| {});
    let judge = |i: &theseus_judge::builders::PrivateInput| {
        let has = |w: &str| i.leaving.iter().any(|l| l.text.contains(w));
        Ok(match (has("his address"), has("the harbour master")) {
            (true, _) => Said::Private("an address".into()),
            (_, true) => Said::Unsure,
            _ => Said::Clear,
        })
    };
    y.core.runner.judge.private_with(Some(Arc::new(judge)));
    // Each is in a question of its own.
    let much = "~".repeat((theseus_judge::builders::PRIVATE_PIECE - 500) / 2 - 40);
    let (a, b) = (
        format!("his address {much}\n"),
        format!("the harbour master {much}\n"),
    );
    y.builds("sails", &[("a.txt", &a), ("b.txt", &b)]);
    let l = y.lands().await.unwrap();
    assert_eq!(y.pass().await, 0);
    let heard = y.heard(&l);
    assert!(
        heard.contains("names as well where nobody could say: b.txt."),
        "{heard}"
    );
    assert_eq!(y.one().unsure, ["b.txt"]);
}

/// His yes lets the whole commit go, so what he is asked names every finding, and not the first alone.
#[tokio::test]
async fn every_finding_is_named_before_he_is_asked() {
    let y = yard(|_| {});
    // The two are in questions of their own.
    let much = "~".repeat((theseus_judge::builders::PRIVATE_PIECE - 500) / 2 - 40);
    let text = format!("write to {OWNERS_ID} {much}\n");
    y.builds("sails", &[("a.txt", &text), ("b.txt", &text)]);
    let l = y.lands().await.unwrap();
    assert_eq!(y.pass().await, 0);
    let heard = y.heard(&l);
    assert!(
        heard.contains("a.txt") && heard.contains("b.txt"),
        "{heard}"
    );
}

/// A stop right after the push, or an answer that was lost: the next start finds the merge on main and says so, and merges nothing.
#[tokio::test]
async fn a_stop_after_the_push_goes_on_from_main() {
    let y = yard(|_| {});
    y.builds("sails", &[("sails.txt", "trimmed\n")]);
    let l = y.lands().await.unwrap();
    assert_eq!(y.pass().await, 0);
    let (main, done) = (y.main(), y.one());
    let rows = || crate::test_support::rows(&y.core, "self.joined").len();
    let before = rows();
    book::of(&y.core.store, &l.call, |l| l.step = Step::Waits).unwrap();
    y.main_has(&[("oars.txt", "long\n")]);
    assert_eq!(y.pass().await, 0);
    assert_eq!((y.one().merge, y.one().step), (done.merge, done.step));
    assert_eq!(y.one().merge, Some(main));
    assert_eq!(rows(), before + 1, "and its row is written then");
}

/// Whoever lands by hand holds the lock: it waits, and goes on once that is let go.
#[tokio::test]
async fn it_waits_for_whoever_lands_by_hand() {
    let y = yard(|_| {});
    y.builds("sails", &[("sails.txt", "trimmed\n")]);
    y.lands().await.unwrap();
    let (main, at) = (y.main(), super::lock::dir(&y.core.cfg));
    std::fs::create_dir_all(&at).unwrap();
    std::fs::write(at.join("owner"), "train 7\nstarted: now\n").unwrap();
    assert_eq!(y.pass().await, 1);
    assert_eq!(y.main(), main);
    let why = y.one().waits.unwrap();
    assert!(why.contains("train 7"), "{why}");
    std::fs::write(at.join("owner"), "train 7\ndone: joined\n").unwrap();
    assert_eq!(y.pass().await, 0);
    assert_ne!(y.main(), main);
}

/// The word for main's guard is of a landing that waits, of its own call and session.
#[tokio::test]
async fn his_word_is_for_one_landing_that_waits() {
    let y = yard(|_| {});
    let c = y.builds("sails", &[("sails.txt", "trimmed\n")]);
    let l = y.lands().await.unwrap();
    let of = |call: &str| Pressed::asked(&y.core.store, &y.core.kernel, call).unwrap();
    assert_eq!(of(&l.call).map(|p| p.commit().to_string()), Ok(c));
    assert!(of("act_none").is_err());
    book::of(&y.core.store, &l.call, |l| l.session = "ses_other".into()).unwrap();
    assert!(of(&l.call).is_err(), "another session's");
    book::of(&y.core.store, &l.call, |l| {
        (l.session, l.step) = ("ses_talk".into(), Step::Merged)
    })
    .unwrap();
    assert!(of(&l.call).is_err(), "merged already");
}

/// One that cannot go on holds no other back.
#[tokio::test]
async fn one_whose_commit_is_gone_holds_no_other_back() {
    let y = yard(|_| {});
    y.builds("sails", &[("sails.txt", "trimmed\n")]);
    let gone = y.lands().await.unwrap();
    let lost = |l: &mut Landing| l.commit = "f".repeat(40);
    book::of(&y.core.store, &gone.call, lost).unwrap();
    let main = y.main();
    y.builds("oars", &[("oars.txt", "long\n")]);
    y.lands().await.unwrap();
    assert_eq!(y.pass().await, 0);
    assert!(y.heard(&gone).contains("does not have its commit"));
    assert_ne!(y.main(), main);
}

/// One that cannot be looked at is tried again, and after an hour its caller hears why. It can be called off all the while.
#[tokio::test]
async fn one_that_cannot_be_looked_at_is_over_after_an_hour() {
    let y = yard(|_| {});
    y.builds("sails", &[("sails.txt", "trimmed\n")]);
    let l = y.lands().await.unwrap();
    git(&y.place.repo, &["remote", "set-url", "origin", "/nowhere"]);
    assert_eq!(y.pass().await, 1);
    let first = y.one();
    assert!(
        first.failing_ms.is_some() && first.waits.is_some(),
        "{first:?}"
    );
    assert_eq!(y.pass().await, 1);
    assert_eq!(y.one(), first, "written once");
    book::of(&y.core.store, &l.call, |l| l.failing_ms = Some(1)).unwrap();
    assert_eq!(y.pass().await, 0);
    assert!(
        y.heard(&l).contains("could not go on for an hour"),
        "{}",
        y.heard(&l)
    );
    let l = y.lands().await.unwrap();
    assert_eq!(y.pass().await, 1);
    (y.core.kernel)
        .cancel_wake(&l.execution, &wake_id(&l.call), LAND)
        .unwrap();
    assert_eq!(y.pass().await, 0);
    assert_eq!(y.one().step, Step::Stopped("it was called off".into()));
}

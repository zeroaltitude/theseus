//! A builder's branch, handed in, from the file to main: over bare repositories, with the project's real keel guard on main.
//! What is refused at once and why; one card, whose guarded files are the code's own reading; his press with a code, a plain one
//! on a signed branch, and every other answer refused; the merge, whose second parent is the commit he pressed for.

use std::path::PathBuf;
use std::process::Command;

use base64::Engine as _;
use serde_json::Value;
use theseus_protocol::handed::{GuardedWords, SelfHandInParams};
use theseus_protocol::rsi::{SelfMode, SelfRevertParams};
use theseus_protocol::{ConfirmRequest, DiscordOrigin};

use super::{Book, Step};
use crate::approval::{Answerer, Surface};
use crate::config::self_improve::SelfInstall;
use crate::owner_proof::Proofs;
use crate::rsi::join::contribute::card::NOT_THE_PRESS;
use crate::rsi::join::tests::{git, rig_parts, Rig};
use crate::rsi::join::tests_publish::{cards, owner_in_dm, owner_presses, owner_presses_with};
use crate::rsi::join::{Pass, Seams};

const KEY: &str = "0123456789ABCDEF0123456789ABCDEF01234567";
const GUARD: &str = include_str!("../../../../../../scripts/keel-guard.py");
/// A guarded limit, and a file only a class of the join holds.
const LIMITS: &str = "scripts/long-files.txt";
const PLACES: &str = "crates/theseus-core/src/approval.rs";

pub(crate) struct Desk {
    pub r: Rig,
    /// The builder's clone.
    pub at: PathBuf,
    /// A signer's ssh key.
    key: PathBuf,
}

fn agent() -> Answerer {
    Answerer {
        label: "agent:claude".into(),
        agent: Some("claude".into()),
        ..crate::test_support::owner_cli()
    }
}

pub(crate) fn desk() -> Desk {
    desk_with(SelfInstall::Off, true)
}

fn desk_with(install: SelfInstall, listed: bool) -> Desk {
    desk_of(|c| c.self_improve.install = install, listed)
}

pub(super) fn desk_of(edit: impl FnOnce(&mut crate::config::Config), listed: bool) -> Desk {
    desk_parts(edit, |_| {}, listed)
}

pub(super) fn desk_parts(
    edit: impl FnOnce(&mut crate::config::Config),
    parts: impl FnOnce(&mut crate::rpc::Parts),
    listed: bool,
) -> Desk {
    let r = rig_parts(SelfMode::Act, edit, parts);
    let root = r.f.place.state.parent().unwrap().to_path_buf();
    let (at, key) = (root.join("builder"), root.join("signer"));
    let made = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-C", "wren", "-f"])
        .arg(&key)
        .status();
    assert!(made.unwrap().success());
    git(&r.f.place.repo, &["config", "user.signingkey", KEY]);
    let up = r.f.upstream.to_str().unwrap().to_string();
    git(&root, &["clone", "-q", &up, at.to_str().unwrap()]);
    let d = Desk { r, at, key };
    let public = std::fs::read_to_string(d.key.with_extension("pub")).unwrap();
    let mut who = format!("signer ssh {public}");
    if listed {
        who = format!("routine gpg {KEY}\n{who}");
    }
    d.main_has(&[
        ("scripts/keel-guard.py", GUARD),
        ("scripts/keel-signers", &who),
        ("scripts/keel-ack.sh", "ask him\n"),
        (LIMITS, "crates/demo/src/big.rs 3000 it is long\n"),
        (PLACES, "first\n\n\n\n\n\nlast\n"),
    ]);
    d
}

impl Desk {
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

    /// The signer's empty commit on the branch that is out, which acknowledges `files`.
    fn signs(&self, files: &str) -> String {
        let m = format!(
            "keel: signed\n\nKeel: keel-file {files} — agreed; the owner (message 123456789012345678): \"yes\""
        );
        let key = format!("user.signingkey={}", self.key.display());
        git(
            &self.at,
            &[
                "-c",
                "gpg.format=ssh",
                "-c",
                &key,
                "commit",
                "-q",
                "--allow-empty",
                "-S",
                "-m",
                &m,
            ],
        );
        git(&self.at, &["rev-parse", "HEAD"])
    }

    /// The file that hands `commit` in, which the branch `name` of the builder's clone is at.
    pub fn file(&self, name: &str, commit: &str, guarded: &[&str]) -> SelfHandInParams {
        let to = self.at.join("../out.bundle");
        let args = [
            "bundle",
            "create",
            "-q",
            to.to_str().unwrap(),
            name,
            "^origin/main",
        ];
        git(&self.at, &args);
        let words = |p: &&str| GuardedWords {
            path: (*p).into(),
            words: "It says the new limit.".into(),
        };
        SelfHandInParams {
            name: name.into(),
            commit: commit.into(),
            bundle: Some(
                base64::engine::general_purpose::STANDARD.encode(std::fs::read(&to).unwrap()),
            ),
            title: "Trim the sails".into(),
            what: "The sails were slack. It trims them.".into(),
            guarded: guarded.iter().map(words).collect(),
            tests: "All green.".into(),
            review: "A second reader found nothing.".into(),
            report: "# The whole story\n".into(),
            ..Default::default()
        }
    }

    pub async fn hands_in(&self, p: SelfHandInParams) -> Result<String, String> {
        let r = self.r.core.self_hand_in(p, &agent()).await;
        r.map(|r| r.words).map_err(|e| format!("{e:#}"))
    }

    /// A branch that raises a guarded limit, handed in: its commit and its card.
    async fn guarded(&self) -> (String, ConfirmRequest) {
        let c = self.builds(
            "reef",
            &[(LIMITS, "crates/demo/src/big.rs 3200 it is long\n")],
        );
        self.hands_in(self.file("reef", &c, &[LIMITS]))
            .await
            .unwrap();
        (c, self.card())
    }

    pub fn card(&self) -> ConfirmRequest {
        let mut all = cards(&self.r.core);
        assert_eq!(all.len(), 1, "one card");
        all.remove(0)
    }

    pub async fn pass(&self) -> Pass {
        self.pass_with(&self.r.seams()).await
    }

    async fn pass_with(&self, seams: &Seams) -> Pass {
        self.r.core.self_join_pass(seams).await.unwrap()
    }

    pub fn main(&self) -> String {
        self.r.upstream_main()
    }

    fn step(&self) -> Step {
        let book = Book::read(&self.r.core.store).unwrap();
        book.handed.last().unwrap().step.clone()
    }

    /// What main's gate was told of a press, in its logs.
    fn gate_heard(&self, press: &str) -> bool {
        let want = format!("pressed {press}");
        let all = std::fs::read_dir(self.r.f.place.gates()).unwrap().flatten();
        all.filter_map(|e| std::fs::read_to_string(e.path()).ok())
            .any(|t| t.contains(&want))
    }

    fn body(&self) -> String {
        self.card().preview.unwrap().body
    }
}

fn refused(r: anyhow::Result<theseus_protocol::ActionConfirmResult>, why: &str) {
    let e = format!("{:#}", r.unwrap_err());
    assert!(e.contains(why), "{e}");
}

/// The whole road: one card with the code's own reading of what is guarded, his press with a code and nothing less, and a merge
/// of that very commit.
#[tokio::test]
async fn a_guarded_branch_is_one_card_and_his_press_with_a_code_merges_that_commit() {
    let d = desk();
    let main = d.main();
    let (commit, card) = d.guarded().await;
    let core = &d.r.core;
    let body = d.body();
    println!("{body}");
    assert!(body.starts_with(crate::rsi::what_why::NONE), "{body}");
    for said in [
        "Merge a builder's finished branch into main?",
        "into main?\n\nTrim the sails\nHanded in by",
        "Handed in by agent:claude: branch reef, commit",
        "in the builder's words:\n> The sails were slack.",
        "It changes guarded code. Approve asks for the code from your authenticator app",
        "a ceiling raised (file sizes, retries, timeouts): scripts/long-files.txt",
        "> scripts/long-files.txt: It says the new limit.",
        "Tests, as the builder says:\n> All green.",
        "Review, as the builder says:\n> A second reader found nothing.",
        "only if that is green. It is not installed by this yes. If main",
    ] {
        assert!(body.contains(said), "{said}: {body}");
    }
    assert!(body.contains(&commit[..12]), "{body}");
    assert!(card.needs_proof && card.needs_fresh_proof);

    // Nobody else's yes, from nowhere else, and none without a good code. No code of his is spent on a wrong place.
    let secret = core.proofs.enrol_stand_in();
    let code = Proofs::stand_in_code(&secret, 0);
    let id = card.correlation_id.as_str();
    refused(core.confirm_action(id, true, None, "cli"), NOT_THE_PRESS);
    refused(core.confirm_action(id, true, None, agent()), "agent");
    let channel = Answerer {
        discord: Some(DiscordOrigin {
            guild_id: Some("4100000000000000309".into()),
            ..owner_in_dm().discord.unwrap()
        }),
        ..owner_in_dm()
    };
    assert!(core.confirm_action(id, true, None, channel).is_err());
    refused(
        core.confirm_action(id, true, None, owner_in_dm()),
        "authenticator",
    );
    refused(owner_presses_with(core, id, "000000"), "code");
    d.pass().await;
    assert_eq!(d.main(), main, "nothing moved");
    owner_presses_with(core, id, &code).unwrap();

    let pass = d.pass().await;
    assert_eq!(pass.joined.len(), 1, "{pass:?} {:?}", d.step());
    let merge = d.main();
    let up = &d.r.f.upstream;
    assert_eq!(git(up, &["rev-parse", "main^1"]), main);
    assert_eq!(
        git(up, &["rev-parse", "main^2"]),
        commit,
        "that commit, as it was"
    );
    assert!(d.gate_heard(&commit));
    assert_eq!(d.step(), Step::Merged(merge.clone()));
    let said = git(up, &["show", "-s", "--format=%B", "main"]);
    assert!(said.starts_with("Merge reef: Trim the sails"), "{said}");
    let posts = d.r.posts();
    assert!(
        posts.iter().any(|p| p.contains("Merged: Trim the sails")),
        "{posts:?}"
    );
    let row = &d.r.rows("self.joined")[0];
    assert_eq!(
        (row["branch"].as_str(), row["merge"].as_str()),
        (Some("handed/reef"), Some(merge.as_str()))
    );
    let list = core.self_handed().unwrap().handed;
    assert_eq!(list[0].state, "merged");
    // The code is nowhere in what is kept.
    let all = format!(
        "{:?}",
        core.store
            .ledger_tail::<crate::ledger::LedgerRow>(5000)
            .unwrap()
    );
    assert!(!all.contains(&code), "a code in the ledger");
    // Once: the next pass does nothing more.
    d.pass().await;
    assert_eq!(d.main(), merge);

    // And it can be taken back, by his word.
    let p = SelfRevertParams {
        merge,
        ..Default::default()
    };
    let undone = core
        .self_revert(
            &p,
            &crate::test_support::owner_cli(),
            &crate::rsi::revert::Seams::default(),
        )
        .await;
    undone.unwrap();
    let tree = |rev: &str| git(up, &["rev-parse", &format!("{rev}^{{tree}}")]);
    assert_eq!(tree("main"), tree(&main), "main is as it was before");
}

/// KEY: the install card of a merged hand-in opens with that hand-in's lines, not those of a later one by its name.
#[tokio::test]
async fn an_install_of_a_hand_in_opens_with_the_lines_of_that_merge() {
    let d = desk();
    let core = &d.r.core;
    let mut merges = vec![];
    for (n, what) in ["It trims the sails.", "It paints the hull."]
        .iter()
        .enumerate()
    {
        let c = d.builds("reef", &[(&format!("notes/{n}.txt"), "x\n")]);
        let mut p = d.file("reef", &c, &[]);
        (p.what_changes, p.why_it_matters) = (Some((*what).into()), Some("You sleep.".into()));
        d.hands_in(p).await.unwrap();
        assert!(d
            .body()
            .starts_with(&format!("What: {what}\nWhy: You sleep.\n")));
        core.confirm_action(&d.card().correlation_id, true, None, owner_in_dm())
            .unwrap();
        assert_eq!(d.pass().await.joined.len(), 1, "{:?}", d.step());
        merges.push(d.main());
    }
    assert_ne!(merges[0], merges[1]);
    assert!(core
        .what_why_of_merge(&merges[0])
        .starts_with("What: It trims the sails."));
    assert!(core
        .what_why_of_merge(&merges[1])
        .starts_with("What: It paints the hull."));
}

/// A branch that touches nothing guarded takes a plain press, his terminal's too.
#[tokio::test]
async fn a_plain_branch_takes_a_plain_press() {
    let d = desk();
    let c = d.builds("plain", &[("sails.txt", "trimmed\n")]);
    let words = d.hands_in(d.file("plain", &c, &[])).await.unwrap();
    assert!(words.contains("a plain press"), "{words}");
    let card = d.card();
    assert!(!card.needs_proof);
    assert!(
        d.body().contains("It changes nothing guarded."),
        "{}",
        d.body()
    );
    let me = crate::test_support::owner_cli();
    d.r.core
        .confirm_action(&card.correlation_id, true, None, me)
        .unwrap();
    assert_eq!(d.pass().await.joined.len(), 1);
    assert_eq!(git(&d.r.f.upstream, &["rev-parse", "main^2"]), c);
    assert!(
        !d.gate_heard(&c),
        "no press is claimed where none was needed"
    );
}

/// His signature on the branch is the other way: a press with no code, and main's guard passes it by the signature. A signature
/// that leaves one protected file out is none for this.
#[tokio::test]
async fn a_signed_branch_takes_a_press_with_no_code() {
    let d = desk();
    let files = [
        ("scripts/keel-ack.sh", "ask him twice\n"),
        (PLACES, "First\n\n\n\n\n\nlast\n"),
    ];
    d.builds("signed", &files);
    let part = d.signs("scripts/keel-ack.sh");
    let words = d
        .hands_in(d.file("signed", &part, &["scripts/keel-ack.sh"]))
        .await
        .unwrap();
    assert!(words.contains("takes the code"), "{words}");
    assert!(d.card().needs_fresh_proof, "one of the two is not signed");

    git(&d.at, &["reset", "-q", "--hard", "HEAD^"]);
    let whole = d.signs(&format!("scripts/keel-ack.sh, {PLACES}"));
    let words = d
        .hands_in(d.file("signed", &whole, &["scripts/keel-ack.sh"]))
        .await
        .unwrap();
    assert!(words.contains("a plain press"), "{words}");
    let card = d.card();
    assert!(!card.needs_proof);
    assert!(
        d.body()
            .contains("your signature is on this commit for all of it"),
        "{}",
        d.body()
    );
    refused(
        d.r.core
            .confirm_action(&card.correlation_id, true, None, "cli"),
        NOT_THE_PRESS,
    );
    d.r.core
        .confirm_action(&card.correlation_id, true, None, owner_in_dm())
        .unwrap();
    let pass = d.pass().await;
    assert_eq!(pass.joined.len(), 1, "{pass:?} {:?}", d.step());
    assert_eq!(git(&d.r.f.upstream, &["rev-parse", "main^2"]), whole);
}

/// What only his signature passes gets no card.
#[tokio::test]
async fn what_only_a_signature_passes_is_refused_at_once() {
    let d = desk();
    for path in [
        "scripts/keel-ack.sh",
        "scripts/keel-signers",
        "crates/theseus-core/src/owner_proof/totp.rs",
    ] {
        let c = d.builds("alone", &[(path, "another\n")]);
        let e = d.hands_in(d.file("alone", &c, &[path])).await.unwrap_err();
        assert!(
            e.contains("only the owner's 1Password signature passes") && e.contains(path),
            "{e}"
        );
    }
    assert!(cards(&d.r.core).is_empty());
}

/// Each thing that is not taken in, with the reason to whoever handed it in, and no card.
#[tokio::test]
async fn what_cannot_go_on_is_refused_with_the_reason() {
    let d = desk();
    let c = d.builds(
        "reef",
        &[(LIMITS, "crates/demo/src/big.rs 3200 it is long\n")],
    );
    let good = d.file("reef", &c, &[LIMITS]);
    type Change = fn(&mut SelfHandInParams);
    let cases: [(&str, Change); 9] = [
        ("says nothing of a guarded file", |p| p.guarded.clear()),
        ("which it does not change", |p| {
            p.guarded.push(GuardedWords {
                path: "README.md".into(),
                words: "the words".into(),
            })
        }),
        ("no branch at that commit", |p| p.commit = "a".repeat(40)),
        ("the whole id of the commit", |p| p.commit = "abc".into()),
        ("either as `bundle` or", |p| p.branch = Some("reef".into())),
        ("no base64", |p| p.bundle = Some("???".into())),
        ("small letters", |p| p.name = "Reef; rm".into()),
        ("`what` is to say something", |p| p.what = "x".repeat(3000)),
        ("the builder's whole report", |p| p.report = String::new()),
    ];
    for (why, change) in cases {
        let mut p = good.clone();
        change(&mut p);
        let e = d.hands_in(p).await.unwrap_err();
        assert!(
            e.contains(why) && e.contains("Nothing was asked"),
            "{why}: {e}"
        );
    }
    // A link, a file nobody may keep for good, somebody's address, a branch that is not there.
    git(&d.at, &["checkout", "-q", "-B", "link", "origin/main"]);
    std::os::unix::fs::symlink("/etc/passwd", d.at.join("out")).unwrap();
    let link = d.writes(&[], "a link");
    git(&d.at, &["checkout", "-q", "main"]);
    let big = "x".repeat(2_200_000);
    let large = d.builds("large", &[("big.txt", big.as_str())]);
    let mail = d.builds("mail", &[("note.txt", "ask wren@harbour.org\n")]);
    for (name, c, why) in [
        ("link", &link, "a link or another repository"),
        ("large", &large, "more than two megabytes"),
        ("mail", &mail, "in what is added to note.txt"),
    ] {
        let e = d.hands_in(d.file(name, c, &[])).await.unwrap_err();
        assert!(e.contains(why), "{why}: {e}");
    }
    let mut p = good.clone();
    (p.bundle, p.branch) = (None, Some("nowhere".into()));
    assert!(d
        .hands_in(p)
        .await
        .unwrap_err()
        .contains("could not be fetched"));
    // Not from a job of Theseus's own, and not from a chat.
    let p = SelfHandInParams {
        from_job: Some("ses_1".into()),
        ..good.clone()
    };
    assert!(d
        .hands_in(p)
        .await
        .unwrap_err()
        .contains("self.propose_change"));
    let job = Answerer {
        agent: Some(crate::peer_proc::JOB.into()),
        ..agent()
    };
    assert!(d.r.core.self_hand_in(good.clone(), &job).await.is_err());
    let chat = Answerer {
        surface: Surface::Discord,
        ..owner_in_dm()
    };
    assert!(d.r.core.self_hand_in(good.clone(), &chat).await.is_err());
    // Main has the same guarded file otherwise by now.
    d.main_has(&[(
        LIMITS,
        "crates/demo/src/big.rs 3000 it is long\nanother 2600 so is this\n",
    )]);
    let e = d.hands_in(good).await.unwrap_err();
    assert!(e.contains("Merge main into it"), "{e}");
    assert!(cards(&d.r.core).is_empty());
    let kept = git(&d.r.f.place.repo, &["for-each-ref", "refs/theseus/handed/"]);
    assert!(kept.is_empty(), "nothing of a refused one is kept: {kept}");
}

/// The merge is made under this install's own name, which goes to main with it: it is judged with the branch, whoever made that.
#[tokio::test]
async fn who_makes_the_merge_is_judged_with_the_branch() {
    let d = desk();
    let c = d.builds("reef", &[("sails.txt", "slack\n")]);
    let mail = |m: &str| git(&d.r.f.place.repo, &["config", "user.email", m]);
    mail("wren@harbour.org");
    let e = d.hands_in(d.file("reef", &c, &[])).await.unwrap_err();
    assert!(
        e.contains("Jev judged") && !e.contains("wren@harbour.org"),
        "{e}"
    );
    assert!(cards(&d.r.core).is_empty());
    mail("theseus@example.org");
    d.hands_in(d.file("reef", &c, &[])).await.unwrap();
    d.card();
}

/// Handed in while Jev cannot be asked, it is taken in and kept: the owner is told once and has no card. When Jev is there again his card
/// comes by itself, or the branch is refused, with the reason in the list that its builder reads.
#[tokio::test]
async fn what_is_handed_in_while_jev_is_away_waits_and_goes_on_by_itself() {
    use crate::judge::private::{Said, Silent};
    use std::sync::{Arc, Mutex};
    for (then, card) in [(Said::Clear, true), (Said::Private("work".into()), false)] {
        let d = desk();
        let says = Arc::new(Mutex::new(Err(Silent::Unreached)));
        let now = says.clone();
        let judge = move |_: &theseus_judge::builders::PrivateInput| now.lock().unwrap().clone();
        d.r.core.runner.judge.private_with(Some(Arc::new(judge)));
        let c = d.builds("reef", &[("sails.txt", "slack\n")]);
        let words = d.hands_in(d.file("reef", &c, &[])).await.unwrap();
        assert!(words.contains("Jev has not judged yet"), "{words}");
        for _ in 0..2 {
            d.pass().await;
            assert!(cards(&d.r.core).is_empty());
            assert_eq!(d.step(), Step::Open);
        }
        let told = d.r.posts().join("\n");
        assert_eq!(told.matches("It waits for Jev").count(), 1, "{told}");
        *says.lock().unwrap() = Ok(then);
        d.pass().await;
        assert_eq!(cards(&d.r.core).len(), usize::from(card));
        match (card, d.step()) {
            (true, Step::Asked(_)) => {}
            (false, Step::Refused(why)) => {
                assert!(
                    why.contains("Jev judged that it reveals something private"),
                    "{why}"
                );
            }
            (_, step) => panic!("{step:?}"),
        }
    }
}

/// Main keeps every commit for good, so all of it is read: a line that only a merge brought and a later commit took out again, the
/// branch's title, who made a commit, a file that is no text. And no message may claim to be an undo.
#[tokio::test]
async fn everything_that_would_be_public_is_read_first() {
    let d = desk();
    let private = "ask wren@harbour.org\n";
    let e = {
        d.builds("side", &[("side.txt", "one\n")]);
        d.builds("evil", &[("sails.txt", "slack\n")]);
        git(&d.at, &["merge", "-q", "--no-ff", "--no-commit", "side"]);
        d.writes(&[("note.txt", private)], "Merge side");
        git(&d.at, &["rm", "-q", "note.txt"]);
        let c = d.writes(&[], "tidy");
        assert_eq!(git(&d.at, &["ls-tree", "--name-only", &c, "note.txt"]), "");
        d.hands_in(d.file("evil", &c, &[])).await.unwrap_err()
    };
    assert!(e.contains("Jev judged"), "{e}");
    let c = d.builds("plain", &[("sails.txt", "slack\n")]);
    let titled = SelfHandInParams {
        title: "Trim the sails of wren@harbour.org".into(),
        ..d.file("plain", &c, &[])
    };
    let e = d.hands_in(titled).await.unwrap_err();
    assert!(e.contains("Jev judged"), "{e}");
    let undo = format!(
        "{} {}",
        crate::rsi::revert::UNDOES,
        git(&d.at, &["rev-parse", "HEAD"])
    );
    let titled = SelfHandInParams {
        title: undo.clone(),
        ..d.file("plain", &c, &[])
    };
    assert!(d
        .hands_in(titled)
        .await
        .unwrap_err()
        .contains("a real undo"));
    git(&d.at, &["commit", "-q", "--allow-empty", "-m", &undo]);
    let c = git(&d.at, &["rev-parse", "HEAD"]);
    let e = d.hands_in(d.file("plain", &c, &[])).await.unwrap_err();
    assert!(e.contains("a real undo"), "{e}");
    let c = d.builds("binary", &[("sail.bin", "a\0b\n")]);
    let e = d.hands_in(d.file("binary", &c, &[])).await.unwrap_err();
    assert!(e.contains("no text"), "{e}");
    git(&d.at, &["checkout", "-q", "-B", "who", "origin/main"]);
    git(
        &d.at,
        &[
            "commit",
            "--author=Wren <wren@harbour.org>",
            "-q",
            "--allow-empty",
            "-m",
            "x",
        ],
    );
    let c = git(&d.at, &["rev-parse", "HEAD"]);
    let e = d.hands_in(d.file("who", &c, &[])).await.unwrap_err();
    assert!(e.contains("Jev judged"), "{e}");
    assert!(cards(&d.r.core).is_empty());
}

/// Two hand-ins by one name at the same moment: one card, for the later of them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_at_once_by_one_name_leave_one_card() {
    let d = desk();
    let files: Vec<SelfHandInParams> = (0..4)
        .map(|n| {
            let text = format!("trimmed {n}\n");
            let c = d.builds("reef", &[("sails.txt", text.as_str())]);
            d.file("reef", &c, &[])
        })
        .collect();
    let all: Vec<_> = (files.into_iter())
        .map(|p| {
            let core = d.r.core.clone();
            tokio::spawn(async move { core.self_hand_in(p, &agent()).await })
        })
        .collect();
    for one in all {
        one.await.unwrap().unwrap();
    }
    assert_eq!(cards(&d.r.core).len(), 1);
    let book = Book::read(&d.r.core.store).unwrap().handed;
    let ids: std::collections::BTreeSet<u64> = book.iter().map(|h| h.offered.id).collect();
    assert_eq!(ids.len(), 4, "each its own");
    let (last, before) = book.split_last().unwrap();
    assert!(matches!(last.step, Step::Asked(_)), "{:?}", last.step);
    assert!(before.iter().all(|h| h.step == Step::Replaced));
}

/// His yes that comes between the look at the old card and its end stands: another commit by the name does not take it away.
#[tokio::test]
async fn a_yes_that_came_first_is_not_taken_back() {
    for guarded in [true, false] {
        let d = desk();
        let (path, text) = match guarded {
            true => (LIMITS, "crates/demo/src/big.rs 3200 it is long\n"),
            false => ("sails.txt", "trimmed\n"),
        };
        let c = d.builds("reef", &[(path, text)]);
        let words: &[&str] = if guarded { &[LIMITS] } else { &[] };
        d.hands_in(d.file("reef", &c, words)).await.unwrap();
        let q = d.card().correlation_id;
        // The replacement read it as waiting; now he answers; then the replacement goes on.
        owner_presses(&d.r.core, &q).unwrap();
        let ended = d.r.core.contribute_withdraw(&q, "another commit").unwrap();
        assert!(!ended, "his answer won");
        d.pass().await;
        assert_eq!(git(&d.r.f.upstream, &["rev-parse", "main^2"]), c);
    }
}

/// The report his card names is written once: a hand-in that is refused changes nothing of it, and it names every test, also those
/// the card has no room for.
#[tokio::test]
async fn the_report_stays_what_it_was_and_names_every_test() {
    let d = desk();
    let tests: String = (0..15)
        .map(|n| format!("#[test]\nfn holds_{n}() {{\n    assert!({n} < 20);\n}}\n\n"))
        .collect();
    d.main_has(&[("crates/demo/src/lib.rs", tests.as_str())]);
    let c = d.builds("reef", &[("crates/demo/src/lib.rs", "// none\n")]);
    let p = d.file("reef", &c, &[]);
    d.hands_in(p.clone()).await.unwrap();
    let body = d.body();
    assert!(body.contains("more, in the report"), "{body}");
    let at = |d: &Desk| {
        let book = Book::read(&d.r.core.store).unwrap();
        book.handed.last().unwrap().offered.report.clone()
    };
    let (first, kept) = (at(&d), std::fs::read_to_string(at(&d)).unwrap());
    assert!(kept.starts_with("# The whole story"));
    for n in 0..15 {
        assert!(kept.contains(&format!("holds_{n}")), "{n}: {kept}");
    }
    owner_presses(&d.r.core, &d.card().correlation_id).unwrap();
    let other = SelfHandInParams {
        report: "another story".into(),
        ..p
    };
    assert!(d.hands_in(other).await.unwrap_err().contains("said yes to"));
    assert_eq!(std::fs::read_to_string(first).unwrap(), kept);
}

/// An install whose key the project's list does not name puts nothing before anybody.
#[tokio::test]
async fn an_install_that_is_no_signer_takes_nothing_in() {
    let d = desk_with(SelfInstall::Off, false);
    let c = d.builds("plain", &[("sails.txt", "trimmed\n")]);
    let e = d.hands_in(d.file("plain", &c, &[])).await.unwrap_err();
    assert!(e.contains("list of signers"), "{e}");
}

/// Another commit by the same name: the card that waited is taken back, and a press on it does nothing. Once he said yes, that
/// one is merged first.
#[tokio::test]
async fn a_branch_that_moved_is_asked_again() {
    let d = desk();
    let (_, old) = d.guarded().await;
    let main = d.main();
    let c = d.writes(&[("more.txt", "more\n")], "more");
    d.hands_in(d.file("reef", &c, &[LIMITS])).await.unwrap();
    let new = d.card();
    assert_ne!(old.correlation_id, new.correlation_id);
    assert!(
        owner_presses(&d.r.core, &old.correlation_id).is_err(),
        "the old card is over"
    );
    d.pass().await;
    assert_eq!(d.main(), main);
    owner_presses(&d.r.core, &new.correlation_id).unwrap();
    let later = d.writes(&[("more.txt", "and more\n")], "and more");
    let e = d
        .hands_in(d.file("reef", &later, &[LIMITS]))
        .await
        .unwrap_err();
    assert!(e.contains("he said yes to"), "{e}");
    d.pass().await;
    assert_eq!(git(&d.r.f.upstream, &["rev-parse", "main^2"]), c);
}

/// Main moved in the same guarded file, and the two fit: main is merged in by itself, and one new card asks about what the two
/// make together, since his press named the commit before.
#[tokio::test]
async fn a_guarded_file_that_main_changed_after_the_yes_is_asked_about_as_the_two_make_it() {
    for (path, his, theirs) in [
        (
            LIMITS,
            "crates/demo/src/big.rs 3200 it is long\n\n\n\n\n\nb 2700 x\n",
            "crates/demo/src/big.rs 3000 it is long\n\n\n\n\n\nb 2600 x\n",
        ),
        (PLACES, "First\n\n\n\n\n\nlast\n", "first\n\n\n\n\n\nLast\n"),
    ] {
        let d = desk();
        let long = "crates/demo/src/big.rs 3000 it is long\n\n\n\n\n\nb 2700 x\n";
        d.main_has(&[(LIMITS, long)]);
        let c = d.builds("reef", &[(path, his)]);
        let worded: &[&str] = if path == LIMITS { &[LIMITS] } else { &[] };
        d.hands_in(d.file("reef", &c, worded)).await.unwrap();
        let first = d.card().correlation_id;
        owner_presses(&d.r.core, &first).unwrap();
        let main = d.main_has(&[(path, theirs)]);
        for _ in 0..3 {
            d.pass().await;
        }
        assert_eq!(d.main(), main, "{path}: his press named the commit before");
        let card = d.card();
        assert_ne!(card.correlation_id, first);
        let told = card.preview.clone().unwrap().body;
        assert!(
            told.contains("merged in cleanly, with no new review"),
            "{told}"
        );
        owner_presses(&d.r.core, &card.correlation_id).unwrap();
        d.pass().await;
        assert!(
            matches!(d.step(), Step::Merged(_)),
            "{path}: {:?}",
            d.step()
        );
        let up = |rev: &str| git(&d.r.f.upstream, &["rev-parse", rev]);
        assert_eq!((up("main^2^1"), up("main^2^2")), (c, main), "{path}");
    }
}

/// Main moves elsewhere: it is merged on main of now, and the commit is still the one he pressed for.
#[tokio::test]
async fn main_that_moved_elsewhere_costs_no_second_press() {
    let d = desk();
    let (c, card) = d.guarded().await;
    owner_presses(&d.r.core, &card.correlation_id).unwrap();
    let main = d.main_has(&[("other.txt", "other\n")]);
    d.pass().await;
    assert_eq!(git(&d.r.f.upstream, &["rev-parse", "main^1"]), main);
    assert_eq!(git(&d.r.f.upstream, &["rev-parse", "main^2"]), c);
}

/// A red gate, and his no: main stays, and each is said.
#[tokio::test]
async fn a_red_gate_and_a_no_leave_main_as_it_is() {
    let d = desk();
    let main = d.main();
    let c = d.builds("red", &[("broken.txt", "x\n")]);
    d.hands_in(d.file("red", &c, &[])).await.unwrap();
    owner_presses(&d.r.core, &d.card().correlation_id).unwrap();
    d.pass().await;
    assert!(matches!(d.step(), Step::Refused(_)), "{:?}", d.step());
    let c = d.builds("no", &[("sails.txt", "x\n")]);
    d.hands_in(d.file("no", &c, &[])).await.unwrap();
    let id = d.card().correlation_id;
    d.r.core
        .confirm_action(&id, false, None, owner_in_dm())
        .unwrap();
    d.pass().await;
    assert_eq!(d.step(), Step::No);
    d.pass().await;
    assert_eq!(d.main(), main);
}

/// Theseus stopped between the push and its row: the merge is found on main, written once, and nothing is merged twice.
#[tokio::test]
async fn a_stop_after_the_push_is_found_for_what_it_is() {
    let d = desk();
    let (_, card) = d.guarded().await;
    owner_presses(&d.r.core, &card.correlation_id).unwrap();
    d.pass().await;
    let merge = d.main();
    Book::update(&d.r.core.store, vec![], |b| b.handed[0].step = Step::Agreed).unwrap();
    d.pass().await;
    assert_eq!(d.main(), merge);
    assert_eq!(d.step(), Step::Merged(merge));
    let rows: Vec<Value> = d.r.rows("self.joined");
    assert_eq!(rows.len(), 1, "{rows:?}");
}

/// Each guarded branch has a card of its own in his DM, whole and with its question's own words, at once and whatever `dm_cards` says:
/// in a post for several, or a post of one line, there would be nothing to press.
#[tokio::test]
async fn each_guarded_card_is_posted_by_itself_at_once() {
    for dm_cards in [true, false] {
        let d = desk_of(|c| c.notify.dm_cards = dm_cards, true);
        d.r.core.bind_places(vec![crate::places::BoundPlace {
            target: "discord:dm:42".into(),
            name: "DM @owner".into(),
            private: true,
            ..Default::default()
        }]);
        let limit = |n: u32| format!("crates/demo/src/big.rs {n} it is long\n");
        for (name, n) in [("reef", 3200), ("tack", 3300)] {
            let c = d.builds(name, &[(LIMITS, limit(n).as_str())]);
            d.hands_in(d.file(name, &c, &[LIMITS])).await.unwrap();
        }
        let now = theseus_protocol::now_unix_ms();
        assert_eq!(d.r.core.escalate_questions(now), 2);
        let posts: Vec<Value> = (d.r.core.outbox)
            .open_for(crate::outbox::OPERATOR_TARGET)
            .iter()
            .map(|a| crate::outbox::body_of(a).clone())
            .filter(|b| b["kind"] == crate::needs_you::KIND)
            .collect();
        assert_eq!(posts.len(), 2, "{posts:#?}");
        let mut asked: Vec<&str> = posts
            .iter()
            .filter_map(|p| p["question"].as_str())
            .collect();
        asked.sort_unstable();
        asked.dedup();
        assert_eq!(asked.len(), 2, "each its own");
        for p in &posts {
            assert!(p["questions"].is_null() && p["press_alone"] == true, "{p}");
            let whole = p["settings"]["detail"].as_str().unwrap();
            assert!(whole.contains("a ceiling raised"), "{whole}");
            assert!(
                !p["text"].as_str().unwrap().contains("theseus answer"),
                "{p}"
            );
        }
        let silent = posts.iter().filter(|p| p["silent"] == true).count();
        assert_eq!(silent, 1, "one of them pings");
        assert_eq!(d.r.core.escalate_questions(now + 1), 0, "once");
    }
}

/// KEY (build 318): a card of Theseus's own that touches nothing guarded is on Discord at once too, with a screen of Theseus open.
/// That any other question waits for the screen is `tests_m3::ask::a_question_with_a_screen_open_waits_five_minutes`.
#[tokio::test]
async fn a_plain_card_of_theseuss_own_is_posted_at_once_with_a_screen_open() {
    for dm_cards in [true, false] {
        let d = desk_of(|c| c.notify.dm_cards = dm_cards, true);
        let core = &d.r.core;
        core.bind_places(vec![crate::places::BoundPlace {
            target: "discord:dm:42".into(),
            name: "DM @owner".into(),
            private: true,
            ..Default::default()
        }]);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        (core.bus).watch_work("screen", tx, crate::push::WorkScope::default(), true);
        assert_eq!(core.bus.interactive_watchers(), 1);
        let c = d.builds("plain", &[("sails.txt", "trimmed\n")]);
        d.hands_in(d.file("plain", &c, &[])).await.unwrap();
        let asked = core.confirm_list().unwrap().remove(0);
        assert_eq!(asked.tool, theseus_protocol::work::ask::OWN_CARD);
        assert_eq!(asked.input["protected"], "", "nothing guarded");
        let now = theseus_protocol::now_unix_ms();
        assert_eq!(core.escalate_questions(now), 1);
        let posts: Vec<Value> = (core.outbox.open_for(crate::outbox::OPERATOR_TARGET).iter())
            .map(|a| crate::outbox::body_of(a).clone())
            .filter(|b| b["kind"] == crate::needs_you::KIND)
            .collect();
        assert_eq!(posts.len(), 1, "{posts:#?}");
        assert_eq!(posts[0]["question"], asked.correlation_id.as_str());
        assert_eq!(posts[0]["press_alone"], false, "a yes counts on a page too");
        // A card of its own, whatever `dm_cards` says: a post of one line has nothing to press.
        assert!(
            posts[0]["card"].is_object() && posts[0]["questions"].is_null(),
            "{posts:#?}"
        );
        assert_eq!(core.escalate_questions(now + 3_600_000), 0, "once");
    }
}

/// A yes in words is no press, in his own DM too, and whoever gives it in his name is told where it counts: no terminal is named.
#[tokio::test]
async fn a_yes_in_words_is_refused_with_the_one_place_it_counts() {
    let d = desk();
    let (_, card) = d.guarded().await;
    let core = &d.r.core;
    let why = core
        .answer_plain_act(&card, "yes", None, owner_in_dm())
        .unwrap_err();
    assert!(
        why.contains("own press of Approve on its card") && !why.contains("theseus answer"),
        "{why}"
    );
    let typed = crate::rpc::Rides {
        typed: true,
        ..Default::default()
    };
    let e = core.confirm_action_with(&card.correlation_id, true, None, owner_in_dm(), typed);
    let e = format!("{:#}", e.unwrap_err());
    assert!(e.contains(NOT_THE_PRESS), "{e}");
    assert_eq!(cards(core).len(), 1, "it waits still");
}

//! Nothing of the self loop reaches the remote without the owner's yes (issue 53). The join asks one card for the
//! commit it would send and parks; his yes sends that commit and only it, on a branch and then into main (issue 172);
//! his no holds it; no answer waits, across passes and a restart. What reached the remote is read twice: git's own trace
//! of every command the loop ran (`GIT_TRACE`), and a `pre-receive` hook on the remote that writes down every ref it is
//! sent. The remote here is a folder, so there is no pull request: `contribute::tests_ours` has the road with one.

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::Value;
use theseus_protocol::rsi::SelfMode;

use super::contribute::card::{Stands, ACK};
use super::contribute::PHASE;
use super::tests::{git, rig, Rig, PROVED, SONNET};
use super::Seams;
use crate::fact::rsi_pr::SelfBranchBuilt;
use crate::Core;

/// Where the loop's git commands and the remote's received refs are written.
struct Watched {
    trace: PathBuf,
    received: PathBuf,
}

/// Watch what `core`'s git commands do and what the rig's remote receives.
fn watch(r: &Rig, core: &Core) -> Watched {
    let root = r.f.upstream.parent().unwrap().to_path_buf();
    let (trace, received) = (root.join("git-trace.log"), root.join("received.log"));
    let hook = r.f.upstream.join("hooks").join("pre-receive");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(
        &hook,
        format!("#!/bin/sh\ncat >> '{}'\n", received.display()),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut env = crate::rsi::tests_tree::hermetic();
    env.push(("GIT_TRACE".into(), trace.clone().into()));
    core.tools.self_pr.set_env(env);
    Watched { trace, received }
}

impl Watched {
    /// Every git command traced that sends to a remote: a push, or the receive end it runs.
    fn sends(&self) -> Vec<String> {
        let text = std::fs::read_to_string(&self.trace).unwrap_or_default();
        text.lines()
            .filter(|l| l.contains("trace: "))
            .filter(|l| {
                l.contains(" push ") || l.contains("receive-pack") || l.contains("send-pack")
            })
            .map(str::to_string)
            .collect()
    }

    /// Every ref update the remote received, one `old new ref` a line.
    fn received(&self) -> Vec<String> {
        let text = std::fs::read_to_string(&self.received).unwrap_or_default();
        text.lines().map(str::to_string).collect()
    }

    /// Whether the trace saw the loop's git at all (so an empty `sends` is not an empty trace).
    fn traced(&self) -> bool {
        std::fs::read_to_string(&self.trace).is_ok_and(|t| t.contains("trace: "))
    }
}

/// The owner's Discord id in the join's rig (`tests::rig_on` names him in `[places] owner`).
pub(crate) const OWNER: u64 = 4_100_000_000_000_000_301;

/// The owner, pressing a card in his DM.
pub(crate) fn owner_in_dm() -> crate::approval::Answerer {
    crate::approval::Answerer {
        label: format!("discord:{OWNER}"),
        surface: crate::approval::Surface::Discord,
        discord: Some(theseus_protocol::DiscordOrigin {
            user_id: OWNER.to_string(),
            channel_id: (OWNER + 1).to_string(),
            guild_id: None,
        }),
        agent: None,
    }
}

/// The owner's press of Approve on the card `question` in his DM, with the code his app shows: what a card that names
/// guarded code takes. A card that asks for none takes it as a plain press.
pub(crate) fn owner_presses(
    core: &Core,
    question: &str,
) -> anyhow::Result<theseus_protocol::ActionConfirmResult> {
    let secret = core.proofs.enrol_stand_in();
    let code = crate::owner_proof::Proofs::stand_in_code(&secret, 0);
    owner_presses_with(core, question, &code)
}

/// The same with the code `code`.
pub(crate) fn owner_presses_with(
    core: &Core,
    question: &str,
    code: &str,
) -> anyhow::Result<theseus_protocol::ActionConfirmResult> {
    let code = theseus_protocol::owner_proof::ProofCode::new(code);
    let rides = crate::rpc::Rides {
        code: Some(&code),
        ..Default::default()
    };
    core.confirm_action_with(question, true, None, owner_in_dm(), rides)
}

/// The owner's yes to every publish card waiting on `core`: what a test that is about something else does where
/// the join now waits for him. A card that names nothing protected is answered as the CLI answers; one that names
/// something is pressed in his DM, the only yes it takes (issue 111). How many it answered.
pub(crate) fn owner_says_yes(core: &Core) -> usize {
    let waiting = cards(core);
    for c in &waiting {
        let protected = c.input["protected"].as_str().is_some_and(|t| !t.is_empty());
        match protected {
            true => owner_presses(core, &c.correlation_id),
            false => core.confirm_action(&c.correlation_id, true, None, "cli"),
        }
        .unwrap();
    }
    waiting.len()
}

/// A join pass as a test about something else needs it: when the pass parks on the owner's card, the owner says
/// yes and the pass runs once more. What the two did, as one pass: the reviews of both, the second's joins and parks,
/// and the stops of both but the first's wait for the card.
pub(crate) trait PassYes {
    async fn self_join_pass_yes(&self, seams: &Seams) -> anyhow::Result<super::Pass>;
}

impl PassYes for Arc<Core> {
    async fn self_join_pass_yes(&self, seams: &Seams) -> anyhow::Result<super::Pass> {
        let mut first = self.self_join_pass(seams).await?;
        if first.parked.is_empty() {
            return Ok(first);
        }
        owner_says_yes(self);
        let second = self.self_join_pass(seams).await?;
        first.reviewed.extend(second.reviewed);
        first.joined = second.joined;
        first.stopped.retain(|(_, phase)| phase != PHASE);
        first.stopped.extend(second.stopped);
        first.parked = second.parked;
        Ok(first)
    }
}

fn seams(r: &Rig) -> Seams {
    Seams {
        reviewer: Arc::new(super::review::CheckTurn),
        ..r.seams()
    }
}

/// The publish cards waiting on `core`.
pub(crate) fn cards(core: &Core) -> Vec<theseus_protocol::ConfirmRequest> {
    core.confirm_list()
        .unwrap()
        .into_iter()
        .filter(|c| c.tool == ACK)
        .collect()
}

/// The commit a card would send, and the branch it goes to.
fn sending(card: &theseus_protocol::ConfirmRequest) -> (String, String) {
    let s = &card.input["what"]["sending"];
    let text = |k: &str| s[k].as_str().unwrap().to_string();
    (text("commit"), text("branch"))
}

/// The remote's branches.
fn remote_heads(r: &Rig) -> String {
    git(
        &r.f.upstream,
        &["for-each-ref", "--format=%(refname)", "refs/heads/"],
    )
}

fn publish_stops(r: &Rig) -> Vec<Value> {
    (r.rows_all("self.join.stopped").into_iter())
        .filter(|d| d["phase"] == PHASE)
        .collect()
}

/// The join parks on one card for the head and sends nothing before the owner's yes: not on the first pass, not on
/// a second. The card names the change and the command that prints all of it.
#[tokio::test]
async fn the_join_parks_on_one_card_and_sends_nothing_before_the_yes() {
    let r = rig(SelfMode::Act);
    let w = watch(&r, &r.core);
    let (branch, head) = r.seed("trim-the-sails", PROVED, SONNET);
    let base = r.upstream_main();
    let seams = seams(&r);
    for n in 1..=2 {
        let pass = r.core.self_join_pass(&seams).await.unwrap();
        assert!(pass.joined.is_empty(), "pass {n}: {pass:?}");
        assert_eq!(
            pass.parked,
            [(branch.clone(), head.clone())],
            "pass {n}: {pass:?}"
        );
        assert_eq!(cards(&r.core).len(), 1, "pass {n}: one card");
        assert_eq!(r.upstream_main(), base, "pass {n}: main at the remote");
        assert_eq!(
            remote_heads(&r),
            "refs/heads/main",
            "pass {n}: no branch at the remote"
        );
    }
    assert!(w.traced(), "the loop's git was traced");
    assert_eq!(
        w.sends(),
        Vec::<String>::new(),
        "no git command sent anything"
    );
    assert_eq!(
        w.received(),
        Vec::<String>::new(),
        "the remote received nothing"
    );
    assert_eq!(publish_stops(&r).len(), 1, "asked once");
    let card = &cards(&r.core)[0];
    let (commit, at) = sending(card);
    for want in [
        "Trim the sails before the wind.",
        at.as_str(),
        &commit[..12],
        "Size: 2 file(s)",
        "What is sent is exactly this, and nothing else.",
        "+test -f fix.txt",
        "This answer is for this commit only.",
    ] {
        assert!(card.reason.contains(want), "{want}: {}", card.reason);
    }
    assert!(!card.needs_proof, "the card alone: no authenticator code");
    assert!(card.grant_offer.is_none(), "and no button for always");
    for own in [branch.as_str(), head.as_str()] {
        assert!(
            !card.reason.contains(own),
            "{own} is the loop's own: {}",
            card.reason
        );
    }
}

/// The owner's yes sends that commit and only it: its branch, then main holding it, then the branch goes.
#[tokio::test]
async fn a_yes_publishes_that_head_and_only_that_head() {
    let r = rig(SelfMode::Act);
    let w = watch(&r, &r.core);
    let (branch, head) = r.seed("trim-the-sails", PROVED, SONNET);
    let base = r.upstream_main();
    let seams = seams(&r);
    r.core.self_join_pass(&seams).await.unwrap();
    let card = cards(&r.core).pop().expect("the card");
    let (commit, at) = sending(&card);
    let q = card.correlation_id;
    r.core.confirm_action(&q, true, None, "cli").unwrap();
    assert!(matches!(
        r.core.contribute_stands(&q).unwrap(),
        Stands::Yes(_)
    ));
    assert_eq!(
        w.received(),
        Vec::<String>::new(),
        "the answer sends nothing itself"
    );
    let pass = r.core.self_join_pass(&seams).await.unwrap();
    let merge = r.upstream_main();
    assert_eq!(pass.joined, [(branch.clone(), merge.clone())], "{pass:?}");
    let parents = git(&r.f.upstream, &["rev-list", "--parents", "-n", "1", &merge]);
    assert_eq!(parents, format!("{merge} {base} {commit}"));
    let trees = |c: &str| git(&r.f.place.repo, &["rev-parse", &format!("{c}^{{tree}}")]);
    assert_eq!(trees(&commit), trees(&head), "it holds what was reviewed");
    assert_eq!(remote_heads(&r), "refs/heads/main", "the branch went again");
    let got = w.received();
    let none = "0".repeat(40);
    assert_eq!(got.len(), 3, "{got:?}");
    assert_eq!(got[0], format!("{none} {commit} refs/heads/{at}"));
    assert_eq!(got[1], format!("{base} {merge} refs/heads/main"));
    assert_eq!(got[2], format!("{commit} {none} refs/heads/{at}"));
    let pushes: Vec<String> = (w.sends().into_iter())
        .filter(|l| l.contains(" push "))
        .collect();
    assert_eq!(pushes.len(), 3, "{pushes:?}");
    assert!(
        pushes[1].contains(&format!("{merge}:refs/heads/main")),
        "{pushes:?}"
    );
    assert!(cards(&r.core).is_empty(), "the card is answered");
}

/// A yes is for the head it was asked about. Here the join meets a new head of the branch (the old one held, so
/// the join cannot take it; in the loop today a head with a card is never replaced on its branch, since a fix comes
/// before the card): the old yes does not count, a new card asks for the new head, and nothing is sent.
#[tokio::test]
async fn a_moved_head_voids_the_yes() {
    let r = rig(SelfMode::Act);
    let w = watch(&r, &r.core);
    let (branch, head) = r.seed("trim-the-sails", PROVED, SONNET);
    let base = r.upstream_main();
    let seams = seams(&r);
    r.core.self_join_pass(&seams).await.unwrap();
    let q = cards(&r.core).pop().expect("the card").correlation_id;
    r.core.confirm_action(&q, true, None, "cli").unwrap();
    // The branch moves on: a commit more, built green, as a later attempt leaves it.
    let wt = r.f.upstream.parent().unwrap().join("moved");
    let repo = &r.f.place.repo;
    git(
        repo,
        &["worktree", "add", "-q", wt.to_str().unwrap(), &branch],
    );
    std::fs::write(wt.join("more.txt"), "more\n").unwrap();
    git(&wt, &["add", "-A"]);
    git(&wt, &["commit", "-q", "-m", "self: more (trim-the-sails)"]);
    let moved = git(&wt, &["rev-parse", "HEAD"]);
    git(
        repo,
        &["worktree", "remove", "--force", wt.to_str().unwrap()],
    );
    let report =
        (r.f.place
            .reports()
            .join(format!("{}.md", branch.replace('/', "-"))))
        .to_string_lossy()
        .into_owned();
    let mut builder =
        crate::session::SessionRecord::new(theseus_protocol::SessionKind::Conversation, None);
    builder.last_target = Some(crate::session::TargetRef {
        profile: "builder".into(),
        provider: "anthropic".into(),
        model: SONNET.into(),
    });
    r.core
        .store
        .put_session(&builder.session_id, &builder)
        .unwrap();
    r.core
        .rec(Some(&builder.session_id))
        .record(&SelfBranchBuilt {
            lines: None,
            item: "trim-the-sails",
            issue: "theseus-sail1",
            branch: &branch,
            head: Some(&moved),
            gate: "green",
            report: Some(&report),
            cost_usd: 1.0,
            stopped_at: None,
            why: "Trim the sails before the wind.",
            numbers: Value::Null,
        });
    assert_ne!(moved, head);
    r.core
        .rec(None)
        .record(&crate::fact::rsi_join::SelfJoinStopped {
            branch: branch.clone(),
            head: head.clone(),
            phase: "keel".into(),
            why: "the old head is held".into(),
            numbers: serde_json::json!({"held": true}),
        });
    let pass = r.core.self_join_pass(&seams).await.unwrap();
    assert!(pass.joined.is_empty(), "{pass:?}");
    assert_eq!(pass.parked, [(branch.clone(), moved.clone())], "{pass:?}");
    assert_eq!(r.upstream_main(), base);
    assert_eq!(w.received(), Vec::<String>::new());
    let waiting = cards(&r.core);
    assert_eq!(waiting.len(), 1, "one card, for the new head");
    assert_eq!(waiting[0].input["head"], moved.as_str());
    assert!(waiting[0].reason.contains("+more"), "{}", waiting[0].reason);
    assert_ne!(waiting[0].correlation_id, q);
}

/// The owner's no holds the head: nothing is sent, and nothing asks again, on the next pass or after a restart.
#[tokio::test]
async fn a_no_holds_and_is_never_asked_again() {
    let r = rig(SelfMode::Act);
    let w = watch(&r, &r.core);
    let (branch, head) = r.seed("trim-the-sails", PROVED, SONNET);
    let base = r.upstream_main();
    let seams = seams(&r);
    r.core.self_join_pass(&seams).await.unwrap();
    let q = cards(&r.core).pop().expect("the card").correlation_id;
    r.core
        .confirm_action(&q, false, Some("not this one"), "cli")
        .unwrap();
    assert_eq!(r.core.contribute_stands(&q).unwrap(), Stands::No);
    let held: Vec<Value> = (publish_stops(&r).into_iter())
        .filter(|d| d["numbers"]["held"] == true)
        .collect();
    assert_eq!(held.len(), 1, "{held:?}");
    assert_eq!(
        (held[0]["branch"].as_str(), held[0]["head"].as_str()),
        (Some(branch.as_str()), Some(head.as_str()))
    );
    let again = r.core.self_join_pass(&seams).await.unwrap();
    assert!(
        again.joined.is_empty() && again.parked.is_empty(),
        "{again:?}"
    );
    assert!(cards(&r.core).is_empty(), "no new card");
    let core = r.restarted();
    let w2 = watch(&r, &core);
    let after = core.self_join_pass(&seams).await.unwrap();
    assert!(
        after.joined.is_empty() && after.parked.is_empty() && after.reviewed.is_empty(),
        "{after:?}"
    );
    assert!(cards(&core).is_empty(), "no new card after a restart");
    assert_eq!(publish_stops(&r).len(), 2, "the one ask and the one no");
    assert_eq!(r.upstream_main(), base);
    assert_eq!((w.received(), w2.received()), (vec![], vec![]));
}

/// No answer waits: the questions' expiry passes over the card, and after a restart the same card is the one that
/// waits, nothing is sent, and the owner's yes on the new core still publishes.
#[tokio::test]
async fn no_answer_survives_a_restart_and_still_sends_nothing() {
    let r = rig(SelfMode::Act);
    let w = watch(&r, &r.core);
    let (branch, head) = r.seed("trim-the-sails", PROVED, SONNET);
    let base = r.upstream_main();
    let seams = seams(&r);
    r.core.self_join_pass(&seams).await.unwrap();
    let q = cards(&r.core).pop().expect("the card").correlation_id;
    assert_eq!(
        r.core.expire_questions(u64::MAX / 2),
        0,
        "nothing expires it"
    );
    assert_eq!(r.core.contribute_stands(&q).unwrap(), Stands::Waiting);
    let core = r.restarted();
    let w2 = watch(&r, &core);
    let pass = core.self_join_pass(&seams).await.unwrap();
    assert_eq!(pass.parked, [(branch.clone(), head.clone())], "{pass:?}");
    let waiting = cards(&core);
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].correlation_id, q, "the same card, not a new one");
    assert_eq!(r.upstream_main(), base);
    assert_eq!((w.received(), w2.received()), (vec![], vec![]));
    core.confirm_action(&q, true, None, "cli").unwrap();
    let pass = core.self_join_pass(&seams).await.unwrap();
    assert_eq!(pass.joined.len(), 1, "{pass:?}");
    let mains = |l: &&String| l.ends_with("refs/heads/main");
    assert_eq!(w2.received().iter().filter(mains).count(), 1);
}

/// While one join waits for the owner, the pass goes on: a second accepted branch is reviewed, and does not join
/// before the first (one join a pass, oldest first).
#[tokio::test]
async fn another_branch_is_reviewed_while_a_join_is_parked() {
    let r = rig(SelfMode::Act);
    let w = watch(&r, &r.core);
    let (first, head) = r.seed("trim-the-sails", PROVED, SONNET);
    let (second, _) = r.seed(
        "reef-the-main",
        &[
            ("reef.txt", "reefed\n"),
            ("tests/reef.sh", "test -f reef.txt\n"),
        ],
        SONNET,
    );
    let seams = seams(&r);
    let pass = r.core.self_join_pass(&seams).await.unwrap();
    assert_eq!(pass.parked, [(first.clone(), head)], "{pass:?}");
    let reviewed: Vec<&str> = pass.reviewed.iter().map(|(b, _)| b.as_str()).collect();
    assert_eq!(reviewed, [first.as_str(), second.as_str()], "{pass:?}");
    assert!(pass.joined.is_empty(), "{pass:?}");
    assert_eq!(
        cards(&r.core).len(),
        1,
        "the second waits behind the first, unasked"
    );
    assert_eq!(w.received(), Vec::<String>::new());
}

/// An agent's process is not the owner: its yes is refused and the card still waits.
#[tokio::test]
async fn an_agents_yes_is_refused() {
    let r = rig(SelfMode::Act);
    r.seed("trim-the-sails", PROVED, SONNET);
    let seams = seams(&r);
    r.core.self_join_pass(&seams).await.unwrap();
    let q = cards(&r.core).pop().expect("the card").correlation_id;
    let mut agent = crate::approval::Answerer::from("cli");
    agent.agent = Some("sess-agent".into());
    let e = r.core.confirm_action(&q, true, None, agent).unwrap_err();
    assert!(format!("{e:#}").contains("only the owner"), "{e:#}");
    assert_eq!(r.core.contribute_stands(&q).unwrap(), Stands::Waiting);
}

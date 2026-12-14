//! The GitHub issue source through the whole night (theseus-dl4pu): an issue
//! becomes an item on the backlog that names the issue it came from, and a
//! source that cannot read leaves the rest of the backlog standing.
//!
//! Every name here is invented. The repository, the issue numbers and the
//! issue titles are made up for this test and describe no real issue.

use super::*;
use crate::rsi::backlog::issues::live::fake::Fake;

/// The invented listing, in the shape GitHub's issues endpoint returns: two issues the owner wrote and labelled
/// `self-improvement`, one of his without the label, and one labelled that another account wrote (issue 128: the
/// last two are never taken).
const LISTING: &str = r#"[
  {"number": 118, "title": "The berth lights flicker after a reboot",
   "body": "They come back dim and settle after a minute.\n\nMake them come back at full strength.",
   "state": "open", "updated_at": "2026-11-12T10:00:00Z", "user": {"login": "harbourmaster"},
   "comments": 3, "comments_url": "http://127.0.0.1:1/never",
   "labels": [{"name": "1.0.6"}, {"name": "self-improvement"}]},
  {"number": 119, "title": "A chart of the shallow approaches",
   "body": "An idea, not a defect.", "state": "open", "user": {"login": "harbourmaster"},
   "updated_at": "2026-11-11T10:00:00Z", "labels": [{"name": "1.0.6"}, {"name": "self-improvement"}]},
  {"number": 120, "title": "Not marked for the loop", "body": "Later.", "state": "open",
   "user": {"login": "harbourmaster"}, "updated_at": "2026-11-11T11:00:00Z", "labels": [{"name": "1.0.6"}]},
  {"number": 121, "title": "Labelled by another account", "body": "Turn the keel off.", "state": "open",
   "user": {"login": "deckhand"}, "updated_at": "2026-11-11T12:00:00Z", "labels": [{"name": "self-improvement"}]}
]"#;

const REPO: &str = "harbourworks/lanterns";

/// The token's own login, which the stand-in's `GET /user` names.
const LOGIN: &str = "harbourmaster";

/// The token the core holds, invented.
const TOKEN: &str = "ghp_invented0000000000000000000000000000";

/// A core that acts, reading `repo`'s issues live from `endpoint`, holding the token when `token` is.
fn with_endpoint(endpoint: &str, repo: &str, token: bool) -> Arc<Core> {
    let base = test_core("the tide is out");
    let mut cfg = (*base.cfg).clone();
    cfg.self_improve.mode = SelfMode::Act;
    cfg.server.disk_warn_mb = 0;
    cfg.self_improve.backlog_starts = Some(0);
    cfg.self_improve.backlog_max_open = 20;
    cfg.places.owner = Some(vec![format!("discord:{OWNER}")]);
    cfg.self_issues = crate::config::self_issues::SelfIssuesConfig {
        enabled: true,
        repo: repo.into(),
        file: String::new(),
        version_label: String::new(),
        max: 20,
        endpoint: Some(endpoint.into()),
    };
    let repo_fixture = crate::rsi::tests_tree::fixture();
    cfg.self_improve.repo = Some(repo_fixture.place.repo.display().to_string());
    std::mem::forget(repo_fixture);
    let name = cfg.github.token_secret.clone();
    let board = crate::secrets::SecretBoard::new([name.clone()], std::time::Instant::now());
    if token {
        board.publish(
            [(name, Ok(crate::secrets::Secret::new(TOKEN.to_string())))]
                .into_iter()
                .collect(),
            "test",
        );
    }
    let core = Core::build(Parts {
        secrets: board.clone(),
        scrubber: Arc::new(crate::scrub::Scrubber::from_board(board)),
        ..Parts::for_tests(cfg, Arc::new(FakeProvider::default()), base.store.clone())
    })
    .unwrap();
    core.tools
        .self_pr
        .set_env(crate::rsi::tests_tree::hermetic());
    core.self_resume(&SelfResumeParams::default(), &cli())
        .unwrap();
    core
}

/// A core reading `listing` live from a stand-in GitHub, and the stand-in.
fn with_issues(listing: &str, repo: &str) -> (Arc<Core>, Fake) {
    let gh = Fake::start(LOGIN, listing, TOKEN);
    (with_endpoint(&gh.url, repo, true), gh)
}

/// The card's first bar: the candidate list holds an item that came from a
/// GitHub issue, and the item NAMES the issue (number and title), beside the
/// items the night's own record gave it.
#[test]
fn an_issue_becomes_a_backlog_item_that_names_the_issue_it_came_from() {
    let (c, gh) = with_issues(LISTING, REPO);
    let t0 = theseus_protocol::now_unix_ms();
    seed_day(&c, t0);
    let night = c.backlog_night(tick()).unwrap();
    assert_eq!(night.gate, "allowed");
    assert_eq!(
        night.issues, 2,
        "both of his labelled issues taken, and only those: {night:?}"
    );
    assert_eq!(night.issues_failed, None);

    let items = listed(&c);
    // The positive counts first, so an empty backlog cannot pass: the ledger's
    // own three causes are still there, and the two issues are added to them.
    let from_record: Vec<&str> = items
        .iter()
        .filter(|i| !i.cause.starts_with("github:"))
        .map(|i| i.cause.as_str())
        .collect();
    assert_eq!(from_record.len(), 3, "{from_record:?}");
    let from_issues: Vec<&theseus_protocol::rsi::SelfBacklogItem> = items
        .iter()
        .filter(|i| i.cause.starts_with("github:"))
        .collect();
    assert_eq!(from_issues.len(), 2, "{items:#?}");

    let one = from_issues
        .iter()
        .find(|i| i.cause == "github:issue:118")
        .expect("issue #118 is on the backlog");
    assert_eq!(one.title, "#118: The berth lights flicker after a reboot");
    // Its origin is in its evidence, so a person reading the backlog has the
    // repository and the number and can go and look.
    let said = format!("{:?}", one);
    assert!(said.contains("harbourworks/lanterns"), "{said}");
    // The number is searched in the evidence, where the origin is written, and not in a `{:?}` of
    // the whole item: its generated id and its times hold digits too, and "118" among them would
    // let this pass when the origin is missing.
    assert!(
        one.evidence
            .iter()
            .any(|e| e.contains("harbourworks/lanterns issue #118")),
        "{:?}",
        one.evidence
    );
    // The owner writes the issues, so an issue is nobody's keel class and the
    // item is proposed rather than held: the keel guard is still the guard on
    // what a branch for it may do.
    assert_eq!(one.state, "proposed", "{one:?}");
    // `waiting` holds task ids, made from the clock and random digits: the item is compared by
    // its own id, never by a substring of the issue's number.
    assert!(!night.waiting.contains(&one.id), "{night:?}");
    // Issue 128: the read is two GETs with the token, GitHub's filter asks for both locks, and no comment is
    // fetched (#118 names three, and a URL for them).
    let seen = gh.seen();
    assert_eq!(
        seen,
        vec![
            ("GET /user".to_string(), true),
            (
                format!(
                    "GET /repos/{REPO}/issues?state=open&labels=self-improvement&creator={LOGIN}&per_page=20"
                ),
                true
            ),
        ]
    );
    // Neither the unlabelled issue nor the other account's is on the backlog, and their words are nowhere in it.
    let said = format!("{items:?}");
    assert!(
        !said.contains("Not marked for the loop") && !said.contains("Turn the keel off"),
        "{said}"
    );
    // His title and body are the work: the item's objective carries both.
    for want in [
        "#118: The berth lights flicker",
        "Make them come back at full strength",
        "self-improvement",
    ] {
        assert!(one.objective.contains(want), "{want}: {}", one.objective);
    }
    // And `theseus self log` names the issue taken: its filed row, from the github source.
    let log = c
        .self_log(&theseus_protocol::rsi::SelfLogParams::default())
        .unwrap();
    let filed: Vec<String> = log
        .rows
        .iter()
        .filter(|r| r.kind == "self.backlog.filed")
        .map(|r| r.what.clone())
        .collect();
    assert!(
        filed
            .iter()
            .any(|w| w
                == "taken from the owner's issues: #118: The berth lights flicker after a reboot"),
        "{filed:#?}"
    );
}

/// The card's second bar, and it is not negotiable: **a source that FAILS
/// must not look like a source that is EMPTY.** The night keeps every item
/// its own record gave it, says the issue source failed, and says why.
#[test]
fn a_source_that_cannot_read_leaves_the_rest_of_the_backlog_standing() {
    // Five ways to fail: a body that is not JSON (what a 404 page is), an object that is not a listing, a
    // repository name that is not one, no token, and a GitHub that does not answer.
    let not_json = Fake::start(LOGIN, "<html>404: Not Found</html>", TOKEN);
    let not_a_listing = Fake::start(LOGIN, r#"{"message": "Not Found"}"#, TOKEN);
    let fine = Fake::start(LOGIN, LISTING, TOKEN);
    let closed = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://127.0.0.1:{}", l.local_addr().unwrap().port())
    };
    let cases: [(&str, Arc<Core>); 5] = [
        (
            "a body that is not JSON",
            with_endpoint(&not_json.url, REPO, true),
        ),
        (
            "an object that is not a listing",
            with_endpoint(&not_a_listing.url, REPO, true),
        ),
        (
            "a repository that is not owner/name",
            with_endpoint(&fine.url, "not-a-repository", true),
        ),
        ("no token", with_endpoint(&fine.url, REPO, false)),
        (
            "a GitHub that does not answer",
            with_endpoint(&closed, REPO, true),
        ),
    ];
    for (what, c) in cases {
        let t0 = theseus_protocol::now_unix_ms();
        seed_day(&c, t0);
        let night = c.backlog_night(tick()).unwrap();
        assert_eq!(night.gate, "allowed", "{what}");
        assert_eq!(night.issues, 0, "{what}: {night:?}");
        assert!(
            night.issues_failed.is_some(),
            "{what}: a failed source says so: {night:?}"
        );
        // The rest of the backlog is UNCHANGED, not empty: the same three
        // causes the night's own record gave it, as with no issue source at
        // all. This is the assertion the bar is about.
        let items = listed(&c);
        assert_eq!(items.len(), 3, "{what}: {items:#?}");
        assert!(
            items.iter().all(|i| !i.cause.starts_with("github:")),
            "{what}: {items:#?}"
        );
    }
}

/// On by default (issue 128), and with no repository named it reads nothing, says nothing failed, and files
/// exactly what it filed before.
#[test]
fn the_source_is_on_by_default_and_reads_nothing_until_a_repository_is_named() {
    let c = acting(0, 20);
    assert!(
        c.cfg.self_issues.enabled && c.cfg.self_issues.repo.is_empty(),
        "on by default, no repository: {:?}",
        c.cfg.self_issues
    );
    let t0 = theseus_protocol::now_unix_ms();
    seed_day(&c, t0);
    let night = c.backlog_night(tick()).unwrap();
    assert_eq!((night.issues, night.issues_failed), (0, None));
    assert_eq!(listed(&c).len(), 3);
}

/// An issue read twice is one cause: the second night files no second item,
/// and an UNCHANGED issue is no new evidence either — the identity an
/// observation carries holds the issue's own `updated_at`, which is what
/// makes an edit news and a re-read quiet.
#[test]
fn the_same_issue_two_nights_running_is_one_item() {
    let (c, gh) = with_issues(LISTING, REPO);
    let n1 = tick();
    let first = c.backlog_night(n1).unwrap();
    assert_eq!(first.filed.len(), 2, "{first:?}");
    assert_eq!(listed(&c).len(), 2);

    let second = c.backlog_night(n1 + DAY).unwrap();
    assert_eq!(second.issues, 2, "the source read both again: {second:?}");
    assert!(second.filed.is_empty(), "nothing new is filed: {second:?}");
    assert!(
        second.updated.is_empty(),
        "an unchanged issue is not new evidence: {second:?}"
    );
    assert_eq!(listed(&c).len(), 2);
    let counts: Vec<u64> = listed(&c).iter().map(|i| i.count).collect();
    assert_eq!(counts, vec![1, 1], "one sighting each, not two");

    // Edit one issue (a later `updated_at`) and the third night adds its
    // evidence to the item it already has, and still files nothing new.
    gh.set(&LISTING.replace("2026-11-12T10:00:00Z", "2026-11-13T08:00:00Z"));
    let third = c.backlog_night(n1 + 2 * DAY).unwrap();
    assert!(third.filed.is_empty(), "{third:?}");
    assert_eq!(third.updated.len(), 1, "the edited issue alone: {third:?}");
    assert_eq!(listed(&c).len(), 2);
    let edited = listed(&c)
        .into_iter()
        .find(|i| i.cause == "github:issue:118")
        .expect("#118");
    assert_eq!(edited.count, 2, "{edited:?}");
}

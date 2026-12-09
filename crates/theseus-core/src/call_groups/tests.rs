//! The board alone (issue 98): a group is made only of an offer kept for that very call, in that session, of that
//! kind; it stands for its hours, in its session alone; it never takes another call's words; and it ends on the
//! owner's word. The whole core is `tests_core.rs`.

use serde_json::json;

use super::{digest, of_pattern, offer_for, Board, Kind, MAX_GROUPS, OFFER_TTL_MS, TTL_HOURS};

const HOUR: u64 = 3_600_000;

fn offered(b: &Board, session: &str, call: &str) {
    b.offer(
        session,
        call,
        Kind::ReviewPosts,
        "run `gh pr comment 12` in /w",
        "jdg_1",
    );
}

/// A press makes a group only of the offer kept for that call in that session, and only of its own kind; the offer
/// is spent by it.
#[test]
fn a_group_is_made_only_of_its_own_calls_offer() {
    let b = Board::default();
    let now = theseus_protocol::now_unix_ms();
    offered(&b, "s1", "c1");
    assert!(
        b.grant("s2", "c1", Kind::ReviewPosts, now).is_none(),
        "another session"
    );
    assert!(
        b.grant("s1", "c2", Kind::ReviewPosts, now).is_none(),
        "another call"
    );
    assert!(
        b.grant("s1", "c1", Kind::BranchPush, now).is_none(),
        "another kind"
    );
    let g = b
        .grant("s1", "c1", Kind::ReviewPosts, now)
        .expect("its own offer");
    assert!(g.id.starts_with("grp_"));
    assert_eq!(g.until_ms, now + TTL_HOURS * HOUR);
    assert_eq!(g.call, "run `gh pr comment 12` in /w");
    assert!(
        b.grant("s1", "c1", Kind::ReviewPosts, now).is_none(),
        "spent"
    );
    assert_eq!(b.open("s1", now), vec![g.clone()]);
    assert!(
        b.open("s2", now).is_empty(),
        "another session holds none of it"
    );
    assert!(b.open("s1", g.until_ms).is_empty(), "lapsed at its hour");
}

/// An offer older than a day offers nothing, and a session holding its most groups is offered no more.
#[test]
fn a_stale_offer_or_a_full_session_offers_nothing() {
    let b = Board::default();
    offered(&b, "s1", "c1");
    let now = theseus_protocol::now_unix_ms();
    assert_eq!(b.offered("s1", "c1", now), Some(Kind::ReviewPosts));
    assert_eq!(b.offered("s1", "c1", now + OFFER_TTL_MS), None, "stale");
    assert!(b
        .grant("s1", "c1", Kind::ReviewPosts, now + OFFER_TTL_MS)
        .is_none());
    for n in 0..MAX_GROUPS {
        let c = format!("k{n}");
        offered(&b, "s1", &c);
        assert!(b.grant("s1", &c, Kind::ReviewPosts, now).is_some());
    }
    offered(&b, "s1", "more");
    assert_eq!(b.offered("s1", "more", now), None, "full");
    assert!(
        b.grant("s1", "more", Kind::ReviewPosts, now).is_none(),
        "full"
    );
}

/// A call too long to be shown whole as a group's call offers no group: a group's call is never cut.
#[test]
fn a_call_too_long_to_show_whole_offers_no_group() {
    let b = Board::default();
    let long = "x".repeat(super::CALL_CHARS + 1);
    b.offer("s1", "c1", Kind::ReviewPosts, &long, "jdg_1");
    assert_eq!(b.offered("s1", "c1", theseus_protocol::now_unix_ms()), None);
}

/// Ending a group takes it off at once; an id nothing stands under ends nothing.
#[test]
fn the_owners_end_takes_a_group_off_at_once() {
    let b = Board::default();
    let now = theseus_protocol::now_unix_ms();
    offered(&b, "s1", "c1");
    let g = b.grant("s1", "c1", Kind::ReviewPosts, now).unwrap();
    assert_eq!(b.all(now).len(), 1);
    assert_eq!(
        b.end(&g.id).map(|(s, x)| (s, x.id)),
        Some(("s1".into(), g.id.clone()))
    );
    assert!(b.open("s1", now).is_empty());
    assert!(b.end(&g.id).is_none());
    assert!(b.end("grp_none").is_none());
}

/// A card offers a group only for a call that waits for approval, not on the floor, with an offer kept; its pattern
/// names the kind and the call's digest, and reads back to them.
#[test]
fn a_cards_offer_names_its_kind_and_call_and_reads_back() {
    let b = Board::default();
    let input = json!({"argv": ["echo", "hi"]});
    let call = digest("proc.run", &input);
    assert_eq!(call.len(), 16);
    assert_ne!(call, digest("proc.run", &json!({"argv": ["echo", "ho"]})));
    assert!(
        offer_for(&b, "s1", "proc.run", &input, true, false).is_none(),
        "no offer kept"
    );
    offered(&b, "s1", &call);
    assert!(
        offer_for(&b, "s1", "proc.run", &input, false, false).is_none(),
        "not waiting"
    );
    assert!(
        offer_for(&b, "s1", "proc.run", &input, true, true).is_none(),
        "the floor's"
    );
    assert!(
        offer_for(&b, "s2", "proc.run", &input, true, false).is_none(),
        "another session"
    );
    let o = offer_for(&b, "s1", "proc.run", &input, true, false).unwrap();
    assert_eq!(o.pattern, format!("review_posts like {call}"));
    assert_eq!(of_pattern(&o.pattern), Some((Kind::ReviewPosts, call)));
    assert_eq!(
        of_pattern("other like abc"),
        None,
        "other is no kind a group holds"
    );
}

/// The steering line waits for its call's result, is taken once, and names the repositories and how to find the acts.
#[test]
fn the_line_waits_for_its_result_once() {
    let b = Board::default();
    let line = super::hint::line(&["example/repo".into()]);
    assert!(line.starts_with("[theseus, not the program:"), "{line}");
    for w in [
        "github_thread_reply",
        "github_pr_comment",
        "example/repo",
        "search your tools",
    ] {
        assert!(line.contains(w), "{w}: {line}");
    }
    assert!(!line.contains('\n'), "one line");
    b.put_hint("act_1", line.clone());
    assert_eq!(b.take_hint("act_2"), None);
    assert_eq!(b.take_hint("act_1"), Some(line));
    assert_eq!(b.take_hint("act_1"), None);
}

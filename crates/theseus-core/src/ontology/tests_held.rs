//! The reverse keys of who holds a category (`held`): written beside each list, both ways; the backfill of a store
//! an older build wrote, restartable and idempotent; a rollback's lists found and filled; and the keys kept out of
//! what every build's ontology load reads.

use theseus_ontology::{keys, Category, CategoryId, MemberList, Membership, Origin, Record};
use theseus_store::{kinds, NewRecord};

use super::*;
use crate::ontology::Board;
use crate::store::Store;

fn topic(local: &str) -> CategoryId {
    CategoryId::new("topic", local).unwrap()
}

fn list(session: &str, held: &[(&str, u64)]) -> MemberList {
    MemberList {
        session: session.into(),
        kind: "topic".into(),
        members: held
            .iter()
            .map(|(t, ms)| Membership::operator(topic(t), *ms))
            .collect(),
    }
}

fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let s = Store::open(&dir.path().join("store")).unwrap();
    (dir, s)
}

/// The topics, written by the board.
fn topics(board: &Board, s: &Store, names: &[&str]) {
    let records = names
        .iter()
        .map(|n| Record::Category(Category::new(topic(n), *n, "operator")))
        .collect();
    board
        .write(s, records, Origin::Operator, |_| Ok(vec![]))
        .unwrap();
}

/// Lists appended as a build that writes no reverse keys appends them.
fn older_build_writes(s: &Store, lists: &[MemberList]) {
    let frame: Vec<NewRecord> = lists
        .iter()
        .map(|l| {
            let r = Record::Members(l.clone());
            NewRecord::json(kinds::META, Some(&r.key()), &r.to_value()).unwrap()
        })
        .collect();
    s.append(&frame).unwrap();
}

/// Every reverse key the store holds, in key order.
fn all_keys(s: &Store) -> Vec<String> {
    s.inner()
        .latest_with_prefix(kinds::META, PREFIX)
        .unwrap()
        .into_iter()
        .filter_map(|r| r.key)
        .collect()
}

/// The sessions `page` gives for a topic, newest first.
fn holders(s: &Store, t: &str) -> Vec<(String, u64)> {
    page(s, topic(t).as_str(), None, 10_000)
        .unwrap()
        .into_iter()
        .map(|h| (h.session, h.as_of_ms))
        .collect()
}

#[test]
fn a_list_written_by_the_board_puts_its_keys_and_a_change_moves_them_both_ways() {
    let (_d, s) = store();
    let board = Board::default();
    topics(&board, &s, &["reefs", "kelp"]);
    // A fresh store holds no list: the keys are whole from the first write, which writes the mark.
    assert!(board.held_whole());
    let w = |l: MemberList| {
        board
            .write(&s, vec![Record::Members(l)], Origin::Operator, |_| {
                Ok(vec![])
            })
            .unwrap();
    };
    w(list("ses_a", &[("reefs", 10), ("kelp", 20)]));
    w(list("ses_b", &[("reefs", 30)]));
    assert_eq!(
        holders(&s, "reefs"),
        vec![("ses_b".to_string(), 30), ("ses_a".to_string(), 10)]
    );
    assert_eq!(holders(&s, "kelp"), vec![("ses_a".to_string(), 20)]);
    assert!(s
        .inner()
        .latest_by_key(kinds::META, MARK)
        .unwrap()
        .is_some());
    // Re-filed later and kelp taken away: the old keys end, the new one is put.
    w(list("ses_a", &[("reefs", 40)]));
    assert_eq!(
        holders(&s, "reefs"),
        vec![("ses_a".to_string(), 40), ("ses_b".to_string(), 30)]
    );
    assert!(holders(&s, "kelp").is_empty());
    // An empty list takes every key of the session's kind away.
    w(list("ses_b", &[]));
    assert_eq!(holders(&s, "reefs"), vec![("ses_a".to_string(), 40)]);
    assert!(
        whole(&s, u64::MAX).is_ok_and(|w| !w),
        "a newer list than the mark is not whole"
    );
}

#[test]
fn two_lists_of_one_session_in_one_frame_leave_the_second_ones_keys() {
    let (_d, s) = store();
    let board = Board::default();
    topics(&board, &s, &["reefs", "kelp"]);
    let staged = board
        .stage(&s, Origin::Operator, |_| {
            Ok((
                vec![
                    Record::Members(list("ses_a", &[("reefs", 10)])),
                    Record::Members(list("ses_a", &[("kelp", 20)])),
                ],
                vec![],
            ))
        })
        .unwrap()
        .unwrap();
    s.append(staged.frame()).unwrap();
    staged.commit();
    assert!(holders(&s, "reefs").is_empty());
    assert_eq!(holders(&s, "kelp"), vec![("ses_a".to_string(), 20)]);
}

#[test]
fn a_store_an_older_build_wrote_is_backfilled_once_and_a_second_run_does_nothing() {
    let (_d, s) = store();
    let board = Board::default();
    topics(&board, &s, &["reefs", "kelp"]);
    let lists: Vec<MemberList> = (0..2_500u64)
        .map(|i| match i % 3 {
            0 => list(&format!("ses_{i:05}"), &[("reefs", 1_000 + i)]),
            1 => list(&format!("ses_{i:05}"), &[("kelp", 1_000 + i)]),
            _ => list(&format!("ses_{i:05}"), &[("reefs", 5), ("kelp", 1_000 + i)]),
        })
        .collect();
    older_build_writes(&s, &lists);
    // A key no list holds (a list an older build changed): the backfill ends it.
    s.append(&[NewRecord::json(
        kinds::META,
        Some(&key(topic("reefs").as_str(), 7, "ses_gone")),
        &Held {
            session: "ses_gone".into(),
            as_of_ms: 7,
        },
    )
    .unwrap()])
        .unwrap();
    let board = Board::default();
    board.snapshot(&s).unwrap();
    assert!(!board.held_whole(), "lists newer than any mark");
    let b = board.backfill_held(&s).unwrap().expect("it ran");
    assert_eq!(b.lists, 2_500);
    let want: usize = lists.iter().map(|l| l.members.len()).sum();
    assert_eq!(b.put as usize, want);
    assert_eq!(b.ended, 1);
    assert_eq!(all_keys(&s).len(), want);
    assert!(board.held_whole());
    let reefs = holders(&s, "reefs");
    assert_eq!(reefs.len(), 834 + 833);
    assert!(reefs.windows(2).all(|w| w[0].1 >= w[1].1), "newest first");
    // Whole: a second run, and a restart's, do nothing.
    assert_eq!(board.backfill_held(&s).unwrap(), None);
    let again = Board::default();
    assert_eq!(again.backfill_held(&s).unwrap(), None);
}

#[test]
fn a_backfill_cut_short_leaves_no_mark_and_the_next_start_finishes_it_without_a_duplicate() {
    let (_d, s) = store();
    let board = Board::default();
    topics(&board, &s, &["reefs"]);
    // A mark from before: the cut backfill must take it away, or the next start would trust the keys.
    board
        .write(
            &s,
            vec![Record::Members(list("ses_first", &[("reefs", 1)]))],
            Origin::Operator,
            |_| Ok(vec![]),
        )
        .unwrap();
    let lists: Vec<MemberList> = (0..2_200u64)
        .map(|i| list(&format!("ses_{i:05}"), &[("reefs", 100 + i)]))
        .collect();
    older_build_writes(&s, &lists);
    let board = Board::default();
    let mut b = board.backfill_start(&s).unwrap().expect("not whole");
    assert!(
        board.backfill_step(&s, &mut b).unwrap(),
        "one page of 2,201 lists"
    );
    drop(b); // killed here
    assert!(s
        .inner()
        .latest_by_key(kinds::META, MARK)
        .unwrap()
        .is_none());
    // A list written meanwhile by this build keeps its own keys and writes no mark.
    board
        .write(
            &s,
            vec![Record::Members(list("ses_new", &[("reefs", 9_999)]))],
            Origin::Operator,
            |_| Ok(vec![]),
        )
        .unwrap();
    assert!(s
        .inner()
        .latest_by_key(kinds::META, MARK)
        .unwrap()
        .is_none());
    let restarted = Board::default();
    restarted.snapshot(&s).unwrap();
    assert!(!restarted.held_whole());
    let done = restarted.backfill_held(&s).unwrap().expect("it ran");
    assert_eq!(done.lists, 2_202);
    assert!(done.put < 2_200, "the first page's keys were not put again");
    let keys = all_keys(&s);
    let mut unique = keys.clone();
    unique.dedup();
    assert_eq!(keys.len(), unique.len());
    assert_eq!(keys.len(), 2_202);
    assert_eq!(holders(&s, "reefs")[0], ("ses_new".to_string(), 9_999));
}

#[test]
fn lists_an_older_build_writes_after_a_rollback_are_found_at_the_next_start_and_filled() {
    let (_d, s) = store();
    let board = Board::default();
    topics(&board, &s, &["reefs"]);
    board
        .write(
            &s,
            vec![Record::Members(list("ses_a", &[("reefs", 10)]))],
            Origin::Operator,
            |_| Ok(vec![]),
        )
        .unwrap();
    // Rolled back: the older build moves ses_a off reefs and files ses_b, and writes no key.
    older_build_writes(&s, &[list("ses_a", &[]), list("ses_b", &[("reefs", 20)])]);
    // Rolled forward: the mark is older than the newest list.
    let board = Board::default();
    board.snapshot(&s).unwrap();
    assert!(!board.held_whole());
    board.backfill_held(&s).unwrap().expect("it ran");
    assert_eq!(holders(&s, "reefs"), vec![("ses_b".to_string(), 20)]);
}

#[test]
fn the_keys_are_outside_what_every_builds_ontology_load_reads() {
    // Every build's load reads `onto:*` and decodes each key as a record: a reverse key there would be warned of
    // at every start of an older build. The keys and the mark sort outside that prefix.
    assert!(!PREFIX.starts_with(keys::PREFIX));
    assert!(!MARK.starts_with(keys::PREFIX));
    let (_d, s) = store();
    let board = Board::default();
    topics(&board, &s, &["reefs"]);
    board
        .write(
            &s,
            vec![Record::Members(list("ses_a", &[("reefs", 10)]))],
            Origin::Operator,
            |_| Ok(vec![]),
        )
        .unwrap();
    let read: Vec<String> = s
        .inner()
        .latest_with_prefix(kinds::META, keys::PREFIX)
        .unwrap()
        .into_iter()
        .filter_map(|r| r.key)
        .collect();
    assert!(!read.is_empty());
    assert!(!read.iter().any(|k| k.starts_with(PREFIX) || k == MARK));
    assert_eq!(all_keys(&s).len(), 1);
}

#[test]
fn a_page_reads_only_its_own_keys_whatever_the_category_holds() {
    let (_d, s) = store();
    let board = Board::default();
    topics(&board, &s, &["reefs"]);
    let lists: Vec<MemberList> = (0..3_000u64)
        .map(|i| list(&format!("ses_{i:05}"), &[("reefs", 1_000 + i)]))
        .collect();
    board
        .write(
            &s,
            lists.into_iter().map(Record::Members).collect(),
            Origin::Operator,
            |_| Ok(vec![]),
        )
        .unwrap();
    HELD_READ.with(|c| c.set(0));
    let first = page(&s, topic("reefs").as_str(), None, 11).unwrap();
    assert_eq!(first.len(), 11);
    assert_eq!(first[0].session, "ses_02999");
    let last = &first[10];
    let next = page(
        &s,
        topic("reefs").as_str(),
        Some((last.as_of_ms, last.session.as_str())),
        11,
    )
    .unwrap();
    assert_eq!(next[0].session, "ses_02988");
    assert_eq!(HELD_READ.with(|c| c.get()), 22);
}

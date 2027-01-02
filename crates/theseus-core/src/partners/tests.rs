use super::*;

fn ip(s: &str) -> IpAddr {
    s.parse().unwrap()
}

/// Three an hour from one place, none for an hour after a no; a network of IPv6 is one place, and the other form of an IPv4
/// address is the same address.
#[test]
fn a_stranger_asks_now_and_then() {
    let mut s = Strangers::default();
    let (a, b) = (ip("203.0.113.4"), ip("2001:db8:1:2::5"));
    assert!((0..3).all(|n| s.may_ask(a, n)));
    assert!(!s.may_ask(a, 4) && !s.may_ask(ip("::ffff:203.0.113.4"), 5));
    assert!(s.may_ask(b, 6));
    s.no(b, 7);
    assert!(!s.may_ask(ip("2001:db8:1:2:ffff::9"), 8));
    assert!(s.may_ask(ip("2001:db8:1:3::5"), 9));
    assert!(s.may_ask(a, HOUR_MS + 1) && s.may_ask(b, HOUR_MS + 8));
}

/// Ten tries an hour at the six digits, however many addresses they come from.
#[test]
fn all_strangers_together_ask_ten_times_an_hour() {
    let mut s = Strangers::default();
    let from = |n: u64| ip(&format!("2001:db8:{n:x}::1"));
    assert_eq!((0..500).filter(|n| s.may_ask(from(*n), *n)).count(), 10);
    assert!(s.may_ask(from(9_000), HOUR_MS + 1));
}

/// Whatever two connections meet, both ends keep the same one.
#[test]
fn both_ends_keep_the_same_of_two() {
    for (newer, older) in [(true, false), (false, true), (true, true), (false, false)] {
        for lower_here in [true, false] {
            let here = newer_stays(newer, older, lower_here);
            let there = newer_stays(!newer, !older, !lower_here);
            assert_eq!(here, there, "{newer} {older} {lower_here}");
            if newer != older {
                // The one that stays is the one the lower fingerprint opened.
                let stays_opened_here = if here { newer } else { older };
                assert_eq!(stays_opened_here, lower_here);
            }
        }
    }
}

#[test]
fn a_days_money_is_shared_by_what_runs_and_opens_again() {
    let mut r = Record {
        id: "ab".into(),
        sha256: String::new(),
        key: String::new(),
        name: "Halcyon".into(),
        address: None,
        paired_at_ms: 0,
        own: String::new(),
        day_usd: 4.0,
        proven: true,
        spent: Default::default(),
        told: Default::default(),
        last: vec![],
        ended_at_ms: None,
        from: None,
        named_at_ms: None,
    };
    assert_eq!(r.left("d1", 0), Some(2_000_000));
    r.spent = ("d1".into(), 3_000_000);
    assert_eq!(r.left("d1", 0), Some(1_000_000));
    assert_eq!(r.left("d1", 960_000), None);
    assert_eq!(r.left("d2", 0), Some(2_000_000));

    let board = Board::default();
    let first = board.may_run(|| Some(r.clone()), "d2", 1).unwrap();
    board.may_run(|| Some(r.clone()), "d2", 2).unwrap();
    assert!(
        board.may_run(|| Some(r.clone()), "d2", 3).is_err(),
        "two at once"
    );
    board.ran("ab", first);
    assert!(board.may_run(|| Some(r.clone()), "d2", 4).is_ok());
}

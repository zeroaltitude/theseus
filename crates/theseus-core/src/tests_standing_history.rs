//! The standing records after they were retired (build 315): a store that holds them opens, `standing.list` gives each
//! with how it ended, its old ledger rows are found by their kinds, and no request carries one.

use serde_json::json;
use theseus_protocol::{StandingKind, StandingRecord, StandingScope};

use crate::approval::{Answerer, Surface};
use crate::tests_layouts::put_standing;
use crate::tests_places::{rig, session, turn};

fn rec(n: u64, kind: StandingKind, text: &str, ends: Option<&str>) -> StandingRecord {
    StandingRecord {
        id: format!("std_{n}"),
        kind,
        text: text.into(),
        scope: StandingScope::Everywhere,
        since_ms: 1_790_000_000_000 + n,
        until_ms: None,
        source: "the CLI".into(),
        ends: ends.map(str::to_string),
    }
}

/// A stranger in a shared channel.
fn stranger() -> Answerer {
    Answerer {
        label: "discord:777".into(),
        surface: Surface::Discord,
        discord: Some(theseus_protocol::DiscordOrigin {
            user_id: "777".into(),
            channel_id: "9001".into(),
            guild_id: Some("7".into()),
        }),
        agent: None,
    }
}

#[tokio::test]
async fn old_records_are_a_history_and_reach_no_request() {
    let r = rig();
    let store = &r.core.store;
    put_standing(
        store,
        &rec(1, StandingKind::Order, "never push to main", None),
    );
    put_standing(
        store,
        &rec(2, StandingKind::Preference, "short answers", None),
    );
    put_standing(
        store,
        &rec(3, StandingKind::Preference, "long answers", Some("std_2")),
    );
    put_standing(store, &rec(4, StandingKind::Order, "", Some("std_1")));
    let mut lapsed = rec(5, StandingKind::Fact, "is at sea", None);
    lapsed.until_ms = Some(1_790_000_000_900);
    put_standing(store, &lapsed);
    store
        .append(&[theseus_store::NewRecord::json(
            theseus_store::kinds::LEDGER,
            None,
            &json!({"at_ms": 1, "kind": "standing.added", "data": {"record": "std_1"}}),
        )
        .unwrap()])
        .unwrap();

    let l = r.core.standing_list("the CLI").unwrap();
    let got: Vec<_> = (l.records.iter())
        .map(|i| {
            let by = i.replaced_by.as_deref();
            (i.record.id.as_str(), i.state.as_str(), i.ended_ms, by)
        })
        .collect();
    assert_eq!(
        got,
        [
            ("std_1", "revoked", Some(1_790_000_000_004), None),
            ("std_2", "replaced", Some(1_790_000_000_003), Some("std_3")),
            ("std_3", "live", None, None),
            ("std_5", "expired", Some(1_790_000_000_900), None),
        ]
    );
    // To anyone else a preference and a fact are private; an order is not.
    let theirs = r.core.standing_list(stranger()).unwrap();
    let texts: Vec<_> = (theirs.records.iter())
        .map(|i| i.record.text.as_str())
        .collect();
    assert_eq!(
        texts,
        ["never push to main", "(private)", "(private)", "(private)"]
    );

    assert!(theseus_protocol::LedgerKind::GONE.contains(&"standing.added"));

    let sid = session(&r.core, None);
    turn(&r.core, &sid, "hello").await;
    let asked = serde_json::to_string(r.requests().last().unwrap()).unwrap();
    assert!(!asked.contains("long answers"), "{asked}");
}

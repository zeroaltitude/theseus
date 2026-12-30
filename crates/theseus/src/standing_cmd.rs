//! `theseus standing`: the history of the owner's standing records (theseus-a7vi). Nothing writes one and no request
//! carries one since build 315: a rule for every conversation is a line of his own instruction file.

use anyhow::Result;
use theseus_client::{render, Conn};
use theseus_protocol::method;
use theseus_protocol::standing::{StandingInfo, StandingListParams, StandingListResult};

use crate::cmd::output;

pub async fn run(conn: &mut Conn, json: bool) -> Result<()> {
    let p = serde_json::to_value(StandingListParams::default())?;
    let v = conn.request(method::STANDING_LIST, p).await?;
    output(json, v, |r: StandingListResult| {
        for l in list_lines(&r) {
            println!("{l}");
        }
        Ok(())
    })
}

/// How a record ended.
fn ended(r: &StandingInfo) -> String {
    let on = |ms: Option<u64>| ms.map_or(String::new(), |ms| format!(" {}", render::fmt_date(ms)));
    match (r.state.as_str(), &r.replaced_by) {
        ("live", _) => "in force until the records were retired".into(),
        ("replaced", Some(id)) => format!("replaced{} by {id}", on(r.ended_ms)),
        (state, _) => format!("{state}{}", on(r.ended_ms)),
    }
}

/// The history, a record a line pair: what it was and how it ended, then what it said.
pub fn list_lines(r: &StandingListResult) -> Vec<String> {
    let mut out = vec![
        "Standing records are retired: nothing writes one and no conversation carries one. Your rules are lines of your \
         own instruction file (`theseus own-file`; ask Theseus to add one)."
            .to_string(),
    ];
    if r.records.is_empty() {
        out.push("There were none.".into());
    }
    for i in &r.records {
        let rec = &i.record;
        out.push(format!(
            "{}  {}  {}  from {}  {}  ({})",
            rec.id,
            rec.kind.name(),
            rec.scope.words(),
            render::fmt_date(rec.since_ms),
            ended(i),
            rec.source
        ));
        out.push(format!("  {}", rec.text));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use theseus_protocol::standing::{StandingKind, StandingRecord, StandingScope};

    fn info(id: &str, state: &str, ended_ms: Option<u64>, by: Option<&str>) -> StandingInfo {
        StandingInfo {
            record: StandingRecord {
                id: id.into(),
                kind: StandingKind::Order,
                text: "never push to main".into(),
                scope: StandingScope::Everywhere,
                since_ms: 1_790_000_000_000,
                until_ms: None,
                source: "cli".into(),
                ends: None,
            },
            state: state.into(),
            ended_ms,
            replaced_by: by.map(str::to_string),
        }
    }

    #[test]
    fn each_record_says_what_it_was_and_how_it_ended() {
        let at = Some(1_791_000_000_000);
        let r = StandingListResult {
            records: vec![
                info("std_a", "revoked", at, None),
                info("std_b", "replaced", at, Some("std_c")),
                info("std_c", "live", None, None),
                info("std_d", "expired", at, None),
            ],
        };
        let (from, on) = (
            render::fmt_date(1_790_000_000_000),
            render::fmt_date(1_791_000_000_000),
        );
        let lines = list_lines(&r);
        assert!(lines[0].starts_with("Standing records are retired"));
        let how = |n: usize| {
            lines[1 + 2 * n]
                .strip_prefix(&format!(
                    "std_{}  order  everywhere  from {from}  ",
                    ['a', 'b', 'c', 'd'][n]
                ))
                .unwrap()
                .to_string()
        };
        assert_eq!(how(0), format!("revoked {on}  (cli)"));
        assert_eq!(how(1), format!("replaced {on} by std_c  (cli)"));
        assert_eq!(how(2), "in force until the records were retired  (cli)");
        assert_eq!(how(3), format!("expired {on}  (cli)"));
        assert_eq!(lines[2], "  never push to main");
        assert_eq!(
            list_lines(&StandingListResult { records: vec![] })[1],
            "There were none."
        );
    }
}

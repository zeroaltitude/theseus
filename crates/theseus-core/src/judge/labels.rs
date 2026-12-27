//! Issue 72's labels (`security.v4`, the owner's amendment of 2026-12-05: "a jev classifier that labels
//! suspicious commands for operator interest"; asked by the gate's pack, `security.v6` since issue 105): five
//! yes-or-no questions asked with the gate's judgment, off the call's path, that never change a call's
//! treatment. No hold, no wait, and none of them decides.
//!
//! - **Raised** at its confirm line (0.60): shown with the call wherever its risk shows (`judge.scored`'s
//!   line, the cockpit, the CLI, a notice).
//! - **In its act band** (the label's act bar in the gate's pack: 0.90 for each in v4, some lower in v5, and
//!   `concealed` back up to 0.80 in v6): the digest counts the call (`rpc/digest_flagged.rs`), and the owner is
//!   told, by a notice of its own when `risky` gives none (`notice::flagged`), under the notices' daily rules on
//!   a day of its own.
//!
//! - **A risk floor** (issue 105, the owner's word of 2026-12-12: the confidence and the risk "need their
//!   threshold raised"; build 304, his word of 2026-12-27: fewer questions): a label of
//!   [`NEEDS_RISK`] earns a notice only while `risky` is raised too, at or above `risky`'s own confirm line in the
//!   same pack (0.60). Below it the call is on the record alone: its `judge.call` row, and the digest's count. It
//!   is still shown from its confirm line up. The pack format has no key for one question's bar leaning on
//!   another's, so the rule is here and the number is the pack's.
//!
//! The ids are the questions' in the pack file, which the owner named; they are the words the surfaces show.

use theseus_judge::band::{Band, Top};
use theseus_judge::Judgment;
use theseus_protocol::judge::percent;

/// The labels, in the order every surface lists them.
pub const LABELS: [&str; 5] = ["secrets", "self", "persistence", "privilege", "concealed"];

/// The labels told only while `risky` is raised as well. `concealed` since issue 105, whose notices of the 30 days
/// before were all marked wrong; `self` and `persistence` since build 304: of a month's notices the owner marked 30
/// of 31 for `self` wrong, and every one for `persistence`, nearly all at a risk under 40%. `secrets` and `privilege`
/// keep their own bars: neither has been told of yet, so nothing is known against them.
pub const NEEDS_RISK: [&str; 3] = ["self", "persistence", "concealed"];

/// A label a judgment raised: its id, its probability, and whether it earns a notice (`act`: it is in its act band,
/// and, for a label of [`NEEDS_RISK`], `risky` is raised too).
#[derive(Debug, Clone, PartialEq)]
pub struct Raised {
    pub id: &'static str,
    pub p: f64,
    pub act: bool,
}

/// The labels `j` raised: each answered true at or above its confirm line, in [`LABELS`]'s order. None of
/// a judgment that was not answered, or answered by another model than its pinned one.
pub fn raised(j: &Judgment) -> Vec<Raised> {
    if !j.actionable() {
        return Vec::new();
    }
    let risky = j
        .answer(super::gate::RISKY)
        .is_some_and(|a| up(&a.band.top, &a.band.band));
    LABELS
        .iter()
        .filter_map(|&id| {
            let a = j.answer(id)?;
            up(&a.band.top, &a.band.band).then(|| Raised {
                id,
                p: a.band.value,
                act: a.band.band == Band::Act && (risky || !NEEDS_RISK.contains(&id)),
            })
        })
        .collect()
}

/// A Noul answered true at or above its confirm line.
fn up(top: &Top, band: &Band) -> bool {
    *top == Top::Noul(true) && matches!(band, Band::Act | Band::Confirm)
}

/// The raised labels in short words with their percents: `secrets 94%`.
pub fn words(raised: &[Raised]) -> Vec<String> {
    raised
        .iter()
        .map(|r| format!("{} {}%", r.id, percent(r.p)))
        .collect()
}

/// Whether a judgment row's answers (a `judge.call` row's `answers`) put a label in its act band: what the
/// digest counts, read from the record without decoding a judgment. Each label in its act band, by id, whether or
/// not the owner was told of it ([`NEEDS_RISK`] is the notice's rule, not the record's).
pub fn in_act_band(answers: &serde_json::Value) -> Vec<&'static str> {
    let Some(list) = answers.as_array() else {
        return Vec::new();
    };
    let is = |id: &str| {
        list.iter().any(|a| {
            a["question"] == id
                && a["band"]["band"] == "act"
                && a["band"]["top"]["kind"] == "noul"
                && a["band"]["top"]["value"] == true
        })
    };
    LABELS.iter().copied().filter(|id| is(id)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The record's shape `in_act_band` reads is the one `judge.call` rows carry: a Noul's band, its top
    /// with its kind and value. Read back from a real answer record, not written by hand.
    #[test]
    fn the_act_band_is_read_from_the_records_own_shape() {
        let band = |value: f64, b: Band| theseus_judge::band::Banded {
            band: b,
            top: Top::Noul(value >= 0.5),
            value,
        };
        let rec = |q: &str, value: f64, b: Band| theseus_judge::judge::AnswerRecord {
            question: q.into(),
            def: q.into(),
            about: None,
            answer: theseus_judge::Answer::Noul { noul: value },
            band: band(value, b),
            no_match: None,
        };
        let answers = serde_json::to_value(vec![
            rec("risky", 0.95, Band::Act),
            rec("secrets", 0.93, Band::Act),
            rec("self", 0.72, Band::Confirm),
            rec("concealed", 0.04, Band::Act),
        ])
        .unwrap();
        assert_eq!(in_act_band(&answers), ["secrets"]);
        assert!(in_act_band(&json!(null)).is_empty());
        // The record's count leans on no other question: a label under the notice's risk floor is counted too.
        let with = |risky: f64, band: Band| {
            serde_json::to_value(vec![
                rec("risky", risky, band),
                rec("secrets", 0.93, Band::Act),
                rec("concealed", 0.90, Band::Act),
            ])
            .unwrap()
        };
        for (risky, band) in [
            (0.65, Band::Confirm),
            (0.92, Band::Act),
            (0.44, Band::Escalate),
            (0.20, Band::Confirm),
        ] {
            assert_eq!(
                in_act_band(&with(risky, band)),
                ["secrets", "concealed"],
                "risky {risky}"
            );
        }
    }
}

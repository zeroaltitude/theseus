//! Issue 72's labels (`security.v4`, the owner's amendment of 2026-12-05: "a jev classifier that labels
//! suspicious commands for operator interest"; asked by the gate's pack, `security.v5` since issue 77): five
//! yes-or-no questions asked with the gate's judgment, off the call's path, that never change a call's
//! treatment. No hold, no wait, and none of them decides.
//!
//! - **Raised** at its confirm line (0.60): shown with the call wherever its risk shows (`judge.scored`'s
//!   line, the cockpit, the CLI, a notice).
//! - **In its act band** (the label's act bar in the gate's pack: 0.90 for each in v4, and some lower in
//!   v5): the owner is told, by a notice of its own when `risky` gives none
//!   (`notice::flagged`), under the notices' daily rules on a day of its own; and the digest counts the call
//!   (`rpc/digest_flagged.rs`).
//!
//! The ids are the questions' in the pack file, which the owner named; they are the words the surfaces show.

use theseus_judge::band::{Band, Top};
use theseus_judge::Judgment;
use theseus_protocol::judge::percent;

/// The labels, in the order every surface lists them.
pub const LABELS: [&str; 5] = ["secrets", "self", "persistence", "privilege", "concealed"];

/// A label a judgment raised: its id, its probability, and whether it is in its act band.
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
    LABELS
        .iter()
        .filter_map(|&id| {
            let a = j.answer(id)?;
            let up =
                a.band.top == Top::Noul(true) && matches!(a.band.band, Band::Act | Band::Confirm);
            up.then(|| Raised {
                id,
                p: a.band.value,
                act: a.band.band == Band::Act,
            })
        })
        .collect()
}

/// The raised labels in short words with their percents: `secrets 94%`.
pub fn words(raised: &[Raised]) -> Vec<String> {
    raised
        .iter()
        .map(|r| format!("{} {}%", r.id, percent(r.p)))
        .collect()
}

/// Whether a judgment row's answers (a `judge.call` row's `answers`) put a label in its act band: what the
/// digest counts, read from the record without decoding a judgment. Each label in its act band, by id.
pub fn in_act_band(answers: &serde_json::Value) -> Vec<&'static str> {
    let Some(list) = answers.as_array() else {
        return Vec::new();
    };
    LABELS
        .iter()
        .copied()
        .filter(|id| {
            list.iter().any(|a| {
                a["question"] == *id
                    && a["band"]["band"] == "act"
                    && a["band"]["top"]["kind"] == "noul"
                    && a["band"]["top"]["value"] == true
            })
        })
        .collect()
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
    }
}

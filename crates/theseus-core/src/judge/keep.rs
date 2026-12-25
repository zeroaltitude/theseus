//! What memory takes in, sorted by the judge (issue 174, number 9), in place of lists of words: which of the things of
//! a day are worth keeping and which set right what was said before (`keep.v1`, asked at night by
//! [`crate::memory_pass::night`]); which lines of the archive say something about the owner (`about_owner.v1`, asked by the
//! card's run before it pays for a draft); and which feedback in an agent's notes is a rule (`directive.v3`, the
//! question his own messages are asked). With no answer everything stays as it was taken in.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use theseus_judge::band::Band;
use theseus_judge::builders::{InboundInput, Input, RerankInput, RerankNote};
use theseus_judge::judge::AnswerRecord;

use super::JudgeService;
use crate::capture::{Heard, Verdict};

pub const PACK: &str = "keep.v1";
pub const ABOUT_OWNER_PACK: &str = "about_owner.v1";

/// The most things one call asks about (a per-item question asks ten).
pub const TOGETHER: usize = 8;
/// How long one call may take: nobody waits for it but the night, or an import.
const WITHIN: Duration = Duration::from_secs(20);

/// What the judge said of one thing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Kept {
    /// The thing's key.
    pub key: String,
    /// Sure to be worth knowing later, sure not to be, or neither.
    pub keeps: Option<bool>,
    /// Sure to set an earlier statement right.
    pub corrects: bool,
    pub judgment: String,
}

fn sure(a: &AnswerRecord) -> Option<bool> {
    match (a.band.acts_true(), a.band.acts_false()) {
        (true, _) => Some(true),
        (_, true) => Some(false),
        _ => None,
    }
}

fn notes(what: &str, notes: Vec<RerankNote>) -> Input {
    Input::Rerank(RerankInput {
        message: what.into(),
        notes,
    })
}

impl JudgeService {
    /// What `items` are worth, at most [`TOGETHER`] of them, each said with who said it. `None`: nobody said.
    pub(crate) async fn judge_kept(&self, items: Vec<RerankNote>) -> Option<Vec<Kept>> {
        let first = items.first()?.key.clone();
        let input = notes(
            "What memory took in today, each with who said or wrote it.",
            items,
        );
        let j = self
            .ask_one(PACK, ("memory", &first), input, WITHIN)
            .await?;
        let mut out: Vec<Kept> = Vec::new();
        for a in j.answers.iter().filter(|a| a.def == "keeps") {
            let key = a.about.clone()?;
            let corrects = (j.answers.iter())
                .any(|c| c.def == "corrects" && c.about == a.about && sure(c) == Some(true));
            out.push(Kept {
                key,
                keeps: sure(a),
                corrects,
                judgment: j.id.clone(),
            });
        }
        Some(out)
    }

    /// Of `groups` (lines of the archive, each with where it stands), by key, whether each surely says nothing lasting
    /// about the owner; one that did not fit in the call has no answer. `None`: nobody said.
    pub(crate) async fn judge_not_about_owner(
        &self,
        groups: Vec<RerankNote>,
    ) -> Option<BTreeMap<String, bool>> {
        let what = "Lines from which something lasting about the person is to be learned, each with where it stands.";
        let first = groups.first()?.key.clone();
        let input = notes(what, groups);
        let j = self
            .ask_one(ABOUT_OWNER_PACK, ("card", &first), input, WITHIN)
            .await?;
        let said = |a: &AnswerRecord| Some((a.about.clone()?, sure(a) == Some(false)));
        Some(j.answers.iter().filter_map(said).collect())
    }

    /// Those of `texts`, feedback found in an agent's notes, that surely state a rule for every later case. Each is asked by
    /// itself, all at once.
    pub(crate) async fn judge_rules(&self, texts: &[String]) -> BTreeSet<String> {
        let asks = texts.iter().map(|t| async move {
            let input = Input::Inbound(InboundInput {
                message: t.clone(),
                author: "operator".into(),
                place_kind: "file".into(),
                ..InboundInput::default()
            });
            let j = self
                .ask_one(
                    super::inbound::DIRECTIVE_PACK,
                    ("persona.import", ""),
                    input,
                    WITHIN,
                )
                .await?;
            let v = Verdict::of(&j)?;
            (v.heard == Heard::Order && v.band != Band::Escalate).then(|| t.clone())
        });
        (futures_util::future::join_all(asks).await)
            .into_iter()
            .flatten()
            .collect()
    }
}

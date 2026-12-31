//! The content flags' facts (theseus-9ymz0): an item judged, a label the owner
//! cleared, and an item that could not be judged. The rule
//! is `content.rs`; the ask is `judge/content.rs`; the removal is
//! `rpc/content.rs`.
//!
//! `content.judged` is written for every item judged, whether or not anything
//! was raised, so the bench and `inspect` see every ask. A row `content.labelled` is an older build's: a label
//! raised on a conversation (`docs/design/item-labels.md`).

use serde_json::{json, Value};
use theseus_protocol::NarrativePart::Session;
use theseus_protocol::{ContentCleared, LedgerKind};

use super::{Fact, Say};
use crate::content::ItemKind;

/// One question's answer, as the row keeps it.
#[derive(Clone)]
pub struct AnswerRow {
    pub question: &'static str,
    pub choice: String,
    pub confidence: f64,
    pub band: theseus_judge::band::Band,
}

/// `content.judged`: one item judged, whether or not anything was raised, so the
/// bench and `inspect` see every ask.
pub struct ContentJudged<'a> {
    pub node: &'a str,
    pub kind: ItemKind,
    pub source: &'a str,
    /// How many pieces the item was asked in.
    pub pieces: u32,
    /// Each question's answer, the union of the pieces': for a question asked of
    /// several pieces, the one that raised, else the first.
    pub answers: Vec<AnswerRow>,
    pub cost_micros: Option<u64>,
    /// The item was longer than `[content_based_security] max_pieces` pieces, and what is
    /// past them was not read (`content::split`).
    pub truncated: bool,
}

impl Fact for ContentJudged<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::ContentJudged);

    fn row(&self) -> Value {
        let answers: Vec<Value> = self
            .answers
            .iter()
            .map(|a| {
                json!({"question": a.question, "choice": a.choice,
                       "confidence": a.confidence, "band": a.band})
            })
            .collect();
        json!({"node": self.node, "kind": self.kind, "source": self.source,
               "pieces": self.pieces, "truncated": self.truncated, "answers": answers,
               "cost_micros": self.cost_micros})
    }
}

/// `content.removed`: the owner cleared a label of one item. Its row rides in the same frame as the item's record.
/// (An older build's row is a removal from a conversation, and names no conversation either: the row's session does.)
pub struct ContentRemoved<'a> {
    pub result: &'a ContentCleared,
}

impl Fact for ContentRemoved<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::ContentRemoved);

    fn row(&self) -> Value {
        let r = self.result;
        json!({"flag": r.flag, "by": r.by, "who": r.who, "via": r.via,
               "how": theseus_protocol::method::CONTENT_CLEAR, "node": r.node, "kind": r.kind, "source": r.source})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        let r = self.result;
        say.line(
            Session,
            format!(
                "Content: {} cleared {} from {} ({}).",
                r.by, r.flag, r.source, r.via
            ),
        );
    }
}

/// `content.unjudged`: an item that could not be judged. Nothing is raised, and
/// nothing is held for later: this row is the whole record of it (theseus-gyjyo.7;
/// a failed ask was asked once more before it was written, and the owner is told
/// once in the session's place).
pub struct ContentUnjudged<'a> {
    pub node: &'a str,
    pub kind: ItemKind,
    pub source: &'a str,
    /// `refused` (the day's budget), `failed` (the call, twice), `unbuilt` (the
    /// state or the client would not build).
    pub why: &'a str,
}

impl Fact for ContentUnjudged<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::ContentUnjudged);

    fn row(&self) -> Value {
        json!({"node": self.node, "kind": self.kind, "source": self.source, "why": self.why})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use theseus_judge::band::Band;

    fn result() -> ContentCleared {
        ContentCleared {
            node: "n7".into(),
            session_id: "ses_1".into(),
            flag: "confidential".into(),
            kind: "tool_result".into(),
            source: "fs.read /srv/notes/plan.md".into(),
            by: "the CLI".into(),
            who: "cli".into(),
            via: "cli".into(),
            at_ms: 9,
        }
    }

    /// Each row is listed under its own kind, and the kind is the one the
    /// registry knows by its word, so a query by the word finds it.
    #[test]
    fn the_three_rows_are_registered_under_their_words() {
        for (word, kind) in [
            ("content.judged", LedgerKind::ContentJudged),
            ("content.removed", LedgerKind::ContentRemoved),
            ("content.unjudged", LedgerKind::ContentUnjudged),
        ] {
            assert_eq!(kind.as_str(), word);
            assert_eq!(LedgerKind::parse(word), Some(kind));
            assert!(
                super::super::FACTS.iter().any(|f| f.kind == Some(kind)),
                "{word} is listed in FACTS"
            );
        }
    }

    /// `content.judged` carries each question's choice, confidence and band,
    /// the cost, the pieces and whether the bound cut the item short, and is a
    /// row whether or not anything was raised.
    #[test]
    fn a_judged_row_names_every_answer() {
        let f = ContentJudged {
            node: "n7",
            kind: ItemKind::FetchedPage,
            source: "http.fetch example.invalid/x",
            pieces: 3,
            answers: vec![
                AnswerRow {
                    question: "injection",
                    choice: "no".into(),
                    confidence: 0.97,
                    band: Band::Act,
                },
                AnswerRow {
                    question: "secret",
                    choice: "yes".into(),
                    confidence: 0.64,
                    band: Band::Confirm,
                },
            ],
            cost_micros: Some(1200),
            truncated: true,
        };
        assert_eq!(
            f.row(),
            json!({"node": "n7", "kind": "fetched_page", "source": "http.fetch example.invalid/x",
                   "pieces": 3, "truncated": true,
                   "answers": [
                       {"question": "injection", "choice": "no", "confidence": 0.97, "band": "act"},
                       {"question": "secret", "choice": "yes", "confidence": 0.64, "band": "confirm"},
                   ],
                   "cost_micros": 1200})
        );
    }

    /// `content.removed` names the flag, who and through what, and the item it was cleared from.
    #[test]
    fn a_removed_row_names_who_and_what() {
        let r = result();
        let row = ContentRemoved { result: &r }.row();
        assert_eq!(row["flag"], "confidential");
        assert_eq!(row["by"], "the CLI");
        assert_eq!(row["via"], "cli");
        assert_eq!(row["how"], "content.clear");
        assert_eq!(row["node"], "n7");
        assert_eq!(row["kind"], "tool_result");
    }

    /// `content.unjudged` says why, and nothing else.
    #[test]
    fn an_unjudged_row_says_why() {
        let f = ContentUnjudged {
            node: "n8",
            kind: ItemKind::OperatorMessage,
            source: "discord:dm",
            why: "the reservation was refused",
        };
        assert_eq!(
            f.row(),
            json!({"node": "n8", "kind": "operator_message", "source": "discord:dm",
                   "why": "the reservation was refused"})
        );
    }
}

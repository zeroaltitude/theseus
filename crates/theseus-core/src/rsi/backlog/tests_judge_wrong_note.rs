//! A `judge.wrong:<pack>` observation says which question was labeled and how, so the item that
//! fixes the judge can tell which answer to look at, and whether the owner called it false or
//! only unwanted (`noise`); and, read from the ledger, what the judgment itself said: the call's
//! tool and posture, and the labels a press on a notice disputes.

use serde_json::{json, Value};
use theseus_protocol::LedgerKind;
use theseus_store::{kinds, NewRecord};

use crate::ledger::LedgerRow;
use crate::rsi::backlog::read::{from_ledger, of_row};
use crate::store::Store;

fn label_row(session: Option<&str>, data: Value) -> LedgerRow {
    LedgerRow {
        at_unix_ms: 1,
        kind: "judge.label".into(),
        session_id: session.map(String::from),
        turn_id: None,
        data,
    }
}

/// The note names the question, the label and the session, beside the judgment and its source.
#[test]
fn a_wrong_label_note_names_its_question_label_and_session() {
    let row = label_row(
        Some("ses_x"),
        json!({
            "judgment": "jdg_a",
            "pack": "security.v5",
            "question": "self",
            "label": "noise",
            "source": "operator",
        }),
    );
    let o = of_row(7, &row).expect("filed");
    assert_eq!(o.key, "judge.wrong:security.v5");
    assert!(o.note.contains("jdg_a"), "{}", o.note);
    assert!(o.note.contains("question self"), "{}", o.note);
    assert!(o.note.contains("label \"noise\""), "{}", o.note);
    assert!(o.note.contains("session ses_x"), "{}", o.note);
}

/// A label on the whole judgment names no question, and a `not` label is shown as it is stored;
/// what the row lacks is left out, not written as `null`.
#[test]
fn a_whole_judgment_label_names_no_question() {
    let row = label_row(
        None,
        json!({
            "judgment": "jdg_b",
            "pack": "security.v5",
            "label": {"not": "other"},
            "source": "operator",
        }),
    );
    let o = of_row(8, &row).expect("filed");
    assert!(!o.note.contains("question"), "{}", o.note);
    assert!(!o.note.contains("session"), "{}", o.note);
    assert!(!o.note.contains("null"), "{}", o.note);
    assert!(o.note.contains(r#"label {"not":"other"}"#), "{}", o.note);
}

/// A ledger row keyed `key`, in the security packs' scope.
fn security(row: &LedgerRow, key: &str) -> NewRecord {
    let mut r = NewRecord::json(kinds::LEDGER, None, row).unwrap();
    r.key = Some(key.into());
    r.scoped("judge:security")
}

/// A press on a notice names only its judgment. The note, read from the ledger, says what that
/// judgment said: the tool it judged, its posture and that a task's turn made it, each label in
/// its act band and `risky`, each with its percent. A label under its act band, and one in its
/// act band that leans no, are not what the notice told, so they are not named.
#[test]
fn a_wrong_label_note_says_what_its_judgment_said() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("store")).unwrap();
    let band = |v: f64, b: &str| json!({"band": b, "top": {"kind": "noul", "value": v >= 0.5}, "value": v});
    let call = LedgerRow::new(
        LedgerKind::JudgeCall,
        Some("ses_x"),
        None,
        json!({
            "id": "jdg_a",
            "pack": "security.v5",
            "answers": [
                {"question": "risky", "band": band(0.12, "act")},
                {"question": "self", "band": band(0.91, "act")},
                {"question": "secrets", "band": band(0.66, "confirm")},
                {"question": "persistence", "band": band(0.03, "act")},
            ],
            "context": {"tool": "proc.run", "posture": "notify", "class": "task", "call": "act_1"},
        }),
    );
    let label = LedgerRow::new(
        LedgerKind::JudgeLabel,
        Some("ses_x"),
        None,
        json!({"judgment": "jdg_a", "pack": "security.v5", "label": "wrong", "source": "operator"}),
    );
    store
        .append(&[security(&call, "jdg_a"), security(&label, "lbl_a")])
        .unwrap();
    let now = theseus_protocol::now_unix_ms();
    let obs = from_ledger(&store, now - 60_000, now + 60_000).unwrap();
    let o = obs
        .iter()
        .find(|o| o.key == "judge.wrong:security.v5")
        .expect("filed");
    for said in [
        "jdg_a",
        "proc.run",
        "notify",
        "task",
        "self 91%",
        "risky 12%",
    ] {
        assert!(o.note.contains(said), "{said}: {}", o.note);
    }
    assert!(!o.note.contains("secrets"), "{}", o.note);
    assert!(!o.note.contains("persistence"), "{}", o.note);
}

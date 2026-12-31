use super::*;

fn label(flag: Flag, node: &str, at_ms: u64) -> Label {
    of_kind(flag, node, at_ms, ItemKind::ToolResult)
}

/// A label raised by an item of `kind`.
fn of_kind(flag: Flag, node: &str, at_ms: u64, kind: ItemKind) -> Label {
    Label {
        flag,
        node: Some(node.into()),
        kind,
        source: "fs.read".into(),
        confidence: 0.9,
        band: Band::Act,
        at_ms,
        judgment: "jdg_1".into(),
    }
}

/// The one session these pure tests read for.
const SID: &str = "ses_1";

fn read(flags: &ContentFlags) -> Reading<'_> {
    Reading {
        session: SID,
        flags,
    }
}

fn asked(outcome: &str, answers: Vec<Answer>) -> Asked {
    Asked {
        pack: "content.v5".into(),
        at_ms: 5,
        outcome: outcome.into(),
        answers,
        pieces: 1,
        truncated: false,
    }
}

fn no(q: Flag) -> Answer {
    Answer {
        question: q,
        choice: "no".into(),
        confidence: 0.95,
        band: Band::Act,
    }
}

/// **(a) A failure is never clean**, and never unmakes an answer: a failed ask reads `failed`, a later answer
/// replaces it, and a later failure leaves the answer kept.
#[test]
fn a_failed_ask_is_failed_and_never_clean() {
    let s = ContentFlags::default();
    let mut i = ItemLabels::new("n1", ItemKind::ToolResult, "fs.read", 1);
    i.asked(asked("failed", vec![]));
    assert_eq!(state(Some(&i), read(&s)), "failed");
    assert_eq!(
        view("n1", Some(&i), read(&s), vec![]).line(),
        "failed (failed)"
    );
    i.asked(asked("answered", vec![no(Flag::Secret)]));
    assert_eq!(state(Some(&i), read(&s)), "clean");
    i.asked(asked("refused", vec![]));
    assert_eq!(
        state(Some(&i), read(&s)),
        "clean",
        "a later failure keeps the answer"
    );
    assert_eq!(
        i.asked.as_ref().map(|a| a.outcome.as_str()),
        Some("answered")
    );
}

/// An item asked and answered `no` throughout reads "asked, clean", each question it was asked with its band,
/// and a question the pack did not ask (`injection`, of the owner's words) reads `not_asked`. No record at all
/// is "not judged then".
#[test]
fn clean_not_asked_and_not_judged_are_told_apart() {
    let s = ContentFlags::default();
    let mut i = ItemLabels::new("n1", ItemKind::OperatorMessage, "operator message", 1);
    let answers = [Flag::Secret, Flag::Confidential, Flag::Personal];
    i.asked(asked("answered", answers.into_iter().map(no).collect()));
    let v = view("n1", Some(&i), read(&s), vec!["topic:rust".into()]);
    assert_eq!(v.state, "clean");
    assert_eq!(v.line(), "asked, clean; topics topic:rust");
    let q = |w: &str| {
        v.questions
            .iter()
            .find(|q| q.question == w)
            .cloned()
            .unwrap()
    };
    assert_eq!(q("injection").said, "not_asked");
    assert_eq!(q("secret").said, "no");
    assert_eq!(q("secret").band.as_deref(), Some("act"));
    let none = view("n2", None, read(&s), vec![]);
    assert_eq!(
        (none.state.as_str(), none.line()),
        ("not_judged", "not judged then".into())
    );
}

/// A flag on the item reads with its band, confidence and pack; a label no model raised reads
/// `deterministic`; one the owner cleared reads `removed`; and a second raise keeps the first label.
#[test]
fn a_flag_reads_its_band_and_pack_and_a_cleared_one_reads_removed() {
    let s = ContentFlags::default();
    let mut i = ItemLabels::new("n1", ItemKind::PersonMessage, "discord:dm", 1);
    i.asked(asked("answered", vec![no(Flag::Secret)]));
    let mut l = label(Flag::Personal, "n1", 2);
    l.band = Band::Confirm;
    l.confidence = 0.91;
    assert!(raise(&mut i, l));
    assert!(!raise(&mut i, label(Flag::Personal, "n1", 8)));
    let mut d = label(Flag::Confidential, "n1", 3);
    d.judgment = String::new();
    assert!(raise(&mut i, d));
    let v = view("n1", Some(&i), read(&s), vec![]);
    assert_eq!(v.state, "labelled");
    assert_eq!(
        v.line(),
        "confidential (act 0.90, deterministic), personal (confirm 0.91, content.v5)"
    );
    clear(&mut i, Flag::Personal, "the owner", "cli", 9);
    assert!(
        !raise(&mut i, label(Flag::Personal, "n1", 10)),
        "it stays cleared"
    );
    let v = view("n1", Some(&i), read(&s), vec![]);
    assert_eq!(
        v.line(),
        "confidential (act 0.90, deterministic), personal removed"
    );
    let p = v.flags.iter().find(|f| f.flag == "personal").unwrap();
    assert_eq!(p.removed.as_deref(), Some("the owner cli"));
}

/// The record is a META family of its own, keyed by the node, and an older reader's shape (no ask, no
/// removals) decodes.
#[test]
fn the_record_is_keyed_by_its_node_and_decodes_sparse() {
    let i = ItemLabels::new("nod_1", ItemKind::Reply, "reply", 4);
    let r = i.record().unwrap();
    assert_eq!(r.kind, kinds::META);
    assert_eq!(r.key.as_deref(), Some("labels.nod_1"));
    let back: ItemLabels = serde_json::from_slice(&r.payload).unwrap();
    assert_eq!(back, i);
    let sparse: ItemLabels =
        serde_json::from_str(r#"{"node":"n","kind":"tool_result","source":"s","entered_ms":1}"#)
            .unwrap();
    assert!(sparse.asked.is_none() && sparse.raised.is_empty());
}

/// **3. What an older build removed.** Its removal kept on the item speaks for the session it was made in alone; one
/// on a session's own record covers an input that had entered by then, and never a reply. The owner's clearing of the
/// item (`clear`) covers it for every reader.
#[test]
fn an_older_builds_removals_still_cover_what_they_covered() {
    let none = ContentFlags::default();
    let at = |session, flags| Reading { session, flags };
    let mut i = ItemLabels::new("n1", ItemKind::PersonMessage, "discord:dm", 5);
    raise(&mut i, label(Flag::Personal, "n1", 6));
    i.removed.push(ItemRemoved {
        session: "ses_fork".into(),
        flag: Flag::Personal,
        by: "the owner".into(),
        via: "cli".into(),
        at_ms: 9,
    });
    assert!(!i.stands(Flag::Personal, at("ses_fork", &none)));
    assert!(i.stands(Flag::Personal, at(SID, &none)));
    let old = |at_ms| ContentFlags {
        removed: vec![crate::content::Removed {
            flag: Flag::Personal,
            by: "the owner".into(),
            via: "cli".into(),
            at_ms,
        }],
        ..ContentFlags::default()
    };
    let (after, before) = (old(5), old(4));
    assert!(!i.stands(Flag::Personal, at(SID, &after)), "it had entered");
    assert!(i.stands(Flag::Personal, at(SID, &before)), "it came later");
    let mut reply = ItemLabels::new("r1", ItemKind::Reply, "reply", 5);
    raise(
        &mut reply,
        of_kind(Flag::Personal, "r1", 6, ItemKind::Reply),
    );
    assert!(reply.stands(Flag::Personal, at(SID, &after)));
    clear(&mut i, Flag::Personal, "the owner", "cli", 9);
    assert!(!i.stands(Flag::Personal, at(SID, &none)));
}

/// An item labelled before items kept their own is read from what its session's record held of it.
#[test]
fn a_label_that_stands_on_an_old_record_alone_is_its_items() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("store")).unwrap();
    let mut rec =
        crate::session::SessionRecord::new(theseus_protocol::SessionKind::Conversation, None);
    let mut old = ContentFlags::default();
    old.raise(label(Flag::Injection, "n1", 2));
    rec.data = Some(Box::new(old));
    store.put_session(&rec.session_id, &rec).unwrap();
    let on = |node: &str, sid: &str| standing(&store, node, sid, Flag::Injection).unwrap();
    assert_eq!(on("n1", &rec.session_id).map(|l| l.at_ms), Some(2));
    assert!(on("n2", &rec.session_id).is_none());
    assert!(on("n1", "ses_none").is_none());
}

/// **4. A cut is never clean.** An answer read in part (`truncated`) reads `failed (truncated)`, and so does
/// a reply the batch's piece bound cut out whole; a flag it raised still stands.
#[test]
fn an_item_read_in_part_is_never_clean() {
    let s = ContentFlags::default();
    let mut i = ItemLabels::new("n1", ItemKind::Reply, "reply", 1);
    let mut part = asked("answered", vec![no(Flag::Secret)]);
    part.truncated = true;
    i.asked(part);
    assert_eq!(
        view("n1", Some(&i), read(&s), vec![]).line(),
        "failed (truncated)"
    );
    let mut cut = ItemLabels::new("n2", ItemKind::Reply, "reply", 1);
    cut.asked(asked("truncated", vec![]));
    assert_eq!(state(Some(&cut), read(&s)), "failed");
    raise(&mut i, of_kind(Flag::Personal, "n1", 2, ItemKind::Reply));
    assert_eq!(state(Some(&i), read(&s)), "labelled");
}

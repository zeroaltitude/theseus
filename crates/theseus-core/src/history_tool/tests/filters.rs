//! The history tool's label filters (issue 86, the data-gap plan's lane 5), through the whole core: an import
//! search narrowed by `label` (a category), `source`, `include` and `exclude`; `exclude` on any read (an
//! exchange page, a category's page, an open); and the privacy rules that bind them. Every partition is searched
//! when nothing is named (the owner's D4); a partner label keeps one partner's conversations in or out; an
//! exclude only ever narrows; a name the filter does not know is refused, never skipped; an erased tag stays gone.

use std::collections::BTreeSet;
use std::sync::Arc;

use serde_json::{json, Value};
use theseus_ontology::{Category, CategoryId, MemberList, Membership, Origin, Record};

use super::super::exclude::Terms;
use super::{answer, args, ex, noon_nov, pov, put, Board, Ex, HERE};
use crate::content::{Flag, ItemKind, Label};
use crate::item_labels::{self, ItemLabels};
use crate::tests_imports::{episode, import, index_over};
use crate::view::Present;
use crate::Core;

/// A rig whose memory is live (a search reads the stand-in index).
fn rig() -> crate::tests_places::Rig {
    crate::tests_places::rig_with(|c| c.memory.mode = crate::config::MemoryMode::Live)
}

/// `answer` for session `me`'s turn, from `HERE`.
async fn ask(core: &Arc<Core>, me: &str, v: Value) -> Result<String, String> {
    // As of 22 November 2026, so a span such as `2026-11-11` reads.
    let at = crate::view::PointOfView {
        now_ms: noon_nov(22),
        ..pov(HERE, Present::Open)
    };
    answer(core, &Board::default(), (me, "t"), &at, &args(v))
        .await
        .map(|o| o.text)
}

/// One imported episode: its sensitivity, partner label, source and credential mark, and a word of its own.
fn ep(n: usize, (sens, partner): (&str, Option<&str>), source: &str, cred: bool) -> Value {
    let mut v = episode(
        n,
        sens,
        "2026-03-03T18:00:00Z",
        &format!("the reef notes {n}"),
    );
    v["source"] = json!(source);
    v["labels"]["partner"] = json!(partner.map(|p| format!("partner-candidate:{p}")));
    v["labels"]["credential_redacted"] = json!(cred);
    v["hash"] = json!(crate::import::episode::hash_of(&v));
    v
}

/// Four conversations: `[0]` a partner's (public), `[1]` another partner's (public), `[2]` personal from the wiki,
/// `[3]` company-confidential with a credential removed.
struct Four {
    ids: Vec<String>,
}

fn four(core: &Arc<Core>) -> Four {
    let ids = import(
        core,
        &[
            ep(1, ("public", Some("osprey")), "claude-cli", false),
            ep(2, ("public", Some("tern")), "claude-cli", false),
            ep(3, ("personal", None), "wiki", false),
            ep(4, ("company-confidential", None), "claude-cli", true),
        ],
    );
    // The stand-in index answers every node of these whatever it is asked: the core's own narrowing is what
    // these tests read.
    core.runner.memory.set_ask(index_over(core, ids.clone()));
    Four { ids }
}

/// The ids of `four` the page shows.
fn shown(f: &Four, page: &str) -> Vec<usize> {
    (0..f.ids.len())
        .filter(|i| page.contains(&f.ids[*i]))
        .collect()
}

async fn found(core: &Arc<Core>, me: &str, f: &Four, extra: Value) -> Vec<usize> {
    let mut v = json!({"place": "import", "words": "reef"});
    for (k, x) in extra.as_object().unwrap() {
        v[k] = x.clone();
    }
    let page = ask(core, me, v).await.unwrap();
    shown(f, &page)
}

fn id(kind: &str, local: &str) -> CategoryId {
    CategoryId::new(kind, local).unwrap()
}

fn write(core: &Core, records: Vec<Record>) {
    core.runner
        .ontology
        .write(&core.store, records, Origin::Operator, |_| Ok(vec![]))
        .unwrap();
}

fn file(session: &str, c: &CategoryId, at: u64) -> Record {
    Record::Members(MemberList {
        session: session.into(),
        kind: c.kind().into(),
        members: vec![Membership::operator(c.clone(), at)],
    })
}

/// A category `c` named `name`, holding `sessions`, newest filed last.
fn category(core: &Core, (c, name): (&CategoryId, &str), sessions: &[&String]) {
    let mut records = vec![Record::Category(Category::new(c.clone(), name, "operator"))];
    records.extend(
        sessions
            .iter()
            .enumerate()
            .map(|(i, s)| file(s, c, noon_nov(11) + i as u64)),
    );
    write(core, records);
}

/// With nothing named, every partition is searched: no partner is left out by default (D4).
#[tokio::test]
async fn by_default_every_partition_is_searched() {
    let r = rig();
    let me = crate::tests_places::session(&r.core, None);
    let f = four(&r.core);
    assert_eq!(found(&r.core, &me, &f, json!({})).await, vec![0, 1, 2, 3]);
    // An empty filter is no filter: nothing is left out, nothing is added.
    for empty in [
        json!({"exclude": ""}),
        json!({"exclude": []}),
        json!({"include": " , "}),
    ] {
        assert_eq!(found(&r.core, &me, &f, empty).await, vec![0, 1, 2, 3]);
    }
}

/// A partner label excludes, as a label and as one codename; another partner stays. The same label includes.
#[tokio::test]
async fn a_partner_label_excludes_and_includes() {
    let r = rig();
    let me = crate::tests_places::session(&r.core, None);
    let f = four(&r.core);
    let go = |v: Value| found(&r.core, &me, &f, v);
    assert_eq!(go(json!({"exclude": "partner"})).await, vec![2, 3]);
    assert_eq!(
        go(json!({"exclude": "partner:osprey"})).await,
        vec![1, 2, 3]
    );
    assert_eq!(
        go(json!({"exclude": "PARTNER-CANDIDATE:Tern"})).await,
        vec![0, 2, 3]
    );
    assert_eq!(go(json!({"include": "partner:osprey"})).await, vec![0]);
    assert_eq!(go(json!({"include": "partner"})).await, vec![0, 1]);
    assert_eq!(
        go(json!({"include": ["partner:osprey", "partner:tern"]})).await,
        vec![0, 1]
    );
    // Both: the exclude wins, whatever the include says.
    assert_eq!(
        go(json!({"include": "partner", "exclude": "partner:tern"})).await,
        vec![0]
    );
    assert!(
        go(json!({"include": "partner:osprey", "exclude": "partner"}))
            .await
            .is_empty()
    );
    // The page says what it left out and what it kept.
    let page = ask(
        &r.core,
        &me,
        json!({"place": "import", "words": "reef", "exclude": "partner", "include": "public"}),
    )
    .await
    .unwrap();
    assert!(
        page.contains("keeping only public") && page.contains("leaving out partner"),
        "{page}"
    );
}

/// `source`, the sensitivities and the credential mark narrow too, alone and together.
#[tokio::test]
async fn a_source_and_the_import_labels_narrow_the_search() {
    let r = rig();
    let me = crate::tests_places::session(&r.core, None);
    let f = four(&r.core);
    let go = |v: Value| found(&r.core, &me, &f, v);
    assert_eq!(go(json!({"source": "wiki"})).await, vec![2]);
    assert_eq!(go(json!({"source": "claude-cli"})).await, vec![0, 1, 3]);
    assert!(go(json!({"source": "no-such-source"})).await.is_empty());
    assert_eq!(go(json!({"exclude": "personal"})).await, vec![0, 1, 3]);
    assert_eq!(
        go(json!({"exclude": "credential-redacted"})).await,
        vec![0, 1, 2]
    );
    assert_eq!(
        go(json!({"include": "company-confidential"})).await,
        vec![3]
    );
    assert_eq!(
        go(json!({"source": "claude-cli", "exclude": "partner,credential-redacted"})).await,
        Vec::<usize>::new()
    );
    assert_eq!(
        go(json!({"source": "claude-cli", "include": "public", "exclude": "partner:tern"})).await,
        vec![0]
    );
}

/// An exclude can only narrow: whatever it names, what it reads is inside what the same call read without it.
#[tokio::test]
async fn an_exclude_only_narrows() {
    let r = rig();
    let me = crate::tests_places::session(&r.core, None);
    let f = four(&r.core);
    let all: BTreeSet<usize> = found(&r.core, &me, &f, json!({}))
        .await
        .into_iter()
        .collect();
    for names in [
        "partner",
        "partner:osprey",
        "personal",
        "secret",
        "confidential,injection",
        "public",
        "company-confidential,partner-confidential",
        "credential-redacted",
        "partner,personal,public,company-confidential,credential-redacted",
    ] {
        let some: BTreeSet<usize> = found(&r.core, &me, &f, json!({"exclude": names}))
            .await
            .into_iter()
            .collect();
        assert!(some.is_subset(&all), "{names}: {some:?} not inside {all:?}");
    }
    // Every label excluded: nothing at all.
    let none = found(
        &r.core,
        &me,
        &f,
        json!({"exclude": "public,personal,company-confidential,partner-confidential"}),
    )
    .await;
    assert!(none.is_empty(), "{none:?}");
}

/// An import search with `extra` added, which is refused.
async fn refusal(core: &Arc<Core>, me: &str, extra: Value) -> String {
    let mut base = json!({"place": "import", "words": "reef"});
    for (k, x) in extra.as_object().unwrap() {
        base[k] = x.clone();
    }
    ask(core, me, base).await.expect_err("refused")
}

/// A filter that would read as nothing is refused, never skipped: a skipped one would read wider than asked.
#[tokio::test]
async fn a_filter_that_names_nothing_it_knows_is_refused() {
    let r = rig();
    let me = crate::tests_places::session(&r.core, None);
    let f = four(&r.core);
    let refused = |v: Value| refusal(&r.core, &me, v);
    let said = refused(json!({"exclude": "partnr"})).await;
    assert!(
        said.contains("not a label") && said.contains("partner:<name>"),
        "{said}"
    );
    assert!(refused(json!({"exclude": "secret, partner:"}))
        .await
        .contains("names no partner"));
    // A content label alone keeps nothing among imports: refused for include, where it would narrow nothing.
    assert!(refused(json!({"include": "secret"}))
        .await
        .contains("not content labels"));
    assert!(refused(json!({"include": "public, bogus"}))
        .await
        .contains("not a label"));
    // `source` and `include` narrow an import search only: elsewhere they would silently read everything.
    for v in [json!({"source": "wiki"}), json!({"include": "public"})] {
        let mut v = v;
        v["when"] = json!("2026-11-11");
        let said = ask(&r.core, &me, v).await.expect_err("refused");
        assert!(said.contains("place \"import\""), "{said}");
    }
    // Refused whichever read it rides on, a bare page and an open included.
    assert!(ask(&r.core, &me, json!({"exclude": "nope"})).await.is_err());
    assert!(ask(
        &r.core,
        &me,
        json!({"open": f.ids[0].clone(), "exclude": "nope"})
    )
    .await
    .is_err());
}

/// `label` on an import search: a category's holders only, however the other filters combine; a category that
/// holds no imported session reads nothing, never everything; an unknown one says so.
#[tokio::test]
async fn a_label_keeps_an_import_search_to_the_sessions_that_hold_it() {
    let r = rig();
    let me = crate::tests_places::session(&r.core, None);
    let f = four(&r.core);
    let reefs = id("topic", "reefs");
    // [0], [1] and [2] hold it; [3] does not (the stand-in index still answers it).
    category(
        &r.core,
        (&reefs, "Reefs"),
        &[&f.ids[0], &f.ids[1], &f.ids[2]],
    );
    let go = |v: Value| found(&r.core, &me, &f, v);
    assert_eq!(go(json!({"label": "topic:reefs"})).await, vec![0, 1, 2]);
    assert_eq!(
        go(json!({"label": "Reefs"})).await,
        vec![0, 1, 2],
        "its exact name"
    );
    assert_eq!(
        go(json!({"label": "topic:reefs", "exclude": "partner"})).await,
        vec![2]
    );
    assert_eq!(
        go(json!({"label": "topic:reefs", "exclude": "partner:osprey", "source": "claude-cli"}))
            .await,
        vec![1]
    );
    assert_eq!(
        go(json!({"label": "topic:reefs", "include": "public", "exclude": "partner:tern"})).await,
        vec![0]
    );
    // An include of a label held only outside the category adds nothing to it.
    assert!(
        go(json!({"label": "topic:reefs", "include": "company-confidential"}))
            .await
            .is_empty()
    );
    // A category that holds no imported session: nothing, not every session.
    let empty = id("topic", "kelp-beds");
    write(
        &r.core,
        vec![Record::Category(Category::new(
            empty,
            "Kelp beds",
            "operator",
        ))],
    );
    let page = ask(
        &r.core,
        &me,
        json!({"place": "import", "words": "reef", "label": "topic:kelp-beds"}),
    )
    .await
    .unwrap();
    assert!(shown(&f, &page).is_empty(), "{page}");
    // Held by a live session only: no imported conversation either.
    let live = id("topic", "ferries");
    category(&r.core, (&live, "Ferries"), &[&me]);
    assert!(go(json!({"label": "topic:ferries"})).await.is_empty());
    // An unknown id is said, with its nearest names; a content label is no category.
    let said = ask(
        &r.core,
        &me,
        json!({"place": "import", "words": "reef", "label": "topic:reff"}),
    )
    .await
    .expect_err("an unknown category is the call's error");
    assert!(
        said.contains("No such category") && said.contains("topic:reefs"),
        "{said}"
    );
    let said = ask(
        &r.core,
        &me,
        json!({"place": "import", "words": "reef", "label": "secret"}),
    )
    .await
    .expect_err("refused");
    assert!(said.contains("category"), "{said}");
}

/// A category held by imported sessions whose tag was later erased: the erased tag stays gone, from the
/// category's own search, from an include of its labels, and from a plain search.
#[tokio::test]
async fn an_erased_tag_stays_gone() {
    let r = rig();
    let me = crate::tests_places::session(&r.core, None);
    let mut keep = ep(11, ("public", Some("osprey")), "claude-cli", false);
    let mut gone = ep(12, ("public", Some("osprey")), "claude-cli", false);
    gone["import_tag"] = json!("tern-2026");
    gone["hash"] = json!(crate::import::episode::hash_of(&gone));
    keep["hash"] = json!(crate::import::episode::hash_of(&keep));
    let ids = import(&r.core, &[keep, gone]);
    r.core
        .runner
        .memory
        .set_ask(index_over(&r.core, ids.clone()));
    let f = Four { ids };
    let reefs = id("topic", "reefs");
    category(&r.core, (&reefs, "Reefs"), &[&f.ids[0], &f.ids[1]]);
    let both = |v: Value| found(&r.core, &me, &f, v);
    assert_eq!(both(json!({"label": "topic:reefs"})).await, vec![0, 1]);
    crate::import::write::erase(&r.core.store, "tern-2026", Some("a test"), "cli").unwrap();
    // A category's own page lists no session of an erased tag either.
    let listed = ask(&r.core, &me, json!({"label": "topic:reefs"}))
        .await
        .unwrap();
    assert_eq!(shown(&f, &listed), vec![0], "{listed}");
    for v in [
        json!({}),
        json!({"label": "topic:reefs"}),
        json!({"include": "partner:osprey"}),
        json!({"source": "claude-cli"}),
        json!({"label": "topic:reefs", "include": "public", "exclude": "personal"}),
    ] {
        assert_eq!(both(v.clone()).await, vec![0], "{v}");
    }
}

/// A category's page leaves out the imported sessions that hold an excluded import label, and lists the rest.
#[tokio::test]
async fn a_category_page_leaves_out_an_excluded_partners_sessions() {
    let r = rig();
    let me = crate::tests_places::session(&r.core, None);
    let f = four(&r.core);
    let reefs = id("topic", "reefs");
    category(
        &r.core,
        (&reefs, "Reefs"),
        &[&f.ids[0], &f.ids[1], &f.ids[2]],
    );
    let all = ask(&r.core, &me, json!({"label": "topic:reefs"}))
        .await
        .unwrap();
    assert_eq!(
        shown(&f, &all),
        vec![0, 1, 2],
        "every partition by default: {all}"
    );
    let some = ask(
        &r.core,
        &me,
        json!({"label": "topic:reefs", "exclude": "partner:osprey"}),
    )
    .await
    .unwrap();
    assert_eq!(shown(&f, &some), vec![1, 2], "{some}");
    let some = ask(
        &r.core,
        &me,
        json!({"label": "topic:reefs", "exclude": "partner"}),
    )
    .await
    .unwrap();
    assert_eq!(shown(&f, &some), vec![2], "{some}");
}

/// An open of an imported session an exclude names reads as no session here; without it, it opens.
#[tokio::test]
async fn an_open_of_an_excluded_session_reads_as_none() {
    let r = rig();
    let me = crate::tests_places::session(&r.core, None);
    let f = four(&r.core);
    let open = ask(&r.core, &me, json!({"open": f.ids[0].clone()}))
        .await
        .unwrap();
    assert!(open.contains("the reef notes 1"), "{open}");
    let said = ask(
        &r.core,
        &me,
        json!({"open": f.ids[0].clone(), "exclude": "partner:osprey"}),
    )
    .await
    .expect_err("excluded");
    assert!(
        said.contains("can be opened here") && !said.contains("reef notes"),
        "{said}"
    );
    // Another partner's, with the same exclude, still opens.
    let other = ask(
        &r.core,
        &me,
        json!({"open": f.ids[1].clone(), "exclude": "partner:osprey"}),
    )
    .await
    .unwrap();
    assert!(other.contains("the reef notes 2"), "{other}");
}

/// A message carrying an excluded content label is left out of an imported session's page and counted; an import
/// hit carrying one is left out of the search.
#[tokio::test]
async fn an_imported_message_with_an_excluded_content_label_is_left_out() {
    let r = rig();
    let me = crate::tests_places::session(&r.core, None);
    let f = four(&r.core);
    // Every node of the session (its message and its summary) carries the label.
    for (_, n) in r.core.store.session_nodes(&f.ids[2]).unwrap() {
        labelled(
            &r.core.store,
            &n.id,
            ItemKind::ToolResult,
            Flag::Secret,
            false,
        );
    }
    let go = |v: Value| found(&r.core, &me, &f, v);
    assert_eq!(go(json!({})).await, vec![0, 1, 2, 3]);
    assert_eq!(go(json!({"exclude": "secret"})).await, vec![0, 1, 3]);
    assert_eq!(
        go(json!({"exclude": "confidential,injection"})).await,
        vec![0, 1, 2, 3]
    );
    // `personal` names the sensitivity too: the personal conversation goes with it.
    assert_eq!(go(json!({"exclude": "personal"})).await, vec![0, 1, 3]);
    let page = ask(
        &r.core,
        &me,
        json!({"open": f.ids[2].clone(), "exclude": "secret"}),
    )
    .await
    .unwrap();
    assert!(
        !page.contains("the reef notes 3") && page.contains("your exclude leaves out"),
        "{page}"
    );
}

/// `node`'s record, raised `flag`.
fn labelled(store: &crate::store::Store, node: &str, kind: ItemKind, flag: Flag, removed: bool) {
    let mut item = ItemLabels::new(node, kind, "test", 1);
    item.raised.push(Label {
        flag,
        node: Some(node.into()),
        kind,
        source: "test".into(),
        confidence: 0.97,
        band: theseus_judge::band::Band::Confirm,
        at_ms: 1,
        judgment: String::new(),
    });
    if removed {
        let r = crate::content::Removed {
            flag,
            by: "the owner".into(),
            via: "cli".into(),
            at_ms: 2,
        };
        item_labels::removed(&mut item, "ses_any", &r);
    }
    store.append(&[item.record().unwrap()]).unwrap();
}

/// Exchanges on 11 November: one touched `secret`, one holding a `secret` label on its message record only (no
/// touch), one whose label the owner removed, one clean.
#[tokio::test]
async fn an_exclude_leaves_labelled_exchanges_off_a_page_and_never_adds_one() {
    let r = crate::tests_places::rig();
    let me = crate::tests_places::session(&r.core, None);
    let day = noon_nov(11);
    let one = |i: u64, things: &'static [&'static str]| Ex {
        at: day + i * 1_000,
        things,
        ..ex(i, HERE, &me)
    };
    // 1: a touch under the label; 2: the record on its message, no touch; 3: raised, then removed by the owner,
    // touched; 4: clean.
    put(&r.core.store, &one(1, &["label:secret"]));
    let (ask2, _) = put(&r.core.store, &one(2, &[]));
    labelled(
        &r.core.store,
        &ask2.id,
        ItemKind::OperatorMessage,
        Flag::Secret,
        false,
    );
    let (ask3, _) = put(&r.core.store, &one(3, &["label:secret"]));
    labelled(
        &r.core.store,
        &ask3.id,
        ItemKind::OperatorMessage,
        Flag::Secret,
        true,
    );
    put(&r.core.store, &one(4, &[]));
    let go = |v: Value| ask(&r.core, &me, v);
    let handles = |page: &str| -> BTreeSet<usize> {
        (1..=4)
            .filter(|i| page.contains(&format!("turn_{i:04}")))
            .collect()
    };
    let all = go(json!({"when": "2026-11-11"})).await.unwrap();
    assert_eq!(handles(&all), BTreeSet::from([1, 2, 3, 4]), "{all}");
    let some = go(json!({"when": "2026-11-11", "exclude": "secret"}))
        .await
        .unwrap();
    // The removed one stays out too: the exclude never reads a removal as a reason to add a line back.
    assert_eq!(handles(&some), BTreeSet::from([4]), "{some}");
    assert!(some.contains("leaving out secret"), "{some}");
    // Another flag names none of them.
    let other = go(json!({"when": "2026-11-11", "exclude": "personal, injection"}))
        .await
        .unwrap();
    assert_eq!(handles(&other), BTreeSet::from([1, 2, 3, 4]), "{other}");
    // On a label's own page too: the exchanges the label was raised in are what an exclude of it empties.
    let said = go(json!({"label": "secret", "when": "2026-11-11", "exclude": "secret"}))
        .await
        .unwrap();
    assert!(handles(&said).is_empty(), "{said}");
    // An open of an excluded exchange reads as nothing, and of a clean one as it did.
    assert!(go(json!({"open": "turn_0001", "exclude": "secret"}))
        .await
        .is_err());
    assert!(go(json!({"open": "turn_0004", "exclude": "secret"}))
        .await
        .is_ok());
    // Never wider: whatever is excluded reads a subset of the unexcluded read.
    for names in [
        "secret",
        "secret,personal",
        "injection",
        "confidential,secret",
    ] {
        let sub = go(json!({"when": "2026-11-11", "exclude": names}))
            .await
            .unwrap();
        assert!(handles(&sub).is_subset(&handles(&all)), "{names}");
    }
}

/// The names: any case, commas or spaces, a list; `personal` is a content label and a sensitivity; an unknown one
/// is an error that lists the names.
#[test]
fn the_names_are_read_in_any_case_and_an_unknown_one_is_refused() {
    let t = Terms::parse(Some("Secret, PARTNER:Osprey  public\tcredential-redacted")).unwrap();
    assert_eq!(t.flags, vec![Flag::Secret]);
    assert_eq!(t.labels.len(), 3);
    let both = Terms::parse(Some("personal")).unwrap();
    assert_eq!((both.flags.len(), both.labels.len()), (1, 1));
    assert!(Terms::parse(None).unwrap().is_empty());
    assert!(Terms::parse(Some("  ")).unwrap().is_empty());
    for bad in ["partner:", "partners", "sensitive", "secret;partner"] {
        let said = Terms::parse(Some(bad)).expect_err(bad);
        assert!(
            said.contains("partner:<name>") || said.contains("names no partner"),
            "{said}"
        );
    }
}

/// An open takes `exclude`, and nothing that narrows a search: `include` and `source` beside an open would read
/// as filters that held, so they are refused, whatever the place says.
#[tokio::test]
async fn include_and_source_are_refused_beside_an_open() {
    let r = rig();
    let me = crate::tests_places::session(&r.core, None);
    let f = four(&r.core);
    for extra in [
        json!({"include": "partner:osprey"}),
        json!({"source": "no-such-source"}),
        json!({"include": "bogus"}),
    ] {
        let mut v = json!({"place": "import", "open": f.ids[1].clone()});
        for (k, x) in extra.as_object().unwrap() {
            v[k] = x.clone();
        }
        let said = ask(&r.core, &me, v.clone()).await.expect_err("refused");
        assert!(
            said.contains("not an open") || said.contains("not a label"),
            "{said}"
        );
        v.as_object_mut().unwrap().remove("place");
        assert!(ask(&r.core, &me, v).await.is_err());
    }
    // `exclude` beside an open stays.
    let said = ask(
        &r.core,
        &me,
        json!({"place": "import", "open": f.ids[1].clone(), "exclude": "partner:osprey"}),
    )
    .await
    .unwrap();
    assert!(said.contains("the reef notes 2"), "{said}");
}

/// A stand-in index that keeps to the sessions a query names, as the real one does.
fn index_honoring(core: &Arc<Core>, all: Vec<String>) -> crate::recall::Ask {
    let base = index_over(core, all);
    Arc::new(move |p| {
        let only = p.filters.sessions.clone();
        let fut = base(p);
        Box::pin(async move {
            let mut r = fut.await?;
            if !only.is_empty() {
                r.hits.retain(|h| only.contains(&h.session_id));
            }
            Ok(r)
        })
    })
}

/// The window of sessions a book or a span makes (the newest 500) is the same call's with an exclude: an exclude
/// leaves sessions out of it and never lets an older one in. An include, as `book` does, selects before the cut.
#[tokio::test]
async fn an_exclude_never_lets_an_older_session_into_the_search_window() {
    let r = rig();
    let me = crate::tests_places::session(&r.core, None);
    // 500 newer conversations a partner's, one older company-confidential one holding the only `needleword`.
    let mut eps: Vec<Value> = (0..500)
        .map(|n| {
            let mut v = ep(100 + n, ("public", Some("osprey")), "claude-cli", false);
            v["as_of"] = json!({"start": "2026-03-03T18:00:00Z", "end": "2026-03-03T18:00:00Z"});
            v["hash"] = json!(crate::import::episode::hash_of(&v));
            v
        })
        .collect();
    let mut old = ep(9, ("company-confidential", None), "claude-cli", false);
    old["as_of"] = json!({"start": "2026-01-01T18:00:00Z", "end": "2026-01-01T18:00:00Z"});
    old["messages"][0]["text"] = json!("a needleword in the oldest conversation");
    old["hash"] = json!(crate::import::episode::hash_of(&old));
    eps.push(old);
    let ids = import(&r.core, &eps);
    r.core
        .runner
        .memory
        .set_ask(index_honoring(&r.core, ids.clone()));
    let oldest = ids[500].clone();
    let search = |extra: Value| {
        let mut v = json!({"place": "import:casebook", "words": "needleword"});
        for (k, x) in extra.as_object().unwrap() {
            v[k] = x.clone();
        }
        ask(&r.core, &me, v)
    };
    let plain = search(json!({})).await.unwrap();
    assert!(
        !plain.contains(&oldest),
        "the newest 500 are searched: {plain}"
    );
    for exclude in ["partner", "partner:osprey", "partner:other"] {
        let page = search(json!({"exclude": exclude})).await.unwrap();
        assert!(!page.contains(&oldest), "{exclude}: {page}");
    }
    // An include selects the sessions first, as a book does: the older one is then in the window.
    let page = search(json!({"include": "company-confidential"}))
        .await
        .unwrap();
    assert!(page.contains(&oldest), "{page}");
}

//! People's proposals one row per person (theseus-fvyx), on a fixture of
//! the owner's store's shape after the backfill (about 1,551 proposals under
//! about 298 names): one name proposed 76 times, a bare first name beside
//! the one full name it is a word of, a held person proposed as held, by
//! name and by first name, and a first name two full names hold. The rows,
//! their counts and order; `min_confidence` and `limit` over rows; a row's
//! one accept (its first name joins its person, no second person made) and
//! one reject; the bulk yes a row at a time, leaving the ambiguous one with
//! why until `as_person` picks. Every name here is invented.

use serde_json::json;
use theseus_judge::fake::FakeJev;
use theseus_judge::{Answer, Judgment};
use theseus_ontology::CategoryId;
use theseus_protocol::{
    OntologyCategoryAddParams, OntologyPersonProposals, OntologyProposalAcceptAllParams,
    OntologyProposalRejectAllParams, OntologyProposalsParams, OntologyProposalsResult,
};
use theseus_store::{kinds, NewRecord};

use super::tests::until_rows;
use super::tests_sweep::shut_gate;
use super::SCOPE;
use crate::ledger::LedgerRow;
use crate::tests_exchange_end::{session, Rig};

/// One planted proposal: its session, the candidate's name, its least
/// probability, and whom Jev matched (`new_person` or a held local id).
pub(super) struct Plant {
    pub(super) sid: String,
    pub(super) name: String,
    pub(super) confidence: f64,
    pub(super) whom: &'static str,
}

/// `people.v1` judgments made from `template` (a real one), one each,
/// written as the sink writes them: keyed by id, in the pack's scope.
pub(super) fn plant(r: &Rig, template: &LedgerRow, ps: &[Plant]) {
    let mut at = template.at_unix_ms;
    for chunk in ps.chunks(100) {
        let mut recs = Vec::new();
        for p in chunk {
            at += 1;
            let mut j: Judgment = serde_json::from_value(template.data.clone()).unwrap();
            j.id = format!("jdg_{}", uuid::Uuid::now_v7().simple());
            j.context["candidate"]["name"] = json!(p.name);
            j.context["candidate"]["handles"] = json!([]);
            for a in &mut j.answers {
                match (a.question.as_str(), &mut a.answer) {
                    ("real" | "involved", Answer::Noul { noul }) => *noul = p.confidence,
                    (
                        "match",
                        Answer::Choice {
                            choice, confidence, ..
                        },
                    ) => {
                        *choice = p.whom.into();
                        *confidence = p.confidence;
                    }
                    _ => {}
                }
            }
            let row = LedgerRow {
                at_unix_ms: at,
                kind: "judge.call".into(),
                session_id: Some(p.sid.clone()),
                turn_id: None,
                data: serde_json::to_value(&j).unwrap(),
            };
            recs.push(
                NewRecord::json(kinds::LEDGER, Some(&j.id), &row)
                    .unwrap()
                    .scoped(SCOPE),
            );
        }
        r.core.store.append(&recs).unwrap();
    }
}

/// The fixture's sessions that exist (the rest are only named), by the
/// person their proposals name, and how many proposals there are.
struct Fixture {
    marlo: Vec<String>,
    tern: Vec<String>,
    orrin: Vec<String>,
    kestrel: usize,
    total: usize,
}

/// The real sessions' proposals: each `(name, whom, confidence)` once a
/// session, `n` sessions made for them.
fn real(
    r: &Rig,
    ps: &mut Vec<Plant>,
    n: usize,
    each: impl Fn(usize) -> (&'static str, &'static str, f64),
) -> Vec<String> {
    let sids: Vec<String> = (0..n).map(|_| session(&r.core, None)).collect();
    for (k, s) in sids.iter().enumerate() {
        let (name, whom, confidence) = each(k);
        ps.push(Plant {
            sid: s.clone(),
            name: name.into(),
            confidence,
            whom,
        });
    }
    sids
}

/// A rig with the fixture planted: a real people.v1 judgment (the sweep's,
/// of Wren) to plant from, Orrin Vale held, 290 names proposed 1 to 9 times
/// each in sessions only named (1,450), and the rows a test answers.
async fn fixture() -> (FakeJev, Rig, Fixture) {
    let (jev, r, _private, _shared) = shut_gate(2.0).await;
    r.fake
        .script
        .lock()
        .unwrap()
        .push_back(super::tests::answer(json!([
            {"name": "Wren Halloway", "handles": [], "role_line": "", "evidence": ["L1"]}
        ])));
    r.core.people_sweep("nightly").await.unwrap();
    let template = until_rows(&r.core.store, "judge.call", 1).await.remove(0);
    let orrin_vale = OntologyCategoryAddParams {
        kind: Some("person".into()),
        name: "Orrin Vale".into(),
        ..Default::default()
    };
    r.core
        .ontology_category_add(&orrin_vale, "the CLI")
        .unwrap();
    let mut ps = Vec::new();
    for i in 0..290 {
        for k in 0..(i % 9 + 1) {
            ps.push(Plant {
                sid: format!("ses_fixture_{i}_{k}"),
                name: format!("Skerry{i} Holm{i}"),
                confidence: if i % 2 == 0 { 0.95 } else { 0.7 },
                whom: "new_person",
            });
        }
    }
    let new = "new_person";
    let pell = |k: usize| {
        (
            ["pell garrow", "Pell Garrow", "Pell Garrow"][k % 3],
            new,
            0.92,
        )
    };
    real(&r, &mut ps, 76, pell);
    let marlo = real(&r, &mut ps, 14, |k| {
        (if k < 10 { "Marlo Quill" } else { "Marlo" }, new, 0.8)
    });
    let terns = [
        "Tern Ashby",
        "Tern Ashby",
        "Tern Mallow",
        "Tern Mallow",
        "Tern",
    ];
    let tern = real(&r, &mut ps, 9, |k| (terns[k % 5], new, 0.9));
    let orrin = real(&r, &mut ps, 8, |k| match k {
        0..=3 => ("Orrin Vale", "orrin-vale", 0.93),
        4 | 5 => ("Orrin Vale", new, 0.93),
        _ => ("Orrin", new, 0.93),
    });
    real(&r, &mut ps, 3, |_| ("Kestrel", new, 0.75));
    plant(&r, &template, &ps);
    // The template's own proposal of Wren Halloway is listed too.
    let total = ps.len() + 1;
    assert!((1_550..1_700).contains(&total), "{total}");
    let f = Fixture {
        marlo,
        tern,
        orrin,
        kestrel: 3,
        total,
    };
    (jev, r, f)
}

fn row<'a>(people: &'a [OntologyPersonProposals], name: &str) -> &'a OntologyPersonProposals {
    people
        .iter()
        .find(|g| g.name == name)
        .unwrap_or_else(|| panic!("no row {name}"))
}

fn by_person(r: &Rig, min: Option<f64>, limit: u32) -> OntologyProposalsResult {
    r.core
        .ontology_proposals(&OntologyProposalsParams {
            by_person: true,
            min_confidence: min,
            limit: Some(limit),
            ..Default::default()
        })
        .unwrap()
}

/// The rows: one per person, their counts and order, a first name inside
/// its person, the ambiguous one flagged; `min_confidence` and `limit`.
fn the_rows(r: &Rig, total: usize) {
    let each = r
        .core
        .ontology_proposals(&OntologyProposalsParams {
            limit: Some(u32::MAX),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(
        each.proposals.len(),
        total,
        "every proposal, one by one (`--each`)"
    );
    assert!(each.people.is_empty());
    // 290 + Pell, Marlo Quill (Marlo inside), Tern Ashby, Tern Mallow, Tern
    // (flagged), Orrin Vale (by id, by name, Orrin inside), Kestrel, Wren.
    let all = by_person(r, None, u32::MAX);
    let names: Vec<&String> = all.people.iter().map(|g| &g.name).collect();
    assert!(all.proposals.is_empty(), "no topic's proposal");
    assert_eq!(all.people.len(), 290 + 8, "{names:?}");
    let n: usize = all.people.iter().map(|g| g.judgments.len()).sum();
    assert_eq!(n, total);
    let first = &all.people[0];
    let top = (first.name.as_str(), first.sessions, first.judgments.len());
    assert_eq!(top, ("Pell Garrow", 76, 76));
    assert!(first.new && first.key == "name:pell garrow" && first.as_person == "Pell Garrow");
    let m = row(&all.people, "Marlo Quill");
    assert_eq!(
        (m.sessions, m.first_names.clone()),
        (14, vec!["Marlo".to_string()])
    );
    assert!(
        names.iter().all(|n| *n != "Marlo"),
        "Marlo is inside Marlo Quill"
    );
    let o = row(&all.people, "Orrin Vale");
    assert_eq!(
        (o.key.as_str(), o.new, o.sessions),
        ("person:orrin-vale", false, 8)
    );
    assert_eq!(o.as_person, "person:orrin-vale");
    assert_eq!(o.first_names, ["Orrin"]);
    let t = row(&all.people, "Tern");
    assert_eq!(t.ambiguous, ["Tern Ashby", "Tern Mallow"]);
    assert!(t.first_names.is_empty() && t.judgments.len() == 1);
    let k = row(&all.people, "Kestrel");
    assert!(k.ambiguous.is_empty() && k.first_names.is_empty(), "{k:?}");
    let s7 = row(&all.people, "Skerry7 Holm7");
    let range = (s7.sessions, s7.confidence_min, s7.confidence_max);
    assert_eq!(range, (8, 0.7, 0.7));
    assert_eq!(s7.bands, ["confirm"]);
    let sure = by_person(r, Some(0.9), u32::MAX);
    assert!(sure.people.iter().all(|g| g.confidence_max >= 0.9));
    assert!(sure.people.iter().any(|g| g.name == "Skerry8 Holm8"));
    assert!(sure
        .people
        .iter()
        .all(|g| g.name != "Skerry7 Holm7" && g.name != "Kestrel"));
    let page = by_person(r, None, 50);
    assert_eq!((page.people.len(), page.people_more), (50, 298 - 50));
}

/// A row's one reject, and its one accept: Marlo joins Marlo Quill, one
/// person made.
fn a_rows_answers(r: &Rig, f: &Fixture) {
    let all = by_person(r, None, u32::MAX);
    let reject = OntologyProposalRejectAllParams {
        judgments: row(&all.people, "Kestrel").judgments.clone(),
        ..Default::default()
    };
    let no = r
        .core
        .ontology_proposal_reject_all(&reject, "the CLI")
        .unwrap();
    assert_eq!((no.rejected.len(), no.left.len()), (f.kestrel, 0), "{no:?}");
    let no = r
        .core
        .ontology_proposal_reject_all(&reject, "the CLI")
        .unwrap();
    assert_eq!((no.rejected.len(), no.left.len()), (0, f.kestrel), "{no:?}");
    assert!(no.left[0].contains("not listed now"), "{no:?}");
    let m = row(&all.people, "Marlo Quill");
    let accept = OntologyProposalAcceptAllParams {
        judgments: m.judgments.clone(),
        as_person: Some(m.as_person.clone()),
        ..Default::default()
    };
    let yes = r
        .core
        .ontology_proposal_accept_all(&accept, "the CLI")
        .unwrap();
    assert_eq!((yes.accepted.len(), yes.left.len()), (14, 0), "{yes:?}");
    let onto = r.core.runner.ontology.snapshot(&r.core.store).unwrap();
    let people: Vec<&str> = onto
        .categories()
        .filter(|c| c.kind() == theseus_ontology::person::KIND && c.name.contains("Marlo"))
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(
        people,
        ["Marlo Quill"],
        "no second person for the first name"
    );
    let mq = CategoryId::new("person", "marlo-quill").unwrap();
    for s in &f.marlo {
        assert!(onto.memberships(s).iter().any(|x| x.category == mq), "{s}");
    }
}

/// The bulk yes, a row at a time: the ambiguous Tern is left with why,
/// Orrin joins Orrin Vale, 76 proposals make one Pell Garrow; then Tern is
/// picked with `as_person`.
fn the_bulk_yes(r: &Rig, f: &Fixture) {
    let bulk = OntologyProposalAcceptAllParams {
        min_confidence: 0.9,
        ..Default::default()
    };
    let bulk = r
        .core
        .ontology_proposal_accept_all(&bulk, "the CLI")
        .unwrap();
    let tern_left: Vec<&String> = bulk.left.iter().filter(|l| l.contains("--as")).collect();
    assert_eq!(tern_left.len(), 1, "{:?}", bulk.left);
    assert!(
        tern_left[0].contains("Tern Ashby, Tern Mallow"),
        "{tern_left:?}"
    );
    let onto = r.core.runner.ontology.snapshot(&r.core.store).unwrap();
    let ov = CategoryId::new("person", "orrin-vale").unwrap();
    for s in &f.orrin {
        assert!(onto.memberships(s).iter().any(|x| x.category == ov), "{s}");
    }
    assert!(onto
        .categories()
        .all(|c| c.name != "Orrin" && c.name != "Tern"));
    let pg = onto
        .categories()
        .filter(|c| c.name.eq_ignore_ascii_case("Pell Garrow"));
    assert_eq!(pg.count(), 1, "one Pell Garrow from 76 proposals");
    let left = by_person(r, None, u32::MAX);
    let pick = OntologyProposalAcceptAllParams {
        judgments: row(&left.people, "Tern").judgments.clone(),
        as_person: Some("Tern Mallow".into()),
        ..Default::default()
    };
    let pick = r
        .core
        .ontology_proposal_accept_all(&pick, "the CLI")
        .unwrap();
    assert_eq!(pick.accepted.len(), 1, "{pick:?}");
    let onto = r.core.runner.ontology.snapshot(&r.core.store).unwrap();
    let tm = CategoryId::new("person", "tern-mallow").unwrap();
    assert!(onto
        .memberships(&f.tern[4])
        .iter()
        .any(|x| x.category == tm));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn proposals_are_one_row_per_person_with_first_names_inside() {
    let (_jev, r, f) = fixture().await;
    the_rows(&r, f.total);
    a_rows_answers(&r, &f);
    the_bulk_yes(&r, &f);
}

/// Two presses at once (a card double-clicked, a card and the cockpit) answer a proposal once
/// (theseus-p4k9): nine callers race to accept, to reject and to reject one by one the same
/// person's fourteen proposals at the same moment, and each proposal ends with exactly one label,
/// written by exactly one caller. Without the turn `answering()` gives them, every caller finds
/// the proposals open and each writes its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn overlapping_answers_to_one_persons_proposals_write_one_label_each() {
    use super::tests::rows;
    use theseus_protocol::OntologyProposalRejectParams;

    const CALLERS: usize = 9;
    let (_jev, r, _f) = fixture().await;
    let all = by_person(&r, None, u32::MAX);
    let m = row(&all.people, "Marlo Quill");
    let (js, as_person) = (m.judgments.clone(), m.as_person.clone());
    assert_eq!(js.len(), 14);
    let before = rows(&r.core.store, "judge.label").len();
    let go = std::sync::Arc::new(std::sync::Barrier::new(CALLERS));
    let hands: Vec<_> = (0..CALLERS)
        .map(|k| {
            let (core, go) = (r.core.clone(), go.clone());
            let (js, as_person) = (js.clone(), as_person.clone());
            tokio::task::spawn_blocking(move || {
                go.wait();
                match k % 3 {
                    0 => {
                        let yes = OntologyProposalAcceptAllParams {
                            judgments: js,
                            as_person: Some(as_person),
                            ..Default::default()
                        };
                        let done = core.ontology_proposal_accept_all(&yes, "the CLI");
                        done.unwrap().accepted.len()
                    }
                    1 => {
                        let no = OntologyProposalRejectAllParams {
                            judgments: js,
                            ..Default::default()
                        };
                        let done = core.ontology_proposal_reject_all(&no, "the CLI");
                        done.unwrap().rejected.len()
                    }
                    _ => {
                        let one = OntologyProposalRejectParams {
                            judgment: js[0].clone(),
                            ..Default::default()
                        };
                        usize::from(core.ontology_proposal_reject(&one, "the CLI").is_ok())
                    }
                }
            })
        })
        .collect();
    let mut taken = Vec::new();
    for h in hands {
        taken.push(h.await.unwrap());
    }
    assert_eq!(
        taken.iter().sum::<usize>(),
        js.len(),
        "each proposal is answered by one caller: {taken:?}"
    );
    let labels = rows(&r.core.store, "judge.label").len() - before;
    assert_eq!(
        labels,
        js.len(),
        "one label per proposal, however many callers: {taken:?}"
    );
}

/// `n` sessions, each with Pell Garrow proposed for it, a new person; their judgments, a session's
/// beside it.
async fn pells(n: usize) -> (FakeJev, Rig, Vec<(String, String)>) {
    let (jev, r, _private, _shared) = shut_gate(2.0).await;
    r.fake
        .script
        .lock()
        .unwrap()
        .push_back(super::tests::answer(json!([
            {"name": "Wren Halloway", "handles": [], "role_line": "", "evidence": ["L1"]}
        ])));
    r.core.people_sweep("nightly").await.unwrap();
    let template = until_rows(&r.core.store, "judge.call", 1).await.remove(0);
    let sids: Vec<String> = (0..n).map(|_| session(&r.core, None)).collect();
    let ps: Vec<Plant> = (sids.iter())
        .map(|s| Plant {
            sid: s.clone(),
            name: "Pell Garrow".into(),
            confidence: 0.95,
            whom: "new_person",
        })
        .collect();
    plant(&r, &template, &ps);
    let listed = open(&r);
    let of = |s: &String| {
        let p = listed.iter().find(|(sid, _)| sid == s).unwrap();
        (s.clone(), p.1.clone())
    };
    let mine = sids.iter().map(of).collect();
    (jev, r, mine)
}

/// The proposals that wait: each one's session and judgment.
fn open(r: &Rig) -> Vec<(String, String)> {
    r.core
        .ontology_proposals(&OntologyProposalsParams::default())
        .unwrap()
        .proposals
        .into_iter()
        .map(|p| (p.session_id, p.judgment))
        .collect()
}

/// One accept writes the person, the operator's membership and the judgment's label in one frame, and
/// a second answer is refused; a reject writes its label alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_answer_is_one_frame_and_a_second_is_refused() {
    use super::tests::rows;
    use theseus_protocol::{OntologyProposalAcceptParams, OntologyProposalRejectParams};
    let (_jev, r, of) = pells(2).await;
    let frames = || r.core.store.stats().unwrap().frames_appended;
    let accept = OntologyProposalAcceptParams {
        judgment: of[0].1.clone(),
        ..Default::default()
    };
    let before = frames();
    let done = r.core.ontology_proposal_accept(&accept, "the CLI").unwrap();
    assert_eq!(frames() - before, 1, "one frame");
    assert_eq!(done.topic.as_deref(), Some("person:pell-garrow"));
    assert!(done
        .memberships
        .iter()
        .any(|m| (m.category.as_str(), m.origin.as_str()) == ("person:pell-garrow", "operator")));
    let labels = rows(&r.core.store, "judge.label");
    let l = labels.last().unwrap();
    assert_eq!(l.data["judgment"], of[0].1);
    assert_eq!(l.data["label"], "accepted");
    assert_eq!(l.data["question"], "match");
    let again = r.core.ontology_proposal_accept(&accept, "the CLI");
    assert!(again.unwrap_err().to_string().contains("answered already"));
    let reject = OntologyProposalRejectParams {
        judgment: of[1].1.clone(),
        note: Some("another Pell".into()),
        ..Default::default()
    };
    let done = r.core.ontology_proposal_reject(&reject, "the CLI").unwrap();
    assert_eq!(done.label, "rejected");
    assert!(done.memberships.is_empty());
    let labels = rows(&r.core.store, "judge.label");
    assert_eq!(labels.last().unwrap().data["note"], "another Pell");
}

/// An answer from someone else, or from a shared place, is refused through `judge_act` and writes
/// nothing: the proposals stay.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_answer_writes_nothing() {
    use crate::approval::{Answerer, Surface};
    use theseus_protocol::{OntologyProposalAcceptParams, OntologyProposalRejectParams};
    let (_jev, r, of) = pells(1).await;
    let (sid, judgment) = of[0].clone();
    let labels = || super::tests::rows(&r.core.store, "judge.label").len();
    let (open_before, labels_before) = (open(&r).len(), labels());
    for user in [222_222_222_222_222_222u64, crate::tests_exchange_end::OWNER] {
        let who = Answerer {
            label: format!("discord:{user}"),
            surface: Surface::Discord,
            discord: Some(theseus_protocol::DiscordOrigin {
                user_id: user.to_string(),
                channel_id: "314159265358979323".into(),
                guild_id: Some("27182818".into()),
            }),
            agent: None,
        };
        let accept = OntologyProposalAcceptParams {
            judgment: judgment.clone(),
            ..Default::default()
        };
        let e = r
            .core
            .ontology_proposal_accept(&accept, who.clone())
            .unwrap_err();
        assert!(
            e.downcast_ref::<crate::approval::Refusal>().is_some(),
            "{e:#}"
        );
        let reject = OntologyProposalRejectParams {
            judgment: judgment.clone(),
            ..Default::default()
        };
        assert!(r
            .core
            .ontology_proposal_reject(&reject, who.clone())
            .is_err());
        assert!(r
            .core
            .ontology_proposal_accept_all(&OntologyProposalAcceptAllParams::default(), who)
            .is_err());
    }
    assert_eq!(labels(), labels_before, "no label");
    let o = r.core.runner.ontology.snapshot(&r.core.store).unwrap();
    assert!(o.memberships(&sid).is_empty(), "no membership");
    assert_eq!(open(&r).len(), open_before, "the proposals stay");
}

/// One `ontology.proposal.accept_all` is one frame (theseus-6o8q8): the ontology is cloned, appended
/// and synced once for all it takes, and each still has its label and its membership.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_accept_all_of_many_is_one_frame_and_each_still_lands() {
    const N: usize = 12;
    let (_jev, r, of) = pells(N).await;
    let all = OntologyProposalAcceptAllParams {
        judgments: of.iter().map(|(_, j)| j.clone()).collect(),
        ..Default::default()
    };
    let before = r.core.store.stats().unwrap().frames_appended;
    let done = r
        .core
        .ontology_proposal_accept_all(&all, "the CLI")
        .unwrap();
    let frames = r.core.store.stats().unwrap().frames_appended - before;
    assert_eq!((done.accepted.len(), done.left.len()), (N, 0), "{done:?}");
    assert_eq!(frames, 1, "one frame for {N} accepts");
    let o = r.core.runner.ontology.snapshot(&r.core.store).unwrap();
    let pell = CategoryId::new("person", "pell-garrow").unwrap();
    for (s, _) in &of {
        assert!(o.memberships(s).iter().any(|m| m.category == pell), "{s}");
    }
    let left = open(&r);
    assert!(of.iter().all(|(s, _)| left.iter().all(|(l, _)| l != s)));
    let again = r
        .core
        .ontology_proposal_accept_all(&all, "the CLI")
        .unwrap();
    assert_eq!((again.accepted.len(), again.left.len()), (0, N));
}

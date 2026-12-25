//! The standing records an imported agent's feedback proposes
//! (theseus-a8n7): the import files proposals and no record; a proposal
//! reaches no prompt until the owner keeps it, and then it is a record for
//! that persona alone; a dismissed one is never proposed again; and a dry run
//! files nothing.

use std::path::Path;

use theseus_protocol::{
    PersonaImportParams, StandingListParams, StandingProposalAnswer, StandingProposalsParams,
    StandingScope,
};

use crate::approval::{Answerer, Surface};
use crate::config::{MemoryMode, PersonaConfig};
use crate::tests_recall::rig_with;

fn cli() -> Answerer {
    Answerer {
        label: "the CLI".into(),
        surface: Surface::Cli,
        discord: None,
        agent: None,
    }
}

fn import(dry_run: bool) -> PersonaImportParams {
    PersonaImportParams {
        from: Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/agents/wren")
            .display()
            .to_string(),
        name: "wren".into(),
        dry_run,
        ..Default::default()
    }
}

fn answer(id: &str) -> StandingProposalAnswer {
    StandingProposalAnswer {
        id: id.into(),
        ..Default::default()
    }
}

#[test]
fn feedback_is_proposed_never_live_and_kept_for_its_persona_alone() {
    let r = rig_with(MemoryMode::Off, |c| {
        c.personas.insert(
            "wren".into(),
            PersonaConfig {
                files: vec![crate::personas::test_soul("wren")],
                ..Default::default()
            },
        );
        c.personas.insert(
            "finch".into(),
            PersonaConfig {
                files: vec![crate::personas::test_soul("finch")],
                ..Default::default()
            },
        );
    });
    let c = &r.core;
    let live = || {
        c.standing_list(&StandingListParams::default(), cli())
            .unwrap()
            .records
    };
    let open = || {
        c.standing_proposals(&StandingProposalsParams::default(), cli())
            .unwrap()
            .proposals
    };

    let run = |dry| {
        let p = import(dry);
        c.persona_import(&p, c.persona_look(&p).unwrap(), &Default::default())
            .unwrap()
    };

    // A dry run says what it would propose and files nothing.
    let dry = run(true);
    assert_eq!(dry.proposals.len(), 3);
    assert!(open().is_empty());

    // The import files three proposals and not one record.
    let done = run(false);
    assert_eq!(done.proposals.len(), 3, "{:?}", done.proposals);
    assert!(
        live().is_empty(),
        "an import made a live record: {:?}",
        live()
    );
    let props = open();
    assert_eq!(props.len(), 3);
    assert!(props
        .iter()
        .all(|p| p.persona == "wren" && p.state == "open"));
    let rows = c
        .store
        .ledger_tail::<crate::ledger::LedgerRow>(1000)
        .unwrap();
    assert!(rows.iter().any(|(_, r)| r.is_kind("persona.imported")));

    // Importing again proposes nothing new.
    let again = run(false);
    assert!(again.proposals.is_empty() && again.proposals_known == 3);
    assert_eq!(open().len(), 3);

    // A keep is a record for the persona, and only then.
    let metres = props
        .iter()
        .find(|p| p.text.contains("metres"))
        .unwrap()
        .clone();
    let kept = c.standing_keep(&answer(&metres.id[..10]), cli()).unwrap();
    assert_eq!(kept.proposal.state, "kept");
    let rec = kept.record.unwrap();
    assert_eq!(rec.scope, StandingScope::Persona("wren".into()));
    assert_eq!(rec.text, metres.text);
    assert_eq!(rec.source, format!("persona-import:{}", metres.id));
    assert_eq!(live().len(), 1);
    assert_eq!(open().len(), 2);
    let e = c.standing_keep(&answer(&metres.id), cli()).unwrap_err();
    assert!(e.message.contains("already kept"), "{}", e.message);

    // A dismissal makes no record, and the words never come back.
    let brevity = open().into_iter().find(|p| p.text.contains("pad")).unwrap();
    let gone = c.standing_dismiss(&answer(&brevity.id), cli()).unwrap();
    assert!(gone.record.is_none() && gone.proposal.state == "dismissed");
    assert_eq!(live().len(), 1);
    let third = run(false);
    assert!(third.proposals.is_empty() && third.proposals_known == 3);
    let all = c
        .standing_proposals(
            &StandingProposalsParams {
                all: true,
                ..Default::default()
            },
            cli(),
        )
        .unwrap()
        .proposals;
    let states: Vec<_> = all.iter().map(|p| p.state.as_str()).collect();
    assert_eq!(
        states.iter().filter(|s| **s == "open").count(),
        1,
        "{states:?}"
    );

    // A proposal's id must name one.
    let e = c.standing_keep(&answer("stp_nosuch"), cli()).unwrap_err();
    assert!(e.message.contains("no open proposal"), "{}", e.message);
}

/// A scope names a persona that exists.
#[test]
fn a_persona_scope_names_a_configured_persona() {
    let r = rig_with(MemoryMode::Off, |c| {
        c.personas.insert(
            "wren".into(),
            PersonaConfig {
                files: vec![crate::personas::test_soul("wren")],
                ..Default::default()
            },
        );
    });
    let add = |name: &str| {
        r.core.standing_add(
            &theseus_protocol::StandingAddParams {
                text: "answer in metres".into(),
                scope: StandingScope::Persona(name.into()),
                ..Default::default()
            },
            cli(),
        )
    };
    assert!(add("wren").is_ok());
    let e = add("nobody").unwrap_err();
    assert!(
        e.message.contains("is no persona") && e.message.contains("wren"),
        "{}",
        e.message
    );
}

/// Which feedback is an order the judge says, asked once about each: never for a preview, and not again when the same
/// notes come once more. A kept one is a record of its kind.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_judge_says_which_feedback_is_an_order_and_is_asked_once() {
    use theseus_judge::fake::{FakeJev, Scripted as Jev};
    use theseus_protocol::{method, PersonaImportResult, StandingKind};
    let jev = FakeJev::start().unwrap();
    let kind = |option: &str| Jev::Choice {
        option: option.into(),
        confidence: 0.95,
    };
    jev.script_when("metres", None, "kind", kind("order"));
    jev.script("kind", kind("none"));
    let r = crate::tests_judge::rig_with(vec![], Some(&jev), |c| {
        c.judge.packs.remove(crate::judge::inbound::DIRECTIVE_PACK);
        c.personas.insert(
            "wren".into(),
            PersonaConfig {
                files: vec![crate::personas::test_soul("wren")],
                ..Default::default()
            },
        );
    });
    crate::tests_judge::warm(&r.core);
    let run = async |dry| {
        let p = serde_json::to_value(import(dry)).unwrap();
        let got = crate::import::tests::call(&r.core, method::PERSONA_IMPORT, p).await;
        serde_json::from_value::<PersonaImportResult>(got.unwrap()).unwrap()
    };
    assert_eq!(run(true).await.proposals.len(), 3);
    assert_eq!(jev.seen().len(), 0, "a preview asks nobody");
    let got = run(false).await.proposals;
    assert_eq!(jev.seen().len(), 3);
    for p in &got {
        let order = p.text.contains("metres");
        assert_eq!(p.kind == StandingKind::Order, order, "{p:?}");
    }
    let again = run(false).await;
    assert_eq!((again.proposals.len(), again.proposals_known), (0, 3));
    assert_eq!(jev.seen().len(), 3, "nothing is asked twice");
    let metres = got.iter().find(|p| p.text.contains("metres")).unwrap();
    let kept = r.core.standing_keep(&answer(&metres.id), cli()).unwrap();
    assert_eq!(kept.record.unwrap().kind, StandingKind::Order);
}

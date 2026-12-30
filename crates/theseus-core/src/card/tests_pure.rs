//! The card's pure parts (theseus-slvl.6): which episodes are evidence, how a
//! text is split into lines, how lines cluster and rank, which clusters are
//! fresh, and how an answer is read back. No store and no model.

use serde_json::json;
use theseus_protocol::{card_options, card_question, StandingKind, StandingScope};

use super::ask::{self, parse, shown};
use super::cluster::{cluster, fresh, similar};
use super::evidence::{classify, lines_of, Episode, Kind, Line};
use crate::import::{AsOf, EpisodeLabels, EpisodePlace, EpisodeTriage, ImportedFrom};

fn imported(kind: &str, name: Option<&str>, file: &str) -> ImportedFrom {
    ImportedFrom {
        tag: "t".into(),
        episode_id: "ep_x".into(),
        hash: "h".into(),
        source: "openclaw-store".into(),
        agent: None,
        place: EpisodePlace {
            kind: kind.into(),
            name: name.map(String::from),
            id: None,
        },
        labels: EpisodeLabels {
            sensitivity: "personal".into(),
            partner: None,
            topic: vec![],
            book_hint: None,
            credential_redacted: false,
        },
        triage: None,
        as_of: AsOf {
            start_ms: 1,
            end_ms: 2,
        },
        messages: 1,
        summary: false,
        file: file.into(),
        line: 1,
        imported_at_ms: 3,
        erased: None,
        diverged_at: vec![],
    }
}

#[test]
fn episodes_are_evidence_by_their_labels_alone() {
    assert_eq!(
        classify(&imported("file", Some("USER.md"), "x.jsonl")),
        Some(Kind::User)
    );
    assert_eq!(
        classify(&imported("file", Some("user-notes.md"), "x.jsonl")),
        Some(Kind::User)
    );
    assert_eq!(
        classify(&imported("file", Some("feedback_tests.md"), "x.jsonl")),
        Some(Kind::Feedback)
    );
    assert_eq!(
        classify(&imported("dm", None, "memory/feedback/a.md")),
        Some(Kind::Feedback)
    );
    let mut sop = imported("file", Some("deploys.md"), "x.jsonl");
    sop.labels.book_hint = Some("sop".into());
    assert_eq!(classify(&sop), Some(Kind::Sop));
    let mut dec = imported("dm", None, "x.jsonl");
    dec.triage = Some(EpisodeTriage {
        category: "decision_or_preference".into(),
        keep: 0.9,
        model: "m".into(),
    });
    assert_eq!(classify(&dec), Some(Kind::Decision));
    dec.triage.as_mut().unwrap().category = "chatter".into();
    assert_eq!(classify(&dec), None);
    assert_eq!(classify(&imported("dm", Some("users"), "x.jsonl")), None);
}

#[test]
fn a_note_splits_into_its_lines_and_a_short_one_is_dropped() {
    let text = "# Feedback\n\n- Never commit before the whole gate is green\n  on the branch\n- ok\n\n1. Run the gate again after a rebase\n\nSome plain paragraph that wraps\nacross two lines of text.";
    let got = lines_of(text);
    assert_eq!(
        got,
        vec![
            "Never commit before the whole gate is green on the branch".to_string(),
            "Run the gate again after a rebase".to_string(),
            "Some plain paragraph that wraps across two lines of text.".to_string(),
        ]
    );
}

fn ep(id: &str, at: u64, lines: &[&str]) -> Episode {
    Episode {
        id: id.into(),
        session_id: format!("ses_{id}"),
        kind: Kind::Decision,
        end_ms: at,
        anchor: format!("{id}_0"),
        from: "his own message".into(),
        partners: false,
        lines: lines
            .iter()
            .map(|t| Line {
                text: (*t).into(),
                node: format!("{id}_0"),
                at_ms: at,
            })
            .collect(),
    }
}

#[test]
fn restatements_cluster_and_support_ranks_before_recency() {
    let eps = vec![
        ep(
            "a",
            10,
            &["wants your opinion when you have one, not a menu of options"],
        ),
        ep(
            "b",
            20,
            &["give me your opinion instead of a menu of options"],
        ),
        ep("c", 30, &["keeps every commit behind a green gate"]),
        ep("d", 40, &["I want your opinion, not a menu of options"]),
    ];
    let cs = cluster(&eps);
    assert_eq!(cs.len(), 2, "{cs:?}");
    // The opinion cluster has three sources and ranks first, though the
    // gate line is newer than two of them.
    assert_eq!(cs[0].episodes.len(), 3);
    assert_eq!(cs[1].episodes.len(), 1);
    assert_eq!(cs[0].newest_ms, 40);
}

#[test]
fn a_cluster_is_fresh_while_most_of_its_episodes_are_new() {
    let eps = vec![
        ep(
            "a",
            1,
            &["wants your opinion when you have one, not a menu of options"],
        ),
        ep(
            "b",
            2,
            &["give me your opinion instead of a menu of options"],
        ),
        ep("c", 3, &["I want your opinion, not a menu of options"]),
    ];
    let c = &cluster(&eps)[0];
    let mut seen = std::collections::HashSet::new();
    assert!(fresh(c, &eps, &seen));
    seen.insert("a".to_string());
    assert!(fresh(c, &eps, &seen), "one of three seen: still mostly new");
    seen.insert("b".to_string());
    assert!(!fresh(c, &eps, &seen), "two of three seen: not fresh");
}

/// What was sent is remembered by the line: the rest of the same file is still to be read. (Planted revert: remember
/// the file.)
#[test]
fn a_line_that_was_sent_leaves_the_rest_of_its_file_fresh() {
    let eps = vec![ep(
        "a",
        1,
        &[
            "Prefers tide tables in metric units",
            "Answers go out before the evening ferry",
        ],
    )];
    let all = cluster(&eps);
    assert_eq!(all.len(), 2);
    let seen = all[0].said.iter().map(|(_, k)| k.clone()).collect();
    assert!(!fresh(&all[0], &eps, &seen));
    assert!(fresh(&all[1], &eps, &seen));
}

#[test]
fn similar_is_a_word_overlap_not_a_substring() {
    assert!(similar(
        "wants your opinion when you have one",
        "wants an opinion when you have one, not a menu of options"
    ));
    assert!(!similar("wants short answers", "keeps the build green"));
}

fn answer(cards: serde_json::Value) -> Vec<serde_json::Value> {
    vec![json!({"type": "tool_use", "id": "tu", "name": ask::TOOL, "input": {"cards": cards}})]
}

#[test]
fn a_statement_is_kept_only_when_it_cites_its_clusters_episodes() {
    let eps = vec![
        ep(
            "a",
            1,
            &["wants your opinion when you have one, not a menu of options"],
        ),
        ep(
            "b",
            2,
            &["give me your opinion instead of a menu of options"],
        ),
        ep(
            "c",
            3,
            &["keeps every commit behind a green gate before pushing"],
        ),
    ];
    let cs = cluster(&eps);
    let picked: Vec<usize> = (0..cs.len()).collect();
    let s = shown(&picked, &cs);
    assert_eq!(s[0].label, "K1");
    let e1 = s[0].episodes[0].0.clone();
    let e_other = s[1].episodes[0].0.clone();
    let content = answer(json!([
        {"cluster": "K1", "text": "wants an opinion, not a menu", "kind": "preference", "scope": "everywhere", "episodes": [e1]},
        {"cluster": "K2", "text": "cites an episode of another cluster", "kind": "fact", "scope": "everywhere", "episodes": [s[0].episodes[0].0.clone()]},
        {"cluster": "K9", "text": "no such cluster", "kind": "fact", "scope": "everywhere", "episodes": ["E1"]},
        {"cluster": "K2", "text": "", "kind": "fact", "scope": "everywhere", "episodes": [e_other]},
        {"cluster": "K2", "text": "gate green before a commit", "kind": "fact", "scope": "terminal", "episodes": [e_other]},
    ]));
    let got = parse(&content, &s, 0).unwrap();
    assert_eq!(got.dropped, 3, "{got:?}");
    assert_eq!(got.statements.len(), 2);
    assert_eq!(got.statements[0].kind, StandingKind::Preference);
    assert_eq!(got.statements[0].scope, StandingScope::Everywhere);
    assert_eq!(got.statements[1].kind, StandingKind::Fact);
    assert_eq!(
        got.statements[1].scope,
        StandingScope::Surface("terminal".into())
    );
    assert!(parse(&[json!({"type": "text", "text": "hm"})], &s, 0).is_none());
}

#[test]
fn the_question_says_what_the_owner_is_asked() {
    assert_eq!(
        card_question("wants your opinion when you have one", &StandingScope::Everywhere, 14),
        "Add to your own instruction file: 'About the owner: wants your opinion when you have one' (from 14 sources)? [Keep] [Edit] [Not this]"
    );
    assert!(
        card_question("x", &StandingScope::Surface("voice".into()), 1)
            .contains("(only when he writes through voice)")
    );
    assert!(card_question("x", &StandingScope::Everywhere, 1).contains("from 1 source)"));
    assert_eq!(card_options(), ["Keep", "Edit", "Not this"]);
}

#[test]
fn the_request_names_no_one_and_carries_the_tool() {
    let eps = vec![ep(
        "a",
        1,
        &["wants your opinion when you have one, not a menu of options"],
    )];
    let cs = cluster(&eps);
    let req = ask::request(
        "m",
        crate::catalog::Catalog::builtin().forcing("m"),
        &shown(&[0], &cs),
        &[],
        &|t| t.replace("opinion", "view"),
    );
    assert_eq!(req.tools.len(), 1);
    let body = req.messages[0]["content"][0]["text"].as_str().unwrap();
    assert!(
        body.contains("K1:") && body.contains("E1") && body.contains("view"),
        "{body}"
    );
    assert!(
        !body.contains("opinion"),
        "the scrub runs over every line sent"
    );
}

/// The committed fixture the daemon's test imports is the builder's export
/// (`THESEUS_GOLDEN=write` rewrites it), and every line is a valid episode.
#[test]
fn the_committed_fixture_is_the_builders_export() {
    let want = super::fixture::export_text(super::fixture::BASE_MS);
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/card/archive.jsonl");
    if std::env::var_os("THESEUS_GOLDEN").is_some_and(|v| v == "write") {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &want).unwrap();
    }
    let got = std::fs::read_to_string(&path).expect("tests/fixtures/card/archive.jsonl");
    assert!(
        got == want,
        "the fixture is stale: THESEUS_GOLDEN=write rewrites it"
    );
    for line in want.lines() {
        crate::import::episode::parse(line).expect("every fixture line is a valid episode");
    }
}

/// The instructions carry the who-and-on-whose-behalf rule, the specific
/// wording rule, and the setup rule; the tool offers `one_task` and
/// `conflicts`.
#[test]
fn the_instructions_keep_who_acts_and_on_whose_behalf() {
    let i = ask::INSTRUCTIONS;
    assert!(
        i.contains("Keep who acts and on whose behalf exactly as the lines say"),
        "{i}"
    );
    assert!(i.contains("not to speak on the owner's behalf"), "{i}");
    assert!(i.contains("in words a later turn could act on"), "{i}");
    assert!(i.contains("an assistant's instructions to itself"), "{i}");
    let t = ask::tool();
    let item = &t["input_schema"]["properties"]["cards"]["items"]["properties"];
    assert!(item["scope"]["enum"]
        .as_array()
        .unwrap()
        .contains(&json!(ask::ONE_TASK)));
    assert_eq!(item["conflicts"]["type"], "array");
}

/// A `one_task` statement is counted and not kept; what a statement's words say is the owner's to judge: each is a question
/// to him.
#[test]
fn a_one_task_statement_is_not_kept() {
    let eps = vec![ep(
        "c",
        3,
        &["For this repo, merge lanes with a plain merge"],
    )];
    let cs = cluster(&eps);
    let s = shown(&[0], &cs);
    let got = parse(
        &answer(json!([
            {"cluster": "K1", "text": "merges lanes with a plain merge", "kind": "preference", "scope": "one_task", "episodes": ["E1"]},
        ])),
        &s,
        0,
    )
    .unwrap();
    assert_eq!(
        (got.statements.len(), got.dropped, got.one_task),
        (0, 0, 1),
        "{got:?}"
    );
}

/// Of two statements that conflict, the better supported stays and the
/// other is noted; statements that conflict with none all stay.
#[test]
fn of_two_conflicting_statements_the_better_supported_stays() {
    use super::run::settle_conflicts;
    let eps = vec![
        ep("a", 1, &["ask before acting on anything in the harbour"]),
        ep("b", 2, &["please ask before acting on the harbour work"]),
        ep("c", 3, &["go ahead and act without waiting for a yes"]),
        ep("d", 4, &["keeps tide tables in metric units always"]),
    ];
    let cs = cluster(&eps);
    assert_eq!(cs[0].episodes.len(), 2, "{cs:?}");
    let st = |c: usize, text: &str, conflicts: Vec<usize>| ask::Statement {
        cluster: c,
        text: text.into(),
        kind: StandingKind::Preference,
        scope: StandingScope::Everywhere,
        conflicts,
    };
    let c_act = (0..cs.len()).find(|&i| cs[i].episodes == vec![2]).unwrap();
    let c_metric = (0..cs.len()).find(|&i| cs[i].episodes == vec![3]).unwrap();
    // The weaker names the stronger: the stronger stays.
    let (kept, notes) = settle_conflicts(
        &[
            st(c_act, "acts without asking", vec![0]),
            st(0, "asks before acting", vec![]),
            st(c_metric, "keeps tide tables metric", vec![]),
        ],
        &cs,
    );
    let texts: Vec<&str> = kept.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(texts, ["asks before acting", "keeps tide tables metric"]);
    assert_eq!(
        notes,
        ["kept 'asks before acting' over 'acts without asking': they conflict"]
    );
}

/// The card call forces its tool where thinking is off, and asks `auto` with
/// a strict, closed tool where it cannot be (theseus-yym79). (Planted
/// revert: the helper always forces.)
#[test]
fn the_card_request_forces_its_tool_only_where_thinking_is_off() {
    let eps = vec![ep("a", 1, &["wants your opinion when you have one"])];
    let cs = cluster(&eps);
    crate::provider::one_tool::assert_both_shapes(
        |how| ask::request("m", how, &shown(&[0], &cs), &[], &|t| t.to_string()),
        ask::TOOL,
    );
}

/// The day's noted block (theseus-6f8t0, the sitting's stop 5): today's open
/// observations only, newest first, capped, and nothing at all for a day with
/// none. (Planted revert: render every open observation.)
#[test]
fn the_noted_block_shows_todays_open_observations_only() {
    use super::noted::{render, MAX_LINES};
    use theseus_protocol::{CardObservation, ObservationKind, ObservationState};

    // Noon today and noon the day before, by the local day the block counts.
    let now = theseus_protocol::now_unix_ms();
    let obs = |n: usize, at_ms: u64, state: ObservationState, text: &str| CardObservation {
        id: format!("cob_{n}"),
        session: "ses_x".into(),
        nodes: vec![format!("nod_{n}")],
        kind: ObservationKind::Fact,
        text: text.into(),
        at_ms,
        contradicts: None,
        state,
        proposal: None,
    };
    let yesterday = now - 26 * 3_600_000;
    let all = vec![
        obs(1, now, ObservationState::Open, "Keeps a praying mantis"),
        obs(2, now, ObservationState::Used, "Reads the barometer"),
        obs(3, yesterday, ObservationState::Open, "Sails a grey dinghy"),
    ];
    let text = render(&all, now).unwrap();
    assert!(text.starts_with(super::noted::HEAD), "{text}");
    assert!(text.contains("Keeps a praying mantis"), "{text}");
    // The count in the head is today's open ones, and only they are lines.
    assert!(text.contains(", 1:"), "{text}");
    assert!(!text.contains("Reads the barometer"), "{text}");
    assert!(!text.contains("Sails a grey dinghy"), "{text}");
    assert_eq!(text.lines().count(), 2, "{text}");
    // The head says what they are, so a turn does not answer them.
    for says in [
        "notes, not records",
        "unless the owner asks",
        "never act on one as settled",
        // theseus-ectzg: the row's ask is "never acknowledged, thanked or
        // restated". This block carries its own framing rather than the
        // shared `content::CONTEXT_NOT_THE_OWNERS`, which would say the owner
        // did not write it when these are his own words quoted back; so its
        // head must carry the whole discipline, the thanking half included.
        "never thank the owner for one",
    ] {
        assert!(text.contains(says), "{says}: {text}");
    }
    // Nothing noted today: no block at all.
    assert!(render(&all[1..], now).is_none());
    assert!(render(&[], now).is_none());
    // Capped at MAX_LINES, with the head's count still the whole day's.
    let many: Vec<CardObservation> = (0..MAX_LINES + 4)
        .map(|n| {
            obs(
                n,
                now,
                ObservationState::Open,
                &format!("Hoists halyard {n}"),
            )
        })
        .collect();
    let text = render(&many, now).unwrap();
    assert_eq!(text.lines().count(), MAX_LINES + 1, "{text}");
    assert!(text.contains(&format!(", {}:", MAX_LINES + 4)), "{text}");
}

/// A line cut at its length stops before a value the vault knows: each line
/// holds the value whole or not at all.
#[test]
fn a_lines_cut_stops_before_a_known_value() {
    use crate::tests_cut_sites::{whole_or_absent, V};
    let board = crate::secrets::SecretBoard::empty();
    board.hold("cut_test", crate::secrets::Secret::new(V.into()));
    let words = "word ".repeat(58);
    let text = format!("- {words}{V} and the rest\n- {V} said once more in the next line");
    let got = lines_of(&text);
    assert_eq!(got.len(), 2, "{got:?}");
    for l in &got {
        whole_or_absent("a line", l, V);
    }
    assert_eq!(got[0], format!("{words}…"));
}

//! `look.classifications` (issue 118): the call is checked whole; the stages list every classification at its moment
//! with its questions, categories and bars and its stored record; a rubric is shown whole; and a search finds past
//! judgments by each key, shows the owner's labels, follows erasure and a conversation's mark for the input, and says
//! how far it read.

use serde_json::{json, Value};
use theseus_judge::pack::{self, Pack};
use theseus_protocol::LedgerKind;

use super::classifications::{ask_of, words, Ask};
use crate::node::Node;
use crate::tests_judge::{rig_on, texts};
use crate::tests_learning::{call_row, choice, judgment, row_at};

fn ask(v: Value) -> Ask {
    ask_of(&v).unwrap()
}

#[test]
fn a_call_is_checked_whole() {
    assert_eq!(ask(json!({})).what, "stages");
    assert_eq!(ask(json!({"do": "search"})).limit, 20);
    assert_eq!(ask(json!({"do": "search", "limit": 500})).limit, 50);
    for bad in [
        json!({"do": "rewrite"}),
        json!({"stage": "after_lunch"}),
        json!({"do": "search", "band": "maybe"}),
        json!({"do": "search", "answer": "opus"}),
        json!({"do": "show"}),
    ] {
        assert!(ask_of(&bad).is_err(), "{bad}");
    }
    assert_eq!(
        ask(json!({"do": "search", "text": "Harbour"}))
            .text
            .as_deref(),
        Some("harbour")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_stages_list_each_classification_at_its_moment_with_its_record() {
    let r = rig_on(texts(0), None, |_| {});
    let c = &r.core;
    let before = words(c, &ask(json!({})), "ses_me", "trn_me").unwrap();
    assert!(before.contains("## after_user_message"), "{before}");
    assert!(before.contains("## before_tool_call"));
    assert!(before.contains(&format!(
        "{} (not yet stored",
        crate::judge::inbound::ROUTE_PACK
    )));
    assert!(
        before.contains(
            "model: choice [haiku, sonnet, opus, fable, gpt_oss, astra, parent]; act 0.90, confirm 0.40; decides"
        ),
        "{before}"
    );
    assert!(before.contains("Search keys for past judgments"));
    crate::judge::rubrics::seed(&c.store, &[]).unwrap();
    let after = words(
        c,
        &ask(json!({"stage": "after_model_answer"})),
        "ses_me",
        "trn_me",
    )
    .unwrap();
    assert!(
        after.contains("## after_model_answer") && !after.contains("## after_user_message"),
        "{after}"
    );
    assert!(
        after.contains("loop.v3 (rb_loop_3; 3 stored versions)"),
        "{after}"
    );
    // One classification, wherever it is.
    let route = words(
        c,
        &ask(json!({"classification": "route"})),
        "ses_me",
        "trn_me",
    )
    .unwrap();
    assert!(
        route.contains("(rb_route_") && !route.contains("security."),
        "{route}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rubric_is_shown_whole_by_its_id_or_its_name() {
    let r = rig_on(texts(0), None, |_| {});
    let c = &r.core;
    let none = words(
        c,
        &ask(json!({"do": "show", "classification": "route.v14"})),
        "ses_me",
        "trn_me",
    )
    .unwrap();
    assert!(none.starts_with("No stored rubric route.v14"), "{none}");
    crate::judge::rubrics::seed(&c.store, &[]).unwrap();
    let (_, text) = pack::RETIRED_TEXTS
        .iter()
        .find(|(n, _)| *n == "route.v14")
        .unwrap();
    let by_name = words(
        c,
        &ask(json!({"do": "show", "classification": "route.v14"})),
        "ses_me",
        "trn_me",
    )
    .unwrap();
    assert!(
        by_name.contains("= route.v14 (classification route") && by_name.contains("retired"),
        "{by_name}"
    );
    assert!(by_name.ends_with(text));
    let id = by_name.split(' ').next().unwrap().to_string();
    let by_id = words(
        c,
        &ask(json!({"do": "show", "rubric": id})),
        "ses_me",
        "trn_me",
    )
    .unwrap();
    assert_eq!(by_id, by_name);
}

/// A route judgment of `pack` (its own digest), at `ms`, in `place`, with its input in a blob and its node named.
fn route_judgment(
    c: &crate::Core,
    id: &str,
    name: &str,
    pick: &str,
    place: &str,
    input: &str,
    node: &str,
) -> theseus_judge::Judgment {
    let text = pack::EMBEDDED
        .iter()
        .chain(pack::RETIRED_TEXTS.iter())
        .find(|(n, _)| *n == name)
        .unwrap()
        .1;
    let p = Pack::parse(text).unwrap();
    let blob = c.store.blobs().put(input.as_bytes()).unwrap();
    let options = ["haiku", "sonnet", "opus", "fable", "parent"];
    let mut j = judgment(
        id,
        name,
        vec![choice("model", pick, 0.95, &options)],
        json!({"session": "ses_other", "turn": format!("turn_{id}"), "node": node, "place_kind": place, "blob": blob}),
        100,
    );
    j.version = p.version;
    j.pack_sha256 = p.sha256;
    j
}

/// Three judgments (a retired route version's, labelled by the owner; two of the acting one, one of them on a node
/// since erased), the rubrics seeded: `a`'s judgment.
fn three(c: &crate::Core) -> theseus_judge::Judgment {
    crate::judge::rubrics::seed(&c.store, &[]).unwrap();
    let a = route_judgment(
        c,
        "jdg_a",
        "route.v14",
        "opus",
        "dm",
        "how should the tide tables be merged?",
        "nod_a",
    );
    let b = route_judgment(
        c,
        "jdg_b",
        crate::judge::inbound::ROUTE_PACK,
        "haiku",
        "discord_channel",
        "thanks!",
        "nod_b",
    );
    let e = route_judgment(
        c,
        "jdg_e",
        crate::judge::inbound::ROUTE_PACK,
        "sonnet",
        "dm",
        "the harbour plan, erased",
        "nod_e",
    );
    c.store
        .append(&[
            call_row(&a, 1_000),
            call_row(&b, 2_000),
            call_row(&e, 3_000),
        ])
        .unwrap();
    let label = row_at(
        LedgerKind::JudgeLabel,
        Some("ses_other"),
        json!({"id": "lbl_1", "judgment": "jdg_a", "question": "model", "label": "sonnet"}),
        4_000,
        "lbl_1",
        "route.v14",
    );
    let mut node = Node::user(
        "ses_other",
        Some("turn_jdg_e"),
        "operator",
        "the harbour plan",
    );
    node.id = "nod_e".into();
    c.store
        .append(&[
            label,
            node.record().unwrap(),
            node.erased(5_000, "a test's erase").record().unwrap(),
        ])
        .unwrap();
    a
}

/// The judgments a search shows, by id, in order.
fn ids(c: &crate::Core, v: Value) -> Vec<String> {
    let said = words(c, &ask(v), "ses_me", "trn_me").unwrap();
    said.lines()
        .filter_map(|l| {
            l.strip_prefix("- ")
                .map(|l| l.split(' ').next().unwrap().to_string())
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_search_finds_judgments_by_each_key() {
    let r = rig_on(texts(0), None, |_| {});
    let c = &r.core;
    let a = three(c);
    assert_eq!(
        ids(c, json!({"do": "search"})),
        ["jdg_e", "jdg_b", "jdg_a"],
        "newest first"
    );
    assert_eq!(
        ids(c, json!({"do": "search", "classification": "route.v14"})),
        ["jdg_a"]
    );
    assert_eq!(
        ids(
            c,
            json!({"do": "search", "question": "model", "answer": "haiku"})
        ),
        ["jdg_b"]
    );
    assert_eq!(
        ids(c, json!({"do": "search", "channel": "dm"})),
        ["jdg_e", "jdg_a"]
    );
    assert_eq!(
        ids(c, json!({"do": "search", "turn": "turn_jdg_b"})),
        ["jdg_b"]
    );
    assert_eq!(ids(c, json!({"do": "search", "label": "*"})), ["jdg_a"]);
    assert_eq!(
        ids(c, json!({"do": "search", "label": "sonnet"})),
        ["jdg_a"]
    );
    assert_eq!(
        ids(c, json!({"do": "search", "band": "escalate"})),
        Vec::<String>::new()
    );
    // By the rubric's record: the retired one's id.
    let rb = crate::judge::rubrics::find(&c.store, "route.v14", &a.pack_sha256)
        .unwrap()
        .unwrap()
        .id;
    assert_eq!(ids(c, json!({"do": "search", "rubric": rb})), ["jdg_a"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_search_follows_erasure_and_says_how_far_it_read() {
    let r = rig_on(texts(0), None, |_| {});
    let c = &r.core;
    three(c);
    // Words of the input: the erased judgment's never match, and its input is not shown.
    assert_eq!(ids(c, json!({"do": "search", "text": "TIDE"})), ["jdg_a"]);
    assert_eq!(
        ids(c, json!({"do": "search", "text": "harbour"})),
        Vec::<String>::new()
    );
    let shown = words(
        c,
        &ask(json!({"do": "search", "show_input": true})),
        "ses_me",
        "trn_me",
    )
    .unwrap();
    assert!(
        shown.contains("input: how should the tide tables be merged?"),
        "{shown}"
    );
    assert!(shown.contains("input not shown: erased"), "{shown}");
    assert!(!shown.contains("the harbour plan, erased"));
    assert!(shown.contains("labelled model=sonnet"));
    assert!(
        shown.contains("(rb_route_") && shown.contains("after_user_message channel=dm"),
        "{shown}"
    );
    // Bounded: one shown, more remain, and `before` goes on from there.
    let one = words(
        c,
        &ask(json!({"do": "search", "limit": 1})),
        "ses_me",
        "trn_me",
    )
    .unwrap();
    assert!(one.starts_with("1 judgments shown"), "{one}");
    let before: u64 = one
        .split("before=")
        .nth(1)
        .and_then(|s| {
            s.trim_end_matches(|ch: char| !ch.is_ascii_digit())
                .parse()
                .ok()
        })
        .expect("a cursor");
    assert_eq!(
        ids(c, json!({"do": "search", "before": before})),
        ["jdg_b", "jdg_a"]
    );
}

/// An older label is found past many newer ones (review r1): the labels are read page by page to the oldest, so a
/// judgment labelled before a thousand and more newer labels still shows its label and is found by `label`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_older_label_is_found_past_many_newer_ones() {
    let r = rig_on(texts(0), None, |_| {});
    let c = &r.core;
    three(c);
    let newer: Vec<_> = (0..1_200)
        .map(|i| {
            row_at(
                LedgerKind::JudgeLabel,
                Some("ses_other"),
                json!({"id": format!("lbl_n{i}"), "judgment": format!("jdg_gone_{i}"), "label": "noise"}),
                10_000 + i,
                &format!("lbl_n{i}"),
                "security.v6",
            )
        })
        .collect();
    c.store.append(&newer).unwrap();
    assert_eq!(
        ids(c, json!({"do": "search", "label": "sonnet"})),
        ["jdg_a"]
    );
    let said = words(c, &ask(json!({"do": "search"})), "ses_me", "trn_me").unwrap();
    assert!(
        said.contains("labelled model=sonnet") && !said.contains("Labels:"),
        "{said}"
    );
}

/// A daemon's core with deferral on, with or without the look, and with the machine looks a daemon has.
fn deferred(with: bool) -> (std::sync::Arc<crate::Core>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = crate::Config::example();
    cfg.server.state_dir = dir.path().to_string_lossy().into_owned();
    cfg.index.enabled = false;
    let store = crate::store::Store::open(&dir.path().join("store")).unwrap();
    let fake = std::sync::Arc::new(crate::provider::FakeProvider::scripted(vec![]));
    let mut parts = crate::rpc::Parts::for_tests(cfg, fake, store);
    parts.cfg.tools.defer.enabled = true;
    parts
        .toollets
        .push(std::sync::Arc::new(crate::look::machine::ProcList));
    parts
        .toollets
        .push(std::sync::Arc::new(crate::look::machine::HostInfo));
    if with {
        parts
            .toollets
            .push(std::sync::Arc::new(super::LookClassifications));
    }
    (crate::Core::build(parts).unwrap(), dir)
}

/// The tool is a family of its own, deferred everywhere, so no first request grows by it (the looks' family is held to
/// its own token bound, which it does not touch); what it costs once loaded is measured and bounded.
#[test]
fn its_family_is_deferred_and_its_cost_is_measured() {
    let (with, _a) = deferred(true);
    let (without, _b) = deferred(false);
    let d = with.tool_defer();
    for place in ["dm", "cli", "channel"] {
        let p = d.places.iter().find(|p| p.place == place).expect(place);
        let fam = p
            .families
            .iter()
            .find(|f| f.family == "classifications")
            .expect("the classifications family");
        assert_eq!(fam.tools, ["look_classifications"]);
        assert!(!fam.loaded, "{place}: deferred ({})", fam.why);
    }
    let fam_tokens = d.places[0]
        .families
        .iter()
        .find(|f| f.family == "classifications")
        .unwrap()
        .tokens;
    let added = |place: &str| {
        let (a, b) = (
            with.first_request(place).unwrap(),
            without.first_request(place).unwrap(),
        );
        assert_eq!(a.loaded, b.loaded, "{place}: it loads nothing by default");
        a.tokens - b.tokens
    };
    let (dm, cli) = (added("dm"), added("cli"));
    eprintln!("MEASURED classifications family: loads at {fam_tokens} tokens; deferred adds {dm} to a dm request, {cli} to a cli one");
    // The owner's rule: a family loads by default only below 400 tokens; deferred, it adds at most that.
    assert!(dm <= 400 && cli <= 400, "{dm} {cli}");
    assert!(fam_tokens > 0, "{fam_tokens}");
}

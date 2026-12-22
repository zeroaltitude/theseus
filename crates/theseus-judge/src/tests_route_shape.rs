//! route.v24's shape and quick cases (issue 131, parts 2 and 3; `packs/route.v24.shape.cases.toml`): invented messages
//! whose `tools` and `history` labels are options of the acting route pack's own questions, and whose `quick` follows
//! from them (no tool, and no more history than the last exchange or two), as the daemon reads a quick reply; and,
//! where a case labels the model, an option of its `model` question, the trivial turns gpt_oss's.

use serde::Deserialize;

use crate::pack::by_name;

const CASES: &str = include_str!("../packs/route.v24.shape.cases.toml");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    pack: String,
    #[serde(rename = "case")]
    cases: Vec<Case>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    id: String,
    message: String,
    #[serde(default)]
    previous: Option<String>,
    tools: String,
    history: String,
    quick: bool,
    /// The `model` label (the Q cases, issue 131, part 3).
    #[serde(default)]
    model: Option<String>,
}

#[test]
fn every_shape_label_is_an_option_of_the_packs_own_questions() {
    let f: File = toml::from_str(CASES).expect("the shape cases parse");
    let pack = by_name(&f.pack).expect("the file's pack is embedded");
    let options = |q: &str| -> Vec<String> {
        let d = pack
            .question(q)
            .unwrap_or_else(|| panic!("{} asks {q}", f.pack));
        assert!(!d.decides, "{q} decides nothing");
        d.options.iter().map(|o| o.id.clone()).collect()
    };
    let (tools, history) = (options("tools"), options("history"));
    let mut ids = std::collections::BTreeSet::new();
    for c in &f.cases {
        assert!(ids.insert(c.id.clone()), "{}: a duplicate id", c.id);
        assert!(
            !c.message.is_empty() && c.previous.as_deref() != Some(""),
            "{}",
            c.id
        );
        assert!(tools.contains(&c.tools), "{}: {}", c.id, c.tools);
        assert!(history.contains(&c.history), "{}: {}", c.id, c.history);
        let quick = c.tools == "no_tools" && matches!(c.history.as_str(), "none" | "recent");
        assert_eq!(c.quick, quick, "{}", c.id);
    }
    // Both kinds, and every option of each, are covered.
    assert!(f.cases.iter().any(|c| c.quick) && f.cases.iter().any(|c| !c.quick));
    for o in tools.iter().chain(&history) {
        assert!(
            f.cases.iter().any(|c| &c.tools == o || &c.history == o),
            "{o} has no case"
        );
    }
}

/// The Q cases (issue 131, part 3; the owner, 2026-12-16 22:27): each labels the model with an option of the acting
/// pack's `model` question; a trivial turn ("hi", "thanks!", "ok", a one-line factual answer) is gpt_oss's; a tool
/// request and a long mechanical rewrite are Haiku's. And the pack's words say so: Haiku's option names the trivial
/// turns as gpt_oss's, gpt_oss's claims them, and neither tells a quick reply to stay for `cheaper_to_stay`.
#[test]
fn the_quick_cases_label_the_model_by_the_packs_words() {
    let f: File = toml::from_str(CASES).expect("the cases parse");
    let pack = by_name(&f.pack).expect("the file's pack is embedded");
    let model = pack.question("model").expect("it asks the model");
    let means = |id: &str| {
        model
            .options
            .iter()
            .find(|o| o.id == id)
            .unwrap_or_else(|| panic!("{id} is an option"))
            .means
            .clone()
            .unwrap_or_default()
    };
    let labelled: Vec<&Case> = f.cases.iter().filter(|c| c.model.is_some()).collect();
    assert_eq!(labelled.len(), 6, "Q1 to Q6");
    for c in &labelled {
        let m = c.model.as_deref().unwrap();
        assert!(model.options.iter().any(|o| o.id == m), "{}: {m}", c.id);
        // A trivial turn needing no tool and no history is gpt_oss's; a tool request is not.
        if c.tools == "needs_tools" {
            assert_ne!(m, "gpt_oss", "{}", c.id);
        }
    }
    for id in ["Q1", "Q2", "Q3", "Q4"] {
        let c = labelled.iter().find(|c| c.id == id).unwrap();
        assert!(c.quick && c.model.as_deref() == Some("gpt_oss"), "{id}");
    }
    let (haiku, gpt_oss) = (means("haiku"), means("gpt_oss"));
    assert!(
        gpt_oss.contains("The trivial and quick turns are its own"),
        "{gpt_oss}"
    );
    assert!(
        haiku.contains("Not for a trivial reply that needs no tool"),
        "{haiku}"
    );
    assert!(haiku.contains("that is gpt_oss's"), "{haiku}");
    assert!(
        !gpt_oss.contains("Not where the state says `switch_cost = cheaper_to_stay`"),
        "{gpt_oss}"
    );
    // Haiku no longer claims a greeting or a thank-you as its own work.
    assert!(
        !haiku.contains("For trivial and mechanical work: a greeting"),
        "{haiku}"
    );
}

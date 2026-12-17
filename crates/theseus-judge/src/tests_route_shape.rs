//! route.v21's shape cases (issue 131, part 2; `packs/route.v21.shape.cases.toml`): invented messages whose `tools`
//! and `history` labels are options of the acting route pack's own questions, and whose `quick` follows from them (no
//! tool, and no more history than the last exchange or two), as the daemon reads a quick reply.

use serde::Deserialize;

use crate::pack::by_name;

const CASES: &str = include_str!("../packs/route.v21.shape.cases.toml");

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

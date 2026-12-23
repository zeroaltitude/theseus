use serde::Deserialize;
use serde_json::{json, Value};

use super::*;

fn view(v: Value) -> WorkView {
    let mut base = json!({"kind": "task", "position": 9, "at_ms": 9, "root": "exe_c", "parent": "exe_c", "title": "",
        "attention": {"level": "working", "label": "turn 1", "since_ms": 5}, "started_at_ms": 1, "state_since_ms": 5});
    for (k, x) in v.as_object().unwrap() {
        base[k] = x.clone();
    }
    serde_json::from_value(base).unwrap()
}

#[derive(Deserialize)]
struct Case {
    name: String,
    views: Vec<Value>,
    groups: Vec<Want>,
}

#[derive(Debug, PartialEq, Deserialize)]
struct Want {
    heading: String,
    folds: bool,
    /// Each role row: what leads it, its newest task, the earlier ones, and those of them that stay in sight.
    roles: Vec<(String, String, Vec<String>, Vec<String>)>,
    at_work: Option<String>,
    /// Each round's line, and how many failures ask for him.
    told: Vec<String>,
    failed: usize,
}

fn told(g: &Group<'_>) -> Want {
    let ids = |v: &[&WorkView]| v.iter().map(|v| v.id.clone()).collect::<Vec<_>>();
    Want {
        heading: g.heading(),
        folds: g.folds(),
        roles: (g.roles.iter())
            .map(|r| {
                (
                    named(r.newest).0,
                    r.newest.id.clone(),
                    ids(&r.earlier),
                    ids(&r.in_sight),
                )
            })
            .collect(),
        at_work: g.at_work().map(|v| v.id.clone()),
        told: g.rounds_told().iter().map(Round::line).collect(),
        failed: g.failures(),
    }
}

#[test]
fn a_panel_is_one_group_as_the_shared_cases_say() {
    let cases: Vec<Case> =
        serde_json::from_str(include_str!("../../tests/fixtures/panel_groups.json")).unwrap();
    assert!(cases.len() >= 8);
    for c in cases {
        let views: Vec<WorkView> = c.views.into_iter().map(view).collect();
        let got: Vec<Want> = groups(&views).iter().map(told).collect();
        assert_eq!(got, c.groups, "{}", c.name);
    }
}

/// Both forms of a role's title: today's, the role first, and the one from before issue 156, still in old stores.
#[test]
fn a_role_title_reads_back_and_others_do_not() {
    let t = title("Cache design", "writer", 2);
    assert_eq!(t, "Writer · round 2 ⧉ Cache design");
    assert_eq!(
        role_of(&t),
        Some(Role {
            panel: "Cache design".into(),
            role: "Writer".into(),
            round: 2
        })
    );
    assert_eq!(
        role_of("⧉ Cache design · writer · round 2"),
        Some(Role {
            panel: "Cache design".into(),
            role: "writer".into(),
            round: 2
        })
    );
    assert_eq!(
        role_of("⧉ a · b · c · reviewer · round 1").unwrap().panel,
        "a · b · c"
    );
    assert_eq!(title("a ⧉ b · c", "architect", 1), "Architect ⧉ a ⧉ b · c");
    assert_eq!(role_of("Architect ⧉ a ⧉ b · c").unwrap().panel, "a ⧉ b · c");
    assert_eq!(role_of("Cache design: writer (round 2)"), None);
    assert_eq!(role_of("⧉ no round · writer"), None);
    assert_eq!(role_of("Count the gulls ⧉ pier"), None);
}

#[test]
fn any_other_task_leads_with_its_title() {
    let v = view(json!({"id": "exe_1", "state": "running", "title": "Count the gulls"}));
    assert_eq!(named(&v), ("Count the gulls".to_string(), None));
}

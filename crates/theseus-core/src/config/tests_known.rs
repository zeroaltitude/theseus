//! Every setting is found by its name, with its default and what it does (issue 170).

use serde_json::Value;

use super::*;
use crate::config_change::show;

/// A settings file that sets nothing but the one entry every file must have.
const BARE: &str = "[secrets]\nanthropic_api_key = \"op://v/i/f\"\n";

fn path(s: &str) -> Vec<String> {
    s.split('.').map(str::to_string).collect()
}

fn value_at(v: &Value, path: &[String]) -> Option<Value> {
    path.iter()
        .try_fold(v, |v, k| v.get(k))
        .filter(|v| !v.is_null())
        .cloned()
}

/// Each leaf of the template with every line un-commented, a table with nothing in it left out.
fn in_the_template() -> Vec<Vec<String>> {
    fn walk(v: &toml::Value, at: &mut Vec<String>, out: &mut Vec<Vec<String>>) {
        match v {
            toml::Value::Table(t) => {
                for (k, v) in t {
                    at.push(k.clone());
                    walk(v, at, out);
                    at.pop();
                }
            }
            _ => out.push(at.clone()),
        }
    }
    let text = crate::config::tests::uncommented(Config::EXAMPLE_TOML);
    let doc = toml::Value::Table(text.parse().unwrap());
    let mut out = Vec::new();
    walk(&doc, &mut Vec::new(), &mut out);
    out
}

/// The walk and the template hold the same settings: what a file may set is known here, and what is known is in the
/// template, so that it can say what it does.
#[test]
fn the_types_and_the_template_hold_the_same_settings() {
    let template = in_the_template();
    assert!(template.len() > 300, "{}", template.len());
    let strange: Vec<String> = template
        .iter()
        // A table the owner writes his own keys in ends the walk: `secrets.x`, a server's `env`.
        .filter(|p| {
            !matches!(
                at(p),
                Some(Known {
                    kind: Kind::Setting { .. },
                    ..
                })
            )
        })
        .map(|p| p.join("."))
        .collect();
    assert!(strange.is_empty(), "no setting of the types: {strange:#?}");
    let known = all();
    assert!(known.len() > 300, "{}", known.len());
    let unsaid: Vec<String> = known
        .iter()
        .filter(|p| !template.iter().any(|t| t.starts_with(p)))
        .map(|p| p.join("."))
        .collect();
    assert!(unsaid.is_empty(), "not in the template: {unsaid:#?}");
}

/// A file that sets nothing: each setting is named, with a value where it has a default, and what it does.
#[test]
fn every_setting_is_found_by_its_name_with_nothing_set() {
    let now = show::effective(BARE).unwrap();
    let (mut without, mut wrong) = (Vec::new(), Vec::new());
    // `secrets` has the entry every file must have, and says that.
    for p in all().into_iter().filter(|p| *p != ["secrets"]) {
        let name = p.join(".");
        let said = show::words(BARE, std::slice::from_ref(&p)).unwrap();
        if !said.starts_with(&format!("- {name}: ")) || said.contains("no such setting") {
            wrong.push(said);
        }
        let known = at(&p).unwrap();
        let valued = value_at(&now, &p).is_some() || known.kind == Kind::Names;
        let empty = matches!(known.kind, Kind::Setting { empty: Some(_) });
        if !(valued || known.optional || empty) {
            wrong.push(format!(
                "{name} has a default, and no value is given: does its type leave it out of what it writes?"
            ));
        }
        if !matches!(known.kind, Kind::Names) && says(&p).is_none() {
            without.push(name);
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert!(
        without.is_empty(),
        "the template says nothing of: {without:#?}"
    );
}

/// The value said is the setting's own default: a file that sets it to that loads to the same settings.
#[test]
fn a_default_that_is_said_is_the_default() {
    let bare = show::effective(BARE).unwrap();
    let mut wrong = Vec::new();
    for p in all() {
        let known = at(&p).unwrap();
        let v = match (value_at(&bare, &p), known.kind) {
            (Some(v), _) => v,
            (None, Kind::Setting { empty: Some(v) }) if !known.optional => v,
            _ => continue,
        };
        let set = [crate::config_change::edit::Change::Set(p.clone(), v)];
        let text = crate::config_change::edit::apply(BARE, &set).unwrap();
        match show::effective(&text) {
            Ok(again) if again == bare => {}
            Ok(_) => wrong.push(format!("{}: another settings than with none", p.join("."))),
            // A section that must name its fork to stand at all.
            Err(e) if e.contains("[contribute] names no fork") => {}
            Err(e) => wrong.push(format!("{}: {e}", p.join("."))),
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_path_is_read_through_names_of_the_owners() {
    let setting = |s: &str| at(&path(s)).is_some_and(|k| matches!(k.kind, Kind::Setting { .. }));
    for s in [
        "tasks.start",
        "profiles.mine.effort",
        "mcp.servers.docs.url",
        "work_hosts.order",
        "work_hosts.mill.max_job_hours",
        "secrets.lantern",
        "self.install",
    ] {
        assert!(setting(s), "{s}");
    }
    for s in [
        "tasks.strat",
        "profiles.mine.efort",
        "tasks.start.now",
        "nope",
        "work_hosts.mill.nope",
    ] {
        assert_eq!(at(&path(s)), None, "{s}");
    }
    assert_eq!(at(&path("profiles")).unwrap().kind, Kind::Names);
    assert_eq!(at(&path("policy.earned")).unwrap().kind, Kind::Retired);
}

#[test]
fn a_slip_finds_its_setting() {
    for (slip, meant) in [
        ("tasks.strat", "tasks.start"),
        ("task.start", "tasks.start"),
        ("start", "tasks.start"),
        ("sessions.quiet_after_day", "sessions.quiet_after_days"),
        ("profiles.mine.efort", "profiles.mine.effort"),
    ] {
        let near = nearest(&path(slip));
        assert_eq!(
            near.first().map(String::as_str),
            Some(meant),
            "{slip}: {near:?}"
        );
    }
    assert!(nearest(&path("harbour.lantern_colour")).is_empty());
}

#[test]
fn what_a_setting_does_is_the_templates_own_words() {
    let says = |s: &str| says(&path(s)).unwrap_or_default();
    assert!(
        says("tasks.start").starts_with("ask | auto: "),
        "{}",
        says("tasks.start")
    );
    assert!(
        says("profiles.mine.effort").contains("coding"),
        "{}",
        says("profiles.mine.effort")
    );
    assert!(says("model.on_max_loops").contains("notify | end"));
}

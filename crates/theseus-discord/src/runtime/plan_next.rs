//! What comes next, from his direct messages (issue 157): `/project next`, `week` and `take`, and `task set`, `order` and
//! `links`. Each is one read or one act of the daemon's, in its words; `plans.rs` has the commands' frame, says them to him
//! alone and presses the buttons.

use std::collections::BTreeMap;

use serde_json::json;
use theseus_protocol::method;
use theseus_protocol::next::{NextAsk, NextParams, NextResult, WeekResult};
use theseus_protocol::plan::{MorePatch, PlanAct, PlanActParams, PlanLink, PlanPatch};
use theseus_protocol::plan_more::{LinkState, LinksResult};
use twilight_model::application::command::CommandOption;
use twilight_model::channel::message::component::{ButtonStyle, Component};
use twilight_util::builder::command::SubCommandBuilder;

use super::plans::{button, pick, row, text, PREFIX, PROJECT, SHOWN, TASK};
use super::project_file::refused;
use super::Shared;
use crate::render::clip;
use crate::rpc_client::CallError;

/// The most characters of an answer: under what a message holds.
const LONG: usize = 1900;

/// `/project next`, `week` and `take`.
pub(super) fn options() -> Vec<CommandOption> {
    let project = || pick("project", PROJECT);
    vec![
        SubCommandBuilder::new("next", "What comes next, what is open, what is late")
            .option(
                text("what", "What to list (default: what can be begun now)").choices([
                    ("next", "next"),
                    ("open", "open"),
                    ("late", "late"),
                ]),
            )
            .option(text("in", "In this project alone, or the Inbox").autocomplete(true))
            .build(),
        SubCommandBuilder::new("week", "What the last seven days of a project came to")
            .option(project())
            .build(),
        SubCommandBuilder::new(
            "take",
            "Have Theseus take the next task of a project by itself; it asks first",
        )
        .option(project())
        .option(
            text(
                "budget",
                "What it may spend on all of them, in dollars; `off` ends it",
            )
            .required(true),
        )
        .option(
            text("at_once", "How many at a time (default: one)").choices([
                ("one", "1"),
                ("two", "2"),
                ("three", "3"),
            ]),
        )
        .build(),
    ]
}

/// `/project task set`, `order` and `links`.
pub(super) fn task_options() -> Vec<SubCommandBuilder> {
    let task = || pick("task", TASK);
    vec![
        SubCommandBuilder::new(
            "set",
            "A task's priority, when it may begin, what it waits for, its notes, a link",
        )
        .option(task())
        .option(text("priority", "How soon").choices([
            ("first", "first"),
            ("normal", "normal"),
            ("later", "later"),
            ("none", "none"),
        ]))
        .option(text("start", "Not before: 2026-11-03, fri, in 3d, or none"))
        .option(text("waits_for", "One more task it waits for, or none").autocomplete(true))
        .option(text("notes", "Its notes, whole, or none"))
        .option(text(
            "link",
            "One more link: a name if you like, then the address; or none",
        )),
        SubCommandBuilder::new("order", "Put a task before or after another, in your order")
            .option(task())
            .option(text("before", "Right before this one").autocomplete(true))
            .option(text("after", "Right after this one").autocomplete(true)),
        SubCommandBuilder::new(
            "links",
            "A task's links, and how each stands where it lives",
        )
        .option(task()),
    ]
}

/// The most tasks one budget is a yes to: as many as its card has room to name.
const TAKES: usize = 12;

/// The tasks a project's budget would be a yes to, each at the version it is shown at: those the card names, and no other. And
/// the mark of that list, and of the project as it is.
fn takes_these(r: &NextResult) -> (BTreeMap<String, u64>, String) {
    let shown: Vec<_> = r.nobodys().take(TAKES).collect();
    let mut mark: u64 = 0xcbf2_9ce4_8422_2325;
    let of = r.project.iter().flat_map(|p| p.version.to_le_bytes());
    let rows = shown
        .iter()
        .flat_map(|x| (x.id.bytes()).chain(x.version.to_le_bytes()));
    for b in of.chain(rows) {
        mark = (mark ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    let ids = shown.iter().map(|x| (x.id.clone(), x.version)).collect();
    (ids, format!("{mark:016x}"))
}

/// `/project take`: what he says yes to, by name, and the button that says it with the sum.
fn take_card(
    id: &str,
    title: &str,
    r: &NextResult,
    (cents, at_once): (u32, u32),
) -> (String, Vec<Component>) {
    let budget = format!("${}.{:02}", cents / 100, cents % 100);
    let (ids, seen) = takes_these(r);
    let names: Vec<String> = (r.nobodys().take(TAKES))
        .map(|x| format!("- {}", clip(&x.title, 80)))
        .collect();
    let more = match r.nobodys().count() - ids.len() + r.more as usize {
        0 => String::new(),
        n => format!(
            "\n{n} more are open in it and are not in this yes: ask again when these are done."
        ),
    };
    let these = match ids.len() {
        0 => "No task that is there now is anybody's to take; what you add yourself will be."
            .to_string(),
        _ => format!(
            "You say yes to these as they are now, and to what you add yourself:\n{}{more}",
            names.join("\n")
        ),
    };
    let text = format!(
        "**{}**\nTheseus takes the next task of this project by itself, {at_once} at a time, for up to {budget} in all. What \
         spends, sends, publishes or deletes asks you first, as always.\n{these}",
        clip(title, 100)
    );
    let go = format!("{PREFIX}take:{cents}:{at_once}:{seen}:{id}");
    let buttons = row(vec![
        button(go, &format!("Go ahead, {budget}"), ButtonStyle::Primary),
        button(
            format!("{PREFIX}leave:it"),
            "Leave it",
            ButtonStyle::Secondary,
        ),
    ]);
    (text, buttons)
}

/// "Not any more", as a button: it is his press that ends it.
fn take_off(r: &NextResult) -> (String, Vec<Component>) {
    let id = r.project.as_ref().map_or("", |p| p.id.as_str());
    let off = format!("{PREFIX}take:0:0:{}:{id}", version_of(r));
    let buttons = row(vec![button(off, "Not any more", ButtonStyle::Primary)]);
    let text = "Shall Theseus take no more tasks of this project by itself? What it has begun goes on, within its own budget.";
    (text.into(), buttons)
}

fn version_of(r: &NextResult) -> u64 {
    r.project.as_ref().map_or(0, |p| p.version)
}

impl Shared {
    /// `/project next`, `week`, `take` and `task links`: what the daemon answers, in its own words.
    pub(super) async fn plan_read(
        &self,
        sub: &str,
        get: &(dyn Fn(&str) -> Option<String> + Sync),
    ) -> Result<(String, Vec<Component>), CallError> {
        let project = get("project").unwrap_or_default();
        Ok(match sub {
            "next" => {
                let ask = match get("what").as_deref() {
                    Some("open") => NextAsk::Open,
                    Some("late") => NextAsk::Late,
                    _ => NextAsk::Next,
                };
                let p = NextParams {
                    ask,
                    project: get("in"),
                    limit: Some(SHOWN as u32),
                };
                let r: NextResult = self.rpc.call(method::PROJECT_NEXT, p).await?;
                (clip(&r.lines().join("\n"), LONG), vec![])
            }
            "week" => {
                let p = json!({"id": project});
                let r: WeekResult = self.rpc.call(method::PROJECT_WEEK, p).await?;
                (clip(&r.text, LONG), vec![])
            }
            "task links" => {
                let p = json!({"id": get("task").unwrap_or_default()});
                let r: LinksResult = self.rpc.call(method::PROJECT_LINKS, p).await?;
                let line = |l: &LinkState| {
                    let state = (l.state.as_deref()).map_or(String::new(), |s| format!(" · {s}"));
                    let why = (l.why_not.as_deref())
                        .map_or(String::new(), |w| format!(" · not known: {w}"));
                    let name = l.title.as_ref().map_or(String::new(), |t| format!("{t} "));
                    format!("- {name}<{}>{state}{why}", l.url)
                };
                let lines: Vec<String> = r.links.iter().map(line).collect();
                match lines.is_empty() {
                    true => ("It has no links.".into(), vec![]),
                    false => (clip(&lines.join("\n"), LONG), vec![]),
                }
            }
            _ => {
                let sum = get("budget").unwrap_or_default();
                let many = get("at_once").and_then(|n| n.parse().ok()).unwrap_or(1);
                if sum == "off" {
                    return Ok(take_off(&self.plan_nobodys(&project).await?));
                }
                let Ok(usd) = sum.trim_start_matches('$').parse::<f64>() else {
                    return Ok((
                        "❌ The budget is a number of dollars, or `off`".into(),
                        vec![],
                    ));
                };
                let r = self.plan_nobodys(&project).await?;
                let p = r.project.clone().unwrap_or_default();
                let cents = (usd * 100.0).round().clamp(1.0, 1e7) as u32;
                take_card(&p.id, &p.title, &r, (cents, many))
            }
        })
    }

    /// The project `name` names, and what is open in it.
    async fn plan_nobodys(&self, name: &str) -> Result<NextResult, CallError> {
        let p = NextParams {
            ask: NextAsk::Open,
            project: Some(name.to_string()),
            limit: Some(200),
        };
        self.rpc.call(method::PROJECT_NEXT, p).await
    }

    /// `/project task set`: one more task it waits for and one more link join those there are; the rest is as he says it.
    pub(super) async fn plan_set(
        &self,
        get: &(dyn Fn(&str) -> Option<String> + Sync),
    ) -> Result<Result<PlanActParams, String>, CallError> {
        let id = get("task").unwrap_or_default();
        let plans = self.plans().await?;
        // What joins what there is goes by what was read: another change meanwhile refuses it.
        let t = match theseus_core::task_graph::resolve(&plans.records, &id) {
            Ok(t) => t.clone(),
            Err(e) => return Ok(Err(format!("⚠️ {e}. Nothing changed."))),
        };
        let had = plans.more.get(&t.id).cloned().unwrap_or_default();
        let waits_for = get("waits_for").map(|w| match w.as_str() {
            "none" => vec![],
            w => t.deps.iter().cloned().chain([w.to_string()]).collect(),
        });
        let links = get("link").map(|l| match l.as_str() {
            "none" => vec![],
            l => {
                let (title, url) = l.rsplit_once(char::is_whitespace).unwrap_or(("", l));
                let title = Some(title.trim().to_string()).filter(|t| !t.is_empty());
                let new = PlanLink {
                    url: url.to_string(),
                    title,
                };
                had.links.iter().cloned().chain([new]).collect()
            }
        });
        let mut p = PlanActParams::of(PlanAct::Edit {
            id: t.id.clone(),
            patch: PlanPatch {
                waits_for,
                more: MorePatch {
                    priority: get("priority"),
                    start: get("start"),
                    notes: get("notes").map(|n| if n == "none" { String::new() } else { n }),
                    links,
                    ..MorePatch::default()
                },
                ..PlanPatch::default()
            },
        });
        p.versions = [(t.id, t.version)].into();
        Ok(Ok(p))
    }

    /// "Go ahead" on the card of `/project take`: the act, where what the card named is still what stands there; "Not any more"
    /// where it says no sum.
    pub(super) async fn plan_take(
        &self,
        id: String,
        (cents, at_once): (u32, u32),
        seen: &str,
    ) -> Result<PlanActParams, String> {
        let now = (self.plan_nobodys(&id).await).map_err(|e| refused(&e))?;
        let (mut ids, mark) = takes_these(&now);
        let mark = if cents == 0 {
            version_of(&now).to_string()
        } else {
            mark
        };
        if mark != seen {
            return Err(
                "⚠️ The project changed since you looked. Nothing changed: ask again.".into(),
            );
        }
        let gives = cents > 0;
        let mut p = PlanActParams::of(PlanAct::Take {
            id: id.clone(),
            budget_usd: gives.then(|| f64::from(cents) / 100.0),
            at_once: gives.then_some(at_once),
            tasks: gives.then(|| ids.keys().cloned().collect()),
        });
        if !gives {
            ids.clear();
        }
        // The project too, as it was shown: another budget meanwhile refuses the press.
        ids.insert(id, version_of(&now));
        p.versions = ids;
        Ok(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use theseus_protocol::next::NextRow;
    use theseus_protocol::stage::Why;

    fn listed(titles: &[(&str, bool)]) -> NextResult {
        let row = |(title, nobodys): &(&str, bool)| NextRow {
            id: format!("tsk_{title}"),
            title: (*title).into(),
            version: 3,
            place: Default::default(),
            stage: Why::Unsaid.view(),
            priority: None,
            due_at_ms: None,
            due: None,
            late: false,
            nobodys: *nobodys,
        };
        NextResult {
            rows: titles.iter().map(row).collect(),
            ..NextResult::default()
        }
    }

    /// KEY: the card of a project's budget names what the press says yes to, and its button holds for that list alone.
    #[test]
    fn a_projects_budget_names_what_it_is_a_yes_to() {
        let r = listed(&[("Lamp", true), ("Oars", false), ("Rope", true)]);
        let (words, buttons) = take_card("tsk_harbour", "Harbour survey", &r, (2050, 1));
        assert!(words.contains("up to $20.50 in all"), "{words}");
        assert!(
            words.contains("- Lamp\n- Rope") && !words.contains("Oars"),
            "{words}"
        );
        let Component::ActionRow(row) = &buttons[0] else {
            panic!("no row")
        };
        let Component::Button(go) = &row.components[0] else {
            panic!("no button")
        };
        let id = go.custom_id.as_deref().unwrap();
        assert!(id.len() <= 100, "Discord's limit: {id}");
        let Some(super::super::plans::Press::Take {
            id,
            cents,
            at_once,
            seen,
        }) = super::super::plans::parse(id)
        else {
            panic!("no press: {id}")
        };
        assert_eq!((id.as_str(), cents, at_once), ("tsk_harbour", 2050, 1));
        assert_eq!(seen, takes_these(&r).1);
        let more = listed(&[("Lamp", true), ("Rope", true), ("Bell", true)]);
        assert_ne!(seen, takes_these(&more).1);
        // The project went on to another budget meanwhile.
        let mut other = listed(&[("Lamp", true), ("Oars", false), ("Rope", true)]);
        other.project = Some(theseus_protocol::next::NextOf {
            version: 9,
            ..Default::default()
        });
        assert_ne!(seen, takes_these(&other).1);
    }

    /// KEY (review 2): a card says yes to no task that it has no room to name.
    #[test]
    fn a_long_list_is_a_yes_to_what_is_named() {
        let long: Vec<String> = (10..40)
            .map(|n| format!("{n} {}", "mooring ".repeat(20)))
            .collect();
        let rows: Vec<(&str, bool)> = long.iter().map(|t| (t.as_str(), true)).collect();
        let r = listed(&rows);
        let (words, _) = take_card("tsk_harbour", &"Harbour ".repeat(30), &r, (2050, 1));
        let (ids, _) = takes_these(&r);
        assert!(words.chars().count() <= LONG, "{}", words.len());
        assert_eq!(ids.len(), TAKES);
        for id in ids.keys() {
            assert!(words.contains(&id["tsk_".len()..][..60]), "{id}");
        }
        assert!(words.contains("18 more are open"), "{words}");
    }
}

//! `grant.end`: a standing grant ended before its time, as `theseus grants end` does (`Core::grant_end`). It only takes
//! an allowance away. The card names the grant, its whole scope (never clipped, as the list's words are) and when it
//! would have ended.

use serde::Deserialize;
use serde_json::{json, Value};
use theseus_protocol::grants::{StandingGrant, KIND_CONTRIBUTE, KIND_GITHUB, KIND_GROUP};

use super::{choose, id_ok, when, Answer, Card, OwnerAct, Pressed};
use crate::config::contribute::Choice;
use crate::rpc::Core;
use crate::rsi::join::contribute::book::Always;

pub const TOOL: &str = "grant.end";

pub const END: OwnerAct = OwnerAct {
    tool: TOOL,
    wire: "grant_end",
    what: "end a standing grant",
    code: false,
    description:
        "End one of the owner's standing grants before its time, in his own private conversation: calls it let run \
         without a card ask again. He gets a card naming the grant and its scope; his own press of Approve ends it, and \
         Decline leaves it standing. With no `id`, it lists the grants that stand. Not in a task or a shared place.",
    schema,
    summary,
    look,
    act,
};

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    #[serde(default)]
    id: Option<String>,
}

fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "id": {"type": "string", "description": "The grant's id (grp_…, grt_…). Leave it out to list those that stand."}
        },
        "additionalProperties": false
    })
}

fn parse(input: &Value) -> Result<Option<String>, String> {
    let i: Input = match input {
        Value::Null => Input::default(),
        v => serde_json::from_value(v.clone()).map_err(|e| format!("invalid input: {e}"))?,
    };
    i.id.as_deref().map_or(Ok(()), |id| id_ok("id", id))?;
    Ok(i.id)
}

fn summary(input: &Value) -> Result<String, String> {
    Ok(match parse(input)? {
        Some(id) => format!("end the standing grant {id}"),
        None => "end a standing grant".into(),
    })
}

/// The grant's scope, whole: a group's words are clipped where they are listed.
fn scope(core: &Core, g: &StandingGrant) -> String {
    let whole = |(_, group): (String, crate::call_groups::Group)| {
        (group.id == g.id).then(|| format!("{} like `{}`", group.kind.words(), group.call))
    };
    let now = theseus_protocol::now_unix_ms();
    core.tools
        .call_groups
        .all(now)
        .into_iter()
        .find_map(whole)
        .unwrap_or_else(|| g.words.clone())
}

fn until(g: &StandingGrant) -> String {
    match g.until_ms {
        0 => "it stands until it is ended".into(),
        t => format!("it would end by itself {}", when(t)),
    }
}

fn look(core: &Core, input: &Value) -> Result<Card, String> {
    let grants = core.grants_list().grants;
    let Some(id) = parse(input)? else {
        let lines: Vec<String> = grants
            .iter()
            .map(|g| format!("{}: {}; {}", g.id, scope(core, g), until(g)))
            .collect();
        return Err(choose(
            "The standing grants",
            "No standing grant is open: there is nothing to end",
            &lines,
        ));
    };
    let g = grants
        .iter()
        .find(|g| g.id == id)
        .ok_or_else(|| format!("No standing grant {id}: it has ended, or there never was one"))?;
    let what = match g.kind.as_str() {
        KIND_GROUP => "lets calls like one you approved run without a card",
        KIND_GITHUB => "lets GitHub review acts run without a card",
        _ => "lets Theseus contribute its own fixes without a card",
    };
    let after = match g.kind.as_str() {
        KIND_GROUP | KIND_GITHUB => {
            "what it covered asks again as it did before the grant, from the next call. A call already running is not \
             stopped, and no other grant changes."
        }
        _ => {
            "what it covered asks again, and so does what was already agreed to under it and has not gone out, unless \
             another permission, your settings included, still covers it. What you approved yourself, on its own card, \
             still goes. What is being sent at that very moment is not stopped. No other grant changes."
        }
    };
    // A yes to answers alone puts no branch up that could come down.
    let sends = g.kind == KIND_CONTRIBUTE
        && !Always::all(&core.store)
            .map_err(|e| format!("Grant {id} could not be read, so nothing is asked: {e}"))?
            .iter()
            .any(|a| a.id == g.id && a.answers);
    let after = match sends {
        true => format!(
            "{after} Before asking again, Theseus tries to remove a branch still waiting for its pull request; one that \
             somebody else has added to is left alone. Anything else that went out stays."
        ),
        false => after.to_string(),
    };
    // His settings may say the same yes, and this ends no setting.
    let settings = &core.cfg.contribute;
    let after = match g.kind == KIND_CONTRIBUTE
        && settings.keep == Choice::Yes
        && settings.propose != Choice::Ask
    {
        true => format!(
            "{after} Your settings ([contribute] keep and propose) send fixes with no card too, and go on doing so."
        ),
        false => after,
    };
    let scope = scope(core, g);
    let place = match g.session_id.as_str() {
        "" => "everywhere".to_string(),
        s => format!("in conversation {s}"),
    };
    Ok(Card {
        body: format!(
            "End this standing grant now.\n- grant {id}, which {what}\n- scope: {scope}\n- it holds {place}; {}\nAfter \
             Approve: {after}",
            until(g)
        ),
        facts: json!({"id": id, "kind": g.kind, "session": g.session_id, "scope": scope, "until_ms": g.until_ms}),
    })
}

fn act(core: &Core, input: &Value, pressed: &Pressed) -> Answer {
    let id = parse(input)?.ok_or("Refused: the call names no grant; nothing changed")?;
    let words = core.grant_end(&id, &pressed.by()).ok_or_else(|| {
        format!("Refused: grant {id} had already ended when the press reached it; nothing changed")
    })?;
    Ok((
        format!("Ended the standing grant {id} on the owner's press: {words}. What it covered asks again, unless \
             another permission covers it."),
        json!({"ended": id}),
    ))
}

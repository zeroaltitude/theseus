//! Tools listed in brief, through the whole core (issue 135): a terse group's tools are offered,
//! cut, on every turn, by either mechanism, the same bytes each time; `tools_describe` is offered
//! everywhere and gives the full text of the place's own tools only; with no terse group nothing
//! about the request moves but `tools_describe` itself.

use serde_json::{json, Value};

use crate::catalog::CatalogRow;
use crate::provider::{ProviderRequest, Scripted};
use crate::tests_places::{
    answers_a_call, last_user, offered, result_of, rig_deferring, session, system_text, turn, Rig,
    LAB,
};
use crate::tools_defer::terse::{words, MAX_WORDS};

/// `DESCRIBE <name>` asks `tools_describe` for it; anything else answers.
fn script(req: &ProviderRequest) -> Scripted {
    if answers_a_call(req) {
        return Scripted::text("Done.");
    }
    let last = last_user(req);
    match last.split_once("DESCRIBE ") {
        Some((_, name)) => Scripted::tools(
            "",
            &[("d1", "tools_describe", json!({"name": name.trim()}))],
        ),
        None => Scripted::text("Hello."),
    }
}

fn without_search(c: &mut crate::Config) {
    c.catalog.insert(
        "claude-sonnet-5-5".into(),
        CatalogRow {
            tool_search: Some(false),
            ..Default::default()
        },
    );
}

fn rig(terse: &[&str], search: bool) -> Rig {
    let terse: Vec<String> = terse.iter().map(|s| s.to_string()).collect();
    rig_deferring(
        move |c| {
            c.tools.terse = terse;
            if !search {
                without_search(c);
            }
        },
        script,
    )
}

fn tool<'a>(req: &'a ProviderRequest, name: &str) -> Option<&'a Value> {
    req.tools.iter().find(|t| t["name"] == name)
}

fn sent(req: &ProviderRequest, name: &str) -> bool {
    tool(req, name).is_some_and(|t| t.get("defer_loading").is_none())
}

/// No terse group: the terminals stay deferred or left out as before, at full length where they
/// go; `tools_describe` is offered (every place offers it since issue 137, terse group or none), and the note
/// says nothing of brief. (The default request,
/// byte for byte, is held by the goldens of `tests_private_view` and `tests_view_compile`, which
/// this build leaves as they were.)
#[tokio::test]
async fn without_a_terse_group_the_request_is_as_before() {
    for search in [true, false] {
        let r = rig(&[], search);
        let sid = session(&r.core, None);
        turn(&r.core, &sid, "hello").await;
        let req = &r.requests()[0];
        assert!(
            !sent(req, "term_open"),
            "search {search}: {:?}",
            offered(req)
        );
        assert!(tool(req, "tools_describe").is_some(), "{:?}", offered(req));
        assert!(!system_text(req).contains("listed in brief"));
        if search {
            let full = tool(req, "term_open").unwrap();
            assert!(words(full["description"].as_str().unwrap()) > MAX_WORDS);
        }
    }
}

/// A terse group: its tools are offered, not deferred, by either mechanism, each in ten words or
/// fewer and with no parameter prose, their schemas whole; the note says to describe first.
#[tokio::test]
async fn a_terse_groups_tools_are_offered_in_brief_by_either_mechanism() {
    for search in [true, false] {
        let r = rig(&["terminals"], search);
        let sid = session(&r.core, None);
        turn(&r.core, &sid, "hello").await;
        let req = &r.requests()[0];
        for name in ["term_open", "term_send", "term_read", "term_close"] {
            assert!(
                sent(req, name),
                "search {search}: {name} in {:?}",
                offered(req)
            );
            let d = tool(req, name).unwrap();
            assert!(
                words(d["description"].as_str().unwrap()) <= MAX_WORDS,
                "{d}"
            );
            let schema = d["input_schema"].to_string();
            assert!(!schema.contains("\"description\":\""), "{schema}");
            assert!(d["input_schema"]["properties"].is_object());
        }
        assert!(
            system_text(req).contains("call tools_describe with a tool's or a group's name"),
            "the note's sentence"
        );
        assert!(
            sent(req, "tools_describe"),
            "offered beside the tools in brief"
        );
        // A group that is not terse is deferred or left out as before.
        assert!(!sent(req, "wake_at"), "{:?}", offered(req));
    }
}

/// The request's tools are the same bytes turn after turn, so the prompt cache holds.
#[tokio::test]
async fn the_list_in_brief_is_the_same_bytes_every_turn() {
    let r = rig(&["terminals", "mail", "calendar"], false);
    let sid = session(&r.core, None);
    turn(&r.core, &sid, "hello").await;
    turn(&r.core, &sid, "and again").await;
    let reqs = r.requests();
    let bytes = |i: usize| serde_json::to_string(&reqs[i].tools).unwrap();
    assert_eq!(bytes(0), bytes(1));
}

/// `tools_describe` gives the full text of a terse group, parameters included.
#[tokio::test]
async fn tools_describe_gives_a_terse_groups_full_text() {
    let r = rig(&["terminals"], false);
    let sid = session(&r.core, None);
    turn(&r.core, &sid, "DESCRIBE terminals").await;
    let text = result_of(&r.core, &sid, "d1");
    assert!(
        text.starts_with("terminals: interactive programs on a terminal"),
        "{text}"
    );
    assert!(
        text.contains("## term_open\nStart a program on a new terminal (a pty)"),
        "{text}"
    );
    assert!(text.contains("Parameters:\n- "), "{text}");
}

/// The place rule: a shared place's `tools_describe` knows only the shared place's tools, so a
/// private tool is "no tool here", and its text never reaches the shared place.
#[tokio::test]
async fn tools_describe_never_shows_a_tool_the_place_may_not_use() {
    // `channels` in brief: both places list a tool in brief, so both are offered `tools_describe`.
    let r = rig(&["channels"], false);
    let shared = session(&r.core, Some(&format!("channel:{LAB}")));
    turn(&r.core, &shared, "DESCRIBE proc_run").await;
    let text = result_of(&r.core, &shared, "d1");
    assert!(
        text.starts_with("No tool or group here is named \"proc_run\""),
        "{text}"
    );
    assert!(!text.contains("commands ("), "{text}");
    let mine = session(&r.core, None);
    turn(&r.core, &mine, "DESCRIBE proc_run").await;
    assert!(result_of(&r.core, &mine, "d1").starts_with("## proc_run"));
}

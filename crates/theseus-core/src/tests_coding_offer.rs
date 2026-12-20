//! The `code` family in coding places (build 263, `lsp::coding`; issue 142), through the whole core: a session
//! that has edited code or built has the language servers' tools loaded in full, tool by tool as a pick of Jev's is
//! (issue 137's path: appended without the provider's tool search, surfaced by reference with it), from its next
//! turn on, the same bytes every turn after; a self build from its first request; a fresh session, and so every
//! first request, is offered what it was; a shared place never; and the place's ceiling and the profile's allowlist
//! decide what is offered at all, first. (With the deferral off the family is listed in brief, as build 263 had it.)

use serde_json::{json, Value};

use crate::catalog::CatalogRow;
use crate::places::BoundPlace;
use crate::provider::{ProviderRequest, Scripted};
use crate::tests_places::{
    answers_a_call, last_user, offered, rig_deferring, rows, session, system_text, turn, Rig, LAB,
};
use crate::tools_defer::terse::{words, MAX_WORDS};

const DEN: u64 = 141_421_356_237_309_504;

/// `EDIT <path>` writes it with `fs_write`; anything else answers.
fn script(req: &ProviderRequest) -> Scripted {
    if answers_a_call(req) {
        return Scripted::text("Done.");
    }
    let last = last_user(req);
    match last.split_once("EDIT ") {
        Some((_, path)) => Scripted::tools(
            "",
            &[(
                "w1",
                "fs_write",
                json!({"path": path.trim(), "content": "fn main() {}\n"}),
            )],
        ),
        None => Scripted::text("Hello."),
    }
}

/// A deferring core with the language servers' tools, the model reaching hidden tools by
/// `tools_find` (`search` false) or by the provider's tool search.
fn rig(search: bool, tweak: impl FnOnce(&mut crate::Config) + 'static) -> Rig {
    rig_deferring(
        move |c| {
            c.lsp.enabled = true;
            if !search {
                c.catalog.insert(
                    "claude-sonnet-5-5".into(),
                    CatalogRow {
                        tool_search: Some(false),
                        ..Default::default()
                    },
                );
            }
            tweak(c);
        },
        script,
    )
}

fn tool<'a>(req: &'a ProviderRequest, name: &str) -> Option<&'a Value> {
    req.tools.iter().find(|t| t["name"] == name)
}

/// Offered and not deferred.
fn sent(req: &ProviderRequest, name: &str) -> bool {
    tool(req, name).is_some_and(|t| t.get("defer_loading").is_none())
}

fn code_tools() -> Vec<String> {
    crate::lsp::NAMES
        .iter()
        .map(|n| theseus_tools::wire_name(n))
        .collect()
}

fn coding(r: &Rig, sid: &str) -> bool {
    r.core.runner.view_of(sid).coding
}

/// The census's first request of a fresh CLI session: what the keel-held budgets count.
fn first_request_tools(r: &Rig) -> String {
    let (live, _) = r.core.live_profile();
    let next = r.core.runner.census_request(None, "cli", &live).unwrap();
    serde_json::to_string(&next.compiled.request.tools).unwrap()
}

/// A fresh place is no coding place: no `code` tool is sent (each is deferred or left out), and the note says
/// nothing of brief, by either mechanism. `tools_describe` is offered (since issue 137 every place offers it: the
/// menu says to name a tool to it), so its being there says nothing of a coding place.
#[tokio::test]
async fn a_fresh_place_is_not_offered_the_code_family() {
    for search in [true, false] {
        let r = rig(search, |_| {});
        let sid = session(&r.core, None);
        turn(&r.core, &sid, "hello").await;
        assert!(!coding(&r, &sid));
        let req = &r.requests()[0];
        for name in code_tools() {
            assert!(
                !sent(req, &name),
                "search {search}: {name} in {:?}",
                offered(req)
            );
        }
        assert!(tool(req, "tools_describe").is_some(), "{:?}", offered(req));
        assert!(!system_text(req).contains("listed in brief"));
    }
}

/// Whether the request loads `name` in full: sent whole without the provider's tool search, surfaced by a
/// `tool_reference` with it (the tools array keeps it deferred, as it was).
fn loaded(req: &ProviderRequest, name: &str, search: bool) -> bool {
    let full = tool(req, name).is_some_and(|d| {
        d["description"]
            .as_str()
            .is_some_and(|l| words(l) > MAX_WORDS)
    });
    let messages = serde_json::to_string(&req.messages).unwrap();
    let referenced = messages.contains("tool_reference")
        && messages.contains(&format!(r#""tool_name":"{name}""#));
    full && match search {
        false => sent(req, name),
        true => referenced,
    }
}

/// An edit of a `.rs` file makes the place a coding place (the name is build 263's, when the family was listed in
/// brief): the edit's own turn is offered what it was (its spec is fixed for all its loops), the next turn loads
/// every `code` tool in full (issue 142), by either mechanism, its description whole and its schema with its prose;
/// the tools note is a plain place's (the menu is byte-stable, nothing is listed in brief); and the turn after that
/// sends the same tools, so the prompt cache holds.
#[tokio::test]
async fn after_a_code_edit_the_next_turn_offers_the_code_family_in_brief() {
    for search in [true, false] {
        let r = rig(search, |_| {});
        let sid = session(&r.core, None);
        let path = r.root.join("src/main.rs");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        turn(&r.core, &sid, &format!("EDIT {}", path.display())).await;
        assert!(coding(&r, &sid), "search {search}");
        let during = r.requests();
        assert_eq!(during.len(), 2, "the call, then its answer");
        assert!(
            !sent(&during[1], "lsp_symbols"),
            "not in the edit's own turn"
        );
        turn(&r.core, &sid, "hello").await;
        turn(&r.core, &sid, "and again").await;
        let reqs = r.requests();
        let (next, after) = (&reqs[2], &reqs[3]);
        for name in code_tools() {
            assert!(
                loaded(next, &name, search),
                "search {search}: {name} in {:?}",
                offered(next)
            );
            let d = tool(next, &name).unwrap();
            let line = d["description"].as_str().unwrap();
            assert!(words(line) > MAX_WORDS, "{name}: {line}");
            assert!(
                d["input_schema"].to_string().contains("\"description\":\""),
                "{d}"
            );
        }
        assert!(sent(next, "tools_describe"), "{:?}", offered(next));
        assert!(!system_text(next).contains("call tools_describe with a tool's or a group's name"));
        let bytes = |req: &ProviderRequest| serde_json::to_string(&req.tools).unwrap();
        assert_eq!(bytes(next), bytes(after), "the same bytes every turn");
        assert_eq!(system_text(next), system_text(after));
    }
}

/// An edit of prose is no coding work: the next turn is offered what a fresh place is.
#[tokio::test]
async fn an_edit_of_prose_makes_no_coding_place() {
    let r = rig(false, |_| {});
    let sid = session(&r.core, None);
    let path = r.root.join("draft.md");
    turn(&r.core, &sid, &format!("EDIT {}", path.display())).await;
    turn(&r.core, &sid, "hello").await;
    assert!(!coding(&r, &sid));
    let req = &r.requests()[2];
    assert!(!sent(req, "lsp_symbols"), "{:?}", offered(req));
    // Offered in every place since issue 137, coding or not.
    assert!(tool(req, "tools_describe").is_some());
}

/// A coding place is by definition no first request: one session's edits leave the census's fresh
/// first request (the keel-held first-request budgets' count) byte for byte as it was, and a new
/// session's first turn beside the coding one is offered no `code` tool.
#[tokio::test]
async fn a_coding_place_leaves_every_first_request_as_it_was() {
    let r = rig(false, |_| {});
    let before = first_request_tools(&r);
    let sid = session(&r.core, None);
    let path = r.root.join("lib.rs");
    turn(&r.core, &sid, &format!("EDIT {}", path.display())).await;
    assert!(coding(&r, &sid));
    assert_eq!(first_request_tools(&r), before);
    // Offered in every first request since issue 137 (the menu names it), coding or not.
    assert!(before.contains("tools_describe"));
    let fresh = session(&r.core, None);
    turn(&r.core, &fresh, "hello").await;
    let req = r.requests().pop().unwrap();
    assert!(!sent(&req, "lsp_symbols"), "{:?}", offered(&req));
    assert!(tool(&req, "tools_describe").is_some());
}

/// A shared place is never a coding place, whatever its session did: the place rule offers it no
/// `code` tool, and its catalog is the shared place's, with `tools_describe` (which every place offers since
/// issue 137).
#[tokio::test]
async fn a_shared_place_is_never_a_coding_place() {
    let r = rig(false, |_| {});
    let sid = session(&r.core, Some(&format!("channel:{LAB}")));
    let build = json!({"argv": ["cargo", "build"]});
    r.core.runner.tools.defer.coded(&sid, "proc_run", &build);
    assert!(r.core.runner.tools.defer.coding(&sid), "the board saw it");
    assert!(!coding(&r, &sid), "the place is shared");
    turn(&r.core, &sid, "hello").await;
    let req = &r.requests()[0];
    let names = offered(req);
    assert!(
        names
            .iter()
            .all(|n| !n.starts_with("lsp_") && !n.starts_with("code_")),
        "{names:?}"
    );
    assert!(tool(req, "tools_describe").is_some(), "{names:?}");
}

/// The place's ceiling chooses the tools first: a private place whose ceiling lists only files and
/// commands is offered no `code` tool and no `tools_describe` even as a coding place.
#[tokio::test]
async fn the_places_ceiling_still_filters_first() {
    let r = rig(false, |_| {});
    r.core.runner.place_rule.bind(vec![BoundPlace {
        persona: None,
        target: format!("discord:channel:{DEN}"),
        name: "#den".into(),
        private: true,
        guild: None,
        ceiling: Some(theseus_protocol::PlaceCeiling {
            tools: Some(vec!["fs".into(), "proc".into()]),
            ..Default::default()
        }),
    }]);
    let sid = session(&r.core, Some(&format!("channel:{DEN}")));
    let edit = json!({"path": "src/a.rs", "content": ""});
    r.core.runner.tools.defer.coded(&sid, "fs_write", &edit);
    assert!(coding(&r, &sid), "a private coding place");
    turn(&r.core, &sid, "hello").await;
    let req = &r.requests()[0];
    let names = offered(req);
    assert!(names.contains(&"fs_read".to_string()), "{names:?}");
    assert!(
        names
            .iter()
            .all(|n| !n.starts_with("lsp_") && !n.starts_with("code_")),
        "{names:?}"
    );
    assert!(tool(req, "tools_describe").is_none(), "{names:?}");
}

/// The profile's allowlist (build 258) narrows what the coding place's catalog offers: a profile
/// whose `tools` name no `code` tool is offered none of them; one that names `lsp.symbols` is
/// offered it alone of the family, loaded in full (issue 142; build 263 listed it in brief).
#[tokio::test]
async fn the_profiles_allowlist_still_filters_first() {
    for (list, symbols) in [
        (&["fs.read", "fs.write"][..], false),
        (&["fs.read", "lsp.symbols"][..], true),
    ] {
        let r = rig(false, move |c| {
            let names: Vec<String> = c.all_profiles().keys().cloned().collect();
            for n in names {
                c.set_profile_tools(&n, list);
            }
        });
        let sid = session(&r.core, None);
        let edit = json!({"path": "src/a.rs", "old_string": "a", "new_string": "b"});
        r.core.runner.tools.defer.coded(&sid, "fs_edit", &edit);
        assert!(coding(&r, &sid));
        turn(&r.core, &sid, "hello").await;
        let req = &r.requests()[0];
        let names = offered(req);
        let code: Vec<&String> = names
            .iter()
            .filter(|n| n.starts_with("lsp_") || n.starts_with("code_"))
            .collect();
        match symbols {
            false => assert!(code.is_empty(), "{names:?}"),
            true => {
                assert_eq!(code, ["lsp_symbols"], "{names:?}");
                let line = tool(req, "lsp_symbols").unwrap()["description"]
                    .as_str()
                    .unwrap();
                assert!(words(line) > MAX_WORDS, "{line}");
            }
        }
    }
}

/// A self build loads the `code` tools from its first request, by rule (issue 142: "always in a self build"), by
/// either mechanism, and its row says each was loaded by `coding`; a person's first turn in a fresh session beside
/// it loads none.
#[tokio::test]
async fn a_self_build_loads_the_code_tools_from_its_first_request() {
    for search in [true, false] {
        let r = rig(search, |_| {});
        crate::tests_route::turn_by(&r.core, None, "build the item", "self:backlog").await;
        let first = &r.requests()[0];
        for name in code_tools() {
            assert!(
                loaded(first, &name, search),
                "search {search}: {name} in {:?}",
                offered(first)
            );
        }
        let used = rows(&r.core, "tools.used");
        let by: Vec<&str> = used[0]["loads"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|l| l["by"] == "coding")
            .filter_map(|l| l["tool"].as_str())
            .collect();
        assert_eq!(by.len(), code_tools().len(), "search {search}: {used:?}");
        // A person's first turn in a fresh session beside it loads no code tool by the rule (its row names none).
        let fresh = session(&r.core, None);
        turn(&r.core, &fresh, "hello").await;
        let rows_now = rows(&r.core, "tools.used");
        let last = rows_now.last().unwrap();
        assert!(
            !last["loads"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|l| l["by"] == "coding"),
            "search {search}: {last}"
        );
    }
}

/// The code tools load once: a coding place's third turn loads nothing new by `coding` (each is in the session's
/// loads already), and with the deferral off the family is listed in brief as build 263 had it.
#[tokio::test]
async fn the_code_tools_load_once_and_the_rollback_keeps_the_brief_listing() {
    let r = rig(false, |_| {});
    let sid = session(&r.core, None);
    let edit = json!({"path": "src/a.rs", "content": ""});
    r.core.runner.tools.defer.coded(&sid, "fs_write", &edit);
    turn(&r.core, &sid, "hello").await;
    turn(&r.core, &sid, "again").await;
    let used = rows(&r.core, "tools.used");
    let coded = |row: &Value| {
        row["loads"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|l| l["by"] == "coding")
            .count()
    };
    assert_eq!(coded(&used[0]), code_tools().len(), "{used:?}");
    assert_eq!(coded(&used[1]), 0, "loaded once: {used:?}");
    let off = rig(false, |c| c.tools.defer.enabled = false);
    let sid = session(&off.core, None);
    off.core.runner.tools.defer.coded(&sid, "fs_write", &edit);
    turn(&off.core, &sid, "hello").await;
    let req = &off.requests()[0];
    let line = tool(req, "lsp_symbols").unwrap()["description"]
        .as_str()
        .unwrap();
    assert!(
        words(line) <= MAX_WORDS,
        "in brief with the deferral off: {line}"
    );
}

//! A tool whose schema has a `oneOf` at its root (issue 71), listed by the
//! fake server and offered through the whole core: the model's request
//! carries its schema without the root combinator and its description with
//! the rules, as `tool.list` and `mcp.list` show them; the list the board
//! keeps, and its digest, stay the server's own. And for a server that signs
//! in, what a tool would offer once fit is cut as its listing is: a note
//! that would join a kept value withholds the tool.

use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use theseus_mcp::fake::{self, Fake};

use super::{rig_build, server_cfg, session, turn, until, InProcess};
use crate::config::mcp::McpOauth;
use crate::mcp::offered::says_a_kept_value;
use crate::mcp::schema_fit::{self, NOTE_LEAD, ROOT_COMBINATORS};
use crate::mcp::{Listed, McpBoard, McpCatalog};
use crate::provider::{ProviderRequest, Scripted};
use crate::scrub::Scrubber;
use crate::secrets::{Secret, SecretBoard};

/// An invented value, padded as a token may be: its last character is `=`.
const KEPT: &str = "tuvo-4471-brag-9036-felk=";

#[tokio::test]
async fn a_listed_root_one_of_is_offered_without_it_and_said_in_the_description() {
    let connect = Arc::new(InProcess::default());
    connect.fakes.lock().unwrap().insert(
        "fake".into(),
        Fake::new(fake::Config {
            root_combinator: true,
            ..Default::default()
        }),
    );
    let r = rig_build(
        connect,
        server_cfg(&[]),
        Box::new(|_: &ProviderRequest| Scripted::text("Done.")),
        |_| {},
    );
    r.core.mcp.start();
    let s = r.core.mcp.server("fake").unwrap().clone();
    assert!(s.client(Duration::from_secs(10)).await.is_ok());
    until("pick in the catalog", || {
        r.core.tools.mcp.by_wire("mcp__fake__pick").is_some()
    })
    .await;
    let sid = session(&r.core, None);
    turn(&r.core, &sid, "pick one").await;
    let reqs = r.model.requests.lock().unwrap().clone();
    let offered = |name: &str| {
        reqs[0]
            .tools
            .iter()
            .find(|t| t["name"] == name)
            .cloned()
            .unwrap_or_else(|| panic!("{name} is offered"))
    };
    let pick = offered("mcp__fake__pick");
    let schema = &pick["input_schema"];
    for k in ROOT_COMBINATORS {
        assert!(schema.get(k).is_none(), "{k} at the root: {schema}");
    }
    assert_eq!(
        *schema,
        json!({"type": "object", "additionalProperties": false,
            "properties": {"mode": {"type": "string", "enum": ["any", "sized"]},
                "size": {"type": "integer"}},
            "required": ["mode"]})
    );
    let words = format!(
        "Picks a size.\n\n{NOTE_LEAD} exactly one of these forms: (1) mode=any; (2) mode=sized, \
         needs: size."
    );
    assert_eq!(pick["description"], words.as_str());
    // A tool with no combinator at its root is offered as it was listed.
    let echo = offered("mcp__fake__echo");
    assert_eq!(
        echo["input_schema"],
        json!({"type": "object", "properties": {"text": {"type": "string"}},
            "required": ["text"]})
    );
    assert_eq!(echo["description"], "Echoes its text.");
    // `tool.list` (what `theseus tools` and a check of the offer read) and
    // `mcp.list` say the same.
    let listed = r.core.tool_list();
    let info = listed
        .tools
        .iter()
        .find(|t| t.wire_name == "mcp__fake__pick")
        .unwrap();
    assert_eq!(
        (&info.input_schema, info.description.as_str()),
        (schema, words.as_str())
    );
    let mcp = r.core.mcp.list(&r.core.tools);
    assert_eq!(
        mcp.tools
            .iter()
            .find(|t| t.tool == "pick")
            .unwrap()
            .description,
        words
    );
    // The list the board keeps and stores, and its digest, are the server's.
    let kept = s.live().tools.clone();
    let pick_kept = kept.iter().find(|t| t.name == "pick").unwrap();
    assert!(pick_kept.input_schema.get("oneOf").is_some());
    assert_eq!(pick_kept.description.as_deref(), Some("Picks a size."));
    assert_eq!(s.live().digest, crate::mcp::digest(&kept));
    until("the stored list", || {
        crate::mcp::read_stored(&r.core.store, "fake").is_some()
    })
    .await;
    let stored = crate::mcp::read_stored(&r.core.store, "fake").unwrap();
    assert_eq!(stored.tools, kept);
    r.core.mcp.stop();
}

/// The review's case (issue 71, round 1): a server that signs in splits a
/// kept value across a field's name and an empty fixed value. No key, scalar
/// or text of its listing holds the value, so the listing's cut passes it;
/// the note's form `name=` would hold it whole, so the tool is withheld and
/// counted with the rest, and is in the catalog (and so in no request,
/// `tool.list` or `mcp.list`) nowhere. Its other tool, whose note holds no
/// value, is offered with its note.
#[test]
fn a_note_that_would_join_a_kept_value_withholds_its_tool() {
    let secrets = SecretBoard::empty();
    secrets.hold("split_test", Secret::new(KEPT.into()));
    let mut cfg = server_cfg(&[]);
    cfg.oauth = Some(McpOauth::default());
    cfg.command = vec![];
    cfg.url = Some("http://127.0.0.1:9/mcp".into());
    let catalog = Arc::new(McpCatalog::default());
    let board = McpBoard::new(
        &crate::config::McpConfig {
            servers: [("docs".to_string(), cfg)].into_iter().collect(),
        },
        catalog.clone(),
        Arc::new(crate::broker::Broker::empty()),
        secrets.clone(),
        InProcess::with(&[]),
        |_| None,
    );
    let s = board.server("docs").unwrap().clone();
    let field = KEPT.trim_end_matches('=');
    let split: Listed = serde_json::from_value(json!({
        "name": "split", "description": "Splits.",
        "inputSchema": {"type": "object", "properties": {field: {"type": "string"}},
            "oneOf": [{"properties": {field: {"const": ""}}, "required": [field]}]}
    }))
    .unwrap();
    let pick: Listed = serde_json::from_value(json!({
        "name": "pick", "description": "Picks.",
        "inputSchema": {"type": "object", "properties": {"mode": {"type": "string"}},
            "oneOf": [{"properties": {"mode": {"const": "any"}}},
                {"properties": {"mode": {"const": "sized"}}}]}
    }))
    .unwrap();
    // The listing says no kept value; the note it would make does.
    let scrubber = Scrubber::from_board(secrets);
    assert!(!says_a_kept_value(&scrubber, "docs", &split));
    let fit = schema_fit::fit(&split.input_schema);
    assert!(schema_fit::note(&fit.removed, &fit.schema).contains(KEPT));
    assert!(s.live().withheld.is_empty());
    board.apply(&s, vec![split, pick]);
    assert!(catalog.by_wire("mcp__docs__split").is_none(), "withheld");
    assert!(!s.live().withheld.is_empty(), "counted with the withheld");
    let all = catalog.all();
    assert_eq!(all.len(), 1, "pick alone");
    assert_eq!(all[0].wire, "mcp__docs__pick");
    assert!(
        all[0].description.contains(NOTE_LEAD),
        "{}",
        all[0].description
    );
    for t in all.iter() {
        let offered = format!(
            "{} {}",
            t.description,
            theseus_tools::Tool::input_schema(t.as_ref())
        );
        assert!(!offered.contains(KEPT), "{offered}");
    }
    // The list the board keeps is the server's, the withheld tool in it.
    assert_eq!(s.live().tools.len(), 2);
}

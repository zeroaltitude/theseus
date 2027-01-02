//! The `external` marker (DD5): a tool result whose text came from outside Theseus carries `external` on its node.
//! The marker is all there is: it holds nothing and waits for no one. What reads it is the content pack (the
//! source of a label), Jev's security state (the first outside text a session read), the index (recall marks
//! outside text, and leaves it out where `[memory] include_external` is off) and egress's "outside text". It also says
//! which results are Theseus's own words, which are not asked whether they steer him (`content::own_words`).
//!
//! **It goes by the tool** (issue 174). [`PLACED`] says for every tool, each action a tool of its own, whose words its
//! result is. No command, script or terminal is read for a word: what a program prints is the owner's machine's, and
//! Jev's injection question reads it as it reads every result. A job is marked by one fact alone, a host it reached
//! beyond `[sandbox] egress` (`egress::marker`). `docs/design/outside-text.md` is the table in words.

use theseus_tools::External;

use crate::node::{Body, Node};

/// Whose words a tool's result is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Anyone's: a page, a search. Always marked.
    Outside,
    /// Other people's may be in it: mail, a shared file, an issue, a log line. The tool decides for each result: by who
    /// wrote it where it can tell, else by what was read.
    People,
    /// The owner's own machine, files, programs and accounts, and the receipt of what was done there. Not marked.
    Owner,
    /// Theseus's own words and records. Not marked, but where one shows text that was marked, it carries the mark on.
    Theseus,
}

use Source as S;

/// Every tool's place: a name, or a family (`fs.*`) whose tools with no line of their own share one. A test holds it
/// to every tool there is.
pub const PLACED: &[(&str, Source)] = &[
    ("http.*", S::Outside),
    ("web.search", S::Outside),
    // Another server's words, and its refusals.
    ("partner.*", S::Outside),
    // A server answers for itself: marked, unless its `[mcp.servers]` entry says `external = false`; an extension of
    // Theseus's own, when it may reach the network.
    ("mcp:*", S::People),
    ("gmail.read", S::People),
    ("gmail.search", S::People),
    ("gmail.*", S::Owner),
    ("calendar.events", S::People),
    // It answers with the event as it stands, which another may have made.
    ("calendar.put", S::People),
    ("calendar.*", S::Owner),
    ("drive.find", S::People),
    ("drive.read", S::People),
    ("drive.*", S::Owner),
    ("sheets.read", S::People),
    ("sheets.*", S::Owner),
    ("slides.*", S::Owner),
    ("google.call", S::People),
    ("google.sign_in_offer", S::Theseus),
    // The acts too: a result quotes GitHub's copy of what was posted, an error its words.
    ("github.*", S::People),
    // An attachment: his own in his own place, anyone's in a shared one.
    ("file.read", S::People),
    // His accounts, but a log line, an object's body and a trail's event hold what others sent.
    ("aws.logs.*", S::People),
    ("aws.s3.get", S::People),
    ("aws.call", S::People),
    ("aws.trail", S::People),
    ("aws.*", S::Owner),
    // Another program's screen, as it stands.
    ("rex.list", S::People),
    ("rex.read", S::People),
    ("rex.*", S::Owner),
    ("fs.*", S::Owner),
    ("git.*", S::Owner),
    ("text.*", S::Owner),
    ("code.*", S::Owner),
    ("lsp.*", S::Owner),
    ("proc.*", S::Owner),
    ("job.*", S::Owner),
    ("term.*", S::Owner),
    ("host.*", S::Owner),
    ("owner_ask", S::Owner),
    ("alerts.*", S::Theseus),
    ("budget.*", S::Theseus),
    ("card.*", S::Theseus),
    ("channel.*", S::Theseus),
    ("chat.*", S::Theseus),
    ("config.*", S::Theseus),
    ("context.*", S::Theseus),
    ("daemon.*", S::Theseus),
    ("defcon.*", S::Theseus),
    ("extend.*", S::Theseus),
    ("import.*", S::Theseus),
    ("judge.*", S::Theseus),
    ("look.*", S::Theseus),
    ("mcp.*", S::Theseus),
    ("ontology.*", S::Theseus),
    ("grant.*", S::Theseus),
    ("plan.*", S::Theseus),
    ("profile.*", S::Theseus),
    // Its result is the harness's own words about the files, never what the model wrote in them.
    ("draft.*", S::Theseus),
    ("project.*", S::Theseus),
    ("routine.*", S::Theseus),
    ("work.land", S::Theseus),
    ("spend.*", S::Theseus),
    // Another run's own account of its work: always marked.
    ("task.ask", S::People),
    ("task.*", S::Theseus),
    ("time.*", S::Theseus),
    ("tools.*", S::Theseus),
    ("vault.*", S::Theseus),
    ("verdict.*", S::Theseus),
    ("wake.*", S::Theseus),
    ("watch", S::Theseus),
    ("work.hold", S::Theseus),
];

/// `tool`'s place: its own line, else its family's. None for a tool nobody placed.
pub fn source(tool: &str) -> Option<Source> {
    let family = |row: &str| {
        row.strip_suffix('*')
            .filter(|f| tool.starts_with(f))
            .map(str::len)
    };
    PLACED
        .iter()
        .find(|(row, _)| *row == tool)
        .or_else(|| {
            (PLACED.iter())
                .filter(|(row, _)| family(row).is_some())
                .max_by_key(|(row, _)| family(row))
        })
        .map(|(_, s)| *s)
}

/// The mark `tool`'s result carries: what the tool said of it (`given`), and for one from outside, or from a tool
/// nobody placed, a mark whatever it said.
pub fn settled(tool: &str, ok: bool, given: Option<External>) -> Option<External> {
    let outside = || matches!(source(tool), Some(S::Outside) | None);
    given.or_else(|| (ok && outside()).then(|| External { url: tool.into() }))
}

/// Whether `node` is a result marked as outside text.
pub fn is_outside(node: &Node) -> bool {
    matches!(
        &node.body,
        Body::ToolResult {
            external: Some(_),
            ..
        }
    )
}

/// The first outside text a session read: the tool whose result it was, what the result is marked with (the
/// page's final URL, the search's request, the hosts a job reached), and when the node was written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outside {
    pub tool: String,
    pub url: String,
    pub at_ms: u64,
}

/// The first of `nodes` that is outside text, which is the one Jev's state names.
pub fn first(nodes: &[Node]) -> Option<Outside> {
    nodes.iter().find_map(|n| match &n.body {
        Body::ToolResult {
            external: Some(e),
            tool,
            ..
        } => Some(Outside {
            tool: tool.clone(),
            url: e.url.clone(),
            at_ms: n.created_at_ms,
        }),
        _ => None,
    })
}

/// Whether `session_id` has read outside text: any result node of it is marked. A session whose nodes cannot be
/// read counts as having, so a fetch or a search in it is judged (the gate's `judged`).
pub fn read_any(store: &crate::store::Store, session_id: &str) -> bool {
    match store.session_nodes(session_id) {
        Ok(nodes) => nodes.iter().any(|(_, n)| is_outside(n)),
        Err(_) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::ResultStatus;

    fn result(id: &str, tool: &str, at_ms: u64, url: Option<&str>) -> Node {
        let mut n = Node::harness_body(
            "nod",
            "ses_a",
            "test",
            Body::ToolResult {
                tool_use_id: format!("tu_{id}"),
                tool: tool.into(),
                status: ResultStatus::Ok,
                is_error: false,
                content: "text".into(),
                correlation_id: None,
                bytes_total: 4,
                truncated: false,
                full_ref: None,
                duration_ms: None,
                late: false,
                meta: serde_json::Value::Null,
                image: None,
                external: url.map(|u| theseus_tools::External { url: u.into() }),
                payload: None,
                parts: Vec::new(),
            },
        );
        n.id = id.into();
        n.created_at_ms = at_ms;
        n
    }

    /// The marker is what makes a result outside text, and the first one is what Jev's state names.
    #[test]
    fn the_marker_is_read_and_the_first_marked_result_is_named() {
        let local = result("n1", "fs.read", 10, None);
        let page = result("n2", "http.fetch", 20, Some("https://site.test/a"));
        let search = result("n3", "web.search", 30, Some("tides"));
        assert!(!is_outside(&local) && is_outside(&page) && is_outside(&search));
        assert_eq!(first(std::slice::from_ref(&local)), None);
        assert_eq!(
            first(&[local, page, search]),
            Some(Outside {
                tool: "http.fetch".into(),
                url: "https://site.test/a".into(),
                at_ms: 20
            })
        );
    }

    /// Every tool there is has a place, and every place a tool.
    #[test]
    fn every_tool_is_placed_and_every_place_has_a_tool() {
        let all = crate::config::every_tool();
        for tool in &all {
            assert!(source(tool).is_some(), "{tool} has no line in PLACED");
        }
        for (row, _) in PLACED.iter().filter(|(r, _)| *r != "mcp:*") {
            let hit = |t: &String| match row.strip_suffix('*') {
                Some(f) => t.starts_with(f),
                None => t == row,
            };
            assert!(all.iter().any(hit), "{row} is no tool's");
        }
    }

    /// Reads apart from sends, by the tool; a tool nobody placed is outside; no command's words are looked at.
    #[test]
    fn the_mark_goes_by_the_tool() {
        assert_eq!(source("gmail.search"), Some(S::People));
        assert_eq!(source("gmail.send"), Some(S::Owner));
        assert_eq!(source("aws.logs.tail"), Some(S::People));
        assert_eq!(source("aws.stack.plan"), Some(S::Owner));
        assert_eq!(source("mcp:forge/list_issues"), Some(S::People));
        assert_eq!(source("proc.run"), Some(S::Owner));
        assert_eq!(source("tide.read"), None);
        let url = |tool: &str, ok, given: Option<&str>| {
            settled(tool, ok, given.map(|u| External { url: u.into() })).map(|e| e.url)
        };
        assert_eq!(
            url("web.search", true, Some("tides")).as_deref(),
            Some("tides")
        );
        assert_eq!(url("web.search", true, None).as_deref(), Some("web.search"));
        assert_eq!(url("web.search", false, None), None, "it never ran");
        assert_eq!(url("tide.read", true, None).as_deref(), Some("tide.read"));
        assert_eq!(url("gmail.read", true, None), None, "his own mail");
        assert_eq!(url("proc.run", true, None), None);
        assert_eq!(
            url("proc.run", true, Some("a.test:443")).as_deref(),
            Some("a.test:443")
        );
    }
}

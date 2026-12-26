//! The tender against real node records: written by `theseus-core`'s own
//! constructors into a real WAL, followed, indexed, and asked.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::json;
use theseus_core::node::{Attachment, AttachmentContent, Body, Node, ResultStatus};
use theseus_follow::Stop;
use theseus_store::{kinds, NewRecord, Wal, WalConfig};

use crate::engine::StoredChunk;
use crate::extract::{extract, Extract};
use crate::proto::{method, Filters, IndexStatus, QueryParams, QueryResult, RebuildResult};
use crate::tender::{Config, OpenError, Shared, Tender, PLACE_META_PREFIX, TASK_META_PREFIX};
use crate::{client::Client, server};

pub(crate) struct Rig {
    pub(crate) _tmp: tempfile::TempDir,
    pub(crate) store: PathBuf,
    pub(crate) index: PathBuf,
    pub(crate) wal: Wal,
}

impl Rig {
    pub(crate) fn new() -> Self {
        Self::of(4096)
    }

    /// A rig whose log rolls at `segment_bytes`. A roll syncs the segment it
    /// leaves whatever `fsync` says, so a small one puts the disk in a long test.
    pub(crate) fn of(segment_bytes: u64) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let store = tmp.path().join("store");
        let index = tmp.path().join("index");
        let wal = Wal::open(
            &store.join("wal"),
            WalConfig {
                segment_bytes,
                fsync: false,
                ..WalConfig::default()
            },
        )
        .unwrap();
        Self {
            _tmp: tmp,
            store,
            index,
            wal,
        }
    }

    /// Batches of 16 KB: several to a backfill here, while a commit (about
    /// 140 ms of fsyncs on this disk) comes once a batch. The follower's own
    /// tests cut reads at every boundary.
    pub(crate) fn cfg(&self, index: &Path) -> Config {
        let mut c = Config::new(&self.store, index);
        c.batch_bytes = 16 << 10;
        c.backstop = Duration::from_millis(200);
        c
    }

    pub(crate) fn open(&self) -> Tender {
        Tender::open(self.cfg(&self.index)).unwrap()
    }

    /// Append each node as its own frame; their positions.
    pub(crate) fn put(&self, nodes: &[Node]) -> Vec<u64> {
        nodes
            .iter()
            .map(|n| self.wal.append(&[n.record().unwrap()]).unwrap()[0].0)
            .collect()
    }

    fn bind_place(&self, place: &str, session: &str) {
        self.wal
            .append(&[NewRecord::json(
                kinds::META,
                Some(&format!("{PLACE_META_PREFIX}{place}")),
                &session,
            )
            .unwrap()])
            .unwrap();
    }
}

/// Read until the follower is caught up.
pub(crate) fn settle(t: &mut Tender) {
    for _ in 0..10_000 {
        if t.step().unwrap().stop != Stop::Budget {
            return;
        }
    }
    panic!("never caught up");
}

fn query(shared: &Shared, text: &str) -> QueryResult {
    shared.query(&QueryParams::new(text)).unwrap()
}

fn ids(r: &QueryResult) -> Vec<String> {
    r.hits.iter().map(|h| h.node_id.clone()).collect()
}

pub(crate) fn user(session: &str, text: &str) -> Node {
    Node::user(session, Some("turn_1"), "cli", text)
}

pub(crate) fn result(session: &str, tool: &str, content: &str, external: bool) -> Node {
    Node::tool_result(
        session,
        Some("turn_1"),
        Some(0),
        Body::ToolResult {
            tool_use_id: "toolu_1".into(),
            tool: tool.into(),
            status: ResultStatus::Ok,
            is_error: false,
            content: content.into(),
            correlation_id: None,
            bytes_total: content.len() as u64,
            truncated: false,
            full_ref: None,
            duration_ms: None,
            late: false,
            meta: json!({}),
            image: None,
            external: external
                .then(|| serde_json::from_value(json!({"url": "https://example.org/a"})).unwrap()),
            payload: None,
            parts: Vec::new(),
        },
    )
}

fn assistant(session: &str, blocks: serde_json::Value) -> Node {
    Node::assistant(
        session,
        "turn_1",
        0,
        Body::AssistantMessage {
            blocks: blocks.as_array().unwrap().clone(),
            model: "m".into(),
            provider: "p".into(),
            stop_reason: Some("end_turn".into()),
            usage: theseus_protocol::Usage::default(),
            cost_usd: None,
            catalog_version: None,
            request_id: None,
            correlation_id: None,
            compilation_id: None,
            request_digest: None,
            effort: None,
        },
    )
}

pub(crate) fn call(session: &str, tool: &str, input: serde_json::Value) -> Node {
    Node::tool_call(
        session,
        Some("turn_1"),
        Some(0),
        Body::ToolCall {
            tool_use_id: "toolu_1".into(),
            tool: tool.into(),
            wire_name: tool.replace('.', "_"),
            input,
            assistant_node: "msg_0".into(),
            correlation_id: None,
            gate: None,
        },
    )
}

/// The registry test (M6 §2.1): every `Body` variant, through the core's own
/// serialization, into the extractor. The match has no wildcard, so a new
/// variant fails this build until the extractor's table gives it a row.
/// A compaction's summary.
fn summary_node() -> Node {
    Node::summary(
        "ses_1",
        "turn_1",
        Body::Summary {
            first: 3,
            last: 40,
            nodes: 12,
            text: "the harbour opens at six".into(),
            profile: "glm".into(),
            model: "glm-5.3-flash".into(),
            cost_usd: Some(0.0011),
            header: "[Summary of 12 earlier messages, 2026-09-20, written by glm]".into(),
        },
    )
}

/// Consolidation's synthesis (M6 31b).
fn synthesis_node() -> Node {
    Node::synthesis(
        "ses_mem",
        Body::Synthesis {
            text: "The relay on 7714 [1].".into(),
            sources: vec!["msg_1".into()],
            check: theseus_core::consolidate::CitationCheck::Unchecked {
                why: "the judge is off".into(),
            },
            stage: theseus_core::consolidate::Stage::Unchecked,
            cluster: "00".into(),
            profile: "glm".into(),
            model: "glm-5.3-flash".into(),
            cost_usd: None,
        },
    )
}

/// An imported message (theseus-0lrr.6), as the import writes it.
pub(crate) fn imported_node(
    session: &str,
    idx: u32,
    integrity: theseus_core::import::Integrity,
) -> Node {
    Node::imported(
        theseus_core::import::node_id_of(session, idx),
        session,
        "wren",
        1_746_194_591_000,
        Body::Imported {
            text: "the tide log moved to the shed".into(),
            integrity,
            source: "wiki".into(),
            unit: format!("u{idx}"),
            sha256: "ab".repeat(32),
            idx,
        },
    )
}

/// One node of each kind the index takes, through the core's constructors.
fn samples() -> Vec<Node> {
    vec![
        Node::user_with(
            "ses_1",
            None,
            "cli",
            "the port is 7433",
            vec![
                Attachment {
                    name: "notes.txt".into(),
                    media_type: "text/plain".into(),
                    size: 4,
                    content: AttachmentContent::Text {
                        text: "attached words".into(),
                        cut: false,
                    },
                },
                Attachment {
                    name: "shot.png".into(),
                    media_type: "image/png".into(),
                    size: 9,
                    content: AttachmentContent::Image {
                        digest: "sha256-deadbeef".into(),
                        width: 1,
                        height: 1,
                    },
                },
            ],
        ),
        assistant(
            "ses_1",
            json!([
                {"type": "thinking", "thinking": "private reasoning", "signature": "s"},
                {"type": "text", "text": "Reading the file."},
                {"type": "tool_use", "id": "toolu_1", "name": "fs_read", "input": {"path": "/x"}},
            ]),
        ),
        call(
            "ses_1",
            "proc.run",
            json!({"argv": ["cargo", "build", "-p", "theseus-index"]}),
        ),
        result("ses_1", "http.fetch", "fetched words", true),
        // A compaction's summary (M6 30c): its text, never its header.
        summary_node(),
        synthesis_node(),
        imported_node("ses_ep01", 0, theseus_core::import::Integrity::Outside),
        Node::imported(
            "imp_01_summary".into(),
            "ses_ep01",
            "summary:m",
            9,
            Body::ImportedSummary {
                text: "the shed holds the tide log".into(),
                cites: vec!["imp_01_0".into()],
                model: "m".into(),
            },
        ),
    ]
}

/// What the extractor gives `node`, by its body's row of the table.
fn holds_its_row(node: &Node, e: &crate::extract::Extracted) {
    assert_eq!(e.node_id, node.id);
    assert_eq!(e.kind, node.kind_str());
    match &node.body {
        Body::UserMessage { .. } => {
            assert_eq!(
                e.text,
                "the port is 7433\n\nnotes.txt\n\nattached words\n\nshot.png"
            );
            assert_eq!(e.origin, "operator");
            assert_eq!(e.author.as_deref(), Some("cli"));
        }
        Body::AssistantMessage { .. } => {
            assert_eq!(e.text, "Reading the file.");
            assert_eq!(e.origin, "agent");
        }
        Body::ToolCall { .. } => {
            assert_eq!(e.text, "cargo build -p theseus-index");
            assert_eq!(e.tool.as_deref(), Some("proc.run"));
        }
        Body::ToolResult { .. } => {
            assert_eq!(e.text, "fetched words");
            assert!(e.external);
            assert_eq!(e.origin, "tool");
        }
        Body::Summary { .. } => assert_eq!(e.text, "the harbour opens at six"),
        Body::Synthesis { .. } => assert_eq!(e.text, "The relay on 7714 [1]."),
        // The operator's past history (theseus-0lrr.6): outside text is
        // external.
        Body::Imported { .. } => {
            assert_eq!(e.text, "the tide log moved to the shed");
            assert_eq!(e.origin, "import");
            assert!(e.external);
        }
        Body::ImportedSummary { .. } => assert_eq!(e.text, "the shed holds the tide log"),
        Body::Erased { .. } => unreachable!("a tombstone is skipped, below"),
        // Below: a recall is never indexed again.
        Body::Recall { .. } => unreachable!("a recall is skipped"),
        Body::Arrangement { .. } => unreachable!("an arrangement is skipped, below"),
        Body::Moved { .. } => unreachable!("a moved range's record is skipped, below"),
    }
}

#[test]
fn the_extractor_covers_every_body_variant() {
    for node in samples() {
        let record = node.record().unwrap();
        let got = extract(&record.payload).unwrap();
        let Extract::Index(e) = got else {
            panic!("{} was skipped", node.kind_str());
        };
        holds_its_row(&node, &e);
    }
    // A `Recall` node (M6 30b), through the core's own serialization: its
    // text is its sources', so it is skipped.
    let recalled = Node::recall("ses_1", "turn_1", "rcl_1", "baseline", Vec::new());
    assert!(matches!(
        extract(&recalled.record().unwrap().payload).unwrap(),
        Extract::Skip { .. }
    ));
    // A task's arrangement (M5 27) copies nodes the index already holds.
    let arrangement = Node::arrangement("ses_1", "session:ses_0", vec![], false);
    assert!(matches!(
        extract(&arrangement.record().unwrap().payload).unwrap(),
        Extract::Skip { .. }
    ));
    // A moved range's record (theseus-q9b85) is a note to the compiler: its nodes stay indexed.
    let moved = Node::harness_body(
        "mov",
        "ses_1",
        "harness:moved",
        Body::Moved {
            split: "spl_1".into(),
            undoes: None,
            thread: "gauges".into(),
            to_session: "ses_2".into(),
            nodes: vec!["msg_1".into()],
            first: 1,
            last: 2,
            gist: "the neap week".into(),
            quiet: false,
        },
    );
    assert!(matches!(
        extract(&moved.record().unwrap().payload).unwrap(),
        Extract::Skip { .. }
    ));
    // A tombstone (§5.6) has nothing to index.
    let erased = imported_node("ses_ep01", 0, theseus_core::import::Integrity::Operator)
        .erased(10, "import.erase of reef-2026");
    assert!(matches!(
        extract(&erased.record().unwrap().payload).unwrap(),
        Extract::Skip { .. }
    ));
    // A call whose input is never indexed: a write's content.
    let w = call(
        "ses_1",
        "fs.write",
        json!({"path": "a.txt", "content": "secret"}),
    );
    assert!(matches!(
        extract(&w.record().unwrap().payload).unwrap(),
        Extract::Skip { .. }
    ));
}

#[test]
fn the_place_prefixes_are_the_cores() {
    assert_eq!(PLACE_META_PREFIX, theseus_core::outbox::PLACE_META_PREFIX);
    assert_eq!(TASK_META_PREFIX, theseus_core::outbox::TASK_META_PREFIX);
}

#[test]
fn a_query_finds_a_node_by_its_words_and_by_its_entities() {
    let rig = Rig::new();
    rig.put(&[
        user("ses_1", "the web UI listens on 127.0.0.1:7433 by default"),
        result(
            "ses_1",
            "fs.read",
            "fn open() in crates/theseus-store/src/wal.rs",
            false,
        ),
        user("ses_2", "unrelated chatter about lunch"),
    ]);
    let mut t = rig.open();
    settle(&mut t);
    let shared = t.shared();
    let r = query(&shared, "7433");
    assert_eq!(r.hits.len(), 1, "{:?}", ids(&r));
    assert!(r.hits[0].text.contains("7433"));
    assert!(r.hits[0].sources.contains_key("bm25"));

    // An exact entity: the path, named in a question.
    let r = query(&shared, "what is in crates/theseus-store/src/wal.rs?");
    let top = &r.hits[0];
    assert!(top.text.contains("wal.rs"));
    assert!(top.sources.contains_key("entity"), "{:?}", top.sources);
    assert!(top
        .entities_matched
        .contains(&"path:crates/theseus-store/src/wal.rs".to_string()));
    assert_eq!(top.tool.as_deref(), Some("fs.read"));
    // Entities alone.
    let mut p = QueryParams::new("wal.rs");
    p.sources = vec!["entity".into()];
    let r = shared.query(&p).unwrap();
    assert_eq!(r.hits.len(), 1);
    assert!(!r.hits[0].sources.contains_key("bm25"));
    assert_eq!(r.indexed_through, t.cursor().position);
    assert_eq!(r.lag.bytes, 0);
    // Vectors, on a tender without them: no hits, and it says why.
    p.sources = vec!["vector".into()];
    let v = shared.query(&p).unwrap();
    assert!(v.hits.is_empty());
    assert!(v.skipped["vector"].contains("off"), "{:?}", v.skipped);
    // A source no tender has.
    p.sources = vec!["nonsense".into()];
    assert!(shared.query(&p).is_err());
}

/// `index.entities` (M6 step 31a): texts through the same extractor the
/// entity field is built by, in order, and a request past its limit
/// refused. The memory pass asks it, so the core keeps no second copy.
#[test]
fn the_socket_names_the_entities_of_texts_with_the_one_extractor() {
    let rig = Rig::new();
    rig.put(&[user("ses_1", "seed")]);
    let mut t = rig.open();
    settle(&mut t);
    let shared = t.shared();
    let ask = |texts: Vec<String>| {
        let line = serde_json::to_string(&theseus_protocol::Request::new(
            theseus_protocol::Id::Num(7),
            method::ENTITIES,
            crate::proto::EntitiesParams { texts },
        ))
        .unwrap();
        server::answer(&line, &shared)
    };
    let texts = vec![
        "see crates/theseus-store/src/wal.rs and https://example.org/x".to_string(),
        "nothing here".to_string(),
    ];
    let r = ask(texts.clone());
    let got: crate::proto::EntitiesResult =
        serde_json::from_value(r.result.expect("answered")).unwrap();
    assert_eq!(got.entities.len(), 2);
    let want: Vec<String> = crate::entity::entities(&texts[0]).into_iter().collect();
    assert_eq!(got.entities[0], want);
    assert!(got.entities[0].contains(&"host:example.org".to_string()));
    assert!(got.entities[0].contains(&"file:wal.rs".to_string()));
    assert!(got.entities[1].is_empty());
    let r = ask(vec![
        String::new();
        crate::proto::EntitiesParams::MAX_TEXTS + 1
    ]);
    assert!(r.error.is_some(), "a request past the limit is refused");
}

/// `index.items` (issue 44): each text's numbered items, in order, which
/// `index.entities` does not name.
#[test]
fn the_socket_names_the_numbered_items_of_texts_apart_from_the_entities() {
    let rig = Rig::new();
    rig.put(&[user("ses_1", "seed")]);
    let mut t = rig.open();
    settle(&mut t);
    let shared = t.shared();
    let ask = |m: &str| {
        let line = serde_json::to_string(&theseus_protocol::Request::new(
            theseus_protocol::Id::Num(8),
            m,
            crate::proto::EntitiesParams {
                texts: vec!["issue 33, then #4".into(), "none".into()],
            },
        ))
        .unwrap();
        let r = server::answer(&line, &shared);
        serde_json::from_value::<crate::proto::EntitiesResult>(r.result.expect("answered"))
            .unwrap()
            .entities
    };
    assert_eq!(
        ask(method::ITEMS),
        vec![vec!["item:4".to_string(), "item:issue-33".into()], vec![]]
    );
    assert!(ask(method::ENTITIES)
        .iter()
        .flatten()
        .all(|t| !t.starts_with("item:")));
}

#[test]
fn as_of_hides_later_nodes() {
    let rig = Rig::new();
    let positions = rig.put(&[
        user("ses_1", "kumquat one"),
        user("ses_1", "kumquat two"),
        user("ses_1", "kumquat three"),
    ]);
    let mut t = rig.open();
    settle(&mut t);
    let shared = t.shared();
    let at = |as_of: Option<u64>| {
        let mut p = QueryParams::new("kumquat");
        p.as_of = as_of;
        let mut got: Vec<u64> = shared
            .query(&p)
            .unwrap()
            .hits
            .iter()
            .map(|h| h.position)
            .collect();
        got.sort_unstable();
        got
    };
    assert_eq!(at(None), positions);
    assert_eq!(at(Some(positions[2])), positions[..2].to_vec());
    assert_eq!(at(Some(positions[1])), positions[..1].to_vec());
    // A node is not before itself.
    assert_eq!(at(Some(positions[0])), Vec::<u64>::new());
    assert_eq!(at(Some(positions[2] + 1)), positions);
}

#[test]
fn filters_keep_and_drop_sessions_kinds_and_external_text() {
    let rig = Rig::new();
    rig.put(&[
        user("ses_1", "zebra in the operator's words"),
        result("ses_2", "http.fetch", "zebra from the web", true),
        result("ses_3", "fs.read", "zebra from a file", false),
    ]);
    let mut t = rig.open();
    settle(&mut t);
    let shared = t.shared();
    let sessions = |p: QueryParams| {
        let mut s: Vec<String> = shared
            .query(&p)
            .unwrap()
            .hits
            .iter()
            .map(|h| h.session_id.clone())
            .collect();
        s.sort();
        s
    };
    let mut p = QueryParams::new("zebra");
    p.filters = Filters {
        external: Some(false),
        ..Filters::default()
    };
    assert_eq!(sessions(p.clone()), vec!["ses_1", "ses_3"]);
    p.filters = Filters {
        kinds: vec!["tool_result".into()],
        ..Filters::default()
    };
    assert_eq!(sessions(p.clone()), vec!["ses_2", "ses_3"]);
    p.filters = Filters::default();
    p.exclude_sessions = vec!["ses_1".into(), "ses_2".into()];
    assert_eq!(sessions(p.clone()), vec!["ses_3"]);
    p.exclude_sessions.clear();
    p.filters.sessions = vec!["ses_2".into()];
    assert_eq!(sessions(p), vec!["ses_2"]);
}

/// A span of time keeps the nodes whose own time is inside it, its start
/// included and its end not (theseus-w9qv), in every source.
#[test]
fn a_span_of_time_keeps_the_nodes_inside_it() {
    // 2026-02-28 23:59:59.999, 2026-03-01 00:00, 2026-03-31 12:00, 2026-04-01 00:00 (UTC).
    const MARCH: u64 = 1_772_323_200_000;
    const APRIL: u64 = 1_775_001_600_000;
    let at = |session: &str, ms: u64| {
        let mut n = user(session, "kelp in the harbour logs");
        n.created_at_ms = ms;
        n
    };
    let rig = Rig::new();
    rig.put(&[
        at("ses_feb", MARCH - 1),
        at("ses_mar1", MARCH),
        at("ses_mar31", APRIL - 43_200_000),
        at("ses_apr", APRIL),
    ]);
    let mut t = rig.open();
    settle(&mut t);
    let shared = t.shared();
    let found = |from: Option<u64>, to: Option<u64>| {
        let mut p = QueryParams::new("kelp");
        p.filters = Filters {
            from_ms: from,
            to_ms: to,
            ..Filters::default()
        };
        let r = shared.query(&p).unwrap();
        for h in &r.hits {
            assert!(p.filters.holds_time(h.time_ms), "{h:?}");
        }
        let mut s: Vec<String> = r.hits.iter().map(|h| h.session_id.clone()).collect();
        s.sort();
        s
    };
    assert_eq!(found(Some(MARCH), Some(APRIL)), ["ses_mar1", "ses_mar31"]);
    assert_eq!(
        found(Some(MARCH), None),
        ["ses_apr", "ses_mar1", "ses_mar31"]
    );
    assert_eq!(found(None, Some(MARCH)), ["ses_feb"]);
    assert_eq!(found(None, None).len(), 4);
}

#[test]
fn a_session_s_place_comes_from_the_core_s_meta_records() {
    let rig = Rig::new();
    rig.bind_place("dm:42", "ses_dm");
    rig.put(&[
        user("ses_dm", "aardvark in a DM"),
        user("ses_cli", "aardvark at the CLI"),
    ]);
    let mut t = rig.open();
    settle(&mut t);
    let r = query(&t.shared(), "aardvark");
    let place = |s: &str| {
        r.hits
            .iter()
            .find(|h| h.session_id == s)
            .unwrap()
            .place
            .clone()
    };
    assert_eq!(place("ses_dm").as_deref(), Some("discord:dm:42"));
    assert_eq!(place("ses_cli"), None);
    assert_eq!(
        t.places().get("ses_dm").map(String::as_str),
        Some("discord:dm:42")
    );
}

/// A `task.place.<session>` record, whatever it holds.
fn task_place(rig: &Rig, session: &str, value: &serde_json::Value) {
    rig.wal
        .append(&[NewRecord::json(
            kinds::META,
            Some(&format!("{TASK_META_PREFIX}{session}")),
            value,
        )
        .unwrap()])
        .unwrap();
}

#[test]
fn a_null_or_empty_task_place_leaves_the_session_without_one() {
    let rig = Rig::new();
    rig.put(&[user("ses_task", "aardvark in a task")]);
    task_place(&rig, "ses_task", &serde_json::json!("discord:dm:42"));
    let mut t = rig.open();
    settle(&mut t);
    assert_eq!(
        t.places().get("ses_task").map(String::as_str),
        Some("discord:dm:42")
    );
    // A rehome to nowhere writes null: the old place stops recalling the task.
    task_place(&rig, "ses_task", &serde_json::Value::Null);
    settle(&mut t);
    assert_eq!(t.places().get("ses_task"), None);
    // So does the empty string an earlier build wrote, after a real place again.
    task_place(&rig, "ses_task", &serde_json::json!("discord:dm:43"));
    settle(&mut t);
    assert_eq!(t.places().len(), 1);
    task_place(&rig, "ses_task", &serde_json::json!(""));
    settle(&mut t);
    assert_eq!(t.places().get("ses_task"), None, "\"\" is no place");
    assert!(t.places().values().all(|p| !p.is_empty()));
}

#[test]
fn a_long_result_is_chunked_and_a_hit_names_its_chunk() {
    let rig = Rig::new();
    let mut long: String = (0..3000).map(|i| format!("filler{i} ")).collect();
    long.push_str("needle-in-the-haystack");
    rig.put(&[result("ses_1", "proc.run", &long, false)]);
    let mut t = rig.open();
    settle(&mut t);
    let shared = t.shared();
    let (docs, nodes) = shared.engine.counts().unwrap();
    assert_eq!(nodes, 1);
    assert!(docs >= 4, "{docs} chunks");
    let r = query(&shared, "haystack");
    assert_eq!(r.hits.len(), 1);
    assert_eq!(r.hits[0].chunk, docs - 1);
    assert!(r.hits[0].text.ends_with("needle-in-the-haystack"));
    for c in shared.engine.dump().unwrap() {
        assert!(crate::chunk::tokens(&c.text) <= crate::chunk::MAX_TOKENS);
    }
}

fn many(rig: &Rig, from: usize, n: usize) -> Vec<u64> {
    let nodes: Vec<Node> = (from..from + n)
        .map(|i| match i % 3 {
            0 => user(
                &format!("ses_{}", i % 4),
                &format!("note {i} about theseus-zaz.{i}"),
            ),
            1 => result(
                &format!("ses_{}", i % 4),
                "fs.read",
                &format!("file body {i} in src/m{i}.rs"),
                false,
            ),
            _ => assistant(
                &format!("ses_{}", i % 4),
                json!([{"type": "text", "text": format!("answer {i}")}]),
            ),
        })
        .collect();
    rig.put(&nodes)
}

fn dump(t: &Tender) -> Vec<StoredChunk> {
    t.shared().engine.dump().unwrap()
}

#[test]
fn a_rebuild_equals_incremental_ingest() {
    let rig = Rig::new();
    let mut t = rig.open();
    // Incremental: three rounds, the follower catching up between them,
    // with a place bound part way and segments rolling (4 KB each).
    many(&rig, 0, 20);
    settle(&mut t);
    rig.bind_place("channel:7", "ses_1");
    many(&rig, 20, 25);
    settle(&mut t);
    many(&rig, 45, 30);
    settle(&mut t);
    assert!(
        rig.wal.segment_count() > 3,
        "{} segments",
        rig.wal.segment_count()
    );
    let incremental = dump(&t);
    assert_eq!(
        incremental.iter().filter(|c| c.chunk == 0).count(),
        75,
        "every node once"
    );

    // From scratch, into another index directory.
    let other = rig._tmp.path().join("index2");
    let mut fresh = Tender::open(rig.cfg(&other)).unwrap();
    settle(&mut fresh);
    assert_eq!(dump(&fresh), incremental);

    // And `index.rebuild` on the first: dropped, then backfilled.
    t.shared().request_rebuild();
    drop(fresh);
    let shared = t.shared();
    let h = std::thread::spawn(move || t.run());
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let s = shared.status();
        if s.rebuilds == 1 && s.state == "ready" && s.position > 0 {
            break;
        }
        assert!(Instant::now() < deadline, "rebuild never finished: {s:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(shared.engine.dump().unwrap(), incremental);
    shared.request_stop();
    h.join().unwrap().unwrap();
}

/// A cursor written under another schema is rebuilt, and the status says
/// why (the install's window is expected); one written by the same numbers
/// resumes, whatever binary wrote it (the cursor holds no binary identity).
#[test]
fn a_rebuild_says_why_and_a_resume_says_nothing() {
    let rig = Rig::new();
    many(&rig, 0, 12);
    let mut t = rig.open();
    settle(&mut t);
    drop(t);
    let path = rig.index.join("cursor.json");
    let saved: crate::state::Saved = crate::state::load(&path).unwrap();
    let same = rig.open();
    let s = same.shared().status();
    assert_eq!((s.rebuilds, s.backfill), (0, None), "same numbers: resumed");
    drop(same);
    let other = crate::state::Saved {
        schema: saved.schema + 1,
        ..saved
    };
    crate::state::save(&path, &other).unwrap();
    let rebuilt = rig.open();
    let s = rebuilt.shared().status();
    assert_eq!(s.rebuilds, 1);
    let why = s.backfill.and_then(|b| b.why).expect("a rebuild names why");
    assert!(why.contains("index schema"), "{why}");
}

/// The same words through the tender's own open, as the health line gets
/// them (theseus-la5oc F1): an intact cursor over an index that is gone says
/// the index is missing, where it said "its cursor is missing" of a cursor
/// that was fine; a cursor file that does not read, with no index either,
/// says both.
#[test]
fn an_index_that_is_gone_says_so_and_does_not_blame_a_cursor_that_is_there() {
    let rig = Rig::new();
    many(&rig, 0, 12);
    let mut t = rig.open();
    settle(&mut t);
    drop(t);
    let cursor = rig.index.join("cursor.json");
    std::fs::remove_dir_all(rig.index.join("bm25")).unwrap();
    assert!(cursor.exists(), "the cursor stays when the index goes");
    let rebuilt = rig.open();
    let s = rebuilt.shared().status();
    assert_eq!(s.rebuilds, 1, "an index that is gone is rebuilt");
    let why = s.backfill.and_then(|b| b.why).expect("a rebuild names why");
    assert!(
        why.starts_with("its index is missing") && !why.contains("cursor is missing"),
        "{why}"
    );
    drop(rebuilt);

    std::fs::remove_dir_all(rig.index.join("bm25")).unwrap();
    std::fs::write(&cursor, b"not a cursor").unwrap();
    let again = rig.open();
    let why = again
        .shared()
        .status()
        .backfill
        .and_then(|b| b.why)
        .expect("a rebuild names why");
    assert!(
        why.starts_with("its index is missing")
            && why.contains("cursor file is unreadable")
            && !why.contains("cursor is missing"),
        "{why}"
    );
}

#[test]
fn a_kill_between_commit_and_cursor_reindexes_idempotently() {
    let rig = Rig::new();
    many(&rig, 0, 12);
    let mut t = rig.open();
    settle(&mut t);
    let before = t.cursor().clone();
    many(&rig, 12, 9);
    // The batch is committed, and the tender dies before its cursor.
    t.crash_after_commit = true;
    assert!(t.step().is_err());
    drop(t);
    let saved: crate::state::Saved = crate::state::load(&rig.index.join("cursor.json")).unwrap();
    assert_eq!(saved.cursor, before, "the cursor was written after all");

    // Restarted: the batch is read again, from the cursor, and indexed again.
    let mut again = rig.open();
    assert_eq!(*again.cursor(), before);
    assert_eq!(
        again.shared().status().rebuilds,
        0,
        "it resumed, not rebuilt"
    );
    settle(&mut again);
    let got = dump(&again);

    let clean_dir = rig._tmp.path().join("clean");
    let mut clean = Tender::open(rig.cfg(&clean_dir)).unwrap();
    settle(&mut clean);
    assert_eq!(got, dump(&clean));
    let mut keys: Vec<(String, u64)> = got.iter().map(|c| (c.node_id.clone(), c.chunk)).collect();
    let n = keys.len();
    keys.dedup();
    assert_eq!(keys.len(), n, "a chunk indexed twice");
    assert_eq!(got.iter().filter(|c| c.chunk == 0).count(), 21);
}

#[test]
fn a_restart_resumes_from_the_cursor_and_reads_only_what_is_new() {
    let rig = Rig::new();
    many(&rig, 0, 10);
    let mut t = rig.open();
    settle(&mut t);
    let at = t.cursor().clone();
    drop(t);
    many(&rig, 10, 3);
    let mut t = rig.open();
    assert_eq!(*t.cursor(), at);
    let mut read = 0;
    loop {
        let s = t.step().unwrap();
        read += s.records;
        if s.stop != Stop::Budget {
            break;
        }
    }
    assert_eq!(read, 3);
    assert_eq!(dump(&t).iter().filter(|c| c.chunk == 0).count(), 13);
}

#[test]
fn a_replaced_wal_or_another_build_s_index_is_rebuilt() {
    let rig = Rig::new();
    many(&rig, 0, 6);
    let mut t = rig.open();
    settle(&mut t);
    drop(t);

    // Another build's index: its extractor's version differs.
    let path = rig.index.join("cursor.json");
    let mut saved: crate::state::Saved = crate::state::load(&path).unwrap();
    saved.extractor += 1;
    crate::state::save(&path, &saved).unwrap();
    let mut t = rig.open();
    assert_eq!(t.shared().status().rebuilds, 1);
    settle(&mut t);
    assert_eq!(dump(&t).iter().filter(|c| c.chunk == 0).count(), 6);
    drop(t);

    // A WAL that is not the one the cursor was taken on (a restore of
    // another copy): rebuilt from it.
    let wal_dir = rig.store.join("wal");
    for s in theseus_store::wal::list_segments(&wal_dir).unwrap() {
        std::fs::remove_file(theseus_store::wal::segment_path(&wal_dir, s)).unwrap();
    }
    let other = Wal::open(&wal_dir, WalConfig::default()).unwrap();
    other
        .append(&[user("ses_9", "only this one").record().unwrap()])
        .unwrap();
    drop(other);
    let mut t = rig.open();
    assert_eq!(t.shared().status().rebuilds, 1);
    settle(&mut t);
    let d = dump(&t);
    assert_eq!(d.len(), 1);
    assert_eq!(d[0].session, "ses_9");
}

#[test]
fn the_tender_waits_at_a_torn_tail_and_indexes_on_after_the_cores_repair() {
    let tmp = tempfile::tempdir().unwrap();
    let (store, index) = (tmp.path().join("store"), tmp.path().join("index"));
    let wal_dir = store.join("wal");
    let cfg = WalConfig {
        fsync: false,
        ..WalConfig::default()
    };
    let wal = Wal::open(&wal_dir, cfg.clone()).unwrap();
    wal.append(&[user("ses_1", "said before the tear").record().unwrap()])
        .unwrap();
    drop(wal);
    // The core dies inside its next frame: half a frame at the log's end.
    let seg = theseus_store::wal::segment_path(&wal_dir, 1);
    let mut torn = theseus_store::wal::MAGIC_MARKED.to_le_bytes().to_vec();
    torn.extend_from_slice(&900u32.to_le_bytes());
    torn.extend_from_slice(&[0u8; 30]);
    std::io::Write::write_all(
        &mut std::fs::OpenOptions::new().append(true).open(&seg).unwrap(),
        &torn,
    )
    .unwrap();

    let mut t = Tender::open(Config::new(&store, &index)).unwrap();
    settle(&mut t);
    let s = t.shared().status();
    assert_eq!(s.state, "ready");
    assert_eq!(s.nodes, 1);
    assert_eq!(
        s.lag.bytes,
        torn.len() as u64,
        "the torn bytes are after its cursor"
    );
    assert!(
        s.waiting
            .as_deref()
            .is_some_and(|w| w.contains("not yet whole")),
        "{s:?}"
    );

    // The core's next open cuts the tail and appends on; the tender follows.
    let wal = Wal::open(&wal_dir, cfg).unwrap();
    wal.append(&[user("ses_1", "said after the repair").record().unwrap()])
        .unwrap();
    settle(&mut t);
    let s = t.shared().status();
    assert_eq!((s.nodes, s.lag.bytes, s.waiting), (2, 0, None));
    assert_eq!(query(&t.shared(), "repair").hits.len(), 1);
}

#[test]
fn an_index_that_will_not_open_is_rebuilt_even_after_a_kill_before_its_first_commit() {
    let rig = Rig::new();
    many(&rig, 0, 6);
    let mut t = rig.open();
    settle(&mut t);
    drop(t);
    std::fs::write(rig.index.join("bm25").join("meta.json"), b"not an index").unwrap();
    // Recreated empty, and killed before it commits anything.
    let t = rig.open();
    assert_eq!(t.shared().status().rebuilds, 1);
    assert!(t.cursor().at_start());
    drop(t);
    // The next start must not trust the old cursor over the empty index.
    let mut t = rig.open();
    assert!(t.cursor().at_start(), "resumed at {:?}", t.cursor());
    settle(&mut t);
    assert_eq!(dump(&t).iter().filter(|c| c.chunk == 0).count(), 6);
}

#[test]
fn a_second_tender_on_the_same_index_is_refused() {
    let rig = Rig::new();
    let t = rig.open();
    assert!(matches!(
        Tender::open(rig.cfg(&rig.index)),
        Err(OpenError::Held(_))
    ));
    drop(t);
    rig.open();
}

#[test]
fn the_socket_answers_and_a_new_node_is_indexed_within_a_second() {
    let rig = Rig::new();
    rig.put(&[user("ses_1", "the first words")]);
    let t = rig.open();
    let shared = t.shared();
    let sock = t.paths().socket();
    let server = server::spawn(&sock, shared.clone()).unwrap();
    drop(server);
    let h = std::thread::spawn(move || t.run());
    let mode = std::fs::metadata(&sock).unwrap();
    assert_eq!(
        std::os::unix::fs::PermissionsExt::mode(&mode.permissions()) & 0o777,
        0o600
    );
    let mut c = Client::connect(&sock, Duration::from_secs(10)).unwrap();
    let wait_for = |c: &mut Client, text: &str| {
        let t0 = Instant::now();
        loop {
            let r: QueryResult = c.call(method::QUERY, QueryParams::new(text)).unwrap();
            if !r.hits.is_empty() {
                return (r, t0.elapsed());
            }
            assert!(
                t0.elapsed() < Duration::from_secs(10),
                "{text:?} never indexed"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    wait_for(&mut c, "first");

    // A new turn: indexed at the inotify event, well inside the backstop.
    rig.put(&[user("ses_1", "a brand new ocelot")]);
    let (r, took) = wait_for(&mut c, "ocelot");
    assert_eq!(r.hits.len(), 1);
    eprintln!("a new node was indexed in {took:?}");
    assert!(took < Duration::from_secs(5), "{took:?}");

    let s: IndexStatus = c.call(method::STATUS, ()).unwrap();
    assert_eq!(s.state, "ready");
    assert_eq!(s.mode, "bm25_only");
    assert_eq!(s.nodes, 2);
    assert_eq!(s.lag.bytes, 0);
    assert!(s.rss_bytes > 0);
    assert!(s.commits >= 2 && s.last_commit_ms > 0, "{s:?}");
    assert!(c.call::<serde_json::Value>("index.nothing", ()).is_err());
    let r: RebuildResult = c.call(method::REBUILD, ()).unwrap();
    assert!(r.accepted);
    wait_for(&mut c, "ocelot");
    shared.request_stop();
    h.join().unwrap().unwrap();
}

#[test]
fn a_reader_shares_the_engine_while_ingest_runs() {
    // `Shared` crosses threads: the socket's and the ingest loop's.
    fn send_sync<T: Send + Sync>() {}
    send_sync::<Arc<Shared>>();
    fn send<T: Send>() {}
    send::<Tender>();
}

/// A burst of frames (a turn's loop writes four within milliseconds) is one commit, one cursor write
/// and one reader reload, not one each (theseus-rwpbg.3, W1); a search after the window finds every
/// node, and the cursor is still written only after a commit.
#[test]
fn index_commits_coalesce_within_the_window() {
    let rig = Rig::new();
    rig.put(&[user("ses_1", "the first words")]);
    let mut cfg = rig.cfg(&rig.index);
    cfg.coalesce = Duration::from_millis(400);
    let mut t = Tender::open(cfg).unwrap();
    settle(&mut t);
    let shared = t.shared();
    let before = shared.status().commits;
    let h = std::thread::spawn(move || t.run());
    // Let the tender reach its wait, then write thirty frames over about a fifth of a second.
    std::thread::sleep(Duration::from_millis(100));
    for i in 0..30 {
        rig.put(&[user("ses_1", &format!("burst marker{i}x"))]);
        std::thread::sleep(Duration::from_millis(4));
    }
    let deadline = Instant::now() + Duration::from_secs(20);
    while shared.status().nodes < 31 {
        assert!(
            Instant::now() < deadline,
            "never indexed: {:?}",
            shared.status()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let commits = shared.status().commits - before;
    eprintln!("30 frames in a burst: {commits} commits");
    assert!(commits <= 2, "{commits} commits for one burst");
    for i in 0..30 {
        let found = query(&shared, &format!("marker{i}x"));
        assert_eq!(found.hits.len(), 1, "marker{i}x");
    }
    // The cursor on disk is the one a commit wrote: nothing past the index.
    let saved: crate::state::Saved = crate::state::load(&rig.index.join("cursor.json")).unwrap();
    assert_eq!(saved.cursor.position, shared.status().position);
    shared.request_stop();
    h.join().unwrap().unwrap();
}

#[test]
fn a_failed_publication_replays_on_the_same_tender() {
    for fail_reload in [false, true] {
        let v = crate::vtests::VRig::new();
        let rig = &v.rig;
        many(rig, 0, 3);
        let doomed = user("ses_removed", "remove this indexed message");
        rig.put(std::slice::from_ref(&doomed));
        let mut t = v.open();
        settle(&mut t);
        let before = t.cursor().clone();
        many(rig, 3, 4);
        rig.put(&[doomed.erased(1_790_000_000_000, "test erase")]);
        let tmp = rig.index.join("cursor.json.tmp");
        if fail_reload {
            t.fail_reload = true;
        } else {
            std::fs::create_dir(&tmp).unwrap();
        }
        assert!(t.step().is_err());
        assert_eq!(*t.cursor(), before, "failed publication must be replayable");
        if !fail_reload {
            std::fs::remove_dir(tmp).unwrap();
        }
        settle(&mut t);
        assert_eq!(dump(&t).iter().filter(|c| c.chunk == 0).count(), 7);
        assert_eq!(t.shared().status().state, "ready");
        assert_eq!(
            t.shared().status().vectors.unwrap().chunks,
            dump(&t).len() as u64
        );
        assert!(!t.shared().engine.holds(&doomed.id).unwrap());
    }
}

#[test]
fn an_interrupted_clear_rebuilds_before_following_again() {
    for restart in [false, true] {
        let rig = Rig::new();
        many(&rig, 0, 7);
        let mut t = rig.open();
        settle(&mut t);
        t.crash_after_clear = true;
        assert!(t.rebuild("test rebuild").is_err());
        assert!(!rig.index.join("cursor.json").exists());
        if restart {
            drop(t);
            t = rig.open();
        }
        settle(&mut t);
        assert_eq!(dump(&t).iter().filter(|c| c.chunk == 0).count(), 7);
    }
}

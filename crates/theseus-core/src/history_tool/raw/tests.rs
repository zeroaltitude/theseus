//! The raw search and the raw open (issue 110), over a store written as the turn writes it: every match word for word
//! with its handle, newest first; the calls' inputs and results only where a call may be shown; a secret's value never
//! found nor said back; a call's bound and a cursor that goes on to the end; erased stays erased; reasoning only behind
//! its flag; and an older exchange with no `ran` record shows its calls built from its nodes.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use super::{find_all, open, search, Asked, Bound, End, Searched, Shows};
use crate::exchange::{exchange_record, touch, Exchange, Opener, Root, OWNER};
use crate::history_tool::page::{Calls, Lens};
use crate::node::{Body, Node, ResultStatus};
use crate::scrub::{Cuts, Scrubber};
use crate::store::Store;
use crate::view::history::HistoryArgs;

const DM: &str = "discord:dm:42";
const LOBBY: &str = "discord:channel:7";
/// An invented vault value, and its name.
const VALUE: &str = "kelp-harbour-vault-value-0091";
const NAME: &str = "harbour_token";

fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("store")).unwrap();
    (dir, store)
}

fn scrubber() -> Scrubber {
    Scrubber::with_values(vec![(VALUE.into(), NAME.into())])
}

fn reply_body(blocks: Vec<Value>) -> Body {
    Body::AssistantMessage {
        blocks,
        model: "m".into(),
        provider: "p".into(),
        stop_reason: None,
        usage: Default::default(),
        cost_usd: None,
        catalog_version: None,
        request_id: None,
        correlation_id: None,
        compilation_id: None,
        request_digest: None,
        effort: None,
    }
}

fn call(session: &str, turn: &str, id: &str, tool: &str, input: Value) -> Node {
    Node::tool_call(
        session,
        Some(turn),
        Some(0),
        Body::ToolCall {
            tool_use_id: id.into(),
            tool: tool.into(),
            wire_name: tool.replace('.', "_"),
            input,
            assistant_node: "ast_0".into(),
            correlation_id: None,
            gate: None,
        },
    )
}

fn result(session: &str, turn: &str, id: &str, tool: &str, content: &str, exit: i64) -> Node {
    Node::tool_result(
        session,
        Some(turn),
        Some(0),
        Body::ToolResult {
            tool_use_id: id.into(),
            tool: tool.into(),
            status: ResultStatus::Ok,
            is_error: exit != 0,
            content: content.into(),
            correlation_id: None,
            bytes_total: content.len() as u64,
            truncated: false,
            full_ref: None,
            duration_ms: None,
            late: false,
            meta: json!({"exit_code": exit}),
            image: None,
            external: None,
            payload: None,
            parts: Vec::new(),
        },
    )
}

/// One exchange as a turn writes it: the message, then `between` (its calls, results, replies), its exchange and its
/// place's touch; no `ran` record (an exchange from before it was written).
fn put(
    store: &Store,
    (turn, session, place): (&str, &str, &str),
    at: u64,
    words: &str,
    between: Vec<Node>,
) {
    let ask = Node::user(session, Some(turn), "owner", words);
    let last = between.last().map(|n| n.id.clone());
    let mut recs = vec![ask.record().unwrap()];
    recs.extend(between.iter().map(|n| n.record().unwrap()));
    let x = Exchange {
        turn_id: turn.into(),
        session_id: session.into(),
        place: place.into(),
        private: place != LOBBY,
        opened_by: Opener::Message,
        person: Some(OWNER.into()),
        start_ms: at,
        end_ms: Some(at + 500),
        ask: Some(ask.id.clone()),
        reply: last,
        messages: vec![ask.id.clone()],
        stop: Some("end_turn".into()),
        rebuilt: false,
    };
    recs.push(exchange_record(&x).unwrap());
    recs.extend(touch(Root::Place(place), turn, session, at));
    store.append(&recs).unwrap();
}

fn lens<'a>(store: &'a Store, calls: Option<bool>) -> Lens<'a> {
    Lens {
        store,
        here: DM.into(),
        in_view: None,
        words: None,
        span: None,
        cut: Default::default(),
        scope: None,
        cuts: Cuts::none(),
        page: crate::view::history::PAGE_EXCHANGES,
        exclude: Default::default(),
        calls: calls.map(|every_place| Calls {
            scrubber: Arc::new(scrubber()),
            every_place,
            ..Default::default()
        }),
    }
}

fn args(v: Value) -> HistoryArgs {
    serde_json::from_value(v).unwrap()
}

fn find(
    l: &Lens<'_>,
    a: &HistoryArgs,
    needle: &str,
    thinking: bool,
    before: Option<crate::view::timeline::Cursor>,
    bound: Bound,
) -> Searched {
    let s = scrubber();
    let q = Asked {
        needle: needle.to_lowercase(),
        asking: None,
        thinking,
        shows: Shows::of(l),
        scrubber: &s,
        cuts: &Cuts::none(),
    };
    search(l, a, &q, before, bound).unwrap()
}

fn texts(s: &Searched) -> Vec<String> {
    s.hits.iter().map(|h| h.text.clone()).collect()
}

/// A rich exchange in the DM: a push rejected then made, its result's text, and a reply.
fn push_exchange(store: &Store, turn: &str, at: u64) {
    let sid = "ses_dm";
    put(
        store,
        (turn, sid, DM),
        at,
        "please push the Tide branch",
        vec![
            call(
                sid,
                turn,
                "c1",
                "proc.run",
                json!({"argv": ["git", "push", "origin", "feature/tide"], "cwd": "/w"}),
            ),
            result(
                sid,
                turn,
                "c1",
                "proc.run",
                " ! [rejected]  feature/tide -> feature/tide (fetch first)",
                1,
            ),
            call(
                sid,
                turn,
                "c2",
                "fs.write",
                json!({"path": "notes.md", "content": "line one\n  Tide notes, indented\nline three"}),
            ),
            result(sid, turn, "c2", "fs.write", "wrote 3 lines", 0),
            Node::assistant(
                sid,
                turn,
                1,
                reply_body(vec![
                    json!({"type": "text", "text": "The Tide push was rejected once."}),
                ]),
            ),
        ],
    );
}

#[test]
fn find_all_matches_any_case_and_maps_back_to_the_texts_own_bytes() {
    let t = "Straße and STRASSE, then ÉCOLE école";
    let got: Vec<&str> = find_all(t, "école").into_iter().map(|r| &t[r]).collect();
    assert_eq!(got, ["ÉCOLE", "école"]);
    let got: Vec<&str> = find_all(t, "strasse").into_iter().map(|r| &t[r]).collect();
    assert_eq!(got, ["STRASSE"]);
    assert!(find_all(t, "").is_empty());
}

/// Every match, word for word, its line breaks kept, with its date, place, kind and raw handle; the call's input and
/// result on the owner's own private turn; newest first.
#[test]
fn a_raw_search_finds_every_match_word_for_word_with_its_kind_and_handle() {
    let (_d, st) = store();
    push_exchange(&st, "turn_0001", 1_000_000);
    put(
        &st,
        ("turn_0002", "ses_dm", DM),
        2_000_000,
        "is the tide high?",
        vec![],
    );
    let l = lens(&st, Some(false));
    let s = find(
        &l,
        &args(json!({"raw": "TIDE"})),
        "TIDE",
        false,
        None,
        Bound::CALL,
    );
    assert_eq!(s.end, End::Exhausted);
    assert_eq!(s.exchanges, 2);
    let kinds: Vec<&str> = s.hits.iter().map(|h| h.kind.as_str()).collect();
    assert_eq!(
        kinds,
        [
            "the owner, message",
            "the owner, message",
            "call proc.run",
            "result proc.run: exit 1",
            "call fs.write",
            "your reply",
        ],
        "{:#?}",
        s.hits
    );
    assert_eq!(s.hits[0].turn, "turn_0002", "newest first");
    assert!(
        texts(&s)
            .iter()
            .any(|t| t == "argv: git push origin feature/tide\ncwd: /w"),
        "{:?}",
        texts(&s)
    );
    assert!(
        texts(&s)
            .iter()
            .any(|t| t.contains("line one\n  Tide notes, indented\nline three")),
        "line breaks kept"
    );
    let page = super::written(
        &s,
        "every place's history",
        (Shows::PrivateCalls, false),
        None,
    );
    assert!(page.contains("\u{b7} raw:turn_0001\n\u{2502} "), "{page}");
    assert!(page.contains("Nothing older is on record"), "{page}");
    assert!(
        !page.contains("TIDE"),
        "the text asked is never said back: {page}"
    );
}

/// Messages and replies for every reader; a call's input and result only for the owner's own private turn, of a
/// private place's exchange; every place's at his terminal.
#[test]
fn calls_and_results_are_searched_only_where_a_call_may_be_shown() {
    let (_d, st) = store();
    push_exchange(&st, "turn_0001", 1_000_000);
    let sid = "ses_lobby";
    put(
        &st,
        ("turn_0002", sid, LOBBY),
        2_000_000,
        "hello all",
        vec![result(
            sid,
            "turn_0002",
            "c9",
            "web.search",
            "tide tables for the bay",
            0,
        )],
    );
    let a = args(json!({"raw": "tide"}));
    let kinds = |s: &Searched| s.hits.iter().map(|h| h.kind.clone()).collect::<Vec<_>>();
    let none = find(&lens(&st, None), &a, "tide", false, None, Bound::CALL);
    assert_eq!(
        kinds(&none),
        ["the owner, message", "your reply"],
        "messages only"
    );
    let private = find(
        &lens(&st, Some(false)),
        &a,
        "tide",
        false,
        None,
        Bound::CALL,
    );
    assert!(
        !kinds(&private).iter().any(|k| k.contains("web.search")),
        "a shared place's result: {:?}",
        kinds(&private)
    );
    assert!(kinds(&private).iter().any(|k| k == "call proc.run"));
    let terminal = find(&lens(&st, Some(true)), &a, "tide", false, None, Bound::CALL);
    assert!(
        kinds(&terminal).iter().any(|k| k.contains("web.search")),
        "{:?}",
        kinds(&terminal)
    );
    let page = super::written(&none, "x", (Shows::Messages, false), None);
    assert!(
        page.contains(
            "Tool calls, results and reasoning are searched only on the owner's own turn"
        ),
        "{page}"
    );
}

/// A secret's value is scrubbed from every text before it is matched: a search for it finds nothing and its page reads
/// as a search for text never written; a search beside it shows the vault's marker, never the value.
#[test]
fn a_search_for_a_secret_value_finds_nothing_and_never_says_it_back() {
    let (_d, st) = store();
    let (sid, turn) = ("ses_dm", "turn_0001");
    let url = format!("https://x-access-token:{VALUE}@forge.example/acme/tide.git");
    put(
        &st,
        (turn, sid, DM),
        1_000_000,
        &format!("my key is {VALUE} for the ferry"),
        vec![
            call(
                sid,
                turn,
                "c1",
                "proc.run",
                json!({"argv": ["git", "push", url, "main"], "env": {"API_TOKEN": "pw-plain-77"}}),
            ),
            result(
                sid,
                turn,
                "c1",
                "proc.run",
                &format!("echoed {VALUE} back for the ferry"),
                0,
            ),
        ],
    );
    let l = lens(&st, Some(true));
    for needle in [VALUE, &VALUE[..12], "pw-plain-77"] {
        let s = find(
            &l,
            &args(json!({"raw": needle})),
            needle,
            false,
            None,
            Bound::CALL,
        );
        assert!(s.hits.is_empty(), "{needle}: {:?}", texts(&s));
        let page = super::written(&s, "x", (Shows::AllCalls, false), None);
        assert!(!page.contains(needle), "{page}");
    }
    let s = find(
        &l,
        &args(json!({"raw": "ferry"})),
        "ferry",
        false,
        None,
        Bound::CALL,
    );
    assert_eq!(s.hits.len(), 2, "{:?}", texts(&s));
    let all = texts(&s).join("\n")
        + &find(
            &l,
            &args(json!({"raw": "git push"})),
            "git push",
            false,
            None,
            Bound::CALL,
        )
        .hits
        .iter()
        .map(|h| h.text.clone())
        .collect::<String>();
    assert!(!all.contains(VALUE) && !all.contains(&VALUE[..12]), "{all}");
    assert!(all.contains(&format!("[redacted:{NAME}]")), "{all}");
    let env = find(
        &l,
        &args(json!({"raw": "API_TOKEN"})),
        "api_token",
        false,
        None,
        Bound::CALL,
    );
    assert_eq!(texts(&env).len(), 1, "{:?}", texts(&env));
    assert!(
        texts(&env)[0].contains("env.API_TOKEN: [secret]"),
        "{:?}",
        texts(&env)
    );
}

/// A call stops between exchanges at its bound; its cursor goes on exactly after the last exchange it searched, and
/// the pages together hold every match once, to the end of what is on record.
#[test]
fn a_bounded_call_goes_on_by_its_cursor_and_finds_every_match_once() {
    let (_d, st) = store();
    for i in 0..30u64 {
        let turn = format!("turn_{i:04}");
        put(
            &st,
            (&turn, "ses_dm", DM),
            1_000_000 + i * 1_000,
            &format!("reef survey {i}"),
            vec![],
        );
    }
    let l = lens(&st, None);
    let a = args(json!({"raw": "reef"}));
    let small = Bound {
        deadline: Duration::from_secs(60),
        records: 7,
        ..Bound::CALL
    };
    let (mut seen, mut before, mut calls) = (Vec::new(), None, 0);
    loop {
        let s = find(&l, &a, "reef", false, before.clone(), small);
        calls += 1;
        seen.extend(texts(&s));
        match s.end {
            End::More => before = Some(s.resume.clone().expect("a cursor")),
            End::Exhausted => break,
            End::SpanStart => panic!("no span"),
        }
        assert!(calls < 40);
    }
    assert!(calls > 3, "bounded: {calls}");
    let unique: HashSet<&String> = seen.iter().collect();
    assert_eq!(seen.len(), 30, "{seen:?}");
    assert_eq!(unique.len(), 30);
    // A page of matches: the page fills, and goes on.
    let hits = Bound {
        hits: 4,
        ..Bound::CALL
    };
    let first = find(&l, &a, "reef", false, None, hits);
    assert_eq!((first.hits.len(), first.end), (4, End::More));
    let second = find(&l, &a, "reef", false, first.resume.clone(), hits);
    assert_eq!(second.hits[0].text, "reef survey 25");
}

/// An exchange with more matches than a page holds shows a page of them and says how many more there are.
#[test]
fn an_exchange_with_more_matches_than_a_page_says_how_many_more() {
    let (_d, st) = store();
    let many: String = (0..30)
        .map(|i| format!("kelp{i} {}\n", "x".repeat(400)))
        .collect();
    put(&st, ("turn_0001", "ses_dm", DM), 1_000_000, &many, vec![]);
    let s = find(
        &lens(&st, None),
        &args(json!({"raw": "kelp"})),
        "kelp",
        false,
        None,
        Bound::CALL,
    );
    assert_eq!(s.hits.len(), 20);
    assert_eq!(s.crowded, [("turn_0001".to_string(), 10)]);
    let page = super::written(&s, "x", (Shows::Messages, false), None);
    assert!(
        page.contains("raw:turn_0001 holds 10 more matches than this page shows"),
        "{page}"
    );
}

/// A node erased after it was written is not found: its newest record is a tombstone.
#[test]
fn an_erased_node_is_not_found() {
    let (_d, st) = store();
    let (sid, turn) = ("ses_dm", "turn_0001");
    let r = result(sid, turn, "c1", "fs.read", "the lagoon password list", 0);
    put(&st, (turn, sid, DM), 1_000_000, "read it", vec![r.clone()]);
    let l = lens(&st, Some(false));
    assert_eq!(
        find(
            &l,
            &args(json!({"raw": "lagoon"})),
            "lagoon",
            false,
            None,
            Bound::CALL
        )
        .hits
        .len(),
        1
    );
    st.append(&[r.erased(2_000_000, "test erase").record().unwrap()])
        .unwrap();
    assert!(find(
        &l,
        &args(json!({"raw": "lagoon"})),
        "lagoon",
        false,
        None,
        Bound::CALL
    )
    .hits
    .is_empty());
}

/// Reasoning is searched only with its flag, and only where a call may be shown; reasoning stored unreadable is said.
#[test]
fn reasoning_is_searched_only_with_its_flag_and_unreadable_reasoning_is_said() {
    let (_d, st) = store();
    let (sid, turn) = ("ses_dm", "turn_0001");
    let blocks = vec![
        json!({"type": "thinking", "thinking": "weighing the estuary route", "signature": "sig"}),
        json!({"type": "redacted_thinking", "data": "opaque"}),
        json!({"type": "text", "text": "Done."}),
    ];
    put(
        &st,
        (turn, sid, DM),
        1_000_000,
        "plan it",
        vec![Node::assistant(sid, turn, 1, reply_body(blocks))],
    );
    let a = args(json!({"raw": "estuary", "thinking": true}));
    assert!(
        find(
            &lens(&st, Some(false)),
            &a,
            "estuary",
            false,
            None,
            Bound::CALL
        )
        .hits
        .is_empty(),
        "no flag"
    );
    assert!(
        find(&lens(&st, None), &a, "estuary", true, None, Bound::CALL)
            .hits
            .is_empty(),
        "not the owner's turn"
    );
    let s = find(
        &lens(&st, Some(false)),
        &a,
        "estuary",
        true,
        None,
        Bound::CALL,
    );
    assert_eq!(s.hits.len(), 1);
    assert_eq!(s.hits[0].kind, "your thinking");
    assert_eq!(s.unreadable, 1);
    let page = super::written(&s, "x", (Shows::PrivateCalls, true), None);
    assert!(
        page.contains("1 exchange searched holds reasoning stored unreadable"),
        "{page}"
    );
}

/// A place narrows the raw search as it narrows a page.
#[test]
fn a_place_narrows_the_raw_search() {
    let (_d, st) = store();
    put(
        &st,
        ("turn_0001", "ses_dm", DM),
        1_000_000,
        "dune walk",
        vec![],
    );
    put(
        &st,
        ("turn_0002", "ses_lobby", LOBBY),
        2_000_000,
        "dune party",
        vec![],
    );
    let l = lens(&st, None);
    let every = find(
        &l,
        &args(json!({"raw": "dune"})),
        "dune",
        false,
        None,
        Bound::CALL,
    );
    assert_eq!(every.hits.len(), 2);
    let one = find(
        &l,
        &args(json!({"raw": "dune", "place": LOBBY})),
        "dune",
        false,
        None,
        Bound::CALL,
    );
    assert_eq!(texts(&one), ["dune party"]);
}

/// A raw handle opens the exchange word for word: every node of its turn in order, a call's input masked, the result's
/// content as stored; paged; withheld calls are counted where they may not be shown.
#[test]
fn a_raw_handle_opens_the_exchange_word_for_word_and_pages() {
    let (_d, st) = store();
    push_exchange(&st, "turn_0001", 1_000_000);
    let s = scrubber();
    let o = open(
        &lens(&st, Some(false)),
        "raw:turn_0001",
        (Shows::PrivateCalls, false),
        &s,
    )
    .unwrap();
    for want in [
        "please push the Tide branch",
        "argv: git push origin feature/tide",
        " ! [rejected]  feature/tide -> feature/tide (fetch first)",
        "\u{2502}   Tide notes, indented",
        "The Tide push was rejected once.",
    ] {
        assert!(o.text.contains(want), "{want}: {}", o.text);
    }
    assert!(o.next.is_none());
    let hidden = open(
        &lens(&st, None),
        "raw:turn_0001",
        (Shows::Messages, false),
        &s,
    )
    .unwrap();
    assert!(
        hidden
            .text
            .contains("4 tool calls and results are not shown"),
        "{}",
        hidden.text
    );
    assert!(!hidden.text.contains("git push"), "{}", hidden.text);
    // A long result pages.
    let (sid, turn) = ("ses_dm", "turn_0002");
    let long: String = (0..600)
        .map(|i| format!("row {i} of the survey table\n"))
        .collect();
    put(
        &st,
        (turn, sid, DM),
        2_000_000,
        "dump it",
        vec![result(sid, turn, "c1", "fs.read", &long, 0)],
    );
    let p1 = open(
        &lens(&st, Some(false)),
        "raw:turn_0002",
        (Shows::PrivateCalls, false),
        &s,
    )
    .unwrap();
    let next = p1.next.clone().expect("a second page");
    assert_eq!(next, "raw:turn_0002@2");
    let p2 = open(
        &lens(&st, Some(false)),
        &next,
        (Shows::PrivateCalls, false),
        &s,
    )
    .unwrap();
    assert!(
        p2.text.contains("row 599 of the survey table"),
        "{}",
        p2.text
    );
    assert!(open(
        &lens(&st, None),
        "raw:turn_9999",
        (Shows::Messages, false),
        &s
    )
    .is_err());
}

/// An exchange from before the `ran` record was written (build 239) shows its calls on a page all the same, built from
/// its own nodes and masked as a written record is; nothing is written by the read.
#[test]
fn an_older_exchange_without_a_ran_record_shows_its_calls_built_from_its_nodes() {
    let (_d, st) = store();
    let (sid, turn) = ("ses_dm", "turn_0001");
    let url = format!("https://x-access-token:{VALUE}@forge.example/acme/tide.git");
    put(
        &st,
        (turn, sid, DM),
        1_000_000,
        "push it",
        vec![
            call(
                sid,
                turn,
                "c1",
                "proc.run",
                json!({"argv": ["git", "push", url, "feature/tide"]}),
            ),
            result(sid, turn, "c1", "proc.run", "rejected", 1),
            Node::assistant(
                sid,
                turn,
                1,
                reply_body(vec![json!({"type": "text", "text": "Rejected."})]),
            ),
        ],
    );
    assert!(
        crate::ladder::ran::ran(&st, turn).unwrap().is_none(),
        "no record was written"
    );
    let l = lens(&st, Some(false));
    let page = l.walk(&args(json!({"place": DM})), None, 0).unwrap().page;
    let ran = page.lines[0]
        .ran
        .clone()
        .expect("calls built from its nodes");
    assert!(
        ran.contains("proc.run `git push") && ran.contains("feature/tide`: exit 1"),
        "{ran}"
    );
    assert!(!ran.contains(VALUE), "{ran}");
    assert!(
        crate::ladder::ran::ran(&st, turn).unwrap().is_none(),
        "the read wrote nothing"
    );
    // Not for a reader that may not see calls.
    let page = lens(&st, None)
        .walk(&args(json!({"place": DM})), None, 0)
        .unwrap()
        .page;
    assert!(page.lines[0].ran.is_none());
}

/// A long path and a run of blanks in a call's input are kept as written (only secrets change), and every value under a
/// secret-named field is hidden whatever its own name.
#[test]
fn a_calls_input_keeps_its_paths_and_blanks_and_hides_a_secret_fields_values() {
    let (_d, st) = store();
    let (sid, turn) = ("ses_dm", "turn_0001");
    let input = json!({
        "argv": ["cat", "/srv/projects/estuary/src/lib.rs", "a  b"],
        "path": "/srv/projects/estuary/README.md",
        "auth": {"value": "river-stone-77", "list": ["moss-key-55"]},
    });
    put(
        &st,
        (turn, sid, DM),
        1_000_000,
        "show it",
        vec![call(sid, turn, "c4", "proc.run", input)],
    );
    let l = lens(&st, Some(false));
    let path = "/srv/projects/estuary/src/lib.rs";
    let s = find(
        &l,
        &args(json!({"raw": path})),
        path,
        false,
        None,
        Bound::CALL,
    );
    assert_eq!(
        texts(&s),
        ["argv: cat /srv/projects/estuary/src/lib.rs a  b\nauth.list.0: [secret]\nauth.value: [secret]\npath: /srv/projects/estuary/README.md"]
    );
    for needle in ["river-stone-77", "moss-key-55"] {
        let s = find(
            &l,
            &args(json!({"raw": needle})),
            needle,
            false,
            None,
            Bound::CALL,
        );
        assert!(s.hits.is_empty(), "{needle}: {:?}", texts(&s));
    }
}

/// A turn's catch-up is written under its id before its exchange opens (a wake's, a job's late result): its run begins
/// there, so the search finds it and the open shows it, and the exchange before it does not take it.
#[test]
fn a_turns_catch_up_before_its_exchange_opens_is_its_own() {
    let (_d, st) = store();
    let sid = "ses_dm";
    put(
        &st,
        ("turn_0001", sid, DM),
        1_000_000,
        "start the survey job",
        vec![],
    );
    // The next turn: a wake, no message. Its late result is written first, then its exchange and touch, then its reply.
    let turn = "turn_0002";
    let mut late = result(
        sid,
        turn,
        "j1",
        "proc.run",
        "survey finished: 41 kelp stations",
        0,
    );
    if let Body::ToolResult { late: l, .. } = &mut late.body {
        *l = true;
    }
    st.append(&[late.record().unwrap()]).unwrap();
    let said = Node::assistant(
        sid,
        turn,
        0,
        reply_body(vec![json!({"type": "text", "text": "The survey is done."})]),
    );
    let x = Exchange {
        turn_id: turn.into(),
        session_id: sid.into(),
        place: DM.into(),
        private: true,
        opened_by: Opener::Wake,
        person: None,
        start_ms: 2_000_000,
        end_ms: Some(2_000_500),
        ask: None,
        reply: Some(said.id.clone()),
        messages: Vec::new(),
        stop: Some("end_turn".into()),
        rebuilt: false,
    };
    let mut recs = vec![exchange_record(&x).unwrap()];
    recs.extend(touch(Root::Place(DM), turn, sid, 2_000_000));
    st.append(&recs).unwrap();
    st.append(&[said.record().unwrap()]).unwrap();
    let l = lens(&st, Some(false));
    let s = find(
        &l,
        &args(json!({"raw": "kelp stations"})),
        "kelp stations",
        false,
        None,
        Bound::CALL,
    );
    assert_eq!(s.hits.len(), 1, "{:?}", s.hits);
    assert_eq!(s.hits[0].turn, turn);
    assert!(
        s.hits[0].kind.starts_with("result proc.run"),
        "{:?}",
        s.hits[0]
    );
    let o = open(
        &l,
        "raw:turn_0002",
        (Shows::PrivateCalls, false),
        &scrubber(),
    )
    .unwrap();
    assert!(
        o.text.contains("survey finished: 41 kelp stations")
            && o.text.contains("The survey is done."),
        "{}",
        o.text
    );
    let first = open(
        &l,
        "raw:turn_0001",
        (Shows::PrivateCalls, false),
        &scrubber(),
    )
    .unwrap();
    assert!(!first.text.contains("kelp stations"), "{}", first.text);
}

/// A background call's end written by a cancel under the turn that started it, after a later turn ran: a search reads
/// it with that turn's exchange, by that exchange's permissions, and its raw open shows it; the later exchange's does
/// not take it.
#[test]
fn a_late_result_written_after_a_later_turn_belongs_to_its_own_exchange() {
    let (_d, st) = store();
    for (place, sid) in [(DM, "ses_dm"), (LOBBY, "ses_lobby")] {
        let a = format!("turn_a_{sid}");
        let mut placeholder = result(sid, &a, "j1", "proc.run", "running as a job", 0);
        if let Body::ToolResult {
            status,
            correlation_id,
            ..
        } = &mut placeholder.body
        {
            *status = ResultStatus::Background;
            *correlation_id = Some(format!("cor_{sid}"));
        }
        let start = call(
            sid,
            &a,
            "j1",
            "proc.run",
            json!({"argv": ["survey", "--long"]}),
        );
        put(
            &st,
            (&a, sid, place),
            1_000_000,
            "run the long survey",
            vec![start, placeholder],
        );
        let b = format!("turn_b_{sid}");
        put(&st, (&b, sid, place), 2_000_000, "anything new?", vec![]);
        let mut end = result(
            sid,
            &a,
            "j1",
            "proc.run",
            "survey ended: 12 eelgrass beds",
            0,
        );
        if let Body::ToolResult {
            late,
            correlation_id,
            ..
        } = &mut end.body
        {
            *late = true;
            *correlation_id = Some(format!("cor_{sid}"));
        }
        st.append(&[end.record().unwrap()]).unwrap();
    }
    let l = lens(&st, Some(false));
    let s = find(
        &l,
        &args(json!({"raw": "eelgrass"})),
        "eelgrass",
        false,
        None,
        Bound::CALL,
    );
    // The DM's is found under its own turn; the lobby's is a shared place's result, not shown on this turn.
    assert_eq!(
        s.hits.iter().map(|h| h.turn.as_str()).collect::<Vec<_>>(),
        ["turn_a_ses_dm"],
        "{:?}",
        s.hits
    );
    let terminal = find(
        &lens(&st, Some(true)),
        &args(json!({"raw": "eelgrass"})),
        "eelgrass",
        false,
        None,
        Bound::CALL,
    );
    assert_eq!(terminal.hits.len(), 2, "{:?}", terminal.hits);
    let o = open(
        &l,
        "raw:turn_a_ses_dm",
        (Shows::PrivateCalls, false),
        &scrubber(),
    )
    .unwrap();
    assert!(
        o.text.contains("survey ended: 12 eelgrass beds"),
        "{}",
        o.text
    );
    let later = open(
        &l,
        "raw:turn_b_ses_dm",
        (Shows::PrivateCalls, false),
        &scrubber(),
    )
    .unwrap();
    assert!(!later.text.contains("eelgrass"), "{}", later.text);
}

/// A turn's catch-up far back, behind thousands of other sessions' records, is still where its run begins: the look
/// back widens until a node of another turn bounds it, with no window to cut it.
#[test]
fn a_catch_up_behind_other_sessions_records_is_still_found() {
    let (_d, st) = store();
    let sid = "ses_dm";
    put(&st, ("turn_0001", sid, DM), 1_000_000, "begin", vec![]);
    let turn = "turn_0002";
    let mut late = result(
        sid,
        turn,
        "j1",
        "proc.run",
        "far catch-up: the seagrass count",
        0,
    );
    if let Body::ToolResult { late: l, .. } = &mut late.body {
        *l = true;
    }
    st.append(&[late.record().unwrap()]).unwrap();
    let noise: Vec<_> = (0..3_000)
        .map(|i| {
            Node::user(
                "ses_other",
                Some("turn_other"),
                "owner",
                &format!("noise {i}"),
            )
            .record()
            .unwrap()
        })
        .collect();
    st.append(&noise).unwrap();
    let said = Node::assistant(
        sid,
        turn,
        0,
        reply_body(vec![json!({"type": "text", "text": "Counted."})]),
    );
    let x = Exchange {
        turn_id: turn.into(),
        session_id: sid.into(),
        place: DM.into(),
        private: true,
        opened_by: Opener::Wake,
        person: None,
        start_ms: 2_000_000,
        end_ms: Some(2_000_500),
        ask: None,
        reply: Some(said.id.clone()),
        messages: Vec::new(),
        stop: Some("end_turn".into()),
        rebuilt: false,
    };
    let mut recs = vec![exchange_record(&x).unwrap()];
    recs.extend(touch(Root::Place(DM), turn, sid, 2_000_000));
    recs.push(said.record().unwrap());
    st.append(&recs).unwrap();
    let l = lens(&st, Some(false));
    let s = find(
        &l,
        &args(json!({"raw": "seagrass"})),
        "seagrass",
        false,
        None,
        Bound::CALL,
    );
    assert_eq!(s.hits.len(), 1, "{:?}", s.hits);
    assert_eq!(s.hits[0].turn, turn);
}

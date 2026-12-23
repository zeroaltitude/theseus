//! Rex's pure parts (issue 83): the events the watch reads (lines as Rex 1.0.1 writes them, with
//! invented names), the watch's once-and-cleared rule, the notice's words, the listing, the argv
//! every call carries, the settings, and the tools' inputs and cards.

use serde_json::json;

use super::events::{parse, Record, Seen};
use super::tools::{asks, preview, shown, shown_argv};
use super::watch::{words, Say, Told, Watch, Why};
use super::*;
use crate::config::rex::{RexConfig, RexServer};
use crate::policy::{Decision, Posture};

const S1: &str = "session:01a28c77-5c65-7409-b4b4-06862e886f29";
const B1: &str = "block:01a28c77-5c65-76b7-83ad-f0580e072599";
const B2: &str = "block:01a28c7b-ac23-7bc3-9932-f3c7fac18f6d";

fn status_line(block: &str, state: &str, msg: &str, at: &str) -> String {
    json!({"type": "session_event", "payload": {"session_id": S1, "event": {"type": "block_event", "payload": {
        "block_id": block, "creator_name": "com.superlogical.terminal", "name": "program_status_changed",
        "payload": {"id": "", "record": {"state": state, "kind": "question", "app": "fakeagent",
            "effective_app": "fakeagent", "msg": msg, "updated_at": at, "owner": {"pid": 7, "name": "sh"}},
            "reason": "report"}}}}})
    .to_string()
}

fn removed_line(block: &str, reason: &str) -> String {
    json!({"type": "session_event", "payload": {"session_id": S1, "event": {"type": "block_event", "payload": {
        "block_id": block, "creator_name": "com.superlogical.terminal", "name": "program_status_removed",
        "payload": {"ids": [""], "reason": reason}}}}})
    .to_string()
}

fn closed_line(block: &str) -> String {
    json!({"type": "session_event", "payload": {"session_id": S1, "event": {"type": "block_closed",
        "payload": {"block_id": block}}}})
    .to_string()
}

fn seen(line: &str) -> Seen {
    parse(line).unwrap_or_else(|| panic!("not read: {line}"))
}

#[test]
fn the_events_the_watch_reads_and_the_ones_it_passes_over() {
    match seen(&status_line(B1, "blocked", "Proceed?", "t1")) {
        Seen::Status {
            session,
            block,
            record,
        } => {
            assert_eq!((session.as_str(), block.as_str()), (S1, B1));
            assert!(record.blocked());
            assert_eq!(
                (
                    record.kind.as_str(),
                    record.app.as_str(),
                    record.msg.as_str(),
                    record.at.as_str()
                ),
                ("question", "fakeagent", "Proceed?", "t1")
            );
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        seen(&removed_line(B1, "child_exited")),
        Seen::Removed {
            block: B1.into(),
            ids: vec![String::new()],
            reason: "child_exited".into()
        }
    );
    assert_eq!(
        seen(&closed_line(B2)),
        Seen::BlockClosed { block: B2.into() }
    );
    let gone = json!({"type": "session_destroyed", "payload": {"session_id": S1}}).to_string();
    assert_eq!(seen(&gone), Seen::SessionGone { session: S1.into() });
    for other in [
        json!({"type": "client_joined", "payload": {"client": {}}}).to_string(),
        json!({"type": "session_event", "payload": {"session_id": S1, "event": {"type": "block_event",
            "payload": {"block_id": B1, "name": "process_changed", "payload": {}}}}})
        .to_string(),
        json!({"type": "session_created", "payload": {"session": {"session_id": S1}}}).to_string(),
        "not json".into(),
        String::new(),
    ] {
        assert_eq!(parse(&other), None, "{other}");
    }
}

/// The notices of `steps`, in order.
fn says(steps: Vec<super::watch::Step>) -> Vec<Say> {
    steps.into_iter().filter_map(|s| s.say).collect()
}

#[test]
fn a_blocked_pane_is_told_once_and_cleared_once() {
    let mut w = Watch::default();
    let said = says(w.on(seen(&status_line(B1, "blocked", "Proceed?", "t1"))));
    assert!(
        matches!(&said[..], [Say::Blocked { block, .. }] if block == B1),
        "{said:?}"
    );
    // The same report again, or a new message while still blocked: told already.
    assert!(w
        .on(seen(&status_line(B1, "blocked", "Proceed?", "t1")))
        .is_empty());
    assert!(w
        .on(seen(&status_line(B1, "blocked", "Really proceed?", "t2")))
        .is_empty());
    // Working again: cleared, once.
    let said = says(w.on(seen(&status_line(B1, "working", "", "t3"))));
    assert_eq!(
        said,
        [Say::Cleared {
            block: B1.into(),
            why: Why::Reported("working".into())
        }]
    );
    assert!(w.on(seen(&status_line(B1, "working", "", "t4"))).is_empty());
    assert!(w.told().is_empty());
    // Blocked again later: a new episode, told again.
    assert_eq!(
        says(w.on(seen(&status_line(B1, "blocked", "Sign in", "t5")))).len(),
        1
    );
    // Its program ended.
    let said = says(w.on(seen(&removed_line(B1, "child_exited"))));
    assert_eq!(
        said,
        [Say::Cleared {
            block: B1.into(),
            why: Why::Ended
        }]
    );
    // A pane closed and a session ended.
    w.on(seen(&status_line(B1, "blocked", "a", "t6")));
    w.on(seen(&status_line(B2, "blocked", "b", "t7")));
    assert_eq!(
        says(w.on(seen(&closed_line(B2)))),
        [Say::Cleared {
            block: B2.into(),
            why: Why::Closed
        }]
    );
    let gone = json!({"type": "session_destroyed", "payload": {"session_id": S1}}).to_string();
    assert_eq!(
        says(w.on(seen(&gone))),
        [Say::Cleared {
            block: B1.into(),
            why: Why::SessionEnded
        }]
    );
    // Nothing told is never cleared.
    assert!(w.on(seen(&closed_line(B1))).is_empty());
    assert!(w.on(seen(&removed_line(B2, "clear"))).is_empty());
}

/// A pane whose programs keep two records is told blocked once, kept for each, and told cleared
/// only when the last one goes (the review's finding: one record clearing is not the pane clearing).
#[test]
fn a_pane_with_two_records_is_told_once_and_cleared_when_both_go() {
    let mut w = Watch::default();
    let line = |id: &str, state: &str| {
        let mut v: serde_json::Value =
            serde_json::from_str(&status_line(B1, state, "Proceed?", id)).unwrap();
        v["payload"]["event"]["payload"]["payload"]["id"] = json!(id);
        v.to_string()
    };
    assert_eq!(says(w.on(seen(&line("a", "blocked")))).len(), 1);
    let second = w.on(seen(&line("b", "blocked")));
    assert_eq!(second.len(), 1, "a change, kept");
    assert_eq!(second[0].say, None, "but not told again");
    assert_eq!(second[0].told.len(), 2);
    let first_gone = w.on(seen(&line("a", "working")));
    assert_eq!(first_gone.len(), 1);
    assert_eq!(first_gone[0].say, None, "the pane is still blocked");
    assert_eq!(
        says(w.on(seen(&line("b", "done")))),
        [Say::Cleared {
            block: B1.into(),
            why: Why::Reported("done".into())
        }]
    );
}

fn snap(panes: &[(&str, &str, Option<&str>)]) -> Snapshot {
    Snapshot {
        sessions: vec![Session {
            id: S1.into(),
            label: "tide".into(),
            panes: panes
                .iter()
                .map(|(id, label, blocked)| Pane {
                    id: (*id).into(),
                    label: (*label).into(),
                    status: blocked
                        .map(|at| Record {
                            state: "blocked".into(),
                            app: "fakeagent".into(),
                            msg: "Proceed?".into(),
                            at: at.into(),
                            ..Default::default()
                        })
                        .into_iter()
                        .collect(),
                })
                .collect(),
        }],
    }
}

/// What META kept stops a restart from telling a report twice; a listing at a reconnect clears what
/// is no longer blocked and tells what newly is; each step carries what is told once its notice is
/// made, so a crash after one notice keeps that one and drops none after it.
#[test]
fn a_restart_tells_nothing_twice_and_a_listing_catches_up() {
    let kept = vec![Told {
        session: S1.into(),
        block: B1.into(),
        id: String::new(),
        at: "t1".into(),
    }];
    let mut w = Watch::kept(kept.clone());
    assert_eq!(w.told(), kept);
    // Still blocked: nothing; B2 and a third pane newly blocked: told, each step its own state.
    let b3 = "block:3";
    let steps = w.seed(&snap(&[
        (B1, "agent", Some("t1")),
        (B2, "build", Some("t9")),
        (b3, "logs", Some("t9")),
    ]));
    assert_eq!(steps.len(), 2, "{steps:?}");
    assert!(
        matches!(&steps[0].say, Some(Say::Blocked { block, .. }) if block == B2),
        "{steps:?}"
    );
    assert_eq!(steps[0].told.len(), 2, "B1 and B2, not yet the third");
    assert_eq!(steps[1].told.len(), 3);
    // The next listing: B1 cleared while the daemon was away, B2 and the third still blocked.
    let said = says(w.seed(&snap(&[
        (B1, "agent", None),
        (B2, "build", Some("t9")),
        (b3, "logs", Some("t9")),
    ])));
    assert_eq!(
        said,
        [Say::Cleared {
            block: B1.into(),
            why: Why::NotNow
        }]
    );
    // Panes gone from the listing are cleared too.
    assert_eq!(says(w.seed(&snap(&[]))).len(), 2);
    assert!(w.seed(&snap(&[])).is_empty());
}

/// The notice: the server, the pane's label and session beside its id, the program's message in
/// quotes on one line and cut, and how to answer it.
#[test]
fn a_notice_names_the_pane_and_quotes_the_programs_one_line() {
    let named = Named {
        session: "tide".into(),
        pane: "agent".into(),
    };
    let record = Record {
        state: "blocked".into(),
        kind: "question".into(),
        app: "fakeagent".into(),
        ..Default::default()
    };
    let say = Say::Blocked {
        session: S1.into(),
        block: B1.into(),
        record,
    };
    let long = format!("Proceed?\n\x1b[31mred\x1b[0m {}", "x".repeat(400));
    let line = words("lab", &say, Some(&named), &long);
    let (line, small) = line
        .split_once('\n')
        .expect("the ids are on a line of their own");
    assert!(line.starts_with(
        "The pane \u{201c}agent\u{201d} of \u{201c}tide\u{201d} in Rex is blocked (question); fakeagent says: \u{201c}Proceed? [31mred [0m"
    ), "{line}");
    assert!(!small.contains('\n') && !line.contains('\x1b'), "{line:?}");
    assert_eq!(small, format!("-# Details: server lab, pane {B1}"));
    assert!(line.contains("…\u{201d}"), "cut: {line}");
    assert!(
        line.ends_with(
            "Answer it there, or tell Theseus what to answer: it asks you before it types."
        ),
        "{line}"
    );
    let cleared = words(
        "lab",
        &Say::Cleared {
            block: B1.into(),
            why: Why::Ended,
        },
        None,
        "",
    );
    assert_eq!(
        cleared,
        format!("A pane in Rex is no longer blocked: its program ended.\n-# Details: server lab, pane {B1}")
    );
}

/// The listing as the Lua script writes it: an empty list as `{}`, a pane with no status.
#[test]
fn a_listing_reads_lua_s_empty_lists_as_none() {
    let v = json!({"sessions": [
        {"session_id": S1, "label": "tide", "panes": [
            {"block_id": B1, "label": "agent", "status": {"records": [
                {"state": "blocked", "kind": "permission", "app": "fakeagent", "msg": "Allow?", "updated_at": "t1"}]}},
            {"block_id": B2, "label": "shell", "status": {"records": {}}},
            {"block_id": "block:3", "label": "logs"}]},
        {"session_id": "session:2", "label": "empty", "panes": {}}]});
    let s = Snapshot::parse(&v);
    assert_eq!(s.sessions.len(), 2);
    let panes: Vec<_> = s
        .panes()
        .map(|(_, p)| (p.label.as_str(), p.status.len()))
        .collect();
    assert_eq!(panes, [("agent", 1), ("shell", 0), ("logs", 0)]);
    assert_eq!(s.sessions[0].panes[0].status[0].kind, "permission");
    assert!(Snapshot::parse(&json!({"sessions": {}}))
        .sessions
        .is_empty());
}

fn cfg(server: &str) -> RexConfig {
    let mut c = RexConfig::default();
    c.servers.insert(
        "lab".into(),
        RexServer {
            server: server.into(),
            watch: true,
        },
    );
    c
}

/// Every call names its server and never starts one, and nothing of a pane's own environment can
/// pick another; a socket the settings name is masked, a host's label is not a path.
#[test]
fn every_call_names_its_server_and_never_starts_one() {
    let mut c = cfg("/run/user/1000/rex-lab/server.sock");
    let r = Rex::of(&c, "lab").unwrap();
    assert_eq!(
        r.argv(&["ls".into()]),
        [
            "rex",
            "--autostart=false",
            "--color",
            "never",
            "--timeout",
            "5s",
            "--server",
            "/run/user/1000/rex-lab/server.sock",
            "ls"
        ]
    );
    assert!(Rex::of(&c, "other").is_none());
    let cmd = r.command(&["ls".into()]);
    let envs: Vec<_> = cmd
        .as_std()
        .get_envs()
        .filter(|(_, v)| v.is_none())
        .map(|(k, _)| k.to_owned())
        .collect();
    for v in ["REX_BLOCK", "REX_CLIENT", "REX_CONFIG"] {
        assert!(envs.iter().any(|k| k == v), "{v} is removed: {envs:?}");
    }
    c.servers.insert(
        "phone".into(),
        RexServer {
            server: "studio-mac".into(),
            watch: false,
        },
    );
    c.servers.insert(
        "tilde".into(),
        RexServer {
            server: "~/rex/s.sock".into(),
            watch: false,
        },
    );
    let masked = mask_paths(&c);
    assert!(
        masked.contains(&PathBuf::from("/run/user/1000/rex-lab")),
        "the socket's directory, whole: {masked:?}"
    );
    assert!(masked.iter().all(|p| p.is_absolute()), "{masked:?}");
    assert_eq!(masked.len(), 2, "a host's label is no path: {masked:?}");
}

#[test]
fn the_settings_name_servers_and_refuse_what_rex_would_misread() {
    let base = "[secrets]\nanthropic_api_key = \"env:THESEUS_TEST_KEY\"\n";
    let c = crate::Config::parse(base).unwrap().0;
    assert!(c.rex.is_default() && !c.rex.any(), "off by default");
    let c = crate::Config::parse(&format!(
        "{base}[rex.servers.lab]\nserver = \"/tmp/rex-lab/r.sock\"\n"
    ))
    .unwrap()
    .0;
    assert!(
        c.rex.servers["lab"].watch,
        "a named server is watched by default"
    );
    for (bad, says) in [
        (
            "[rex.servers.Lab]\nserver = \"/tmp/r.sock\"\n",
            "lower case",
        ),
        ("[rex.servers.lab]\nserver = \"\"\n", "socket's path"),
        (
            "[rex.servers.lab]\nserver = \"--allow-anonymous\"\n",
            "begins with `-`",
        ),
        ("[rex]\nprogram = \"rex\"\n", "whole path"),
        (
            "[rex.servers.lab]\nserver = \"/tmp/r.sock\"\n",
            "a directory every program shares",
        ),
        (
            "[rex.servers.lab]\nserver = \"/run/user/1000/r.sock\"\n",
            "a directory every program shares",
        ),
        (
            "[rex.servers.lab]\nserver = \"/tmp/r.sock\"\nwatch = true\ntype = 1\n",
            "unknown field",
        ),
    ] {
        let e = crate::Config::parse(&format!("{base}{bad}")).unwrap_err();
        assert!(format!("{e:#}").contains(says), "{bad}: {e:#}");
    }
}

/// An act names a pane by its block id and nothing else, its text and keys are bounded, and an
/// input meant for another tool is refused.
#[test]
fn an_acts_input_names_a_pane_by_its_id() {
    let plan = |t: &str, i: serde_json::Value| {
        super::tools::RexTool(match t {
            "list" => LIST,
            "read" => READ,
            "open" => OPEN,
            "type" => TYPE,
            _ => KEY,
        })
        .plan(&i, &theseus_tools::ToolCtx::default())
    };
    use theseus_tools::Tool;
    plan("type", json!({"pane": B1, "text": "y"})).unwrap();
    for (t, bad) in [
        ("type", json!({"pane": "agent", "text": "y"})),
        ("type", json!({"pane": "block:zz", "text": "y"})),
        ("type", json!({"pane": B1, "text": ""})),
        ("type", json!({"pane": B1, "text": "y".repeat(4001)})),
        ("type", json!({"pane": B1, "text": "y", "keys": ["enter"]})),
        ("key", json!({"pane": B1, "keys": []})),
        ("key", json!({"pane": B1, "keys": ["--help"]})),
        ("key", json!({"pane": B1, "keys": ["ctrl+c; rm"]})),
        ("open", json!({"argv": ["htop"], "command": "htop"})),
        ("open", json!({})),
        ("open", json!({"argv": ["htop"], "session": "-s"})),
        ("open", json!({"argv": ["htop"], "pane": B1})),
        ("read", json!({"pane": B1, "text": "y"})),
        ("list", json!({"pane": B1})),
    ] {
        assert!(plan(t, bad.clone()).is_err(), "{t}: {bad}");
    }
    plan(
        "key",
        json!({"pane": B1, "keys": ["ctrl+c", "enter", "[Slash]"]}),
    )
    .unwrap();
    plan(
        "open",
        json!({"command": "htop", "session": "tide", "cwd": "~/src"}),
    )
    .unwrap();
}

/// The card shows the exact text, every unseen character written out, the command with each word
/// quoted as a shell would need it, the pane's names a listing saw beside its id, and the server's
/// name and address, as a `post` (every surface shows it whole); the server is kept by the card's id
/// the first time. Every act asks at every posture; a read keeps the posture it was given.
#[test]
fn the_card_shows_the_exact_text_the_pane_and_the_server() {
    assert_eq!(shown("y\n\tz\x1b[A\\"), "y\\n\\tz\\u{1b}[A\\\\");
    assert_eq!(shown("a\u{200b}b"), "a\\u{200b}b");
    let argv = |w: &[&str]| w.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_ne!(
        shown_argv(&argv(&["echo", "a b"])),
        shown_argv(&argv(&["echo", "a", "b"]))
    );
    assert_eq!(
        shown_argv(&argv(&["sh", "-c", "it's\n"])),
        "sh -c 'it'\\''s\\n'"
    );
    let d = tempfile::tempdir().unwrap();
    let store = crate::store::Store::open(&d.path().join("store")).unwrap();
    let board = Board::new(&cfg("/tmp/lab/s.sock"));
    let p = preview(
        &board,
        Some(&store),
        TYPE,
        &json!({"pane": B1, "text": "rm -rf build\n", "enter": true}),
        "q1",
    )
    .unwrap();
    assert_eq!(p.kind, theseus_protocol::ConfirmPreview::POST);
    assert_eq!(
        p.body,
        format!("type into the pane {B1} (its name not yet listed: rex_list lists it) on Rex server lab (/tmp/lab/s.sock), then press Enter, exactly:\nrm -rf build\\n")
    );
    let kept: Option<super::tools::Shown> = store
        .get_meta(&format!("{}q1", super::tools::CARD_KEY))
        .unwrap();
    assert_eq!(
        kept,
        Some(super::tools::Shown {
            server: "lab".into(),
            address: "/tmp/lab/s.sock".into()
        })
    );
    // No store to keep the server in: no card is drawn for an act, so it cannot run.
    assert!(preview(&board, None, TYPE, &json!({"pane": B1, "text": "y"}), "q2").is_none());
    board.learn("lab", &snap(&[(B1, "agent", None)]));
    let p = preview(
        &board,
        Some(&store),
        KEY,
        &json!({"pane": B1, "keys": ["y", "enter"]}),
        "q3",
    )
    .unwrap();
    assert_eq!(
        p.body,
        format!("press these keys in the pane \u{201c}agent\u{201d} in session \u{201c}tide\u{201d} ({B1}) on Rex server lab (/tmp/lab/s.sock):\ny enter")
    );
    let p = preview(
        &board,
        Some(&store),
        OPEN,
        &json!({"argv": ["htop", "-d", "5"], "session": "tide"}),
        "q4",
    )
    .unwrap();
    assert_eq!(p.body, "open a new window in session \u{201c}tide\u{201d} on Rex server lab (/tmp/lab/s.sock), running:\nhtop -d 5");
    let p = preview(&board, None, READ, &json!({"pane": B1}), "q5").unwrap();
    assert_eq!(p.kind, theseus_protocol::ConfirmPreview::TEXT);
    for posture in [Posture::Open, Posture::Notify, Posture::Approve] {
        let d = Decision::new(posture, "r".into());
        for t in ACTS {
            assert_eq!(asks(t, d.clone(), "s").posture, Posture::Approve, "{t}");
        }
        assert_eq!(asks(READ, d.clone(), "s").posture, posture);
        assert_eq!(asks(LIST, d.clone(), "s").posture, posture);
    }
}

/// The output's newest bytes are kept past the cap, and both streams are read to their end.
#[tokio::test]
async fn a_long_output_keeps_its_newest_part() {
    let big: Vec<u8> = (0..300_000u32)
        .flat_map(|i| format!("{i}\n").into_bytes())
        .collect();
    let (kept, cut) = super::newest(&big[..], 1000).await.unwrap();
    assert!(cut);
    assert_eq!(kept.len(), 1000);
    assert!(String::from_utf8(kept).unwrap().ends_with("299999\n"));
    let (kept, cut) = super::newest(&b"short"[..], 1000).await.unwrap();
    assert_eq!((kept.as_slice(), cut), (&b"short"[..], false));
}

#[test]
fn one_line_draws_nothing_and_is_cut() {
    assert_eq!(one_line("  a\n\n b\x07c\t", 10), "a b c");
    assert_eq!(one_line(&"é".repeat(5), 3), "ééé…");
    assert_eq!(one_line("", 3), "");
}

/// A listing at a reconnect that finds the pane blocked by another record than the one told (the
/// first cleared and a second came while the watch was away) says nothing: the pane is still
/// blocked (round 2's finding).
#[test]
fn a_listing_that_finds_another_blocked_record_keeps_the_pane_quiet() {
    let kept = vec![Told {
        session: S1.into(),
        block: B1.into(),
        id: "a".into(),
        at: "t1".into(),
    }];
    let mut w = Watch::kept(kept);
    let mut s = snap(&[(B1, "agent", Some("t2"))]);
    s.sessions[0].panes[0].status[0].id = "b".into();
    let steps = w.seed(&s);
    assert!(steps.iter().all(|st| st.say.is_none()), "{steps:?}");
    assert_eq!(w.told().len(), 1);
    assert_eq!(w.told()[0].id, "b");
}

/// Every drawing of an act's card names the server it kept the first time, whatever the settings
/// name now (round 2's finding): the card the owner presses is the server the run reaches.
#[test]
fn a_card_drawn_again_names_the_server_it_kept() {
    let d = tempfile::tempdir().unwrap();
    let store = crate::store::Store::open(&d.path().join("store")).unwrap();
    let input = json!({"pane": B1, "text": "y"});
    let first = Board::new(&cfg("/srv/rex-a/s.sock"));
    let p = preview(&first, Some(&store), TYPE, &input, "q1").unwrap();
    assert!(p.body.contains("(/srv/rex-a/s.sock)"), "{}", p.body);
    let moved = Board::new(&cfg("/srv/rex-b/s.sock"));
    let p = preview(&moved, Some(&store), TYPE, &input, "q1").unwrap();
    assert!(
        p.body.contains("(/srv/rex-a/s.sock)") && !p.body.contains("rex-b"),
        "{}",
        p.body
    );
}

/// `rex.open` places its pane (issue 138): a new session (the default with no session), a new window
/// in a named session (the default when one is named), or a split beside a pane named by its block
/// id, on one of four sides; the card says where in words, the pane by its names and its id.
#[test]
fn an_open_says_where_its_pane_goes() {
    let d = tempfile::tempdir().unwrap();
    let store = crate::store::Store::open(&d.path().join("store")).unwrap();
    let board = Board::new(&cfg("/tmp/lab/s.sock"));
    let on = "on Rex server lab (/tmp/lab/s.sock)";
    let card = |input: serde_json::Value, q: &str| {
        preview(&board, Some(&store), OPEN, &input, q)
            .expect("a card")
            .body
    };
    assert_eq!(
        card(json!({"argv": ["make"], "label": "work"}), "p1"),
        format!("open a new session \u{201c}work\u{201d} {on}, running:\nmake")
    );
    assert_eq!(
        card(json!({"argv": ["make"], "placement": "new_session"}), "p2"),
        format!("open a new session \u{201c}theseus\u{201d} {on}, running:\nmake")
    );
    assert_eq!(
        card(
            json!({"argv": ["make"], "placement": "window", "session": "tide", "label": "build"}),
            "p3"
        ),
        format!("open a new window in session \u{201c}tide\u{201d}, labelled \u{201c}build\u{201d} {on}, running:\nmake")
    );
    assert_eq!(
        card(
            json!({"argv": ["make"], "placement": "split", "pane": B1, "direction": "right"}),
            "p4"
        ),
        format!("open a new pane split to the right of the pane {B1} (its name not yet listed: rex_list lists it) {on}, running:\nmake")
    );
    board.learn("lab", &snap(&[(B1, "agent", None)]));
    for (dir, words) in [
        ("right", "to the right of"),
        ("left", "to the left of"),
        ("above", "above"),
        ("below", "below"),
    ] {
        assert_eq!(
            card(
                json!({"command": "tail -f app.log", "placement": "split", "pane": B1, "direction": dir}),
                &format!("s-{dir}")
            ),
            format!("open a new pane split {words} the pane \u{201c}agent\u{201d} in session \u{201c}tide\u{201d} ({B1}) {on}, running:\n/bin/sh -c 'tail -f app.log'")
        );
    }
}

/// The shapes a placement refuses, each in words the model can act on: an unknown side, a split with
/// no pane or with a pane that is not a block id, a window with no session, an unknown placement, and
/// a word that belongs to another placement.
#[test]
fn an_open_refuses_a_placement_it_cannot_say() {
    use theseus_tools::Tool;
    let plan = |i: serde_json::Value| {
        super::tools::RexTool(OPEN).plan(&i, &theseus_tools::ToolCtx::default())
    };
    let split = |more: serde_json::Value| {
        let mut i = json!({"argv": ["htop"], "placement": "split"});
        for (k, v) in more.as_object().unwrap() {
            i[k] = v.clone();
        }
        i
    };
    for (bad, says) in [
        (
            split(json!({"pane": B1, "direction": "up"})),
            "`direction` is right, left, above or below",
        ),
        (
            split(json!({"direction": "right"})),
            "a split names the pane it goes beside",
        ),
        (split(json!({"pane": B1})), "a split needs its `direction`"),
        (
            split(json!({"pane": "agent", "direction": "left"})),
            "not \"agent\"",
        ),
        (
            split(json!({"pane": "block:zz", "direction": "left"})),
            "`pane` is a pane's id",
        ),
        (
            split(json!({"pane": B1, "direction": "left", "session": "tide"})),
            "not `session`",
        ),
        (
            json!({"argv": ["htop"], "placement": "window"}),
            "name it with `session`",
        ),
        (
            json!({"argv": ["htop"], "placement": "tab"}),
            "`placement` is new_session, window or split",
        ),
        (
            json!({"argv": ["htop"], "session": "tide", "direction": "left"}),
            "`direction` is for placement \"split\"",
        ),
        (
            json!({"argv": ["htop"], "session": "tide", "pane": B1}),
            "give it with placement \"split\"",
        ),
        (
            json!({"argv": ["htop"], "placement": "new_session", "session": "tide"}),
            "a new session takes no `session`",
        ),
    ] {
        let e = plan(bad.clone()).unwrap_err();
        assert!(e.contains(says), "{bad}: {e}");
    }
    for t in [TYPE, KEY, READ, LIST] {
        let e = super::tools::RexTool(t)
            .plan(
                &json!({"pane": B1, "placement": "split"}),
                &theseus_tools::ToolCtx::default(),
            )
            .unwrap_err();
        assert!(e.contains("takes no `placement`"), "{t}: {e}");
    }
    plan(split(
        json!({"pane": B1, "direction": "below", "label": "logs"}),
    ))
    .unwrap();
    plan(json!({"argv": ["htop"], "placement": "window", "session": "tide"})).unwrap();
}

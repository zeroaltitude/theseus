//! Work about code is offered the code tools that only read, whoever does it and whether or not it edits: a self
//! reviewer from its first request, a reply judged to read only, a conversation whose verdict says its work is code, and
//! one that has read a code file. None of them is offered a tool that writes by it. Each is counted by one query over the
//! `tools.used` rows (`tally`), offered and used.

use serde_json::{json, Value};
use theseus_judge::fake::{FakeJev, Scripted as Jev};

use crate::catalog::CatalogRow;
use crate::provider::{ProviderRequest, Scripted};
use crate::routing::model::SONNET;
use crate::rsi::roles::Role;
use crate::tests_places::{answers_a_call, last_user, rig_deferring, rows, session, turn, Rig};

/// The code tools that only read, by wire name.
const READS: [&str; 8] = [
    "code_read",
    "lsp_calls",
    "lsp_definition",
    "lsp_diagnostics",
    "lsp_hover",
    "lsp_implementations",
    "lsp_references",
    "lsp_symbols",
];
/// The rest of the family: two write, and the third plans one of them.
const WRITES: [&str; 3] = ["code_replace", "lsp_rename", "lsp_rename_plan"];

/// `READ <path>`, `EDIT <path>` and `BOTH <path>` (a read, then an edit) call the file tools, `SYMBOL` calls
/// `code_read`; anything else answers.
fn script(req: &ProviderRequest) -> Scripted {
    let last = last_user(req);
    let read = |p: &str| Scripted::tools("", &[("r1", "fs_read", json!({"path": p.trim()}))]);
    let edit = |p: &str| {
        let input = json!({"path": p.trim(), "content": "fn main() {}\n"});
        Scripted::tools("", &[("w1", "fs_write", input)])
    };
    let sent = serde_json::to_string(&req.messages).unwrap();
    // Before the rest: a pair the harness wrote ends a first request as a call's answer does.
    if sent.contains("SYMBOL") && !sent.contains("\"c1\"") {
        return Scripted::tools("", &[("c1", "code_read", json!({"symbols": ["hoist"]}))]);
    }
    if answers_a_call(req) {
        // The path as the message in the JSON ends it.
        let both = (sent.split_once("BOTH ")).and_then(|(_, p)| p.split(['"', '\\']).next());
        return match both {
            Some(p) if !sent.contains("\"w1\"") => edit(p),
            _ => Scripted::text("Done."),
        };
    }
    match last.rsplit_once(' ') {
        Some((what, p)) if what.ends_with("READ") || what.ends_with("BOTH") => read(p),
        Some((what, p)) if what.ends_with("EDIT") => edit(p),
        _ => Scripted::text("Hello."),
    }
}

/// A deferring core with the language servers' tools, reaching hidden tools by the provider's search or by `tools_find`.
fn rig(search: bool) -> Rig {
    rig_deferring(move |c| settings(c, search), script)
}

fn settings(c: &mut crate::Config, search: bool) {
    c.lsp.enabled = true;
    if !search {
        let row = CatalogRow {
            tool_search: Some(false),
            ..Default::default()
        };
        c.catalog.insert(SONNET.into(), row);
    }
}

/// Whether the model can call `name` from this request: sent whole, or surfaced by a reference in its messages.
fn can_call(req: &ProviderRequest, name: &str) -> bool {
    let Some(d) = req.tools.iter().find(|t| t["name"] == name) else {
        return false;
    };
    let messages = serde_json::to_string(&req.messages).unwrap();
    d.get("defer_loading").is_none() || messages.contains(&format!(r#""tool_name":"{name}""#))
}

fn callable(req: &ProviderRequest, of: &[&'static str]) -> Vec<&'static str> {
    of.iter().copied().filter(|n| can_call(req, n)).collect()
}

/// The turns whose rows say a code tool was offered, and those whose rows say one was used.
fn tally(rows: &[Value]) -> (usize, usize) {
    let code = |v: &Value| {
        let name = v.as_str().or(v["tool"].as_str()).unwrap_or_default();
        name.starts_with("code_") || name.starts_with("lsp_")
    };
    let any = |r: &Value, key: &str| r[key].as_array().is_some_and(|a| a.iter().any(code));
    let whole = |r: &Value| (r["loaded"].as_array()).is_some_and(|a| a.contains(&json!("code")));
    let offered =
        |r: &&Value| whole(r) || any(r, "loads") || any(r, "already") || any(r, "narrowed");
    (
        rows.iter().filter(offered).count(),
        rows.iter().filter(|r| any(r, "called")).count(),
    )
}

/// A reviewer is offered the code tools that only read from its first request, and none that writes; a call to one is
/// not refused by its role.
#[tokio::test]
async fn a_self_reviewer_is_offered_the_code_tools_that_only_read() {
    for search in [true, false] {
        let r = rig(search);
        let sid = session(&r.core, None);
        r.core.tools.self_pr.set_role(&sid, Role::Reviewer).unwrap();
        crate::tests_route::turn_by(&r.core, Some(&sid), "judge it: SYMBOL", "self:review").await;
        let reqs = r.requests();
        assert_eq!(callable(&reqs[0], &READS), READS, "search {search}");
        let listed = |n: &str| reqs[0].tools.iter().any(|t| t["name"] == n);
        for n in WRITES.iter().chain(&["fs_write", "fs_edit", "fs_patch"]) {
            assert!(!listed(n), "search {search}: {n}");
        }
        let said = serde_json::to_string(&reqs[1].messages).unwrap();
        assert!(!said.contains("is not offered in"), "{said}");
        assert_eq!(tally(&rows(&r.core, "tools.used")), (1, 1), "{search}");
    }
}

/// A conversation that reads a code file can call the code tools that only read from its next request, in the same turn;
/// the next turn has them still. One that reads prose is offered what it was.
#[tokio::test]
async fn a_conversation_that_reads_code_is_offered_the_code_tools_that_only_read() {
    for search in [true, false] {
        let r = rig(search);
        std::fs::write(r.root.join("sail.rs"), "fn hoist() {}\n").unwrap();
        std::fs::write(r.root.join("log.md"), "calm\n").unwrap();
        let sid = session(&r.core, None);
        let at = |f: &str| format!("READ {}", r.root.join(f).display());
        turn(&r.core, &sid, &at("log.md")).await;
        turn(&r.core, &sid, &at("sail.rs")).await;
        turn(&r.core, &sid, "and SYMBOL").await;
        let q = r.requests();
        assert_eq!(q.len(), 6, "two calls a turn");
        for (n, had) in [(1, false), (2, false), (3, true), (4, true)] {
            let want: &[&str] = if had { &READS } else { &[] };
            assert_eq!(callable(&q[n], &READS), want, "search {search}, call {n}");
            assert!(callable(&q[n], &WRITES).is_empty(), "search {search}: {n}");
        }
        assert_eq!(tally(&rows(&r.core, "tools.used")), (2, 1), "{search}");
    }
}

/// An edit after a read in one turn brings the rest of the family, and each tool is surfaced or listed once.
#[tokio::test]
async fn an_edit_after_a_read_in_one_turn_brings_the_rest() {
    for search in [true, false] {
        let r = rig(search);
        let path = r.root.join("sail.rs");
        std::fs::write(&path, "fn hoist() {}\n").unwrap();
        let sid = session(&r.core, None);
        turn(&r.core, &sid, &format!("BOTH {}", path.display())).await;
        let q = r.requests();
        assert_eq!(q.len(), 3, "a read, an edit, the answer");
        assert_eq!(callable(&q[1], &READS), READS, "search {search}");
        assert!(callable(&q[1], &WRITES).is_empty(), "search {search}");
        assert_eq!(callable(&q[2], &READS), READS, "search {search}");
        assert_eq!(callable(&q[2], &WRITES), WRITES, "search {search}");
        let messages = serde_json::to_string(&q[2].messages).unwrap();
        for n in READS.iter().chain(&WRITES) {
            let refs = messages.matches(&format!(r#""tool_name":"{n}""#)).count();
            assert_eq!(refs, usize::from(search), "search {search}: {n}");
        }
    }
}

fn choose(jev: &FakeJev, answers: &[(&str, &str)]) {
    for (q, option) in answers {
        let option = option.to_string();
        jev.script(
            q,
            Jev::Choice {
                option,
                confidence: 0.95,
            },
        );
    }
}

/// A question whose verdict says its work is code can call them in its first request, on the session's own model and on a
/// switch; the same question judged conversation cannot.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_question_judged_to_be_about_code_is_offered_them_at_once() {
    for search in [true, false] {
        for (work, model) in [
            ("coding", "sonnet"),
            ("coding", "opus"),
            ("conversation", "sonnet"),
        ] {
            let jev = FakeJev::start().unwrap();
            choose(
                &jev,
                &[("model", model), ("effort", "high"), ("work", work)],
            );
            let r = crate::tests_route::rig_parts(
                Some(&jev),
                2,
                |c| {
                    c.routing.max_wait_ms = 5_000;
                    settings(c, search);
                    c.catalog
                        .entry(crate::routing::model::OPUS.into())
                        .or_default()
                        .tool_search = Some(search);
                },
                |p| p.cfg.tools.defer.enabled = true,
            );
            let ask = "How does the hoist function decide when to stop?";
            let one = crate::tests_route::turn(&r.core, None, ask, None).await;
            crate::tests_route::turn(&r.core, Some(&one.session_id), "And after?", None).await;
            let q = r.claude.requests();
            let want: &[&str] = if work == "coding" { &READS } else { &[] };
            let who = format!("search {search}, {work}, {model}");
            for sent in &q[..2] {
                assert_eq!(callable(sent, &READS), want, "{who}");
                assert!(callable(sent, &WRITES).is_empty(), "{who}");
            }
            let n = if work == "coding" { 2 } else { 0 };
            assert_eq!(tally(&rows(&r.core, "tools.used")), (n, 0), "{who}");
        }
    }
}

/// A reply judged to read only is offered the file reads, the code reads and the conversation's history, and nothing
/// that writes or runs; a call to the history is not refused; and the turn's row says what it was offered.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reply_that_only_reads_keeps_the_code_reads_and_the_history() {
    let jev = FakeJev::start().unwrap();
    choose(
        &jev,
        &[("model", "sonnet"), ("tools", "reads"), ("history", "none")],
    );
    let model = std::sync::Arc::new(crate::provider::FakeProvider::scripted(vec![
        Scripted::tools("", &[("h1", "context_history", json!({}))]),
        Scripted::text("Nothing earlier."),
    ]));
    let m = model.clone();
    let r = crate::tests_route::rig_parts(
        Some(&jev),
        2,
        |c| settings(c, false),
        move |p| {
            p.cfg.tools.defer.enabled = true;
            p.providers.insert("anthropic".into(), m);
        },
    );
    crate::tests_route::turn(&r.core, None, "What did we say of the hoist?", None).await;
    let q = model.requests();
    let names: Vec<&str> = (q[0].tools.iter())
        .filter_map(|d| d["name"].as_str())
        .collect();
    let mut want: Vec<&str> = READS.to_vec();
    want.extend(["context_history", "fs_grep", "fs_list", "fs_read"]);
    want.sort();
    assert_eq!(names, want);
    let said = serde_json::to_string(&q[1].messages).unwrap();
    assert!(!said.contains("is not offered in this turn"), "{said}");
    let size = |keep: &dyn Fn(&str) -> bool| -> usize {
        (q[0].tools.iter())
            .filter(|d| keep(d["name"].as_str().unwrap()))
            .map(|d| d.to_string().len())
            .sum()
    };
    println!(
        "bytes: file reads {}, history {}, code reads {}",
        size(&|n| n.starts_with("fs_")),
        size(&|n| n == "context_history"),
        size(&|n| READS.contains(&n))
    );
    let used = rows(&r.core, "tools.used");
    assert_eq!(tally(&used), (1, 0), "{used:?}");
}

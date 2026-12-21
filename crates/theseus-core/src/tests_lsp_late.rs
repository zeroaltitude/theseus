//! An edit's errors that come after its result (issue 143): they ride on the session's next result, whatever its tool,
//! past that result's own cap; a second edit of the same file does not throw them away; and no edit waits for a check
//! after a save that its server does not run.

use std::path::Path;
use std::time::Duration;

use serde_json::{json, Value};
use theseus_lsp::fake::{Config as FakeConfig, Diagnostics};

use crate::provider::Scripted;
use crate::tests_lsp_edits::{edit, result_of, rig, session, turn};

const LATE: &str = "Diagnostics that arrived since an earlier edit:";

/// The fake answers a pull `slow_ms` late, past the edit's own wait.
fn slow(slow_ms: u64) -> FakeConfig {
    FakeConfig {
        diagnostics: Diagnostics::Pull,
        slow_ms,
        ..FakeConfig::default()
    }
}

fn quick(cfg: &mut crate::Config, _: &Path) {
    cfg.lsp.edit_wait_ms = 100;
    cfg.tools.defer.enabled = false;
}

fn then(id: &str, tool: &str, input: Value) -> Vec<Scripted> {
    vec![
        Scripted::tools("Next.", &[(id, tool, input)]),
        Scripted::text("Done."),
    ]
}

/// The edit's result says its errors are pending; a file read (whose result is cut at its cap) and a job each come
/// next: the first after they arrive carries them whole, after its own text, and the one after it nothing.
#[tokio::test]
async fn late_errors_ride_the_next_result_of_any_tool() {
    let sleep = json!({"argv": ["sleep", "0.6"]});
    for (tool, input, own) in [
        ("fs_read", json!({"path": "long.txt"}), "     1\tline"),
        ("proc_run", json!({"argv": ["echo", "built"]}), "built"),
        ("time_wait", json!({"seconds": 1}), ""),
    ] {
        let mut script = edit("e1", "a.fake", "let y = 2\n", "ERROR 2\n");
        script.extend(then("w1", "proc_run", sleep.clone()));
        script.extend(then("n1", tool, input.clone()));
        script.extend(then("n2", "fs_read", json!({"path": "b.fake"})));
        let r = rig(script, slow(300), |cfg, w| {
            quick(cfg, w);
            cfg.policy.enforcement = crate::policy::Posture::Open;
            std::fs::write(w.join("long.txt"), "line of text\n".repeat(40_000)).unwrap();
        });
        let sid = session(&r.core, None);
        turn(&r.core, &sid, "edit").await;
        let (text, _) = result_of(&r.core, &sid, "e1");
        assert!(
            text.contains("pending: fake had not answered for it within 100 ms"),
            "{text}"
        );
        for _ in 0..3 {
            turn(&r.core, &sid, "go on").await;
        }
        // It may have come while the sleep still ran: then the sleep's own result, the next one, has it.
        let (slept, _) = result_of(&r.core, &sid, "w1");
        let (next, meta) = result_of(&r.core, &sid, "n1");
        let (last, _) = result_of(&r.core, &sid, "n2");
        assert!(next.contains(own), "{tool}: {next}");
        let with: Vec<&String> = [&slept, &next, &last]
            .into_iter()
            .filter(|t| t.contains(LATE))
            .collect();
        assert_eq!(with.len(), 1, "{tool}: said once: {slept}\n{next}\n{last}");
        assert!(!last.contains(LATE), "{tool}: {last}");
        assert!(
            with[0].contains("(fake): 2 errors") && with[0].matches("planted error").count() == 2,
            "{tool}: {}",
            with[0]
        );
        if next.contains(LATE) {
            assert_eq!(meta["lsp"]["arrived"]["errors"], 2, "{tool}: {meta}");
        }
    }
}

/// Two edits of one file, the first's report come and unsaid when the second is made, whose own is pending too: the
/// first's is said with the second edit, as one of an earlier text, and the second's follows.
#[tokio::test]
async fn a_second_edit_of_the_file_does_not_throw_the_first_ones_errors_away() {
    let board_of = |fake: FakeConfig| {
        let r = rig(vec![], fake, quick);
        let board = r.core.tools.lsp.clone().unwrap();
        (r, board)
    };
    let (r, board) = board_of(slow(400));
    let a = r.work.join("a.fake");
    let ctx = r.core.tools.ctx.clone();
    let meta = json!({"path": a});
    let write = |text: &str| std::fs::write(&a, text).unwrap();
    write("ERROR one\nERROR two\n");
    let first = board
        .attach("s1", "tu_1", "fs.edit", true, &meta, &ctx)
        .await
        .unwrap();
    assert_eq!(first.meta["freshness"], "pending");
    tokio::time::sleep(Duration::from_millis(900)).await;
    write("fine\n");
    let second = board
        .attach("s1", "tu_2", "fs.edit", true, &meta, &ctx)
        .await
        .unwrap();
    assert_eq!(second.meta["freshness"], "pending");
    assert!(
        second.text.contains(LATE)
            && second
                .text
                .contains("(fake): 2 errors (of its text before your last edit)"),
        "{}",
        second.text
    );
    tokio::time::sleep(Duration::from_millis(900)).await;
    let now = board
        .attach("s1", "tu_3", "lsp.hover", true, &json!({}), &ctx)
        .await
        .unwrap();
    assert!(now.text.contains("(fake): no errors"), "{}", now.text);
}

/// The second edit's own report comes with it: it takes the first one's place, which is not said beside it.
#[tokio::test]
async fn an_edits_own_report_takes_an_older_ones_place() {
    let r = rig(vec![], slow(300), quick);
    let board = r.core.tools.lsp.clone().unwrap();
    let a = r.work.join("a.fake");
    let ctx = r.core.tools.ctx.clone();
    let meta = json!({"path": a});
    std::fs::write(&a, "ERROR one\nERROR two\n").unwrap();
    let first = board
        .attach("s1", "tu_1", "fs.edit", true, &meta, &ctx)
        .await;
    assert_eq!(first.unwrap().meta["freshness"], "pending");
    tokio::time::sleep(Duration::from_millis(900)).await;
    // The server is quick now: its next connection is a fresh fake with no delay.
    *r.spawner.cfg.lock().unwrap() = Some(slow(0));
    board.disconnect();
    for _ in 0..100 {
        if board.up().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    std::fs::write(&a, "ERROR one\n").unwrap();
    let second = board
        .attach("s1", "tu_2", "fs.edit", true, &meta, &ctx)
        .await
        .unwrap();
    assert!(second.text.contains("(fake): 1 error"), "{}", second.text);
    assert!(!second.text.contains(LATE), "{}", second.text);
    let none = board
        .attach("s1", "tu_3", "lsp.hover", true, &json!({}), &ctx)
        .await;
    assert!(none.is_none(), "nothing is left to say");
}

/// A server that runs no check after a save (its broker names no token) costs an edit no wait for one: the answer comes
/// as soon as the server gives it. One that names its token is waited for, and its check's error is in the block.
#[tokio::test]
async fn an_edit_waits_for_a_check_only_where_the_server_runs_one() {
    for (diagnostics, errors) in [(Diagnostics::Pull, 1), (Diagnostics::PullAndCheck, 2)] {
        let fake = FakeConfig {
            diagnostics,
            ..FakeConfig::default()
        };
        let r = rig(vec![], fake, |_, _| {});
        let board = r.core.tools.lsp.clone().unwrap();
        let a = r.work.join("a.fake");
        std::fs::write(&a, "ERROR one\nCHECK two\n").unwrap();
        let t0 = std::time::Instant::now();
        let got = board
            .after_edit("s1", "tu_1", std::slice::from_ref(&a))
            .await
            .unwrap();
        assert_eq!(got.meta["errors"], errors, "{}", got.text);
        if diagnostics == Diagnostics::Pull {
            assert!(
                t0.elapsed() < Duration::from_millis(900),
                "no grace for a check nobody runs: {:?}",
                t0.elapsed()
            );
        }
    }
}

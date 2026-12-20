//! Pointers at the point of use (issue 142), against theseus-lsp's fake served in this process:
//! an `fs.grep` of one identifier ends with the true references' count and the `lsp_references`
//! call where a server is ready and they are fewer; an `fs.read` of a large code file with no
//! range starts with its size, its symbols and the `code_read` call for its largest function.
//! Neither shows where no server is ready (and none is started), where the code tool would not
//! be better (few matches, a small file, a range), or a second time in the conversation.

use std::time::Duration;

use serde_json::{json, Value};
use theseus_lsp::fake::Config as FakeConfig;

use crate::provider::Scripted;
use crate::tests_code::{call, rust_too};
use crate::tests_lsp_edits::{result_of, rig, session, turn, Rig};

/// A file the fake serves: `tally` defined and used twice, then twelve look-alikes a grep for
/// `tally` matches and its references do not (`subtally`), and `few`, defined and used once.
const TALLY: &str = "fn tally\nend\nfn use_it\n    tally\n    tally\nend\nfn few\n    few\nend\n";

fn tally_file() -> String {
    let mut s = TALLY.to_string();
    for i in 0..12 {
        s.push_str(&format!("// subtally {i}\n"));
    }
    s
}

/// A code file of 454 lines: `small` (2 lines) and `large` (452).
fn big_file() -> String {
    format!(
        "fn small\nend\nfn large\n{}end\n",
        "    let a = 1\n".repeat(450)
    )
}

/// A server up and ready for the rig's root: one started by a code tool, as a coding
/// conversation's own call would.
async fn ready(r: &Rig, file: &str) {
    call(&r.core, "lsp.symbols", json!({"path": r.work.join(file)}))
        .await
        .unwrap();
    let board = r.core.tools.lsp.clone().unwrap();
    for _ in 0..200 {
        if board.health().iter().all(|s| s.state == "ready") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn steps(calls: &[(&str, &str, Value)]) -> Vec<Scripted> {
    let mut out: Vec<Scripted> = calls
        .iter()
        .map(|(id, tool, input)| Scripted::tools("Looking.", &[(*id, *tool, input.clone())]))
        .collect();
    out.push(Scripted::text("Done."));
    out
}

/// `fs.grep` of `tally`: nothing where no server is ready (and none started); with one, the
/// line with the grep's 15 lines and the 3 true uses, and the call; nothing the second time
/// for the same pattern, nor for `few` (2 lines), nor for a pattern that is not one identifier.
#[tokio::test]
async fn a_greps_pointer_shows_the_true_uses_only_where_a_server_is_ready_and_once() {
    let mut script = steps(&[("g1", "fs_grep", json!({"pattern": "tally"}))]);
    script.extend(steps(&[
        ("g2", "fs_grep", json!({"pattern": "tally"})),
        ("g3", "fs_grep", json!({"pattern": "tally"})),
        ("g4", "fs_grep", json!({"pattern": "few"})),
        ("g5", "fs_grep", json!({"pattern": "tally|use_it"})),
    ]));
    let r = rig(script, FakeConfig::default(), rust_too);
    std::fs::write(r.work.join("tally.rs"), tally_file()).unwrap();
    let sid = session(&r.core, None);
    turn(&r.core, &sid, "find it").await;
    let (text, meta) = result_of(&r.core, &sid, "g1");
    assert!(text.contains("tally.rs:4:    tally"), "{text}");
    assert!(!text.contains("lsp_references"), "{text}");
    assert!(meta.get("pointer").is_none(), "{meta}");
    assert_eq!(r.spawner.count(), 0, "a grep starts no server");

    ready(&r, "tally.rs").await;
    turn(&r.core, &sid, "find it again").await;
    let (text, meta) = result_of(&r.core, &sid, "g2");
    let p = r.work.join("tally.rs").display().to_string();
    let line = format!(
        "[grep matched 15 lines in 1 file; lsp_references has the 3 true uses of `tally` in 1 \
         file (no comments, strings or look-alikes): lsp_references {{\"path\": \"{p}\", \
         \"line\": 1, \"symbol\": \"tally\"}}]"
    );
    assert!(text.ends_with(&line), "{text}");
    assert_eq!(text.matches("lsp_references {").count(), 1, "{text}");
    assert!(line.chars().count() <= 250, "{line}");
    assert_eq!(meta["pointer"]["to"], "lsp.references", "{meta}");
    for (id, why) in [
        ("g3", "the same identifier again"),
        ("g4", "two lines"),
        ("g5", "not one identifier"),
    ] {
        let (text, meta) = result_of(&r.core, &sid, id);
        assert!(!text.contains("lsp_references"), "{id}, {why}: {text}");
        assert!(meta.get("pointer").is_none(), "{id}, {why}: {meta}");
    }
    assert_eq!(r.spawner.count(), 1, "only the code tool's own start");
}

/// `fs.read` of a 454-line code file with no range: nothing where no server is ready; with one,
/// the file's size, its symbols and `large`'s 452 lines first, before the rows; nothing the
/// second time, for a read with a range, or for a small file.
#[tokio::test]
async fn a_reads_pointer_names_code_read_for_a_large_file_only_where_a_server_is_ready_and_once() {
    let mut script = steps(&[("r1", "fs_read", json!({"path": "big.rs"}))]);
    script.extend(steps(&[
        ("r2", "fs_read", json!({"path": "big.rs"})),
        ("r3", "fs_read", json!({"path": "big.rs"})),
        (
            "r4",
            "fs_read",
            json!({"path": "other.rs", "offset": 1, "limit": 600}),
        ),
        ("r5", "fs_read", json!({"path": "tally.rs"})),
    ]));
    let r = rig(script, FakeConfig::default(), rust_too);
    std::fs::write(r.work.join("big.rs"), big_file()).unwrap();
    std::fs::write(r.work.join("other.rs"), big_file()).unwrap();
    std::fs::write(r.work.join("tally.rs"), tally_file()).unwrap();
    let sid = session(&r.core, None);
    turn(&r.core, &sid, "read it").await;
    let (text, meta) = result_of(&r.core, &sid, "r1");
    assert!(text.contains("     1\tfn small"), "{text}");
    assert!(!text.contains("code_read"), "{text}");
    assert!(meta.get("pointer").is_none(), "{meta}");
    assert_eq!(r.spawner.count(), 0, "a read starts no server");

    ready(&r, "tally.rs").await;
    turn(&r.core, &sid, "read it again").await;
    let (text, meta) = result_of(&r.core, &sid, "r2");
    let p = r.work.join("big.rs").display().to_string();
    let line = format!(
        "[this file is 454 lines with 2 symbols; code_read reads one by name (large is 452 \
         lines): code_read {{\"path\": \"{p}\", \"symbol\": \"large\"}}]\n     1\tfn small\n"
    );
    assert!(text.starts_with(&line), "{}", &text[..text.len().min(600)]);
    assert_eq!(meta["pointer"]["to"], "code.read", "{meta}");
    for (id, why) in [
        ("r3", "the same file again"),
        ("r4", "a range"),
        ("r5", "a small file"),
    ] {
        let (text, meta) = result_of(&r.core, &sid, id);
        assert!(!text.contains("code_read {"), "{id}, {why}: {text}");
        assert!(meta.get("pointer").is_none(), "{id}, {why}: {meta}");
    }
    assert_eq!(r.spawner.count(), 1, "only the code tool's own start");
}

/// What the rig's server saw opened (`didOpen` and `didChange`: each document's URI), and the
/// requests it was sent.
async fn opened_and_asked(r: &Rig) -> (Vec<String>, Vec<String>) {
    let board = r.core.tools.lsp.clone().unwrap();
    let live = board.up().pop().expect("a server is up");
    let seen = live.client.request("fake/seen", Value::Null).await.unwrap();
    let strings = |k: &str, at: Option<usize>| -> Vec<String> {
        seen[k]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| at.map_or(v, |i| &v[i]).as_str().map(String::from))
            .collect()
    };
    (strings("versions", Some(0)), strings("requests", None))
}

/// A grep's definition comes from the server's answer when no hit file has the symbol, and a
/// server names any file it likes: here, through a link under the root, a file outside the
/// roots (`stash`), and a file on the floor (`vault_key`). Neither is read nor opened in the
/// server, so its text never reaches it, and no pointer is shown (review r1, finding 1: both
/// were read and sent in a `didOpen` before the read rule was put to them).
#[tokio::test]
async fn a_greps_definition_in_a_file_the_session_may_not_read_is_never_read_or_opened() {
    let script = steps(&[
        ("g1", "fs_grep", json!({"pattern": "stash"})),
        ("g2", "fs_grep", json!({"pattern": "vault_key"})),
    ]);
    let r = rig(script, FakeConfig::default(), |cfg, w| {
        rust_too(cfg, w);
        let out = w.parent().unwrap().join("outside");
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("s.rs"), "fn stash\n    SecretOutside\nend\n").unwrap();
        std::os::unix::fs::symlink(out.join("s.rs"), w.join("s.rs")).unwrap();
        std::fs::write(w.join("k.rs"), "fn vault_key\n    SecretFloor\nend\n").unwrap();
        // The config file is a floor path a test can point at one file.
        cfg.config_file = Some(w.join("k.rs"));
    });
    let uses = "    stash\n    vault_key\n".repeat(12);
    std::fs::write(r.work.join("hits.rs"), format!("fn here\n{uses}end\n")).unwrap();
    ready(&r, "hits.rs").await;
    let sid = session(&r.core, None);
    turn(&r.core, &sid, "find them").await;
    for (id, first) in [
        ("g1", "hits.rs:2:    stash"),
        ("g2", "hits.rs:3:    vault_key"),
    ] {
        let (text, meta) = result_of(&r.core, &sid, id);
        assert!(text.contains(first), "{id}: {text}");
        assert!(!text.contains("lsp_references {"), "{id}: {text}");
        assert!(meta.get("pointer").is_none(), "{id}: {meta}");
    }
    let (opened, asked) = opened_and_asked(&r).await;
    assert_eq!(
        asked
            .iter()
            .filter(|m| *m == "textDocument/definition")
            .count(),
        2,
        "each grep asked the server where its identifier is defined: {asked:?}"
    );
    assert!(
        opened
            .iter()
            .all(|u| !u.ends_with("/s.rs") && !u.ends_with("/k.rs")),
        "a file the session may not read was opened in the server: {opened:?}"
    );
    assert!(opened.iter().any(|u| u.ends_with("/hits.rs")), "{opened:?}");
}

/// The pointer is a private place's alone: in a shared channel whose public paths hold the
/// file, the grep runs and nothing is pointed or asked; the same grep in a private place, the
/// server as ready, is pointed.
#[tokio::test]
async fn a_shared_place_gets_no_pointer() {
    let mut script = steps(&[("s1", "fs_grep", json!({"pattern": "tally"}))]);
    script.extend(steps(&[("p1", "fs_grep", json!({"pattern": "tally"}))]));
    let r = rig(script, FakeConfig::default(), |cfg, w| {
        rust_too(cfg, w);
        cfg.places.public_paths = vec![w.to_string_lossy().into_owned()];
    });
    std::fs::write(r.work.join("tally.rs"), tally_file()).unwrap();
    ready(&r, "tally.rs").await;
    let lab = crate::tests_places::LAB;
    let shared = session(&r.core, Some(&format!("channel:{lab}")));
    turn(&r.core, &shared, "find it").await;
    let (text, meta) = result_of(&r.core, &shared, "s1");
    assert!(
        text.contains("tally.rs:4:    tally"),
        "the grep ran: {text}"
    );
    assert!(!text.contains("lsp_references {"), "{text}");
    assert!(meta.get("pointer").is_none(), "{meta}");
    let (_, asked) = opened_and_asked(&r).await;
    assert!(
        !asked.iter().any(|m| m == "textDocument/references"),
        "{asked:?}"
    );
    let private = session(&r.core, None);
    turn(&r.core, &private, "find it").await;
    let (text, meta) = result_of(&r.core, &private, "p1");
    assert!(text.contains("lsp_references {"), "{text}");
    assert_eq!(meta["pointer"]["to"], "lsp.references", "{meta}");
}

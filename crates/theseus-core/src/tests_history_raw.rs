//! The raw search through a whole core (issue 110): a turn in the owner's direct messages pushes a branch through
//! `proc.run` (a stand-in `git` first on the jobs' PATH, its push refused), and the next turn's `context.history`
//! finds the branch's name word for word in the call's input and the result's content, then opens the exchange word
//! for word by the handle the match gave; the asking turn's own exchange is not searched. A search for the credential in the push's URL finds nothing and is never
//! said back. The owner's terminal reads the same search through `history.read`; an MCP client is refused it.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Arc;

use serde_json::json;
use theseus_protocol::{method, SessionKind};

use crate::approval::Surface;
use crate::node::Body;
use crate::policy::Posture;
use crate::provider::{FakeProvider, Scripted};
use crate::rpc::{Core, Parts};
use crate::session::SessionRecord;
use crate::store::Store;
use crate::tests_mcp_memory::rpc;
use crate::Config;

const OWNER: u64 = 314_159_265_358_979_323;
/// An invented installation token, in a URL's credentials, held by the vault: never found, never shown.
const TOKEN: &str = "ghs_TidewaterInventedInventedToken0042";
const BRANCH: &str = "feature/estuary";

fn stand_in_git(dir: &Path) {
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let script = format!(
        "#!/bin/sh\nif [ \"$1\" = push ]; then\n  echo ' ! [rejected]        {BRANCH} -> {BRANCH} (fetch first)' >&2\n  exit 1\nfi\nexit 0\n"
    );
    let path = bin.join("git");
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn rig(script: impl FnOnce(&Path) -> Vec<Scripted>) -> (Arc<Core>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("work");
    std::fs::create_dir_all(&root).unwrap();
    let root = root.canonicalize().unwrap();
    stand_in_git(dir.path());
    let mut cfg = Config::example();
    cfg.server.state_dir = dir.path().join("state").to_string_lossy().into_owned();
    cfg.tools.projects_dir = Some(root.to_string_lossy().into_owned());
    cfg.tools.roots = vec![];
    cfg.tools.path_prepend = vec![dir.path().join("bin").to_string_lossy().into_owned()];
    cfg.policy.enforcement = Posture::Notify;
    cfg.policy.tools.remove("proc.run");
    cfg.places.owner = Some(vec![format!("discord:{OWNER}")]);
    cfg.judge.enabled = false;
    cfg.model.end_note = false;
    cfg.mcp_server.memory = true;
    let store = Store::open(&dir.path().join("store")).unwrap();
    let fake = Arc::new(FakeProvider::scripted(script(&root)));
    let core = Core::build(Parts::for_tests(cfg, fake, store)).unwrap();
    core.secrets
        .hold("forge_token", crate::secrets::Secret::new(TOKEN.into()));
    (core, dir)
}

fn dm(core: &Core) -> String {
    let r = SessionRecord::new(SessionKind::Conversation, None);
    core.store.put_session(&r.session_id, &r).unwrap();
    core.outbox
        .bind_place(&format!("dm:{OWNER}"), &r.session_id)
        .unwrap();
    r.session_id
}

/// The text of call `id`'s result in `sid`, as written.
fn result(core: &Core, sid: &str, id: &str) -> String {
    (core.store.session_nodes(sid).unwrap().into_iter())
        .find_map(|(_, n)| match n.body {
            Body::ToolResult {
                tool_use_id,
                content,
                parts,
                ..
            } if tool_use_id == id => Some(crate::tests_places::kept_text(core, content, &parts)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no result of {id}"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_models_raw_search_finds_a_push_word_for_word_and_opens_it() {
    let url = format!("https://x-access-token:{TOKEN}@forge.example/acme/estuary.git");
    let (core, _dir) = rig(|root| {
        let input =
            json!({"argv": ["git", "push", url, BRANCH], "cwd": root.display().to_string()});
        vec![
            Scripted::tools("Pushing.", &[("p1", "proc_run", input)]),
            Scripted::text("It was rejected."),
            Scripted::tools(
                "",
                &[
                    ("h1", "context_history", json!({"raw": "feature/ESTUARY"})),
                    ("h2", "context_history", json!({"raw": TOKEN})),
                ],
            ),
            Scripted::text("Found it."),
        ]
    });
    let sid = dm(&core);
    crate::test_support::turn_in(&core, Some(&sid), "Push the estuary branch.").await;
    let turn = (core.store.session_nodes(&sid).unwrap().into_iter())
        .find_map(|(_, n)| match n.body {
            Body::ToolCall { .. } => n.turn_id,
            _ => None,
        })
        .unwrap();
    crate::test_support::turn_in(&core, Some(&sid), "Did you push it?").await;
    let found = result(&core, &sid, "h1");
    for want in [
        format!("call proc.run \u{b7} raw:{turn}"),
        format!("argv: git push https://[secret]@forge.example/acme/estuary.git {BRANCH}"),
        format!("result proc.run: exit 1 \u{b7} raw:{turn}"),
        format!("! [rejected]        {BRANCH} -> {BRANCH}"),
        "Nothing older is on record: the search is complete.".to_string(),
    ] {
        assert!(found.contains(&want), "{want}\n{found}");
    }
    // The asking turn's own exchange (its call names the text) is not searched, and the text asked is not said back.
    assert!(!found.contains("feature/ESTUARY"), "{found}");
    let secret = result(&core, &sid, "h2");
    assert!(
        secret.contains("No exchange was searched") || secret.contains("0 matches"),
        "{secret}"
    );
    assert!(
        !secret.contains(TOKEN) && !secret.contains("redacted"),
        "{secret}"
    );
    // The handle opens the exchange word for word (the scripted call names it by a stand-in, so ask directly).
    let board = Arc::new(crate::history_tool::Board::default());
    board.attach(&core);
    let a: crate::view::history::HistoryArgs =
        serde_json::from_value(json!({"open": format!("raw:{turn}")})).unwrap();
    let pov = crate::history_tool::pov_of(
        &core,
        &sid,
        "turn_reader",
        None,
        crate::places::PlaceClass::Private,
    );
    let o =
        crate::history_tool::answer_with(&core, &board, (&sid, "turn_reader"), (&pov, true), &a)
            .await
            .unwrap();
    assert!(o.text.contains("Push the estuary branch."), "{}", o.text);
    assert!(
        o.text
            .contains(&format!("{BRANCH} -> {BRANCH} (fetch first)")),
        "{}",
        o.text
    );
    assert!(!o.text.contains(TOKEN), "{}", o.text);
}

/// The owner's terminal reads the raw search through `history.read`, every place's calls shown; an MCP client is
/// refused it in words, and a raw handle too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_terminal_reads_the_raw_search_and_an_mcp_client_may_not() {
    let (core, _dir) = rig(|root| {
        let input =
            json!({"argv": ["git", "push", "origin", BRANCH], "cwd": root.display().to_string()});
        vec![
            Scripted::tools("Pushing.", &[("p1", "proc_run", input)]),
            Scripted::text("It was rejected."),
        ]
    });
    let sid = dm(&core);
    crate::test_support::turn_in(&core, Some(&sid), "Push the estuary branch.").await;
    let v = rpc(
        &core,
        Surface::Cli,
        method::HISTORY_READ,
        json!({"raw": "estuary"}),
    )
    .await
    .unwrap();
    let text = v["open"]["text"].as_str().unwrap_or_else(|| panic!("{v}"));
    assert!(text.contains("call proc.run"), "{text}");
    assert!(text.contains("result proc.run: exit 1"), "{text}");
    assert_eq!(v["end"], "history_exhausted", "{v}");
    for params in [json!({"raw": "estuary"}), json!({"open": "raw:turn_x"})] {
        let e = rpc(&core, Surface::Mcp, method::HISTORY_READ, params)
            .await
            .unwrap_err();
        assert!(e.message.contains("theseus history --raw"), "{e:?}");
    }
}

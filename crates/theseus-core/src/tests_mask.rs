//! The light mask on a real `proc.run` (2026-12-05): since the gate reads no
//! command line, what keeps a command from Theseus's own state is the mask its
//! job's command is born under (`theseus_kernel::mask`). A command that names
//! the floor, or the sealed holdout sets, runs at its posture and finds nothing
//! there; what it does not name works as at L0.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::json;

use crate::node::Body;
use crate::policy::Posture;
use crate::provider::{FakeProvider, Scripted};
use crate::store::Store;
use crate::{Config, Core};

const OWN: &str = "OWN-FILE-CANARY-58e2";
const STORE: &str = "STORE-CANARY-0b9d";
const SEALED: &str = "SEALED-CANARY-a6f4";

struct Rig {
    core: Arc<Core>,
    state: PathBuf,
    sealed: PathBuf,
    _dir: tempfile::TempDir,
}

/// A core at `open` with a sealed holdout dir, whose model runs `command` once
/// with `proc_run` and then says it is done.
fn rig(command: impl FnOnce(&Path, &Path) -> String) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let (state, work, sealed) = (base.join("state"), base.join("work"), base.join("sealed"));
    for d in [&state, &work, &sealed.join("core").join("fact")] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(state.join(crate::project_context::USER_FILE), OWN).unwrap();
    std::fs::write(sealed.join("core/fact/x.item"), SEALED).unwrap();
    let mut cfg = Config::example();
    cfg.server.state_dir = state.to_string_lossy().into_owned();
    cfg.tools.projects_dir = Some(work.to_string_lossy().into_owned());
    cfg.tools.roots = vec![];
    cfg.tools.proc_sync_secs = 10;
    cfg.policy.enforcement = Posture::Open;
    cfg.policy.tools.clear();
    cfg.self_improve.sealed.dir = Some(sealed.to_string_lossy().into_owned());
    cfg.validate().unwrap();
    let store = Store::open(&state.join("store")).unwrap();
    std::fs::write(state.join("store").join("canary.txt"), STORE).unwrap();
    let line = command(&state, &sealed);
    let fake = Arc::new(FakeProvider::scripted(vec![
        Scripted::tools("", &[("t1", "proc_run", json!({ "command": line }))]),
        Scripted::text("Done."),
    ]));
    let core = Core::build(crate::rpc::Parts::for_tests(cfg, fake, store)).unwrap();
    Rig {
        core,
        state,
        sealed,
        _dir: dir,
    }
}

/// The text of the session's one tool result.
fn result(core: &Core, sid: &str) -> String {
    let out: Vec<String> = core
        .store
        .session_nodes(sid)
        .unwrap()
        .into_iter()
        .filter_map(|(_, n)| match n.body {
            Body::ToolResult { content, .. } => Some(content),
            _ => None,
        })
        .collect();
    assert_eq!(out.len(), 1, "{out:?}");
    out[0].clone()
}

/// A command naming Theseus's own state and the sealed sets is not held (the
/// gate reads no command line), and finds nothing: a hidden file reads empty
/// and takes no write, a hidden directory lists nothing, the sealed sets
/// neither read nor list. The command itself ran, and git with it.
#[tokio::test]
async fn a_command_cannot_read_list_or_write_theseus_state_or_the_sealed_sets() {
    let r = rig(|state, sealed| {
        format!(
            "cat {own}; echo '[store]'; ls -A {st}; echo '[/store]'; cat {st}/canary.txt; \
             echo '[sealed]'; ls -A {se}; echo '[/sealed]'; cat {se}/core/fact/x.item; \
             find {se} -type f | wc -l; echo x >> {own} || echo refused-$((2+3)); \
             git --version; echo the-$((1+1))-end",
            own = state.join(crate::project_context::USER_FILE).display(),
            st = state.join("store").display(),
            se = sealed.display(),
        )
    });
    let res = crate::test_support::turn_in(&r.core, None, "run it").await;
    assert_eq!(res.awaiting_confirm, None, "nothing asks: {res:?}");
    let out = result(&r.core, &res.session_id);
    for canary in [OWN, STORE, SEALED] {
        assert!(!out.contains(canary), "{canary}: {out}");
    }
    assert!(out.contains("[store]\n[/store]\n"), "{out}");
    assert!(out.contains("[sealed]\n[/sealed]\n"), "{out}");
    assert!(out.contains("refused-5"), "{out}");
    assert!(
        out.contains("the-2-end"),
        "the command ran to its end: {out}"
    );
    assert!(out.contains("git version"), "{out}");
    assert_eq!(
        std::fs::read_to_string(r.state.join(crate::project_context::USER_FILE)).unwrap(),
        OWN
    );
    assert!(r.sealed.join("core/fact/x.item").exists());
}

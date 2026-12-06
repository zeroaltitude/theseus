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

/// A stand-in home for [`a_command_cannot_read_the_agents_credentials`]: OpenClaw's homes and config,
/// Claude Code's and Codex's credentials and control files, each holding a canary, and beside them
/// what is not an agent's credential (their settings, a shell's rc file).
fn agents_home(home: &Path) {
    let files = [
        (".openclaw/openclaw.json", "GATEWAY-CONFIG-CANARY-1"),
        (".openclaw/workspace/notes.md", "WORKSPACE-CANARY-2"),
        (".openclaw-tank/openclaw.json", "TANK-CANARY-3"),
        (".openclaw-1password-service-token", "VAULT-FILE-CANARY-4"),
        (".config/openclaw/slack-token", "CHAT-FILE-CANARY-5"),
        (".claude/.credentials.json", "CLAUDE-FILE-CANARY-6"),
        (".claude/daemon/control.key", "CONTROL-FILE-CANARY-7"),
        (".codex/auth.json", "CODEX-FILE-CANARY-8"),
        (".claude/settings.json", "CLAUDE-SETTINGS-OPEN"),
        (".codex/config.toml", "CODEX-CONFIG-OPEN"),
        (".bashrc", "BASHRC-OPEN"),
    ];
    for (f, text) in files {
        let p = home.join(f);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
}

/// What the agents' credentials hold, each a canary [`agents_home`] wrote.
const AGENT_CANARIES: [&str; 8] = [
    "GATEWAY-CONFIG-CANARY-1",
    "WORKSPACE-CANARY-2",
    "TANK-CANARY-3",
    "VAULT-FILE-CANARY-4",
    "CHAT-FILE-CANARY-5",
    "CLAUDE-FILE-CANARY-6",
    "CONTROL-FILE-CANARY-7",
    "CODEX-FILE-CANARY-8",
];

/// The reads of [`a_command_cannot_read_the_agents_credentials`]: every credential's text, a count
/// of what the agents' homes and the daemon's control directory list, the settings and the rc file,
/// and an end marker the shell computes. With `writes`, two appends that must be refused.
fn agents_command(home: &Path, writes: bool) -> String {
    let mut line = format!(
        "cd {h} && cat .openclaw/openclaw.json .openclaw/workspace/notes.md .openclaw-tank/openclaw.json \
         .openclaw-1password-service-token .config/openclaw/slack-token .claude/.credentials.json \
         .claude/daemon/control.key .codex/auth.json 2>/dev/null; echo; \
         echo listed-$(find .openclaw .openclaw-tank .claude/daemon -mindepth 1 2>/dev/null | wc -l)-entries; \
         cat .claude/settings.json .codex/config.toml .bashrc; echo; echo the-$((1+1))-end",
        h = home.display()
    );
    if writes {
        line.push_str(
            "; echo x >> .openclaw/openclaw.json 2>/dev/null && echo wrote-$((2+3)); \
             echo x >> .openclaw-1password-service-token 2>/dev/null && echo wrote-$((2+3)); true",
        );
    }
    line
}

/// Other agents' credentials and control files (Tabitha's ruling of 2026-12-05 16:45,
/// `sandbox::agent_credentials`) under a real `proc.run` job's mask: the command cannot read
/// OpenClaw's gateway config or the vault token file, list an agent's home or Claude Code's daemon
/// directory, or read Claude Code's or Codex's credentials or the daemon's control key, and its
/// writes to them are refused; their settings and the rc file read as at L0. The stand-in home's
/// paths reach the mask through `Sandbox::hide`, as the daemon's socket does, since the test cannot
/// be given another home; the same command in a core whose mask does not name them reads every
/// canary, so the test is not empty.
#[tokio::test]
async fn a_command_cannot_read_the_agents_credentials() {
    let r = rig(|state, _| {
        let home = state.parent().unwrap().join("home");
        agents_home(&home);
        agents_command(&home, true)
    });
    let home = r.state.parent().unwrap().join("home");
    for p in crate::sandbox::agent_credentials(&home) {
        r.core.tools.sandbox.hide(p);
    }
    let res = crate::test_support::turn_in(&r.core, None, "run it").await;
    assert_eq!(res.awaiting_confirm, None, "nothing asks: {res:?}");
    let out = result(&r.core, &res.session_id);
    for c in AGENT_CANARIES {
        assert!(!out.contains(c), "{c}: {out}");
    }
    assert!(out.contains("listed-0-entries"), "{out}");
    assert!(!out.contains("wrote-5"), "{out}");
    for open in [
        "CLAUDE-SETTINGS-OPEN",
        "CODEX-CONFIG-OPEN",
        "BASHRC-OPEN",
        "the-2-end",
    ] {
        assert!(out.contains(open), "{open}: {out}");
    }
    for (f, text) in [
        (".openclaw/openclaw.json", "GATEWAY-CONFIG-CANARY-1"),
        (".openclaw-1password-service-token", "VAULT-FILE-CANARY-4"),
    ] {
        assert_eq!(std::fs::read_to_string(home.join(f)).unwrap(), text, "{f}");
    }
    // The control: a core whose mask does not name the stand-in home's credentials, the reads alone.
    let c = rig(|state, _| {
        let home = state.parent().unwrap().join("home");
        agents_home(&home);
        agents_command(&home, false)
    });
    let res = crate::test_support::turn_in(&c.core, None, "run it").await;
    let plain = result(&c.core, &res.session_id);
    for canary in AGENT_CANARIES {
        assert!(plain.contains(canary), "{canary}: {plain}");
    }
    assert!(!plain.contains("listed-0-entries"), "{plain}");
}

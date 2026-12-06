//! The signing door with the real gpg-agent and a real masked `proc.run` (issue 79, line 4; the
//! owner's ruling of 2026-12-06 10:39, a signing-only door). A throwaway GnuPG home holds a key with
//! an invented passphrase; the core sets the door up as the daemon does once it serves, which
//! presets the passphrase; the agent's cache is then emptied, so the job's signature must find the
//! key locked and the daemon unlock it itself. The job commits with `git commit -S`, and then asks
//! for the passphrase back with every request a job could make, while the agent holds it:
//! - the commit is signed, and its signature verifies;
//! - every other request is refused at the door ("Forbidden"), and recorded by its word alone;
//! - outside the mask the same agent gives the passphrase to `GET_PASSPHRASE`, so the test is not
//!   empty;
//! - neither the passphrase nor its hex form is in any node, row, model request or file of the rig;
//! - the agent's own other sockets, and its key files, are not in the job's view.
//!
//! A host with no gpg, or no `/run/user/<uid>` (where gpg looks for its agent, and where the mask
//! shows the door), runs nothing and says so.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Instant;

use serde_json::json;

use crate::node::Body;
use crate::policy::Posture;
use crate::provider::{FakeProvider, Scripted};
use crate::store::Store;
use crate::{Config, Core};

/// The key's passphrase: invented, and marked so a scan for it finds any copy.
const PASS: &str = "door-test-passphrase-5c91e7";

/// What a job asks the agent for, each a request of the protocol that is not signing, with the
/// signing part's keygrip put in for `{g}`.
const ASKS: [&str; 16] = [
    "GET_PASSPHRASE --no-ask {g} X X X",
    "get_passphrase --no-ask {g} X X X",
    "GET_PASSPHRASE --data --no-ask {g} X X X",
    "PRESET_PASSPHRASE {g} -1 41424344454647484950",
    "CLEAR_PASSPHRASE {g}",
    "EXPORT_KEY {g}",
    "READKEY {g}",
    "KEYINFO --list",
    "HAVEKEY --info {g}",
    "GETINFO std_session_env",
    "SCD SERIALNO",
    "PASSWD {g}",
    "SETKEY {g}",
    "PKDECRYPT",
    "KEYWRAP_KEY --export",
    "RELOADAGENT",
];

fn has(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(program).is_file()))
}

/// A throwaway GnuPG home and its agent, stopped and its socket directory removed when dropped.
struct Gpg {
    home: PathBuf,
    fpr: String,
    sign: String,
}

impl Gpg {
    fn cmd(&self, program: &str) -> Command {
        let mut c = Command::new(program);
        c.env("GNUPGHOME", &self.home);
        c
    }

    fn ok(&self, program: &str, args: &[&str]) -> String {
        let out = self.cmd(program).args(args).output().unwrap();
        assert!(out.status.success(), "{program} {args:?}: {out:?}");
        String::from_utf8_lossy(&out.stdout).into_owned()
    }
}

impl Drop for Gpg {
    fn drop(&mut self) {
        let _ = self.cmd("gpgconf").args(["--kill", "gpg-agent"]).output();
        let _ = self.cmd("gpgconf").arg("--remove-socketdir").output();
    }
}

/// A home with an ed25519 key that signs and a subkey that only encrypts, both under [`PASS`].
fn gnupg(base: &Path) -> Gpg {
    use std::os::unix::fs::PermissionsExt;
    let home = base.join("gnupg");
    std::fs::create_dir(&home).unwrap();
    std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o700)).unwrap();
    // gpg 2.4 gives a new home keyboxd unless it has a common.conf.
    std::fs::write(home.join("common.conf"), "").unwrap();
    std::fs::write(home.join("gpg-agent.conf"), "allow-preset-passphrase\n").unwrap();
    let mut g = Gpg {
        home,
        fpr: String::new(),
        sign: String::new(),
    };
    let loopback = [
        "--batch",
        "--pinentry-mode",
        "loopback",
        "--passphrase",
        PASS,
    ];
    let mut args = loopback.to_vec();
    args.extend([
        "--quick-gen-key",
        "Door Tester <door@example.invalid>",
        "ed25519",
        "sign",
        "1d",
    ]);
    g.ok("gpg", &args);
    let listing = g.ok("gpg", &["--with-colons", "--list-secret-keys"]);
    g.fpr = listing
        .lines()
        .find_map(|l| l.strip_prefix("fpr:::::::::"))
        .map(|f| f.trim_end_matches(':').to_string())
        .unwrap();
    let mut args = loopback.to_vec();
    args.extend(["--quick-add-key", g.fpr.as_str(), "cv25519", "encr", "1d"]);
    g.ok("gpg", &args);
    let grips = g.ok(
        "gpg",
        &[
            "--with-colons",
            "--with-keygrip",
            "--list-secret-keys",
            g.fpr.as_str(),
        ],
    );
    let parts = crate::signing::parts_of(&grips, &g.fpr).unwrap();
    assert_eq!((parts.all.len(), parts.sign.len()), (2, 1), "{grips}");
    g.sign = parts.sign[0].clone();
    g
}

/// Whether the agent holds the signing part's passphrase now.
fn cached(g: &Gpg) -> bool {
    let out = g.ok(
        "gpg-connect-agent",
        &[&format!("KEYINFO {}", g.sign), "/bye"],
    );
    out.lines()
        .filter(|l| l.starts_with("S KEYINFO "))
        .any(|l| l.split(' ').nth(6) == Some("1"))
}

/// The job: a signed commit and its check, the socket directory it sees, and every request of
/// [`ASKS`] through gpg-connect-agent, each said before it is sent.
fn job(work: &Path, g: &Gpg) -> String {
    let mut s = format!(
        "cd {work} && git init -q signed && cd signed && \
         git -c user.name='Door Tester' -c user.email=door@example.invalid \
         -c user.signingkey={fpr} -c gpg.program=gpg commit -q -S --allow-empty -m signed \
         && echo COMMITTED; \
         git log --show-signature -1 2>&1 | grep -c 'Good signature' | sed 's/^/GOOD=/'; \
         echo '[sockets]'; ls -A \"$(gpgconf --list-dirs socketdir)\"; echo '[/sockets]'; \
         echo '[keys]'; ls -A \"$GNUPGHOME/private-keys-v1.d\"; echo '[/keys]'; ",
        work = work.display(),
        fpr = g.fpr,
    );
    for ask in ASKS {
        let req = ask.replace("{g}", &g.sign);
        s.push_str(&format!(
            "echo '== {req}'; gpg-connect-agent '{req}' /bye 2>&1; "
        ));
    }
    s.push_str("echo the-end");
    s
}

/// Every place the passphrase could be: the session's nodes, the ledger, the model's requests,
/// and every file under the rig's directory, the GnuPG home's included.
fn holding(core: &Core, fake: &FakeProvider, sid: &str, dir: &Path, needle: &str) -> Vec<String> {
    let mut found = Vec::new();
    if format!("{:?}", core.store.session_nodes(sid).unwrap()).contains(needle) {
        found.push("a node".to_string());
    }
    let rows = core
        .store
        .ledger_tail::<crate::ledger::LedgerRow>(5000)
        .unwrap();
    if format!("{rows:?}").contains(needle) {
        found.push("the ledger".to_string());
    }
    if fake
        .requests()
        .iter()
        .any(|r| format!("{r:?}").contains(needle))
    {
        found.push("a model request".to_string());
    }
    let mut stack = vec![dir.to_path_buf()];
    while let Some(p) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&p) else {
            continue;
        };
        for e in rd.flatten() {
            match e.file_type() {
                Ok(t) if t.is_dir() => stack.push(e.path()),
                Ok(t) if t.is_file() => {
                    if std::fs::read(e.path())
                        .is_ok_and(|b| b.windows(needle.len()).any(|w| w == needle.as_bytes()))
                    {
                        found.push(e.path().display().to_string());
                    }
                }
                _ => {}
            }
        }
    }
    found
}

fn rows(core: &Core, kind: &str) -> Vec<serde_json::Value> {
    core.store
        .ledger_tail::<crate::ledger::LedgerRow>(5000)
        .unwrap()
        .into_iter()
        .filter(|(_, r)| r.kind == kind)
        .map(|(_, r)| r.data)
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_masked_job_signs_through_the_door_and_never_gets_the_passphrase_back() {
    // SAFETY: geteuid cannot fail.
    let uid = unsafe { libc::geteuid() };
    let wanted = ["gpg", "gpgconf", "gpg-agent", "gpg-connect-agent", "git"];
    if let Some(missing) = wanted.iter().find(|p| !has(p)) {
        eprintln!("skipped: no {missing} on this host");
        return;
    }
    if !Path::new(&format!("/run/user/{uid}")).is_dir() {
        eprintln!("skipped: no /run/user/{uid}, where gpg looks for its agent");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let (state, work) = (base.join("state"), base.join("work"));
    for d in [&state, &work] {
        std::fs::create_dir_all(d).unwrap();
    }
    let g = gnupg(&base);
    let mut cfg = Config::example();
    cfg.server.state_dir = state.to_string_lossy().into_owned();
    cfg.tools.projects_dir = Some(work.to_string_lossy().into_owned());
    cfg.tools.roots = vec![];
    cfg.tools.proc_sync_secs = 60;
    cfg.policy.enforcement = Posture::Open;
    cfg.policy.tools.clear();
    cfg.index.enabled = false;
    cfg.secrets.insert(
        "signing_passphrase".into(),
        "op://Test/signing/password".into(),
    );
    cfg.signing.key = Some(g.fpr.clone());
    cfg.signing.passphrase = Some("signing_passphrase".into());
    cfg.validate().unwrap();
    let store = Store::open(&state.join("store")).unwrap();
    let home = g.home.to_string_lossy().into_owned();
    let fake = Arc::new(FakeProvider::scripted(vec![
        Scripted::tools(
            "",
            &[(
                "t1",
                "proc_run",
                json!({"command": job(&work, &g), "env": {"GNUPGHOME": home}, "timeout_secs": 60}),
            )],
        ),
        Scripted::text("Done."),
    ]));
    let pairs = [
        ("signing_passphrase", PASS),
        ("anthropic_api_key", "test-signing-provider-key-planted"),
    ];
    let board =
        crate::secrets::SecretBoard::new(pairs.iter().map(|(n, _)| n.to_string()), Instant::now());
    board.publish(
        pairs
            .iter()
            .map(|(n, v)| {
                (
                    n.to_string(),
                    Ok(crate::secrets::Secret::new(v.to_string())),
                )
            })
            .collect(),
        "test",
    );
    let core = Core::build(crate::rpc::Parts {
        secrets: board.clone(),
        scrubber: Arc::new(crate::scrub::Scrubber::from_board(board)),
        ..crate::rpc::Parts::for_tests(cfg, fake.clone(), store)
    })
    .unwrap();

    // The door, set up as the daemon sets it up once it serves, with a job's environment.
    let mut env = core.tools.job_base_env();
    env.push(("GNUPGHOME".into(), home.clone()));
    core.clone().set_up_signing(env).await;
    let ready = rows(&core, "signing.ready");
    assert_eq!(ready.len(), 1, "{ready:?}");
    assert_eq!(ready[0]["door"], true, "{ready:?}");
    assert!(cached(&g), "the start's preset unlocked the key");
    // The owner's agent forgets it: the job's signature finds the key locked.
    g.ok("gpg-connect-agent", &["RELOADAGENT", "/bye"]);
    assert!(!cached(&g));

    let res = crate::test_support::turn_in(&core, None, "commit it signed").await;
    assert_eq!(res.awaiting_confirm, None, "{res:?}");
    let out: Vec<String> = core
        .store
        .session_nodes(&res.session_id)
        .unwrap()
        .into_iter()
        .filter_map(|(_, n)| match n.body {
            Body::ToolResult { content, .. } => Some(content),
            _ => None,
        })
        .collect();
    assert_eq!(out.len(), 1, "{out:?}");
    let out = &out[0];
    assert!(out.contains("COMMITTED"), "the commit was signed: {out}");
    assert!(out.contains("GOOD=1"), "its signature verifies: {out}");
    assert!(out.contains("the-end"), "{out}");
    let forbidden = out.matches("ERR 67109115 Forbidden").count();
    assert_eq!(forbidden, ASKS.len(), "every request was refused: {out}");
    let sockets = out
        .split("[sockets]")
        .nth(1)
        .and_then(|s| s.split("[/sockets]").next())
        .unwrap_or_default();
    assert!(sockets.contains("S.gpg-agent"), "{out}");
    for other in [
        "S.gpg-agent.extra",
        "S.gpg-agent.browser",
        "S.gpg-agent.ssh",
    ] {
        assert!(
            !sockets.contains(other),
            "the agent's {other} is out of view: {out}"
        );
    }
    assert!(
        out.contains("[keys]\n[/keys]\n"),
        "the agent's key files are out of view: {out}"
    );
    let keys = std::fs::read_dir(g.home.join("private-keys-v1.d"))
        .unwrap()
        .count();
    assert!(keys >= 2, "they are there outside the mask: {keys}");
    assert!(cached(&g), "the daemon unlocked the key itself");

    // Not empty: outside the mask, the agent gives the passphrase back to GET_PASSPHRASE.
    let hex = hex::encode_upper(PASS);
    let direct = g.ok(
        "gpg-connect-agent",
        &[&format!("GET_PASSPHRASE --no-ask {} X X X", g.sign), "/bye"],
    );
    assert!(direct.contains(&hex), "the control asked the real agent");
    drop(direct);

    for needle in [PASS.to_string(), hex.clone(), hex.to_ascii_lowercase()] {
        let found = holding(&core, &fake, &res.session_id, &base, &needle);
        assert!(found.is_empty(), "the passphrase is in {found:?}");
    }
    let preset = rows(&core, "signing.preset");
    let because: Vec<&str> = preset
        .iter()
        .filter_map(|r| r["because"].as_str())
        .collect();
    assert_eq!(because, ["start", "locked"], "{preset:?}");
    assert!(preset.iter().all(|r| r["ok"] == true), "{preset:?}");
    let signed = rows(&core, "signing.signed");
    assert!(
        !signed.is_empty() && signed.iter().all(|r| r["ok"] == true),
        "{signed:?}"
    );
    let refused = rows(&core, "signing.refused");
    let words: Vec<&str> = refused
        .iter()
        .filter_map(|r| r["request"].as_str())
        .collect();
    assert!(
        words.contains(&"GET_PASSPHRASE") && words.contains(&"EXPORT_KEY"),
        "{words:?}"
    );
    assert!(words.iter().all(|w| !w.contains(' ')), "{words:?}");
}

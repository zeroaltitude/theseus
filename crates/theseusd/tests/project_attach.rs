//! Which project a conversation files its work under (issue 157), with the real `theseusd` and the real `theseus`: the
//! terminal shows it, changes it and says what came of it when the owner types it; the same command with no terminal
//! behind it, as an agent's or a service's, is refused and changes nothing.

mod common;

use common::{table, Served};
use serde_json::{json, Value};

const TITLE: &str = "Harbour survey";

struct Rig {
    s: Served,
    _keys: tempfile::TempDir,
}

impl Rig {
    fn start() -> Self {
        let keys = tempfile::tempdir().unwrap();
        let key = keys.path().join("key");
        std::fs::write(&key, "test-secret-value-0000").unwrap();
        std::fs::set_permissions(&key, std::os::unix::fs::PermissionsExt::from_mode(0o600))
            .unwrap();
        let s = Served::start(
            |_| {},
            move |t| {
                for (_, v) in table(t, "secrets").iter_mut() {
                    *v = format!("file:{}", key.display()).into();
                }
            },
        );
        Self { s, _keys: keys }
    }

    fn argv(&self, args: &[&str]) -> Vec<String> {
        let cli = common::cli_bin();
        assert!(cli.exists(), "no {} to run", cli.display());
        let sock = self.s.path("sock").display().to_string();
        let mut argv = vec![cli.display().to_string(), "--socket".into(), sock];
        argv.extend(args.iter().map(|a| a.to_string()));
        argv
    }

    /// `theseus <args>` typed at a terminal, as he types it.
    fn typed(&self, args: &[&str]) -> (bool, String) {
        let xdg = self.s.path("xdg-state").display().to_string();
        let (code, out) =
            common::terminal::on_a_terminal(&self.argv(args), &[("XDG_STATE_HOME", &xdg)]);
        (code == 0, out)
    }

    /// The same from a process with no terminal.
    fn untyped(&self, args: &[&str]) -> (bool, String) {
        use std::os::unix::process::CommandExt;
        let argv = self.argv(args);
        let mut c = std::process::Command::new(&argv[0]);
        c.args(&argv[1..])
            .env("XDG_STATE_HOME", self.s.path("xdg-state"))
            .env_remove("THESEUS_SESSION")
            .stdin(std::process::Stdio::null());
        // SAFETY: `setsid` takes nothing and is async-signal-safe.
        unsafe {
            c.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
        let out = c.output().unwrap();
        let text = [out.stdout, out.stderr].map(|b| String::from_utf8_lossy(&b).into_owned());
        (out.status.success(), text.concat())
    }

    fn project_of(&self, sid: &str) -> Value {
        let r = (self.s)
            .call("project.attachments", json!({"session": sid}))
            .unwrap();
        r["conversations"][0]["project"]["title"].clone()
    }
}

#[test]
fn the_terminal_shows_attaches_and_detaches_and_only_when_he_types_it() {
    let r = Rig::start();
    let s = (r.s)
        .call("session.open", json!({"label": "Harbour notes"}))
        .unwrap();
    let sid = s["session_id"].as_str().unwrap().to_string();
    let end = &sid[sid.len() - 6..];
    let (ok, said) = r.typed(&["project", "new", TITLE, "--review", "none"]);
    assert!(ok, "{said}");
    assert_eq!(r.project_of(&sid), Value::Null);

    // Not typed: refused, in words, and nothing moves.
    let (ok, said) = r.untyped(&["project", "attach", end, TITLE]);
    assert!(!ok && said.contains("no terminal"), "{said}");
    assert_eq!(r.project_of(&sid), Value::Null);

    // Typed: by the end of the conversation's id and the project's title.
    let (ok, said) = r.typed(&["project", "attach", end, TITLE]);
    assert!(ok, "{said}");
    assert!(
        said.contains("now files its work under “Harbour survey”."),
        "{said}"
    );
    assert!(said.contains("Future work only."), "{said}");
    assert_eq!(r.project_of(&sid), TITLE);

    // Seen: the one, and under the projects. A look changes nothing, typed or not.
    for args in [&["project", "attached", end][..], &["project"][..]] {
        for (ok, said) in [r.typed(args), r.untyped(args)] {
            assert!(ok && said.contains("Harbour notes"), "{args:?}: {said}");
            assert!(
                said.contains("Project: “Harbour survey”"),
                "{args:?}: {said}"
            );
        }
    }
    assert_eq!(r.project_of(&sid), TITLE);

    let (ok, said) = r.untyped(&["project", "detach", end]);
    assert!(!ok, "{said}");
    assert_eq!(r.project_of(&sid), TITLE);
    let (ok, said) = r.typed(&["project", "detach", "Harbour notes"]);
    assert!(
        ok && said.contains("is in no project now. It was under “Harbour survey”."),
        "{said}"
    );
    assert_eq!(r.project_of(&sid), Value::Null);
}

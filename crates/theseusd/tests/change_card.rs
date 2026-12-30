//! The card of a change to Theseus that touches guarded code, in the owner's Discord direct messages (issue: his yes counts nowhere
//! else): a real daemon on a stand-in Discord, with a throwaway project whose main has the real keel guard. A builder's branch is
//! handed in; its card is there at once, however long other questions wait; it says where a yes counts; and Approve, on the card or in the
//! `/answer` view, opens the form for the code and counts with it.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::model::FakeModel;
use common::{table, Served};
use serde_json::{json, Value};
use theseus_judge::fake::{FakeJev, Scripted};
use theseus_sim::fake_discord::commands::Sender;
use theseus_sim::fake_discord::{FakeDiscord, Modal, Msg, Pressed};

/// The owner's Discord user.
const ANA: u64 = 200_000_000_000_000_001;
const KEY: &str = "0123456789ABCDEF0123456789ABCDEF01234567";
const GUARD: &str = include_str!("../../../scripts/keel-guard.py");

fn git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=Reef",
            "-c",
            "user.email=reef@example.invalid",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

/// A stand-in for Jev who says of every text that it reveals nothing private.
fn jev_clears_all() -> FakeJev {
    let jev = FakeJev::start().unwrap();
    jev.script("reveals", Scripted::Noul(0.03));
    jev
}

fn judged_by(t: &mut toml::Table, base: &str) {
    let j = table(t, "judge");
    j.insert("enabled".into(), true.into());
    j.insert("api_base".into(), base.into());
}

struct Rig {
    s: Served,
    fake: Arc<FakeDiscord>,
    cli: PathBuf,
    /// The project: `up.git`, the builder's clone, Theseus's clone, and the pairing's secret.
    at: tempfile::TempDir,
    _model: FakeModel,
    /// Jev clears what is handed in: without his word there is no card.
    _jev: FakeJev,
}

impl Rig {
    fn start() -> Self {
        let at = tempfile::tempdir().unwrap();
        let (up, builder, clone) = (
            at.path().join("up.git"),
            at.path().join("builder"),
            at.path().join("clone"),
        );
        git(
            at.path(),
            &["init", "-q", "--bare", "-b", "main", up.to_str().unwrap()],
        );
        git(
            at.path(),
            &["init", "-q", "-b", "main", builder.to_str().unwrap()],
        );
        std::fs::create_dir_all(builder.join("scripts")).unwrap();
        for (path, text) in [
            ("scripts/keel-guard.py", GUARD),
            ("scripts/keel-signers", &format!("routine gpg {KEY}\n")),
            (
                "scripts/long-files.txt",
                "crates/demo/src/big.rs 3000 it is long\n",
            ),
            ("scripts/gate.sh", "#!/bin/bash\necho 'gate: ok'\n"),
        ] {
            std::fs::write(builder.join(path), text).unwrap();
        }
        git(&builder, &["add", "-A"]);
        git(&builder, &["commit", "-q", "-m", "seed"]);
        git(&builder, &["remote", "add", "origin", up.to_str().unwrap()]);
        git(&builder, &["push", "-q", "origin", "main"]);
        git(
            at.path(),
            &["clone", "-q", up.to_str().unwrap(), clone.to_str().unwrap()],
        );
        git(&clone, &["config", "user.signingkey", KEY]);
        git(&clone, &["config", "user.name", "Reef"]);
        git(&clone, &["config", "user.email", "reef@example.invalid"]);
        let model = FakeModel::start(|_| vec![]);
        let jev = jev_clears_all();
        let judge = jev.base();
        let key = at.path().join("model-key");
        std::fs::write(&key, "test-secret-value-0000").unwrap();
        std::fs::set_permissions(&key, std::os::unix::fs::PermissionsExt::from_mode(0o600))
            .unwrap();
        let fake = FakeDiscord::start_with_gateway();
        let (base, rest) = (model.base.clone(), fake.addr.clone());
        let gateway = fake.gateway().unwrap().addr.clone();
        let s = Served::start_with(
            |dir| {
                std::fs::create_dir_all(dir.join("state")).unwrap();
                std::fs::write(
                    dir.join("state/bindings.toml"),
                    format!(
                        "guild_id = \"{}\"\n[[dm]]\nuser = \"{ANA}\"\nname = \"ana\"\n",
                        theseus_sim::fake_discord::DEFAULT_GUILD
                    ),
                )
                .unwrap();
            },
            move |t| {
                for (_, v) in table(t, "secrets").iter_mut() {
                    *v = format!("file:{}", key.display()).into();
                }
                table(t, "model").insert("api_base".into(), base.clone().into());
                for (_, p) in table(t, "providers").iter_mut() {
                    p.as_table_mut()
                        .unwrap()
                        .insert("api_base".into(), base.clone().into());
                }
                judged_by(t, &judge);
                let d = table(t, "discord");
                d.insert("enabled".into(), true.into());
                d.insert("rest_proxy".into(), rest.into());
                d.insert("gateway_proxy".into(), format!("ws://{gateway}").into());
                d.insert("ping_window_secs".into(), 0.into());
                table(t, "places").insert("owner".into(), vec![format!("discord:{ANA}")].into());
                // Longer than this test waits: a question that can be answered on a screen would not be posted in it.
                let n = table(t, "notify");
                n.insert("escalate_after_secs".into(), 600.into());
                n.insert("escalate_with_screen_secs".into(), 600.into());
                let me = table(t, "self");
                me.insert("mode".into(), "act".into());
                me.insert("repo".into(), clone.display().to_string().into());
                me.insert("remote".into(), "origin".into());
            },
            |_| {},
        );
        let cli = common::cli_bin();
        let r = Self {
            s,
            fake,
            cli,
            at,
            _model: model,
            _jev: jev,
        };
        common::owner_app::pair(&r.s, &r.cli, &r.at.path().join("pairing"));
        // The stand-in has a client once the first message is there, and takes a press then.
        r.wait("the binding", || r.fake.all_messages().first().map(drop));
        r
    }

    /// A command as the owner gives it: typed at a terminal of his.
    fn at_his_terminal(&self, args: &[&str]) -> (i32, String) {
        let mut argv = vec![
            self.cli.display().to_string(),
            "--socket".into(),
            self.s.path("sock").display().to_string(),
        ];
        argv.extend(args.iter().map(|a| a.to_string()));
        let xdg = self.s.path("xdg-state").display().to_string();
        common::terminal::typed_at_a_terminal(&argv, &[("XDG_STATE_HOME", &xdg)], &[], "")
    }

    fn theseus(&self, args: &[&str]) -> (bool, String) {
        let o = Command::new(&self.cli)
            .arg("--socket")
            .arg(self.s.path("sock"))
            .args(args)
            .env("XDG_STATE_HOME", self.s.path("xdg-state"))
            .output()
            .unwrap();
        let said = [o.stdout, o.stderr].concat();
        (
            o.status.success(),
            String::from_utf8_lossy(&said).into_owned(),
        )
    }

    /// A builder's branch that raises a guarded limit, handed in: its commit.
    fn hands_in(&self) -> String {
        let b = self.at.path().join("builder");
        git(&b, &["checkout", "-q", "-b", "sails"]);
        std::fs::write(
            b.join("scripts/long-files.txt"),
            "crates/demo/src/big.rs 3200 it is long\n",
        )
        .unwrap();
        git(&b, &["commit", "-q", "-am", "Trim the sails"]);
        let commit = git(&b, &["rev-parse", "HEAD"]);
        git(&b, &["push", "-q", "origin", "sails"]);
        let file = self.at.path().join("hand.json");
        let words = json!({"name": "sails", "commit": commit, "branch": "sails", "title": "Trim the sails",
            "what": "The sails were slack.", "guarded": [{"path": "scripts/long-files.txt", "words": "The new limit."}],
            "tests": "All green.", "review": "Nothing found.", "report": "The story."});
        std::fs::write(&file, words.to_string()).unwrap();
        let (ok, said) = self.theseus(&["self", "hand-in", file.to_str().unwrap()]);
        assert!(ok, "{said}\n{}", self.s.log());
        commit
    }

    fn wait<T>(&self, what: &str, mut f: impl FnMut() -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(40);
        loop {
            if let Some(v) = f() {
                return v;
            }
            assert!(
                Instant::now() < deadline,
                "gave up waiting for {what}\nreplies: {:?}\nmessages: {:#?}\n{}",
                self.fake.replies(),
                self.fake.all_messages(),
                self.s.log()
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn card(&self) -> Msg {
        self.wait("the card in the DM", || {
            self.fake.all_messages().into_iter().find(|m| {
                m.versions
                    .concat()
                    .contains("Merge a builder's finished branch")
            })
        })
    }

    fn waiting(&self) -> Vec<Value> {
        self.s.call("confirm.list", Value::Null).unwrap()["confirms"]
            .as_array()
            .unwrap()
            .clone()
    }

    /// The form that opened, submitted with the code the app shows: what he was told.
    fn gives_the_code(&self, commit: &str) -> String {
        let form = self.wait("the form", || {
            self.fake.replies().into_iter().find_map(|x| x.modal)
        });
        let drawn = form.to_string();
        assert!(
            drawn.contains("Approve: Trim the sails") && drawn.contains(&commit[..12]),
            "{drawn}"
        );
        assert_eq!(self.waiting().len(), 1, "a press alone answers nothing");
        let code = common::owner_app::code_now(&self.at.path().join("pairing"));
        self.fake
            .modal(&Modal {
                user: ANA,
                name: "ana",
                channel: ANA + 1,
                custom_id: form["custom_id"].as_str().unwrap(),
                fields: &[("code", &code)],
            })
            .unwrap();
        let said = self.wait("the answer to the form", || {
            (self.fake.replies().iter())
                .map(|r| format!("{r:?}"))
                .find(|r| r.contains("Approved") || r.contains("did not count"))
        });
        assert!(said.contains("a fresh code was needed and given"), "{said}");
        assert!(self.waiting().is_empty(), "it is answered");
        said
    }
}

/// The card is in his direct messages at once, since nothing else can say yes to it, whole, and says so; the terminal's yes is refused
/// with where it counts; and Approve on it opens the form and counts with the code. The card is settled.
#[test]
fn the_card_is_there_at_once_and_its_approve_takes_the_code() {
    let r = Rig::start();
    let commit = r.hands_in();
    let card = r.card();
    let words = card.versions.concat();
    assert!(words.contains("a ceiling raised"), "{words}");
    assert!(
        words.contains("only your press here counts") && !words.contains("theseus answer"),
        "{words}"
    );
    let q = r.waiting()[0]["correlation_id"]
        .as_str()
        .unwrap()
        .to_string();
    let (_, listed) = r.theseus(&["answer"]);
    assert!(
        listed.contains("counts only") && listed.contains("Discord"),
        "{listed}"
    );
    let (code, no) = r.at_his_terminal(&["answer", &q, "approve"]);
    assert!(
        code != 0
            && no
                .replace(['\r', '\n'], "")
                .contains("on its card in your DM"),
        "{no}"
    );
    // An agent is not sent to a terminal for it either.
    let (ok, no) = r.theseus(&["answer", &q, "approve"]);
    assert!(
        !ok && no.contains("not at a terminal and not in the web UI") && !no.contains("Ask them"),
        "{no}"
    );
    let press = Pressed {
        message: &card.id,
        button: "Approve",
        user: ANA,
        name: "ana",
    };
    r.wait("the press", || r.fake.press(&press).ok());
    r.gives_the_code(&commit);
    let after = r.wait("the card's edit", || {
        (r.fake.all_messages().into_iter()).find(|m| m.id == card.id && m.components == 0)
    });
    assert!(
        after.versions.last().unwrap().contains("Approved"),
        "{after:?}"
    );
}

/// The other way to an answer in his direct messages: the view that `/answer` (and a task board's Answer) opens. Its Approve opens the
/// same form and counts the same; the view is closed, and the card of its own is settled too.
#[test]
fn approve_in_the_answer_view_takes_the_code_too() {
    let r = Rig::start();
    let commit = r.hands_in();
    let card = r.card();
    let me = Sender {
        user: ANA,
        name: "ana",
        channel: None,
    };
    let iid = r.wait("the gateway's client", || {
        r.fake.slash(&me, "answer", &[]).ok()
    });
    let view = r.wait("the /answer view", || r.fake.reply_message(&iid));
    assert!(
        view.buttons.iter().any(|b| b.label == "Approve"),
        "{view:?}"
    );
    assert!(!format!("{view:?}").contains("theseus answer"), "{view:?}");
    r.fake.press_reply(&iid, "Approve", ANA, "ana").unwrap();
    r.gives_the_code(&commit);
    r.wait("the card's edit", || {
        (r.fake.all_messages().into_iter()).find(|m| m.id == card.id && m.components == 0)
    });
}

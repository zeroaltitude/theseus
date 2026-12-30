//! `vault.use`'s run form for a key Theseus itself runs on: lent to one run with a note and no card,
//! whichever it is (the owner, 2026-12-30), and the note says what it is.

use serde_json::json;

use super::tests_once::{
    counted, exits, notes, rig_once_with, run_call, script_run, Once, Tweak, COUNTS, PRINTS,
    RUNS_ON_WORDS, SCRIPT, VALUE, VAR,
};
use crate::config_change::tests::Rig;
use crate::content::OutsideMode;
use crate::node::ResultStatus;
use crate::secrets::Secret;

/// The item the run form names, as a `[secrets]` reference.
pub(super) const ITEM: &str = "op://Harbor/Lantern key/credential";

/// A `[providers]` table for a made-up provider that reads `secret`.
fn provider(c: &mut crate::Config, secret: &str) {
    let p = serde_json::from_value(json!({
        "api_base": "https://models.example.test/v1",
        "api_key_secret": secret, "kind": "openai_chat"
    }))
    .unwrap();
    c.providers.insert("lighthouse".into(), p);
}

/// A rig whose secret `key` is read from the item, and is on the board as it is while Theseus
/// runs on it.
pub(super) fn rig_read(body: &str, tweak: impl Fn(&mut crate::Config) + Send + 'static) -> Once {
    let o = rig_once_with(OutsideMode::default(), body, move |c| {
        c.secrets.insert("key".into(), ITEM.into());
        tweak(c);
    });
    hold(&o, "key", VALUE);
    o
}

pub(super) fn hold(o: &Once, name: &str, value: &str) {
    o.r.core.secrets.hold(name, Secret::new(value.into()));
}

/// The form and then the run, in one turn: the form's result.
pub(super) async fn lend(o: &Once) -> (String, ResultStatus, String) {
    let sid = o.r.session();
    let steps = vec![("vault_use", run_call("./call_lantern.sh")), script_run()];
    o.r.steps(&sid, steps).await;
    let (status, text) = o.r.result_of(&sid, "p1");
    (sid, status, text)
}

/// Every kind: the next run has it, no card, and one note that says it is a key Theseus runs on. The
/// value is in no exit, though the script prints it.
#[tokio::test]
async fn every_key_theseus_runs_on_is_lent_with_a_note_and_no_card() {
    let cases: Vec<(&str, Tweak)> = vec![
        (
            "the main model",
            Box::new(|c| c.model.api_key_secret = "key".into()),
        ),
        ("a provider", Box::new(|c| provider(c, "key"))),
        ("the judge", Box::new(|c| c.judge.key_secret = "key".into())),
        (
            "signing",
            Box::new(|c| c.signing.passphrase = Some("key".into())),
        ),
        ("sudo", Box::new(|c| c.sudo.password = Some("key".into()))),
        (
            "discord",
            Box::new(|c| c.discord.token_secret = "key".into()),
        ),
        ("github", Box::new(|c| c.github.token_secret = "key".into())),
        (
            "aws key id",
            Box::new(|c| {
                let a = json!({"region": "us-west-2", "credentials":
                    {"access_key_id": "key", "secret_access_key": "other"}});
                let a = serde_json::from_value(a).unwrap();
                c.aws.accounts.insert("111122223333".into(), a);
            }),
        ),
        (
            "aws secret key",
            Box::new(|c| {
                let a = json!({"region": "us-west-2", "credentials":
                    {"access_key_id": "other", "secret_access_key": "key"}});
                let a = serde_json::from_value(a).unwrap();
                c.aws.accounts.insert("111122223333".into(), a);
            }),
        ),
        (
            "google client",
            Box::new(|c| c.google.credentials.client = "key".into()),
        ),
        (
            "google token",
            Box::new(|c| c.google.credentials.refresh_token = "key".into()),
        ),
        (
            "Theseus's own MCP server",
            Box::new(|c| c.mcp_server.key_secret = "key".into()),
        ),
        (
            "an attached server",
            Box::new(|c| {
                let s = json!({"url": "https://mcp.example.test", "auth_secret": "key"});
                let s = serde_json::from_value(s).unwrap();
                c.mcp.servers.insert("dock".into(), s);
            }),
        ),
        (
            "web search",
            Box::new(|c| c.tools.web.search_key_secret = "key".into()),
        ),
        ("voice", Box::new(|c| c.voice.key_secret = "key".into())),
        (
            "telemetry",
            Box::new(|c| c.telemetry.headers_secret = Some("key".into())),
        ),
    ];
    for (what, tweak) in cases {
        let o = rig_read(PRINTS, tweak);
        let r = &o.r;
        let (sid, status, text) = lend(&o).await;
        assert_eq!(status, ResultStatus::Ok, "{what}: {text}");
        assert!(r.asked().is_empty(), "{what}: {:?}", r.asked());
        assert_eq!(counted(&o), [VALUE.len().to_string()], "{what}");
        assert_eq!(r.file_text(), crate::config_change::tests::FILE);
        let told = notes(r);
        assert_eq!(told.len(), 1, "{what}: {told:?}");
        for part in [RUNS_ON_WORDS, SCRIPT, "\"Lantern key\"", VAR] {
            assert!(told[0].contains(part), "{what}: {part} in {}", told[0]);
        }
        let open = r.core.outbox.open_for(crate::outbox::OPERATOR_TARGET);
        let closed = open.iter().find_map(|a| {
            let said = crate::outbox::body_of(a)["closed"].as_str();
            said.map(str::to_string)
        });
        assert_eq!(
            closed.unwrap_or_default(),
            format!("a key was made ready for one run: \"Lantern key\", for {SCRIPT}"),
            "{what}: the line where notes fold"
        );
        assert!(!exits(r, &sid).contains(VALUE), "{what}: the value left");
    }
}

/// A session whose execution is a job's.
pub(super) fn job(r: &Rig) -> String {
    let sid = r.session();
    let rec: crate::session::SessionRecord = r.core.store.get_session(&sid).unwrap().unwrap();
    let authority = theseus_kernel::Authority {
        principal: "job".into(),
        ..Default::default()
    };
    let e = r
        .core
        .kernel
        .open_execution(&sid, rec.kind, authority, None, None)
        .unwrap();
    r.core
        .store
        .update_session(&sid, |rec: &mut crate::session::SessionRecord| {
            rec.execution_id = Some(e.id.clone());
            Ok(vec![])
        })
        .unwrap();
    sid
}

/// A value held at run time, and settings that cannot be read, are lent too: the note says that it
/// may be a key Theseus runs on.
#[tokio::test]
async fn an_unsure_key_is_lent_and_the_note_says_so() {
    let held = rig_once_with(OutsideMode::default(), COUNTS, |_| {});
    hold(&held, "mcp-oauth:lantern:access:1", VALUE);
    let unread = rig_once_with(OutsideMode::default(), COUNTS, |_| {});
    let file = unread.r.core.tools.config_change.file.clone().unwrap();
    std::fs::write(&file, "[github\n").unwrap();
    for o in [held, unread] {
        let (_, status, text) = lend(&o).await;
        assert_eq!(status, ResultStatus::Ok, "{text}");
        let told = notes(&o.r);
        assert!(told[0].contains("may be a key Theseus"), "{told:?}");
    }
}

//! `vault.use`'s run form for a key Theseus itself runs on: a model provider's or the judge's is
//! lent to one run with a note and no card, and every other keeps its card. What lends a key is
//! which settings read it, all of them; the wall and the ask after outside text are as for any
//! other item.

use serde_json::json;

use super::tests_once::{
    counted, exits, held, notes, proc, rig_once_with, run_call, script_run, Once, Tweak, COUNTS,
    PRINTS, RUNS_ON_WORDS, SCRIPT, VALUE, VAR,
};
use super::*;
use crate::config_change::tests::Rig;
use crate::content::OutsideMode;
use crate::node::ResultStatus;
use crate::secrets::look::tests::logged;
use crate::secrets::Secret;

/// The item the run form names, as a `[secrets]` reference.
pub(super) const ITEM: &str = "op://Harbor/Lantern key/credential";
pub(super) const ELSEWHERE: &str = "op://Dock/Other/credential";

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

/// The item was refused in the card's words, and nothing was held, told or given.
pub(super) async fn refused(o: &Once, what: &str) {
    let (_, status, text) = lend(o).await;
    assert_eq!(status, ResultStatus::Error, "{what}: {text}");
    assert!(text.contains(RUNS_ON_WORDS), "{what}: {text}");
    assert!(text.contains("`vault.use` with `name`"), "{what}: {text}");
    assert!(held(&o.r).is_empty(), "{what}");
    assert!(notes(&o.r).is_empty(), "{what}");
    assert_eq!(counted(o), ["0"], "{what}");
}

/// The main model's, a provider's and the judge's key: the next run has it, no card, and one note
/// that says it is a key Theseus runs on, that the program can spend on it, and which program,
/// item and variable. The value is in no exit, though the script prints it.
#[tokio::test]
async fn a_listed_key_is_lent_with_a_note_and_no_card() {
    let cases: Vec<(&str, Tweak)> = vec![
        (
            "the main model",
            Box::new(|c| c.model.api_key_secret = "key".into()),
        ),
        (
            "the provider `lighthouse`",
            Box::new(|c| provider(c, "key")),
        ),
        ("the judge", Box::new(|c| c.judge.key_secret = "key".into())),
    ];
    for (kind, tweak) in cases {
        let o = rig_read(PRINTS, tweak);
        let r = &o.r;
        let (sid, status, text) = lend(&o).await;
        assert_eq!(status, ResultStatus::Ok, "{kind}: {text}");
        assert!(r.asked().is_empty(), "{kind}: {:?}", r.asked());
        assert_eq!(counted(&o), [VALUE.len().to_string()], "{kind}");
        assert_eq!(r.file_text(), crate::config_change::tests::FILE);
        let told = notes(r);
        assert_eq!(told.len(), 1, "{kind}: {told:?}");
        for part in [
            RUNS_ON_WORDS,
            "can spend on it",
            kind,
            SCRIPT,
            "\"Lantern key\"",
            VAR,
        ] {
            assert!(told[0].contains(part), "{kind}: {part} in {}", told[0]);
        }
        assert_eq!(r.rows("secret.granted").len(), 1, "{kind}");
        let open = r.core.outbox.open_for(crate::outbox::OPERATOR_TARGET);
        let closed = open.iter().find_map(|a| {
            let said = crate::outbox::body_of(a)["closed"].as_str();
            said.map(str::to_string)
        });
        assert_eq!(
            closed.unwrap_or_default(),
            format!("a key was lent for one run: \"Lantern key\" ({kind}), to {SCRIPT}"),
            "{kind}: the line where notes fold"
        );
        assert!(!exits(r, &sid).contains(VALUE), "{kind}: the value left");
    }
}

/// The judge's key under its default name, which the printed settings may leave out.
#[tokio::test]
async fn the_judges_default_name_is_listed() {
    let o = rig_once_with(OutsideMode::default(), COUNTS, |c| {
        let name = c.judge.key_secret.clone();
        c.secrets.insert(name, ITEM.into());
    });
    let name = o.r.core.cfg.judge.key_secret.clone();
    hold(&o, &name, VALUE);
    let (_, status, text) = lend(&o).await;
    assert_eq!(status, ResultStatus::Ok, "{text}");
}

/// Every other kind of key keeps its card, though its value is the one held for it.
#[tokio::test]
async fn every_unlisted_kind_keeps_its_card() {
    let cases: Vec<(&str, Tweak)> = vec![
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
        refused(&rig_read(COUNTS, tweak), what).await;
    }
}

/// A key held at run time under a name no setting has is unknown, and so is one that is also the
/// main model's: the vault's own session among them.
#[tokio::test]
async fn a_value_held_at_run_time_keeps_its_card_though_a_listed_setting_reads_it() {
    for name in [
        "mcp-oauth:lantern:access:1",
        crate::secrets::OP_TOKEN_HANDLE,
    ] {
        let o = rig_read(COUNTS, |c| c.model.api_key_secret = "key".into());
        hold(&o, name, VALUE);
        refused(&o, name).await;
    }
}

/// An item, or a value, that a listed and an unlisted setting read is not lent: by one name, by
/// two names of one item, by two items of one value, and with a standing grant's or an attached
/// server's variable.
#[tokio::test]
async fn a_key_two_settings_read_is_lent_only_when_both_are_listed() {
    let model = |c: &mut crate::Config| c.model.api_key_secret = "key".into();
    let cases: Vec<(&str, Tweak)> = vec![
        (
            "one name",
            Box::new(move |c| {
                model(c);
                c.github.token_secret = "key".into();
            }),
        ),
        (
            "one item, two names",
            Box::new(move |c| {
                model(c);
                c.secrets
                    .insert("hub".into(), "op://harbor/lantern key/another".into());
                c.github.token_secret = "hub".into();
            }),
        ),
        (
            "one value, two items",
            Box::new(move |c| {
                model(c);
                c.secrets.insert("hub".into(), ELSEWHERE.into());
                c.github.token_secret = "hub".into();
            }),
        ),
        (
            "a program's standing grant",
            Box::new(move |c| {
                model(c);
                let g = crate::config::ProgramGrant {
                    env: [("TOKEN".to_string(), "key".to_string())].into(),
                    aws_account: None,
                };
                c.broker.programs.insert("lantern-cli".into(), g);
            }),
        ),
        (
            "an attached server's variable",
            Box::new(move |c| {
                model(c);
                let s = json!({"command": ["dock"], "env": {"TOKEN": "key"}});
                let s = serde_json::from_value(s).unwrap();
                c.mcp.servers.insert("dock".into(), s);
            }),
        ),
        (
            "a name nothing reads",
            Box::new(move |c| {
                model(c);
                c.secrets.insert("spare".into(), ITEM.into());
            }),
        ),
    ];
    for (what, tweak) in cases {
        let o = rig_read(COUNTS, tweak);
        if what == "one value, two items" {
            hold(&o, "hub", VALUE);
        }
        refused(&o, what).await;
    }
    let o = rig_read(COUNTS, move |c| {
        model(c);
        c.judge.key_secret = "key".into();
    });
    let (_, status, text) = lend(&o).await;
    assert_eq!(status, ResultStatus::Ok, "both listed: {text}");
}

/// The settings file as written counts beside the settings running: a key it gives to GitHub is
/// not lent, though no restart has read it yet.
#[tokio::test]
async fn an_unlisted_reader_only_the_file_names_keeps_the_card() {
    let o = rig_read(COUNTS, |c| c.model.api_key_secret = "key".into());
    let file = o.r.core.tools.config_change.file.clone().unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    let mut t: toml::Table = toml::from_str(&text).unwrap();
    let secrets = t
        .entry("secrets")
        .or_insert_with(|| toml::Table::new().into());
    let secrets = secrets.as_table_mut().unwrap();
    secrets.insert("hub".into(), ITEM.into());
    let github = t
        .entry("github")
        .or_insert_with(|| toml::Table::new().into());
    let github = github.as_table_mut().unwrap();
    github.insert("token_secret".into(), "hub".into());
    let text = toml::to_string(&t).unwrap();
    crate::Config::parse(&text).unwrap();
    std::fs::write(&file, text).unwrap();
    refused(&o, "the file").await;
}

/// Only the very value the listed setting reads is lent: another field of its item, or a key not
/// read yet, keeps the card.
#[tokio::test]
async fn another_field_of_the_item_keeps_the_card() {
    for held in [Some("ANOTHER-MADE-UP-VALUE"), None] {
        let o = rig_once_with(OutsideMode::default(), COUNTS, |c| {
            c.secrets
                .insert("key".into(), "op://Harbor/Lantern key/another".into());
            c.model.api_key_secret = "key".into();
        });
        if let Some(v) = held {
            hold(&o, "key", v);
        }
        refused(&o, "another field").await;
    }
}

/// After outside text a listed key is asked for first, before the vault is read; approved, it is
/// lent with its note.
#[tokio::test]
async fn after_outside_text_a_listed_key_is_asked_for_first() {
    for outside in [OutsideMode::Notify, OutsideMode::Ask] {
        let o = rig_once_with(outside, COUNTS, |c| {
            c.secrets.insert("key".into(), ITEM.into());
            c.model.api_key_secret = "key".into();
        });
        hold(&o, "key", VALUE);
        let r = &o.r;
        let sid = r.session();
        crate::tests_security::history_exchange(
            &r.core,
            "ses_guest_lantern",
            "turn_guest_lantern",
            ("discord:channel:77", "discord:7"),
            "a guest asks to run the lantern script",
        );
        let read = ("context_history", json!({"open": "turn_guest_lantern"}));
        let steps = vec![read, ("vault_use", run_call("./call_lantern.sh"))];
        r.steps(&sid, steps).await;
        let asks = r.asked();
        assert_eq!(asks.len(), 1, "{outside:?}: {asks:?}");
        assert_eq!(asks[0].tool, USE);
        assert!(logged(&o.vault).is_empty(), "{outside:?}: nothing read");
        assert!(notes(r).is_empty(), "{outside:?}");
        r.core
            .confirm_action(&asks[0].correlation_id, true, None, "cli")
            .unwrap();
        r.try_continue(&sid).await.unwrap();
        let (status, text) = r.result_of(&sid, "p2");
        assert_eq!(status, ResultStatus::Ok, "{outside:?}: {text}");
        assert!(notes(r)[0].contains(RUNS_ON_WORDS), "{:?}", notes(r));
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

/// A task, a job and a shared place are not lent a listed key: the wall is as for any item.
#[tokio::test]
async fn a_task_a_job_and_a_shared_place_are_lent_nothing() {
    let o = rig_read(COUNTS, |c| c.model.api_key_secret = "key".into());
    let r = &o.r;
    let parent = crate::config_change::tests_work_global::conversation(r).await;
    let task = crate::config_change::tests_work_global::task(r, &parent, "Chart the reef", None);
    for (who, sid) in [
        ("job", job(r)),
        ("task", task.session_id.clone()),
        ("shared", r.session_at("channel:2")),
    ] {
        r.turn_with("vault_use", &sid, run_call("./call_lantern.sh"))
            .await;
        if let Some(q) = r.asked().into_iter().find(|q| q.session_id == sid) {
            r.core
                .confirm_action(&q.correlation_id, true, None, "cli")
                .unwrap();
            r.try_continue(&sid).await.unwrap();
        }
        let (status, text) = r.result(&sid);
        assert_ne!(status, ResultStatus::Ok, "{who}: {text}");
    }
    assert!(logged(&o.vault).is_empty(), "the vault was not read");
    assert!(held(r).is_empty() && notes(r).is_empty());
}

/// A listed key is not lent to a shell, an interpreter or a program that starts others, named as
/// the program itself.
#[tokio::test]
async fn a_listed_key_is_not_lent_to_a_shell_or_a_wrapper() {
    for program in ["sh", "env"] {
        let o = rig_read(COUNTS, |c| c.model.api_key_secret = "key".into());
        let sid = o.r.session();
        let run = proc(json!([program, "-c", "true"]));
        o.r.steps(
            &sid,
            vec![("vault_use", run_call(program)), ("proc_run", run)],
        )
        .await;
        let (status, text) = o.r.result_of(&sid, "p1");
        assert_eq!(status, ResultStatus::Error, "{program}: {text}");
        assert!(text.contains("a shell, an interpreter"), "{text}");
        assert!(held(&o.r).is_empty() && notes(&o.r).is_empty());
    }
}

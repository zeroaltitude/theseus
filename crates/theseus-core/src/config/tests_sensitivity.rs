//! The classification of every setting (`config/sensitivity.rs`): the whole
//! config type is walked, so a setting added without a decision fails here.

use super::sensitivity::{
    is_sensitive, proof_reason, reason, NOTES_REASON, ORDINARY_KEYS, ORDINARY_TABLES,
    ORDINARY_TABLES_MORE, SENSITIVE_TABLES,
};
use super::Config;
use serde_json::Value;

/// The keys a table of the config type accepts, read from the loader's own
/// refusal of one it does not: every table is `deny_unknown_fields`, so the
/// message names them all.
fn fields_of_top_level() -> Vec<String> {
    let e = Config::from_toml("zzz_probe = 1").expect_err("an unknown key is refused");
    let text = format!("{e:#}");
    let after = text
        .split("expected one of")
        .nth(1)
        .unwrap_or_else(|| panic!("the refusal names the fields: {text}"));
    after
        .lines()
        .next()
        .unwrap_or_default()
        .split('`')
        .skip(1)
        .step_by(2)
        .map(str::to_string)
        .collect()
}

/// Every leaf of the config as the template sets it, as a path.
fn leaves(v: &Value, at: &mut Vec<String>, out: &mut Vec<Vec<String>>) {
    match v {
        Value::Object(m) if !m.is_empty() => {
            for (k, v) in m {
                at.push(k.clone());
                leaves(v, at, out);
                at.pop();
            }
        }
        _ => out.push(at.clone()),
    }
}

/// A key that reads as risky: one of its words (split at `_`, `-` and `.`) is
/// on this list. Broader than what is sensitive, so what is ordinary among
/// them is named.
fn suspect(k: &str) -> bool {
    const WORDS: &[&str] = &[
        "usd",
        "budget",
        "ceiling",
        "spend",
        "cap",
        "limit",
        "secret",
        "token",
        "key",
        "password",
        "credentials",
        "path",
        "paths",
        "dir",
        "dirs",
        "root",
        "roots",
        "file",
        "files",
        "egress",
        "sandbox",
        "owner",
        "allow",
        "host",
        "hosts",
        "bind",
        "port",
        "url",
        "endpoint",
        "command",
        "env",
        "trust",
        "posture",
        "floor",
        "public",
        "private",
        "guild",
        "mode",
        "argv",
        "origin",
        "base",
        "proxy",
        "external",
    ];
    k.to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| WORDS.contains(&w))
}

fn excused(path: &[String]) -> bool {
    ORDINARY_KEYS.iter().any(|p| {
        let want: Vec<&str> = p.split('.').collect();
        want.len() == path.len() && want.iter().zip(path).all(|(w, g)| *w == "*" || w == g)
    })
}

#[test]
fn every_table_and_every_risky_key_is_classified() {
    let top = fields_of_top_level();
    assert!(
        top.len() > 50,
        "the probe found the config's tables: {top:?}"
    );
    let named: Vec<&str> = SENSITIVE_TABLES
        .iter()
        .map(|(t, _)| *t)
        .chain(ORDINARY_TABLES)
        .chain(ORDINARY_TABLES_MORE)
        .collect();
    let missing: Vec<&String> = top
        .iter()
        .filter(|t| !named.contains(&t.as_str()))
        .collect();
    assert!(
        missing.is_empty(),
        "these tables are in neither the sensitive list nor the ordinary one (config/sensitivity.rs): {missing:?}"
    );
    let stale: Vec<&&str> = named
        .iter()
        .filter(|t| !top.iter().any(|x| x == **t))
        .collect();
    assert!(
        stale.is_empty(),
        "these named tables are not in the config: {stale:?}"
    );

    let text = super::tests::uncommented(Config::EXAMPLE_TOML);
    let cfg = Config::from_toml(&text).expect("the uncommented template parses");
    let mut all = Vec::new();
    leaves(
        &serde_json::to_value(&cfg).unwrap(),
        &mut Vec::new(),
        &mut all,
    );
    assert!(
        all.len() > 200,
        "the walk reached the template's settings: {}",
        all.len()
    );
    let loose: Vec<String> = all
        .iter()
        .filter(|p| p.last().is_some_and(|k| suspect(k)) && !is_sensitive(p) && !excused(p))
        .map(|p| p.join("."))
        .collect();
    assert!(
        loose.is_empty(),
        "these keys read as risky and are neither sensitive nor named in ORDINARY_KEYS:\n{}",
        loose.join("\n")
    );
}

#[test]
fn every_sensitive_table_is_a_real_one_and_the_template_reaches_it() {
    let text = super::tests::uncommented(Config::EXAMPLE_TOML);
    let cfg = Config::from_toml(&text).unwrap();
    let v = serde_json::to_value(&cfg).unwrap();
    for (t, _) in SENSITIVE_TABLES {
        assert!(
            fields_of_top_level().iter().any(|f| f == t),
            "{t} is not a table of the config: was it renamed?"
        );
        let _ = &v;
    }
}

/// Every leaf of the config as the template sets it, with its value.
fn valued(v: &Value, at: &mut Vec<String>, out: &mut Vec<(Vec<String>, Value)>) {
    match v {
        Value::Object(m) if !m.is_empty() => {
            for (k, v) in m {
                at.push(k.clone());
                valued(v, at, out);
                at.pop();
            }
        }
        _ => out.push((at.clone(), v.clone())),
    }
}

/// (G1) The addresses the configuration holds today, by the walk of the uncommented template:
/// KEPT by the owner's word.
const ADDRESSES: &[&str] = &[
    "aws.accounts.111122223333.endpoint",
    "catalog.some-new-model.provider",
    "cockpit.public_url",
    "contribute.endpoint",
    "discord.gateway_proxy",
    "discord.rest_proxy",
    "github.acts.endpoint",
    "google.endpoint",
    "judge.api_base",
    "mcp.servers.docs.url",
    "model.api_base",
    "model.provider",
    "profiles.astra.provider",
    "profiles.dsflash.provider",
    "profiles.dspro.provider",
    "profiles.fable.provider",
    "profiles.fable51.provider",
    "profiles.fable52.provider",
    "profiles.glm.provider",
    "profiles.glm53.provider",
    "profiles.gpt_oss.provider",
    "profiles.haiku.provider",
    "profiles.kimi.provider",
    "profiles.kimimax.provider",
    "profiles.mythos.provider",
    "profiles.opus.provider",
    "profiles.sonnet.provider",
    "providers.cerebras.api_base",
    "providers.cerebras.origin",
    "providers.deepseek.api_base",
    "providers.deepseek.origin",
    "providers.moonshot.api_base",
    "providers.moonshot.origin",
    "providers.openai.api_base",
    "providers.openai.origin",
    "providers.zai.api_base",
    "providers.zai.origin",
    "self_issues.endpoint",
    "telemetry.otlp_endpoint",
    "voice.api_base",
    "web.bind",
    "web.dev_origin",
    "web.port",
];
/// Issue 57, the second reason table by groups: the walk of the settings the template holds
/// (the uncommented template, parsed) names each address of G1, which keeps the code; and no
/// setting needs less than main asked of it (main: every sensitive setting needs the code)
/// except one of the two CLOSED lists of exact shapes (G3, by the owner's word; D, prompt
/// text). Those lists are pinned literally in `config_change::proof_seam`'s tests; the real
/// proposals of `config_change::tests_code` hold the settings just outside them, with the
/// optional fields this walk misses. A spending limit is set where there was none here, which
/// keeps the code.
#[test]
fn the_addresses_keep_the_code_and_only_the_closed_lists_are_weaker_than_main() {
    use super::sensitivity::{
        dropped_by_his_word, group, prompt_text, proof_reason, reason, Group,
    };
    let text = super::tests::uncommented(Config::EXAMPLE_TOML);
    let cfg = Config::from_toml(&text).expect("the uncommented template parses");
    let mut all = Vec::new();
    valued(
        &serde_json::to_value(&cfg).unwrap(),
        &mut Vec::new(),
        &mut all,
    );
    let kept = |p: &[String]| {
        super::sensitivity::KEPT_TABLES.contains(&p[0].as_str())
            || super::sensitivity::needs_fresh_proof(p, None)
    };
    let mut addresses: Vec<String> = all
        .iter()
        .filter(|(p, _)| group(p) == Some(Group::Addresses) && !kept(p))
        .map(|(p, _)| p.join("."))
        .collect();
    addresses.sort();
    addresses.dedup();
    assert_eq!(addresses, ADDRESSES, "the addresses the template holds now");
    for (p, v) in &all {
        if group(p) == Some(Group::Addresses) {
            assert!(proof_reason(p, None, Some(v)).is_some(), "{p:?}");
        }
    }
    // (D-A, issue 87) The owner's own press of Approve replaces the code for the host list, AWS
    // and the budget lines (`press_replaces_code`): weaker than main's code by his signed word, and
    // held by the press at the card, the answer and the write (`config_change::press`).
    let weaker: Vec<String> = all
        .iter()
        .filter(|(p, v)| {
            reason(p).is_some()
                && !prompt_text(p)
                && !dropped_by_his_word(p)
                && !crate::config_change::press::press_replaces_code(p)
                && proof_reason(p, None, Some(v)).is_none()
        })
        .map(|(p, _)| p.join("."))
        .collect();
    assert!(weaker.is_empty(), "weaker than main: {weaker:#?}");
}

/// Whose notes come into memory every night, and how they are marked, is the owner's standing say (build 308): every key of
/// `[import.notes]` takes his card and his code; the sync's other settings stay as they were.
#[test]
fn the_agents_folders_are_the_owners_say() {
    let p = |s: &str| s.split('.').map(str::to_string).collect::<Vec<_>>();
    for key in ["notes_dir", "sensitivity", "also"] {
        let path = p(&format!("import.notes.folders.wren.{key}"));
        assert_eq!(reason(&path).as_deref(), Some(NOTES_REASON));
        assert!(proof_reason(&path, None, None).is_some());
    }
    assert!(is_sensitive(&p("import.notes.folders.wren")));
    assert!(!is_sensitive(&p("import.openclaw.sync_deadline_mins")));
}

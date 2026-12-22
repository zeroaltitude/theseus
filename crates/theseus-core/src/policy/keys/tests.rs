//! A key Theseus was given is told and never asked; the floor's words say a
//! key from Theseus's own state (issue 116).
//!
//! Planted: `!self.is_key(p)` taken out of `ToolPolicy::floor`, every read of
//! the token file below is the floor's ask again (`a_given_key_is_told_and_never_asked`
//! reds at its first `assert!(!d.floor)`); `key_used` taken out of
//! `decide_with`, an `open` line reads the key silently (the notify assert reds).

use std::path::{Path, PathBuf};

use serde_json::Value;
use theseus_tools::{Access, Plan, Resource, Retry, Tool, ToolClass, ToolCtx};

use crate::policy::{Posture, ToolPolicy};

struct T(&'static str);
impl Tool for T {
    fn name(&self) -> &'static str {
        self.0
    }
    fn description(&self) -> &'static str {
        ""
    }
    fn input_schema(&self) -> Value {
        serde_json::json!({})
    }
    fn class(&self) -> ToolClass {
        ToolClass::Read
    }
    fn retry(&self) -> Retry {
        Retry::SafeToRepeat
    }
    fn plan(&self, _: &Value, _: &ToolCtx) -> Result<Plan, String> {
        Ok(Plan::default())
    }
}

/// A policy over `root`: its state dir's store on the floor, and the token
/// file in the state dir both on the floor's list (as `guarded.rs` names it)
/// and a key.
fn policy(root: &Path, enforcement: Posture) -> (ToolPolicy, PathBuf, PathBuf) {
    let state = root.join("state");
    let token = state.join("vault-token");
    let p = ToolPolicy {
        roots: vec![root.to_path_buf()],
        enforcement,
        tools: Default::default(),
        mcp: Default::default(),
        aws: Default::default(),
        confirmer: "operator".into(),
        floor_paths: vec![state.join("store"), token.clone()],
        own_text: vec![],
        keys: vec![token.clone()],
        prompt: Default::default(),
        private_addresses: Default::default(),
    };
    (p, state, token)
}

fn read(path: PathBuf) -> Plan {
    Plan {
        resources: vec![Resource {
            path,
            access: Access::Read,
        }],
        summary: "the call".into(),
        ..Default::default()
    }
}

/// The token file is a key: read at every enforcement it is told (a notice
/// at least), never the floor's ask, and its words name the key and not its
/// value. A copy kept beside it is the key too. An `approve` line still asks,
/// as that line asks for any read: the key is not why.
#[test]
fn a_given_key_is_told_and_never_asked() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    for enforcement in [Posture::Open, Posture::Notify] {
        let (p, state, token) = policy(&root, enforcement);
        for path in [token.clone(), state.join("vault-token.bak-1")] {
            let d = p.decide(&T("fs.read"), &read(path.clone()));
            assert!(!d.floor, "{path:?}: {}", d.reason);
            assert_eq!(d.posture, Posture::Notify, "{path:?}: {}", d.reason);
            assert!(d.reason.contains(super::LABEL), "{}", d.reason);
            let n = d.notify.expect("a notice");
            assert!(
                n.rule.contains("1Password service-account token"),
                "{}",
                n.rule
            );
            assert!(p.fails_open(&read(path.clone())), "{path:?}");
            assert!(p.key_of(&read(path.clone())).is_some(), "{path:?}");
            assert!(!p.decide(&T("fs.list"), &read(path)).floor);
        }
    }
    let (p, _, token) = policy(&root, Posture::Approve);
    let d = p.decide(&T("fs.read"), &read(token));
    assert_eq!(d.posture, Posture::Approve, "{}", d.reason);
    assert!(!d.floor, "the line asks, not the floor: {}", d.reason);
}

/// Theseus's own state is still the floor's, and its words say so: no
/// longer "or the 1Password token". A call given both a key and the state
/// is the floor's.
#[test]
fn theseuss_own_state_keeps_the_floor_and_says_it_is_the_state() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let (p, state, token) = policy(&root, Posture::Open);
    let d = p.decide(&T("fs.read"), &read(state.join("store/blobs")));
    assert!(d.floor, "{}", d.reason);
    // Which of the floor's two kinds held it is said too (issue 146): a floor path not on the own-text list
    // is a secret.
    assert!(
        d.reason.ends_with(&format!(
            "is Theseus's own state, {})",
            crate::policy::SECRET_WORDS
        )),
        "{}",
        d.reason
    );
    assert!(!d.reason.contains("1Password"), "{}", d.reason);
    assert!(p.key_of(&read(state.join("store"))).is_none());
    let mut both = read(token);
    both.resources.push(Resource {
        path: state.join("store/x"),
        access: Access::Read,
    });
    assert!(p.decide(&T("fs.read"), &both).floor);
}

/// The 1Password CLI's own sign-in is no key Theseus was given: it keeps the
/// floor, in words that say what it is.
#[test]
fn the_cli_sign_in_keeps_the_floor_in_its_own_words() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let op = root.join("home/.config/op");
    let (mut p, _, _) = policy(&root, Posture::Open);
    p.floor_paths.push(op.clone());
    let d = p.decide(&T("fs.read"), &read(op.join("config")));
    assert!(d.floor, "{}", d.reason);
    assert!(
        d.reason
            .contains("is the 1Password CLI's own sign-in, not a key Theseus was given)"),
        "{}",
        d.reason
    );
    assert_eq!(
        super::floor_words(Path::new("/x/.config/opx")),
        crate::policy::FLOOR_STATE
    );
}

/// No key moves anything else off the floor (review r1, B1): a key named so
/// that the bindings file reads as its copy, a key named as a directory, and
/// a key inside the store leave the bindings file, what is under the
/// directory and the store on the floor. An MCP argument naming the key
/// whole is the key; one naming the state is the floor.
#[test]
fn a_key_moves_nothing_else_off_the_floor() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let state = root.join("state");
    let bindings = state.join("bindings.toml");
    std::fs::create_dir_all(state.join("store/blobs")).unwrap();
    for key in [
        state.join("bindings"),
        bindings.clone(),
        state.join("store"),
        state.join("store/vault-token"),
    ] {
        let p = ToolPolicy {
            roots: vec![root.clone()],
            enforcement: Posture::Open,
            tools: Default::default(),
            mcp: Default::default(),
            aws: Default::default(),
            confirmer: "operator".into(),
            floor_paths: vec![state.join("store"), bindings.clone(), key.clone()],
            own_text: vec![],
            keys: vec![key.clone()],
            prompt: Default::default(),
            private_addresses: Default::default(),
        };
        for held in [bindings.clone(), state.join("store/blobs/b1")] {
            let d = p.decide(&T("fs.read"), &read(held.clone()));
            assert!(d.floor, "key {key:?}: {held:?}: {}", d.reason);
        }
        let mcp = |s: &Path| Plan {
            summary: "mcp:files/read".into(),
            lines: vec![s.display().to_string()],
            ..Default::default()
        };
        assert!(p.decide(&T("mcp:files/read"), &mcp(&bindings)).floor);
        let d = p.decide(&T("mcp:files/read"), &mcp(&key));
        assert_eq!(
            d.floor,
            key.starts_with(state.join("store")) || key == bindings,
            "{key:?}: {}",
            d.reason
        );
    }
}

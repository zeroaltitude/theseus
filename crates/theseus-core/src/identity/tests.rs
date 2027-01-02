//! The identity (372): one key for a folder and a machine, never mended in silence, in no answer, row or store; and a
//! signature that counts only whole and only for its use. The start of a real daemon: `theseusd/tests/identity.rs`.

use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;

use serde_json::json;

use super::*;
use crate::provider::FakeProvider;

fn ready(s: Stand) -> Box<Identity> {
    match s {
        Stand::Ready(i) => i,
        Stand::Broken(why) | Stand::None(why) => panic!("{why}"),
    }
}

fn broken(s: Stand) -> String {
    match s {
        Stand::Broken(why) => why,
        _ => panic!("it was taken"),
    }
}

fn machine(id: Option<&str>, board: Option<&str>) -> Machine {
    Machine {
        id: id.map(str::to_string),
        board: board.map(str::to_string),
    }
}

fn here() -> Machine {
    machine(Some("here"), None)
}

fn mode(p: &Path) -> u32 {
    fs::metadata(p).unwrap().permissions().mode() & 0o777
}

fn chmod(p: &Path, mode: u32) {
    fs::set_permissions(p, fs::Permissions::from_mode(mode)).unwrap();
}

/// A key is made once, for this user alone, and every later start has the same one; eight starts at once make one.
#[test]
fn a_folder_has_one_key_from_its_first_start_on() {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().join("id");
    let ids: Vec<String> = std::thread::scope(|s| {
        let all: Vec<_> = (0..8)
            .map(|_| s.spawn(|| ready(open(&dir, here())).id()))
            .collect();
        all.into_iter().map(|h| h.join().unwrap()).collect()
    });
    assert!(ids.iter().all(|i| *i == ids[0]), "{ids:?}");
    assert!(ids[0].starts_with("ed25519+ml-dsa-87:"), "{}", ids[0]);
    assert_eq!((mode(&dir), mode(&dir.join(FILE))), (0o700, 0o600));
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1, "nothing beside it");
    let other = ready(open(&t.path().join("other"), here()));
    assert_ne!(other.id(), ids[0]);
    assert_eq!(other.groups().replace(' ', ""), other.id()[18..]);
}

/// On another machine the key that came along is set aside, unused, and a new one made; where a machine has no id it is used,
/// and said to be unbound.
#[test]
fn a_key_from_another_machine_is_set_aside() {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().join("id");
    let first = ready(open(&dir, here()));
    assert!(first.bound && !first.moved);
    let there = ready(open(&dir, machine(Some("there"), None)));
    assert!(there.moved && there.id() != first.id());
    let aside: Vec<String> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.starts_with("set-aside-"))
        .collect();
    assert_eq!(aside.len(), 1);
    assert_eq!(mode(&dir.join(&aside[0])), 0o600);
    let again = ready(open(&dir, machine(Some("there"), None)));
    assert!(!again.moved && again.id() == there.id());
}

/// An id that cannot be read at one start takes no key away: it goes on, and says that it is not sure of the machine. Only an
/// id that both have and that differs is another machine; and a key put back by hand on its own machine is used again.
#[test]
fn an_id_that_cannot_be_read_takes_no_key_away() {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().join("id");
    let both = machine(Some("here"), Some("i-1"));
    let first = ready(open(&dir, both.clone()));
    assert!(first.bound);
    for (id, board) in [(None, Some("i-1")), (Some("here"), None), (None, None)] {
        let i = ready(open(&dir, machine(id, board)));
        assert_eq!((i.id(), i.moved, i.bound), (first.id(), false, false));
    }
    assert!(ready(open(&dir, both.clone())).bound);
    let moved = ready(open(&dir, machine(Some("here"), Some("i-2"))));
    assert!(moved.moved);
    let aside = fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path());
    let aside = aside.filter(|p| !p.ends_with(FILE)).collect::<Vec<_>>();
    fs::rename(&aside[0], dir.join(FILE)).unwrap();
    let back = ready(open(&dir, both));
    assert_eq!((back.id(), back.moved), (first.id(), false));
    assert!(!ready(open(&t.path().join("loose"), machine(None, None))).bound);
}

/// Every key of the folder is held, also one that is set aside, refused for its rights, or in a file that is cut short. What
/// prints one is written down without it, by a turn, by the kernel and in a kept text, whatever its form; other words stay;
/// and the owner is told once, at no later start again.
#[tokio::test]
async fn a_key_of_the_folder_is_held_and_in_no_record() {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().join("state-identity");
    drop(ready(open(&dir, here())));
    drop(ready(open(&dir, machine(Some("there"), None))));
    let seeds = seeds_in(&dir);
    assert_eq!(seeds.len(), 4);
    let key = fs::read_to_string(dir.join(FILE)).unwrap();
    let own: serde_json::Value = serde_json::from_str(&key).unwrap();
    let cut = key.find(own["keys"][0]["seed"].as_str().unwrap()).unwrap() + 30;
    fs::write(dir.join("half.json"), &key[..cut]).unwrap();
    chmod(&dir.join(FILE), 0o644);
    for start in 0..2 {
        let c = core(t.path());
        c.take_identity(open(&dir, here()));
        assert_eq!(c.identity_health().unwrap().state, "broken");
        let all = seeds.join(" and ");
        let bare: Vec<&str> = seeds.iter().map(|s| s.trim_end_matches('=')).collect();
        let raw = |s: &String| hex::encode(B64.decode(s).unwrap());
        let digits: Vec<String> = seeds.iter().map(raw).collect();
        let printed = [
            all.clone(),
            B64.encode(&all),
            json!({ "in": json!({ "a string": all }).to_string() }).to_string(),
            key[..cut].to_string(),
            // `grep -ow`, `xxd -p`, and one line of digits.
            bare.join(" "),
            digits
                .iter()
                .map(|d| format!("{}\n{}", &d[..60], &d[60..]))
                .collect(),
            digits.join("\n").to_uppercase(),
        ];
        let masked = crate::scrub::Scrubber::from_board(c.secrets.clone());
        for (n, text) in printed.iter().enumerate() {
            let out = masked.scrub(text).0;
            assert!(!seeds.iter().any(|s| out.contains(&s[..30])), "{n}: {out}");
            let low = out.to_lowercase();
            assert!(!digits.iter().any(|d| low.contains(&d[..40])), "{n}: {out}");
            let row = json!({ "said": text, "beside": "a word that stays" });
            let rec = || NewRecord::json(kinds::META, Some(&format!("t.{n}")), &row).unwrap();
            c.store.append(&[rec()]).unwrap();
            let read = c.store.get_meta::<serde_json::Value>(&format!("t.{n}"));
            let read = read.unwrap().unwrap();
            assert_eq!(read["beside"], "a word that stays");
            assert!(read["said"]
                .as_str()
                .unwrap()
                .contains("[redacted:identity-key-"));
            c.store.shared().append(&[rec()]).unwrap();
        }
        let upper: Vec<String> = digits.iter().map(|d| d.to_uppercase()).collect();
        let long = seeds.iter().chain(&digits).chain(&upper);
        let words: Vec<&[u8]> = long.map(|s| &s.as_bytes()[..30]).collect();
        let coded = B64.encode(&all);
        assert_eq!(walk(&t.path().join("state"), &words), 0);
        assert_eq!(
            walk(&t.path().join("state"), &[&coded.as_bytes()[20..50]]),
            0
        );
        let alerts = || {
            let open = c.outbox.open_for(crate::outbox::OPERATOR_TARGET);
            let of = |a| crate::outbox::body_of(a)["text"].to_string();
            open.iter()
                .map(of)
                .filter(|t| t.contains("printed the private key"))
                .count()
        };
        for _ in 0..200 {
            if alerts() > 0 && start == 0 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(2)).await;
        }
        assert_eq!(alerts(), 1, "start {start}");
    }
}

/// What others could read, what is a link, and what does not hold the key it names is said and not used, and stays as it is.
#[test]
fn a_key_that_cannot_be_trusted_is_said_and_never_replaced() {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().join("id");
    let id = ready(open(&dir, here())).id();
    let file = dir.join(FILE);
    let whole = fs::read_to_string(&file).unwrap();
    chmod(&file, 0o644);
    let why = broken(open(&dir, here()));
    assert!(
        why.contains("others may read") && why.contains("mode 644"),
        "{why}"
    );
    chmod(&file, 0o600);
    chmod(&dir, 0o755);
    assert!(broken(open(&dir, here())).contains("others may read"));
    chmod(&dir, 0o700);
    let mut changed: serde_json::Value = serde_json::from_str(&whole).unwrap();
    changed["keys"][1]["seed"] = json!(B64.encode([7u8; 32]));
    for (text, says) in [
        ("", "is not whole"),
        (&whole[..whole.len() / 2], "is not whole"),
        (&changed.to_string(), "does not hold the key it names"),
        (
            &whole.replace("ml-dsa-87\"", "ml-dsa-99\""),
            "does not know",
        ),
    ] {
        fs::write(&file, text).unwrap();
        let why = broken(open(&dir, here()));
        assert!(why.contains(says), "{why}");
        assert!(!why.contains("seed"), "{why}");
        assert_eq!(fs::read_to_string(&file).unwrap(), text, "left as it is");
    }
    fs::write(&file, &whole).unwrap();
    assert_eq!(ready(open(&dir, here())).id(), id);
    fs::rename(&file, t.path().join("k")).unwrap();
    std::os::unix::fs::symlink(t.path().join("k"), &file).unwrap();
    assert!(broken(open(&dir, here())).contains("is a link"));
}

/// A signature counts when both halves hold, over the same bytes: each alone is none.
#[test]
fn a_signature_counts_only_whole() {
    let t = tempfile::tempdir().unwrap();
    let i = ready(open(&t.path().join("id"), here()));
    let [a, b] = i.pair.sign(b"bytes").unwrap();
    let public = i.pair.public();
    assert!(pair::holds(public, b"bytes", [&a, &b]));
    assert!(!pair::holds(public, b"other", [&a, &b]));
    for n in 0..2 {
        let mut both = [a.clone(), b.clone()];
        both[n][9] ^= 1;
        assert!(!pair::holds(public, b"bytes", [&both[0], &both[1]]), "{n}");
        both[n].clear();
        assert!(!pair::holds(public, b"bytes", [&both[0], &both[1]]), "{n}");
    }
    let j = ready(open(&t.path().join("other"), here()));
    assert!(!pair::holds(j.pair.public(), b"bytes", [&a, &b]));
}

/// The key has its own folder beside the state folder, and in it none is made: every copy of the state would have it.
#[test]
fn the_key_is_never_in_the_state_folder() {
    let t = tempfile::tempdir().unwrap();
    let state = t.path().join("state");
    fs::create_dir_all(&state).unwrap();
    let mut cfg = crate::Config::example();
    cfg.server.state_dir = state.to_string_lossy().into_owned();
    ready(start(&cfg));
    assert!(t.path().join("state-identity").join(FILE).is_file());
    cfg.server.identity_dir = Some(state.join("who").to_string_lossy().into_owned());
    assert!(broken(start(&cfg)).contains("in the state folder"));
    assert_eq!(fs::read_dir(&state).unwrap().count(), 0);
}

/// The same key can serve as a TLS server's own later: rustls, as the tree has it, signs with it, and the public half that
/// this identity shows holds that signature.
#[test]
fn rustls_signs_with_the_first_key() {
    use aws_lc_rs::signature::{Ed25519KeyPair, UnparsedPublicKey, ED25519};
    use rustls::{pki_types::PrivatePkcs8KeyDer, SignatureScheme};
    let t = tempfile::tempdir().unwrap();
    let i = ready(open(&t.path().join("id"), here()));
    let [seed, _] = i.pair.seeds().unwrap();
    let key = Ed25519KeyPair::from_seed_unchecked(&seed).unwrap();
    let der = key.to_pkcs8v1().unwrap();
    let key = rustls::crypto::ring::sign::any_eddsa_type(&PrivatePkcs8KeyDer::from(der.as_ref()))
        .unwrap();
    let signer = key.choose_scheme(&[SignatureScheme::ED25519]).unwrap();
    let signed = signer.sign(b"a handshake").unwrap();
    UnparsedPublicKey::new(&ED25519, i.pair.public()[0])
        .verify(b"a handshake", &signed)
        .unwrap();
}

fn core(dir: &Path) -> Arc<Core> {
    called(dir, None)
}

fn called(dir: &Path, name: Option<&str>) -> Arc<Core> {
    let mut cfg = crate::Config::example();
    cfg.server.name = name.map(String::from);
    cfg.server.state_dir = dir.join("state").to_string_lossy().into_owned();
    fs::create_dir_all(dir.join("state")).unwrap();
    let store = crate::store::Store::open(&dir.join("state/store")).unwrap();
    let model = Arc::new(FakeProvider::default());
    Core::build(crate::rpc::Parts::for_tests(cfg, model, store)).unwrap()
}

fn told(c: &Core) -> Vec<String> {
    (c.outbox.open_for(crate::outbox::OPERATOR_TARGET).iter())
        .map(|a| {
            crate::outbox::body_of(a)["text"]
                .as_str()
                .unwrap_or_default()
                .to_string()
        })
        .filter(|t| t.contains("new identity"))
        .collect()
}

/// A state's first identity is a row and no word; another one is a row that names the one before, and one word to the owner,
/// at that start alone. What goes out is the public half: no answer, row or file of the state holds a seed.
#[tokio::test]
async fn a_state_knows_its_identity_and_says_once_when_it_is_another() {
    let t = tempfile::tempdir().unwrap();
    let key = |n: &str| open(&t.path().join(n), here());
    let (one, two) = (ready(key("one")).id(), ready(key("two")).id());
    for (name, origin, before, words) in [
        ("one", "first", None, 0),
        ("one", "first", None, 0),
        ("two", "restored", Some(&one), 1),
        ("two", "restored", Some(&one), 1),
    ] {
        let c = core(t.path());
        c.take_identity(key(name));
        let g = c.identity_get();
        let id = if name == "one" { &one } else { &two };
        assert_eq!((&g.identity.id, g.identity.origin.as_str()), (id, origin));
        assert_eq!(g.identity.before.as_ref(), before);
        assert_eq!(told(&c).len(), words, "{name}: {:?}", told(&c));
        assert!(g.keys[0]
            .ssh
            .as_ref()
            .unwrap()
            .starts_with("ssh-ed25519 AAAA"));
        assert_eq!(B64.decode(&g.keys[1].public).unwrap().len(), 2592);
        let p = c
            .identity_prove(IdentityProveParams {
                nonce: "0123456789abcdef".into(),
            })
            .unwrap();
        let said = json!([g, p, c.health()]).to_string();
        for seed in ready(key(name)).pair.seeds().unwrap() {
            assert!(!said.contains(&B64.encode(&*seed)) && !said.contains(&hex::encode(&*seed)));
            let in_state = walk(
                &t.path().join("state"),
                &[&*seed, B64.encode(&*seed).as_bytes()],
            );
            assert_eq!(in_state, 0, "the state holds a seed");
        }
    }
    let rows = core(t.path())
        .store
        .ledger_tail::<crate::ledger::LedgerRow>(50)
        .unwrap();
    let set: Vec<_> = rows
        .iter()
        .filter(|(_, r)| r.kind == "identity.set")
        .map(|(_, r)| r.data.clone())
        .collect();
    assert_eq!(set.len(), 2, "{set:?}");
    assert_eq!(
        set[1],
        json!({"id": two, "origin": "restored", "before": one})
    );
}

/// The files below `dir` that hold one of `words`.
fn walk(dir: &Path, words: &[&[u8]]) -> usize {
    let mut found = 0;
    for e in fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
        found += match e.is_dir() {
            true => walk(&e, words),
            false => {
                let b = fs::read(&e).unwrap_or_default();
                usize::from(words.iter().any(|w| b.windows(w.len()).any(|x| x == *w)))
            }
        };
    }
    found
}

/// The word to prove on is the caller's own random one: neither short, nor long, nor a text. Without a key nothing is proven.
#[tokio::test]
async fn a_proof_takes_a_random_word_and_no_text() {
    let t = tempfile::tempdir().unwrap();
    let c = core(t.path());
    let prove = |n: &str| c.identity_prove(IdentityProveParams { nonce: n.into() });
    assert!(prove("0123456789abcdef").is_err(), "no identity yet");
    c.take_identity(open(&t.path().join("id"), here()));
    for bad in [
        "",
        "0123456789abcde",
        "I owe you a boat, truly.",
        "0123456789abcdef\n",
        &"a".repeat(129),
    ] {
        assert!(prove(bad).is_err(), "{bad:?}");
    }
    let p = prove("0123456789abcdef").unwrap();
    assert_eq!(p.namespace, "identity-prove@theseus");
    assert_eq!(
        p.signatures
            .iter()
            .map(|s| s.algorithm.as_str())
            .collect::<Vec<_>>(),
        pair::NAMES
    );
    assert!(p.signatures[0].ssh.is_some() && p.signatures[1].ssh.is_none());
    // A proof on one word is none on another.
    let of = |n: usize| B64.decode(&p.signatures[n].signature).unwrap();
    let held = &c.identity.get().unwrap().identity.as_ref().unwrap();
    let (again, _) = held.sign(Purpose::Prove, b"0123456789abcdee").unwrap();
    assert_ne!(again[0], of(0));
}

/// No tool takes the key's folder, a file in it or a copy beside it, whatever way the path is written; and every mask and
/// walk leaves it out.
#[tokio::test]
async fn the_folder_is_closed_to_every_tool() {
    let t = tempfile::tempdir().unwrap();
    let c = core(t.path());
    let dir = super::dir(&c.cfg);
    assert_eq!(dir, t.path().canonicalize().unwrap().join("state-identity"));
    drop(open(&dir, here()));
    std::os::unix::fs::symlink(&dir, t.path().join("link")).unwrap();
    let says = |p: PathBuf| refuses(&c.tools.identity, [p].iter());
    for p in [
        "state-identity",
        "state-identity/key.json",
        "state/../state-identity/key.json",
        "link/key.json",
    ] {
        assert!(says(t.path().join(p)).is_some(), "{p}");
    }
    for p in ["state", "state-identity-notes.md", "elsewhere"] {
        assert!(says(t.path().join(p)).is_none(), "{p}");
    }
    assert!(c.tools.sandbox.mask().hide.contains(&dir));
    assert!(crate::toolrun::floor_paths(&c.cfg).contains(&dir));
    let mut cfg = (*c.cfg).clone();
    cfg.server.identity_dir = Some("/srv/who".into());
    assert_eq!(super::dir(&cfg), PathBuf::from("/srv/who"));
}

/// Health and `identity.get` say what the server is called, and why it can't be paired by that name (375).
#[tokio::test]
async fn the_name_is_said_with_the_identity() {
    let dir = tempfile::tempdir().unwrap();
    for (name, lacks) in [
        (None, Some("no name of its own")),
        (Some("Halcyon"), None),
        (Some("Theseus"), Some("kept for one server")),
    ] {
        let at = dir.path().join(name.unwrap_or("none"));
        fs::create_dir_all(&at).unwrap();
        let core = called(&at, name);
        core.take_identity(open(&at.join("who"), here()));
        let said = core.identity_get().identity;
        assert_eq!(said.name.as_deref(), name);
        match (lacks, &said.name_lacks) {
            (None, None) => {}
            (Some(want), Some(why)) => assert!(why.contains(want), "{why}"),
            other => panic!("{other:?}"),
        }
    }
}

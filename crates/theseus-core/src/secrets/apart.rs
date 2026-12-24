//! The one secret that is handed to nothing: the key Theseus contributes with (issue 160). Everything that reads a
//! secret reads the board, a program's grant, an attached server, a web tool and the daemon's own helpers alike, so it
//! is kept apart there, under its own name too: only [`SecretBoard::own_key`] hands it out. A name, or a reference
//! written another way, can read the same value: the values are compared. What is withheld is still masked everywhere.
//!
//! [`SecretBoard::own_key`]: super::SecretBoard::own_key

use std::collections::{BTreeMap, BTreeSet};

use super::{Secret, SecretState};

/// Why a value is not handed out.
const OWN: &str = "it is the key Theseus contributes with, which is handed to nothing else";
const IS_IT: &str = "it reads the key Theseus contributes with, which is handed to nothing else";
const NOT_TOLD: &str =
    "it may read the key Theseus contributes with, which could not be read, so it is not handed \
                        out until the two can be told apart";

pub(super) struct Apart {
    /// The key's own name.
    pub(super) name: String,
    /// The names whose reference may read the same value: they wait until the key is read and compared.
    alike: BTreeSet<String>,
}

impl Apart {
    pub(super) fn new(name: &str, alike: BTreeSet<String>) -> Self {
        Self {
            name: name.into(),
            alike,
        }
    }

    /// Withhold every value in `m` that is, holds or may be the key, and give back what is told apart from it.
    pub(super) fn judge(&self, m: &mut BTreeMap<String, SecretState>) {
        let Some(key) = m.get(&self.name).cloned() else {
            return;
        };
        for (n, s) in m.iter_mut() {
            let Some(value) = s.value().cloned() else {
                continue;
            };
            let why = match (n == &self.name, key.value(), &key) {
                (true, ..) => Some(Some(OWN)),
                (_, Some(k), _) => holds(&value, k).then_some(Some(IS_IT)),
                _ if !self.alike.contains(n) => None,
                (.., SecretState::Failed(_)) => Some(Some(NOT_TOLD)),
                _ => Some(None),
            };
            *s = match why {
                Some(why) => SecretState::Withheld { value, why },
                None => SecretState::Ready(value),
            };
        }
    }

    /// Why `v`, read from the vault for one use, is not used: it is, or holds, the key; or the key was not read, and
    /// nobody can say.
    pub(super) fn refuses(
        &self,
        m: &BTreeMap<String, SecretState>,
        v: &Secret,
    ) -> Option<&'static str> {
        match m.get(&self.name)?.value() {
            Some(k) => holds(v, k).then_some(
                "this item holds the key Theseus contributes with, which is handed to nothing else",
            ),
            None => Some(
                "the key Theseus contributes with has not been read, so nobody can say whether this item holds it: \
                 ask again once it has (`theseus health` says how the secrets are)",
            ),
        }
    }
}

fn holds(v: &Secret, key: &Secret) -> bool {
    let key = key.expose().trim();
    !key.is_empty() && v.expose().contains(key)
}

/// Whether two entries of `[secrets]` may read one value: the same words, or one item of the vault. A vault and an item
/// go by a title in any case, or by an id, which says nothing about the title.
pub fn may_read_one(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let (Ok(a), Ok(b)) = (super::SecretRef::parse(a), super::SecretRef::parse(b)) else {
        return false;
    };
    let id = |s: &str| s.len() == 26 && s.bytes().all(|c| c.is_ascii_alphanumeric());
    let one = |a: &str, b: &str| {
        let (a, b) = (a.trim(), b.trim());
        id(a) || id(b) || a.to_lowercase() == b.to_lowercase()
    };
    one(&a.vault, &b.vault) && one(&a.item, &b.item)
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::super::SecretBoard;
    use super::*;

    const KEY: &str = "made-up-key-1";

    fn board(others: &[&str]) -> std::sync::Arc<SecretBoard> {
        let names = ["ours", "alias", "note", "other"].map(str::to_string);
        let b = SecretBoard::new(names, Instant::now());
        b.keep_apart("ours", others.iter().map(|s| s.to_string()).collect());
        b
    }

    fn round(b: &SecretBoard, r: &[(&str, Result<&str, &str>)]) {
        let r = r.iter().map(|(n, v)| {
            let v = v.map(|v| Secret::new(v.into())).map_err(str::to_string);
            (n.to_string(), v)
        });
        b.publish(r.collect(), "test");
    }

    fn says(b: &SecretBoard, n: &str) -> String {
        match b.states().get(n) {
            Some(SecretState::Ready(v)) => v.expose().to_string(),
            Some(SecretState::Failed(e)) => e.clone(),
            Some(SecretState::Resolving | SecretState::Withheld { why: None, .. }) => {
                "resolving".into()
            }
            Some(SecretState::Withheld { why: Some(e), .. }) => e.to_string(),
            None => "none".into(),
        }
    }

    #[test]
    fn the_key_is_read_by_its_own_name_and_by_no_other() {
        let b = board(&["alias", "note"]);
        let note = format!("a note\nkey: {KEY}\n");
        round(
            &b,
            &[
                ("ours", Ok(KEY)),
                ("alias", Ok(KEY)),
                ("note", Ok(&note)),
                ("other", Ok("another-2")),
            ],
        );
        assert_eq!(
            (says(&b, "ours"), says(&b, "other")),
            (OWN.into(), "another-2".into())
        );
        assert_eq!(
            (says(&b, "alias"), says(&b, "note")),
            (IS_IT.into(), IS_IT.into())
        );
        // By its own name it is Theseus's to use, and no reader's.
        assert_eq!(b.own_key_now().unwrap().expose(), KEY);
        assert!(b.get("ours").is_none() && b.get("alias").is_none());
        // Withheld is not forgotten: every value read is masked in what leaves.
        let mask = crate::scrub::Scrubber::from_board(b.clone());
        let (out, n) = mask.scrub(&format!("ours {KEY}, other another-2"));
        assert!(n == 2 && !out.contains(KEY), "{out}");
        // A value held for one run is judged the same, and so is every later change.
        b.hold("vault-use:1", Secret::new(note));
        assert_eq!(says(&b, "vault-use:1"), IS_IT);
        round(&b, &[("ours", Ok("made-up-key-2"))]);
        assert_eq!(says(&b, "alias"), KEY);
        round(&b, &[("alias", Ok("made-up-key-2"))]);
        assert_eq!(says(&b, "alias"), IS_IT);
    }

    /// A key that failed or is still being read cannot be compared: what may be the same waits, and the rest does not.
    #[test]
    fn what_may_be_the_key_waits_until_the_key_is_read() {
        let b = board(&["alias"]);
        round(&b, &[("alias", Ok(KEY)), ("other", Ok("another-2"))]);
        assert_eq!(
            (says(&b, "alias"), says(&b, "other")),
            ("resolving".into(), "another-2".into())
        );
        round(
            &b,
            &[("ours", Err("timed out")), ("note", Err("timed out"))],
        );
        assert_eq!(says(&b, "alias"), NOT_TOLD);
        let mask = crate::scrub::Scrubber::from_board(b.clone());
        assert_eq!(mask.scrub(KEY).1, 1, "a value that waits is masked too");
        assert!(b.apart_refuses(&Secret::new("x".into())).is_some());
        round(&b, &[("ours", Ok(KEY))]);
        assert_eq!(says(&b, "alias"), IS_IT);
        assert!(b.apart_refuses(&Secret::new("x".into())).is_none());
        assert!(b.apart_refuses(&Secret::new(format!("a {KEY}"))).is_some());
        // What turns out to be another value is handed out as ever.
        round(&b, &[("alias", Ok("another-3"))]);
        assert_eq!(says(&b, "alias"), "another-3");
    }

    #[test]
    fn a_title_goes_in_any_case_and_an_id_says_nothing() {
        let a = "op://Harbor/Theseus GitHub/credential";
        for b in [
            a,
            "op://harbor/theseus github/token",
            "op://Harbor/abcdefghijklmnopqrstuvwxy2/credential",
        ] {
            assert!(may_read_one(a, b), "{b}");
        }
        for b in [
            "op://Harbor/Lantern/credential",
            "op://Pier/Theseus GitHub/x",
            "file:/k",
            "env:K",
        ] {
            assert!(!may_read_one(a, b), "{b}");
        }
    }
}

//! The one secret that is handed to nothing: the key Theseus contributes with (issue 160). Whatever uses a secret asks
//! the board for it, a program's grant, an attached server, a web tool and the daemon's own helpers alike, so it is kept
//! apart there, under its own name too: only [`SecretBoard::own_key`] hands it out. A name, or a reference written
//! another way, can read the same value: the values are compared. What is withheld is still masked everywhere.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use super::{Secret, SecretBoard, SecretState};

/// Why a value is not handed out.
const OWN: &str = "it is the key Theseus contributes with, which is handed to nothing else";
const IS_IT: &str = "it reads the key Theseus contributes with, which is handed to nothing else";

/// What a reader says after a secret's reason `why`: `again`, or, where no later read changes it, what does.
pub fn then(why: &str, again: &'static str) -> &'static str {
    match why == OWN || why == IS_IT {
        true => "its [secrets] entry must name a secret of its own",
        false => again,
    }
}
const NOT_TOLD: &str =
    "it may read the key Theseus contributes with, which could not be read, so it is not handed \
                        out until the two can be told apart";

pub(super) struct Apart {
    /// The key's own name.
    name: String,
    /// The names whose reference may read the same value: they wait until the key is read and compared.
    alike: BTreeSet<String>,
}

impl Apart {
    pub(super) fn is(&self, name: &str) -> bool {
        self.name == name
    }

    /// Where `name` stands for whoever would use it, when that is not where it stands: its value is, holds or may be
    /// the key.
    pub(super) fn withholds(
        &self,
        m: &BTreeMap<String, SecretState>,
        name: &str,
    ) -> Option<SecretState> {
        let SecretState::Ready(value) = m.get(name)? else {
            return None;
        };
        let failed = |why: &str| SecretState::Failed(why.into());
        if self.is(name) {
            return Some(failed(OWN));
        }
        match m.get(&self.name)? {
            SecretState::Ready(k) => holds(value, k).then(|| failed(IS_IT)),
            _ if !self.alike.contains(name) => None,
            SecretState::Resolving => Some(SecretState::Resolving),
            SecretState::Failed(_) => Some(failed(NOT_TOLD)),
        }
    }

    /// Why `v`, read from the vault for one use, is not used: it is, or holds, the key; or the key was not read, and
    /// nobody can say.
    pub(super) fn refuses(
        &self,
        m: &BTreeMap<String, SecretState>,
        v: &Secret,
    ) -> Option<&'static str> {
        match m.get(&self.name)? {
            SecretState::Ready(k) => holds(v, k).then_some(
                "this item holds the key Theseus contributes with, which is handed to nothing else",
            ),
            _ => Some(
                "the key Theseus contributes with has not been read, so nobody can say whether this item holds it: \
                 ask again once it has (`theseus health` says how the secrets are)",
            ),
        }
    }
}

impl SecretBoard {
    /// Keep the secret `name` apart. `alike` are the names whose reference may read the same value.
    pub fn keep_apart(&self, name: &str, alike: BTreeSet<String>) {
        let _ = self.apart.set(Apart {
            name: name.into(),
            alike,
        });
    }

    /// Why `v`, read for one use, is not used: it is or holds the secret that is kept apart, or nobody can say.
    pub fn apart_refuses(&self, v: &Secret) -> Option<&'static str> {
        self.apart.get()?.refuses(&self.tx.borrow(), v)
    }

    /// The secret that is kept apart, for the one use it has, waited for at most `max`.
    pub async fn own_key(&self, max: Duration) -> Option<Secret> {
        let _ = self.wait(&self.apart.get()?.name, max).await;
        self.own_key_now()
    }

    fn own_key_now(&self) -> Option<Secret> {
        match self.tx.borrow().get(&self.apart.get()?.name)? {
            SecretState::Ready(k) => Some(k.clone()),
            _ => None,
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
        match b.state_of(n) {
            Some(SecretState::Ready(v)) => v.expose().to_string(),
            Some(SecretState::Failed(e)) => e,
            Some(SecretState::Resolving) => "resolving".into(),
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
        assert!(matches!(b.shown("ours"), Some(SecretState::Ready(_))));
        assert_eq!(b.ready_names(), ["other", "ours"]);
        // Health says of the key that it is there, and of the others why they are not.
        let st = b.status();
        assert!(st.ready.contains(&"ours".into()) && st.failed.iter().any(|f| f.name == "alias"));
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

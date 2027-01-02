//! Health's `identity:` line (372): who this Theseus is to another one, or loudly why its key is not used.

use theseus_protocol::identity::IdentityHealth;

use super::{push, Line, Tag};

/// Health's line.
pub(super) fn push_health(o: &mut Vec<Line>, i: Option<&IdentityHealth>) {
    if let Some(i) = i {
        push(o, Tag::Plain, &identity_line(i));
    }
}

/// `identity: 3f2a … · ed25519+ml-dsa-87 · made 2027-01-02 (first)`.
pub fn identity_line(i: &IdentityHealth) -> String {
    let why = i.why.as_deref().unwrap_or_default();
    if i.state != "ready" {
        let mark = if i.state == "broken" { "⚠ " } else { "" };
        return format!("identity: {mark}{}: {why}", i.state);
    }
    let names = i.id.split(':').next().unwrap_or_default();
    let made = super::time::fmt_day(i.made_at_ms);
    let loose = if why.is_empty() {
        String::new()
    } else {
        format!(" · ⚠ {why}")
    };
    format!(
        "identity: {} · {names} · made {made} ({}){loose}",
        i.fingerprint, i.origin
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_says_who_or_why_not() {
        let mut i = IdentityHealth {
            state: "ready".into(),
            id: "ed25519+ml-dsa-87:3f2a".into(),
            fingerprint: "3f2a 11bb".into(),
            origin: "first".into(),
            ..Default::default()
        };
        let line = identity_line(&i);
        assert!(
            line.starts_with("identity: 3f2a 11bb · ed25519+ml-dsa-87 · made "),
            "{line}"
        );
        assert!(line.ends_with("(first)"), "{line}");
        (i.state, i.why) = ("broken".into(), Some("others may read it".into()));
        assert_eq!(identity_line(&i), "identity: ⚠ broken: others may read it");
    }
}

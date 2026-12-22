//! Why a call the floor holds is held, in words that say where the look is
//! (issue 26).
//!
//! A turn asked whether a model's key was in the vault reached for Theseus's
//! own state, and the card said only that the call "touches Theseus's own
//! state or a secret". The owner could not tell a turn that was lost from one
//! that needed him. The floor's reason names what it found, and this reads it.
//! The floor's decision is not touched (`policy.rs` says what is held; this
//! says it).
//!
//! The floor reads no command line (the owner, 2026-12-05), so no sentence of
//! it names a program: what it holds is a path a call is given, and an MCP
//! call's argument that is one. The reason is the floor's own sentence
//! (`policy::floor`), so a test plays a real one through the gate's decision
//! and a change to the sentence fails it.

const LOOKS: &str = "To look, Theseus has tools, and a look is not a question for you";

/// The clause of a floor hold: what is between `(floor: ` and the `)` that
/// closes the reason, or `None` for a reason that is not the floor's.
fn clause(reason: &str) -> Option<&str> {
    let at = reason.rfind("(floor: ")?;
    reason[at + "(floor: ".len()..].trim_end().strip_suffix(')')
}

/// The general words for a floor hold: Theseus's own state. A key Theseus was given is told and never
/// asks (issue 116), so no card about the floor says "a secret" any more.
pub(crate) const GENERAL: &str = "it touches Theseus's own state, which always asks";

/// The words for a floor hold: an argument that names Theseus's state, and
/// what to use to look; the 1Password CLI's own sign-in, which is no key
/// Theseus was given; the general words for any other clause. Each says which
/// it is, Theseus's own state or a key (issue 116).
pub(super) fn words(reason: &str) -> String {
    use crate::policy::{FLOOR_STATE, OWN_TEXT_WORDS, SECRET_WORDS};
    match clause(reason) {
        // An argument the floor holds as the state: today's sentence, which says which kind
        // (issue 146), and an older card's, which said "or the 1Password token" after it.
        Some(c) if c.starts_with("argument `") && c.contains(FLOOR_STATE) => {
            let what = if c.contains(SECRET_WORDS) {
                "one of Theseus's secrets, which always asks"
            } else if c.contains(OWN_TEXT_WORDS) {
                "Theseus's own text, to a tool that may write it, which always asks"
            } else {
                "Theseus's own state or its settings file, which always asks"
            };
            format!(
                "it names {what}. {LOOKS}: `config.show` reads a setting and `look.theseus` \
                 shows Theseus itself"
            )
        }
        Some(c) if c.ends_with("not a key Theseus was given") => {
            "it touches the 1Password CLI's own sign-in, which is not a key Theseus was given, \
             so it always asks"
                .to_string()
        }
        // The two kinds the floor holds (issue 146): which one held the call.
        Some(c) if c.contains(SECRET_WORDS) => SECRET.to_string(),
        Some(c) if c.contains(OWN_TEXT_WORDS) => OWN_TEXT.to_string(),
        _ => GENERAL.to_string(),
    }
}

/// The words for a hold on one of Theseus's secrets (issue 146): a read is the harm.
pub(crate) const SECRET: &str = "it touches one of Theseus's secrets (a key, an MCP server's \
     sign-in, the owner-proof secret, the work hosts' keys, the 1Password sign-in or token, or a \
     crash file, or a folder that holds one, such as the store), so every read and every write of \
     it asks";

/// The words for a hold on Theseus's own text (issue 146): a write is the harm, and a read is told.
pub(crate) const OWN_TEXT: &str = "it would change Theseus's own text (its history, settings, \
     bindings, instruction file or a persona's files), which always asks; a read of it only tells \
     you";

#[cfg(test)]
mod tests {
    use super::*;

    const ARG: &str = "mcp:files/read {\"path\":\"/etc/x\"}: mcp:files/read — approve (floor: argument `/etc/x` is Theseus's own state)";

    /// An argument the floor holds says it is the state and where the look
    /// is, and repeats no path.
    #[test]
    fn an_argument_hold_says_where_the_look_is_and_names_no_path() {
        let arg = words(ARG);
        assert!(
            arg.contains("`config.show`") && arg.contains("`look.theseus`"),
            "{arg}"
        );
        assert!(!arg.contains("/etc/x"), "{arg}");
    }

    /// A tool by name only, for the gate's own decision below.
    struct Mcp;
    impl theseus_tools::Tool for Mcp {
        fn name(&self) -> &'static str {
            "mcp:files/read"
        }
        fn description(&self) -> &'static str {
            ""
        }
        fn input_schema(&self) -> serde_json::Value {
            serde_json::json!({})
        }
        fn class(&self) -> theseus_tools::ToolClass {
            theseus_tools::ToolClass::Read
        }
        fn retry(&self) -> theseus_tools::Retry {
            theseus_tools::Retry::SafeToRepeat
        }
        fn plan(
            &self,
            _: &serde_json::Value,
            _: &theseus_tools::ToolCtx,
        ) -> Result<theseus_tools::Plan, String> {
            Ok(theseus_tools::Plan::default())
        }
    }

    /// The gate's own sentence for an MCP argument on the floor, from its
    /// real decision, reads as the argument words: a change to the sentence
    /// in `policy::floor` fails here.
    #[test]
    fn the_gates_own_argument_sentence_reads_as_the_argument_words() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().canonicalize().unwrap();
        let policy = crate::policy::ToolPolicy {
            roots: vec![state.clone()],
            enforcement: crate::policy::Posture::Open,
            tools: Default::default(),
            mcp: Default::default(),
            aws: Default::default(),
            confirmer: "operator".into(),
            floor_paths: vec![state.join("store")],
            own_text: vec![],
            keys: vec![],
            prompt: Default::default(),
            private_addresses: Default::default(),
        };
        let plan = theseus_tools::Plan {
            summary: "mcp:files/read".into(),
            lines: vec![state.join("store/0.wal").display().to_string()],
            ..Default::default()
        };
        let d = policy.decide(&Mcp, &plan);
        assert!(d.floor, "{}", d.reason);
        let said = words(&d.reason);
        assert!(said.contains("`config.show`"), "{}: {said}", d.reason);
        assert!(!said.contains("0.wal"), "{said}");
    }

    /// A hold the floor made for another reason, or a reason that is not a
    /// floor's, keeps the general words.
    #[test]
    fn any_other_reason_keeps_the_general_words() {
        let general = "it touches Theseus's own state, which always asks";
        assert_eq!(
            words("x: aws.stack.apply — approve (floor: the budget: replaces a thing)"),
            general
        );
        assert_eq!(
            words("x: fs.grep — approve (floor: /s/store is Theseus's own state)"),
            general
        );
        assert!(
            words("x: fs.read — approve (floor: /h/.config/op/c is the 1Password CLI's own sign-in, not a key Theseus was given)")
                .contains("not a key Theseus was given"),
            "the sign-in says it is no key"
        );
        assert_eq!(words("anything else"), general);
        assert_eq!(
            words("x (floor: `other` is Theseus's own binary or the 1Password CLI)"),
            general,
            "a program sentence of the retired program floor, in an old reason"
        );
    }
}

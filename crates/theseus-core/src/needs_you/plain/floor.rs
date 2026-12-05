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

/// The words for a floor hold: an argument that names Theseus's state, and
/// what to use to look; the general words for any other clause.
pub(super) fn words(reason: &str) -> String {
    let general = "it touches Theseus's own state or a secret, which always asks".to_string();
    match clause(reason) {
        Some(c) if c.starts_with("argument `") => format!(
            "it names Theseus's own state or its settings file, which always asks. {LOOKS}: \
             `config.show` reads a setting and `look.theseus` shows Theseus itself"
        ),
        _ => general,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ARG: &str = "mcp:files/read {\"path\":\"/etc/x\"}: mcp:files/read — approve (floor: argument `/etc/x` is Theseus's own state or the 1Password token)";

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
            allow_argv: vec![],
            notify_argv: vec![],
            enforcement: crate::policy::Posture::Open,
            tools: Default::default(),
            mcp: Default::default(),
            aws: Default::default(),
            confirmer: "operator".into(),
            floor_paths: vec![state.join("store")],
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
        let general = "it touches Theseus's own state or a secret, which always asks";
        assert_eq!(
            words("x: aws.stack.apply — approve (floor: the budget: replaces a thing)"),
            general
        );
        assert_eq!(words("x: fs.grep — approve (floor: /s/store is Theseus's own state or the 1Password token)"), general);
        assert_eq!(words("anything else"), general);
        assert_eq!(
            words("x (floor: `other` is Theseus's own binary or the 1Password CLI)"),
            general,
            "a program sentence of the retired program floor, in an old reason"
        );
    }
}

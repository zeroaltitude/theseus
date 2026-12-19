//! The pre-gate check (build 263, item 3): before a self branch goes to its
//! gate, the gate's own cheap reds are looked for in the builder's tree, and
//! what they say goes back to the builder's turn, so it fixes them before the
//! gate rather than after a whole gate. In the ledger, 35 of 170 red branches
//! were the test build (22), `cargo fmt` (9) and clippy (4).
//!
//! - **What runs**, in the gate's order and words: `cargo fmt --all -- --check`,
//!   then `cargo clippy --workspace --all-targets -q -- -D warnings`, whose
//!   check of every target compiles the tests as the gate's test build does
//!   (a compile error is told as one, a lint as one). The first that fails
//!   ends the check. A tree with no `Cargo.toml` at its root is not checked.
//! - **Where**: in the tree, as the builder's own `proc.run` runs (`toolrun/
//!   job.rs`): the job environment with the item's build folder (cargo's
//!   target and `TMPDIR` there, so the builder's later builds reuse it), under
//!   the light mask (`Sandbox::mask_for`) and the operator's umask, in a
//!   process group of its own. Never looser than the builder's own command,
//!   which could run the same.
//! - **Bounded**: [`WITHIN`] for the whole check; past it, the branch goes to
//!   its gate as before. What goes back is capped ([`MAX_TEXT`] characters,
//!   its head, where rustc and rustfmt put the first error).
//! - **Not an attempt**: the branch is committed, the tree stays open, no
//!   try is used and no `self.branch.built` row is written; the check's own
//!   row is `self.prechecked`. After [`MAX_BACK`] checks in a row that sent
//!   one tree back, the next goes to the gate, so a check that cannot be
//!   satisfied never holds a branch from its gate.
//! - **The gate is unchanged**: it runs every phase as before when the check
//!   is clean, and judges alone.

use std::collections::HashMap;
use std::path::Path;
use std::process::Stdio;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::lsp::confine::Confine;

/// The longest the whole check may take.
pub const WITHIN: Duration = Duration::from_secs(20 * 60);

/// The most of a failure's text that goes back to the builder.
pub const MAX_TEXT: usize = 4000;

/// The checks in a row that may send one tree back before it goes to its
/// gate regardless.
pub const MAX_BACK: u32 = 3;

/// A check that failed: its phase (`fmt`, `compile`, `clippy`) and what it
/// said, capped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub phase: &'static str,
    pub text: String,
}

/// What the check came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Checked {
    Clean,
    Back(Found),
    /// It did not run to an answer (no `Cargo.toml`, cargo missing, past
    /// [`WITHIN`]): why. The gate judges as before.
    Skipped(String),
}

/// The phases: a name, then the argv after `cargo`.
const PHASES: [(&str, &[&str]); 2] = [
    ("fmt", &["fmt", "--all", "--", "--check"]),
    (
        "clippy",
        &[
            "clippy",
            "--workspace",
            "--all-targets",
            "-q",
            "--",
            "-D",
            "warnings",
        ],
    ),
];

/// Run the check in `tree` with `env`, under `c`.
pub async fn run(tree: &Path, env: &[(String, String)], c: &Confine) -> Checked {
    if !tree.join("Cargo.toml").is_file() {
        return Checked::Skipped("the tree has no Cargo.toml at its root".into());
    }
    let until = Instant::now() + WITHIN;
    for (phase, args) in PHASES {
        let mut argv = vec!["cargo".to_string()];
        argv.extend(args.iter().map(|a| (*a).to_string()));
        let left = until.saturating_duration_since(Instant::now());
        match one(&argv, tree, env, c, left).await {
            Ok((true, _)) => {}
            Ok((false, text)) => {
                let phase = match phase {
                    "clippy" if compile_error(&text) => "compile",
                    p => p,
                };
                return Checked::Back(Found {
                    phase,
                    text: capped(&text),
                });
            }
            Err(why) => return Checked::Skipped(format!("{phase}: {why}")),
        }
    }
    Checked::Clean
}

/// Whether clippy's failure is the compiler's (an error with a code, or a
/// crate that did not compile with no lint named), not a lint's.
fn compile_error(text: &str) -> bool {
    text.contains("error[E") || (text.contains("could not compile") && !text.contains("clippy::"))
}

/// The head of `text`, at most [`MAX_TEXT`] characters on a line's edge,
/// with how much was left out.
fn capped(text: &str) -> String {
    let text = text.trim();
    if text.chars().count() <= MAX_TEXT {
        return text.to_string();
    }
    let cut: String = text.chars().take(MAX_TEXT).collect();
    let cut = cut.rfind('\n').map_or(cut.as_str(), |n| &cut[..n]);
    format!(
        "{cut}\n…[{} more characters not shown: run the same command in the tree for the rest]",
        text.chars().count() - cut.chars().count()
    )
}

/// One command: whether it exited 0, and what it printed (both streams).
async fn one(
    argv: &[String],
    tree: &Path,
    env: &[(String, String)],
    c: &Confine,
    within: Duration,
) -> Result<(bool, String), String> {
    let mut cmd = crate::lsp::confine::command(argv, tree, env, c, None)
        .map_err(|e| format!("could not start `{}`: {e}", argv.join(" ")))?;
    cmd.stdin(Stdio::null()).kill_on_drop(true);
    let child = theseus_kernel::children::spawn(
        theseus_kernel::children::Kind::Owned,
        || cmd.spawn(),
        tokio::process::Child::id,
    )
    .map_err(|e| format!("could not start `{}`: {e}", argv.join(" ")))?;
    let out = tokio::time::timeout(within, child.wait_with_output())
        .await
        .map_err(|_| format!("no answer within {} s", WITHIN.as_secs()))?
        .map_err(|e| e.to_string())?;
    let mut text = String::from_utf8_lossy(&out.stderr).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stdout));
    Ok((out.status.success(), text))
}

/// The checks in a row that sent each tree back, by its branch.
static BACK: Mutex<Option<HashMap<String, u32>>> = Mutex::new(None);

/// Count one more check that sent `branch` back, or clear its count (a clean
/// check, a gate); whether it may still be sent back.
pub fn may_send_back(branch: &str) -> bool {
    let g = BACK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    g.as_ref().and_then(|m| m.get(branch)).copied().unwrap_or(0) < MAX_BACK
}

pub fn sent_back(branch: &str) {
    let mut g = BACK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *g.get_or_insert_with(HashMap::new)
        .entry(branch.to_string())
        .or_default() += 1;
}

pub fn cleared(branch: &str) {
    let mut g = BACK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(m) = g.as_mut() {
        m.remove(branch);
    }
}

/// The check before `branch`'s gate, in the builder's tree `tree`, as its
/// `proc.run` runs (the job environment and its build folder, the light
/// mask, the umask), recorded (`self.prechecked`): what goes back to the
/// builder's turn, or none when the branch goes to its gate.
pub(crate) async fn before_gate(
    rt: &crate::toolrun::ToolRuntime,
    tc: &crate::toolrun::TurnCtx<'_>,
    item: &str,
    branch: &str,
    tree: &Path,
) -> Option<String> {
    let t0 = Instant::now();
    let record = |phase: Option<&str>, outcome: &str, why: &str| {
        tc.record(&crate::fact::rsi_pr::SelfPrechecked {
            item,
            branch,
            phase,
            outcome,
            ms: t0.elapsed().as_millis() as u64,
            why,
        });
    };
    if !may_send_back(branch) {
        cleared(branch);
        record(
            None,
            "skipped",
            "it sent this tree back as often as it may in a row",
        );
        return None;
    }
    let mut env = rt.proc_env.clone();
    let folder = theseus_store::blocking(|| super::own_tree::builder_folder(rt, tc.session_id));
    if let Ok(Some(dir)) = folder {
        for (k, v) in crate::sandbox::builder_env(&dir) {
            env.retain(|(ek, _)| *ek != k);
            env.push((k, v));
        }
    }
    let c = Confine {
        mask: Some(rt.sandbox.mask_for(&env)),
        umask: theseus_kernel::umask::operator(),
        memory_bytes: None,
        cgroup: None,
    };
    match run(tree, &env, &c).await {
        Checked::Back(f) => {
            sent_back(branch);
            record(Some(f.phase), "back", &f.text);
            Some(told(&f, tree))
        }
        Checked::Clean => {
            cleared(branch);
            record(None, "clean", "");
            None
        }
        Checked::Skipped(why) => {
            cleared(branch);
            record(None, "skipped", &why);
            None
        }
    }
}

/// What the builder's turn is told of a check that sent the branch back.
pub fn told(f: &Found, tree: &Path) -> String {
    let what = match f.phase {
        "fmt" => "`cargo fmt --all -- --check` found unformatted code",
        "compile" => "the tests do not compile (`cargo clippy --workspace --all-targets`)",
        _ => "clippy found warnings, which the gate's `-D warnings` makes errors",
    };
    format!(
        "Not gated yet: the pre-gate check in {} says {what}. Fix it in the tree, then call \
         self.propose_change again; this did not use a try. What it said:\n{}",
        tree.display(),
        f.text
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn krate(dir: &Path, lib: &str) {
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"mast\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n[workspace]\n",
        )
        .unwrap();
        std::fs::write(dir.join("src/lib.rs"), lib).unwrap();
    }

    async fn check(lib: &str) -> Checked {
        let d = tempfile::tempdir().unwrap();
        krate(d.path(), lib);
        let path = std::env::var("PATH").unwrap_or_default();
        let mut env = vec![
            ("PATH".to_string(), path),
            (
                "CARGO_TARGET_DIR".to_string(),
                d.path().join("target").display().to_string(),
            ),
        ];
        for k in ["HOME", "CARGO_HOME", "RUSTUP_HOME", "RUSTUP_TOOLCHAIN"] {
            if let Ok(v) = std::env::var(k) {
                env.push((k.to_string(), v));
            }
        }
        run(d.path(), &env, &Confine::default()).await
    }

    /// A fmt error, a compile error and a clippy warning each go back with
    /// their text and phase; a clean crate is clean; a tree with no
    /// Cargo.toml is not checked.
    #[tokio::test]
    async fn each_cheap_red_goes_back_with_its_text() {
        let Checked::Back(f) = check("pub fn sail( a:u32 )->u32{a}\n").await else {
            panic!("unformatted code goes back");
        };
        assert_eq!(f.phase, "fmt");
        assert!(f.text.contains("pub fn sail"), "{}", f.text);
        let Checked::Back(f) =
            check("pub fn sail(a: u32) -> u32 {\n    a + undefined_thing\n}\n").await
        else {
            panic!("a compile error goes back");
        };
        assert_eq!(f.phase, "compile");
        assert!(f.text.contains("E0425"), "{}", f.text);
        let Checked::Back(f) =
            check("pub fn sail(a: u32) -> u32 {\n    let b = a;\n    return b;\n}\n").await
        else {
            panic!("a clippy warning goes back");
        };
        assert_eq!(f.phase, "clippy");
        assert!(
            f.text.contains("needless_return") || f.text.contains("let_and_return"),
            "{}",
            f.text
        );
        assert_eq!(
            check("pub fn sail(a: u32) -> u32 {\n    a\n}\n").await,
            Checked::Clean
        );
        let d = tempfile::tempdir().unwrap();
        assert!(matches!(
            run(d.path(), &[], &Confine::default()).await,
            Checked::Skipped(_)
        ));
    }

    #[test]
    fn what_goes_back_is_capped_on_a_line() {
        let long: String = (0..2000).map(|i| format!("line {i}\n")).collect();
        let c = capped(&long);
        assert!(c.chars().count() < MAX_TEXT + 200);
        assert!(c.contains("more characters not shown"), "{c}");
        assert!(c.starts_with("line 0\n"));
        let f = Found {
            phase: "fmt",
            text: "Diff in src/lib.rs".into(),
        };
        let t = told(&f, Path::new("/t"));
        assert!(
            t.starts_with("Not gated yet") && t.contains("Diff in src/lib.rs"),
            "{t}"
        );
    }

    #[test]
    fn a_tree_is_sent_back_at_most_max_back_times_in_a_row() {
        let b = "self/test-precheck-cap";
        for _ in 0..MAX_BACK {
            assert!(may_send_back(b));
            sent_back(b);
        }
        assert!(!may_send_back(b), "then it goes to its gate");
        cleared(b);
        assert!(may_send_back(b));
    }
}

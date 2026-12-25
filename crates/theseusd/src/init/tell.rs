//! What the person has to hear of a Theseus that was just started (issue 168): printed by `theseus init --apply`, for the
//! agent to pass on. Each line is read off these settings and this machine, so that nobody is promised a guard that is not there.

use theseus_core::config::Start;
use theseus_core::policy::Posture;
use theseus_core::Config;
use theseus_protocol::setup::SETUPS;

/// What is said of commands: `no_sandbox` is why this machine can't run one, where it can't.
fn commands(cfg: &Config, no_sandbox: Option<&str>) -> String {
    if cfg.sandbox.default.as_str() == "l1" {
        return "The commands it runs are in a sandbox, with an empty home folder and none of your keys. A program it opens in a \
                terminal is not, and neither are the files it reads and writes itself."
            .into();
    }
    let why = match no_sandbox {
        Some(why) => format!("this machine can't give it one ({why})"),
        None => "its settings say so ([sandbox] default)".into(),
    };
    format!(
        "The commands it runs are NOT in a sandbox: {why}. They can do nearly all you can do here."
    )
}

/// All of it, a line each.
pub(super) fn lines(cfg: &Config, no_sandbox: Option<&str>) -> Vec<String> {
    let mut out = vec![commands(cfg, no_sandbox)];
    let sandboxed = cfg.sandbox.default.as_str() == "l1";
    out.push(match (cfg.policy.enforcement, sandboxed) {
        (Posture::Approve, false) => "In general it asks you before it acts; to read, it does not.".into(),
        (Posture::Approve, true) => {
            "In general it asks you before it acts; to read, or to run a command in the sandbox, it does not.".into()
        }
        _ => format!(
            "In general it does not ask before it acts, in {} or anywhere else you can reach on this machine. A command as root it \
             always asks for.",
            cfg.tools.projects_dir.as_deref().unwrap_or("your projects")
        ),
    });
    out.push(match cfg.tasks.start {
        Start::Ask => "A task you give it waits for your yes before it starts.".into(),
        Start::Auto => "A task you give it starts by itself.".into(),
    });
    let later: Vec<String> = (SETUPS[2..].iter())
        .map(|s| format!("{} (`{}`)", s.gives, s.command))
        .collect();
    out.push(format!(
        "There is more it can have, whenever you like: {}.",
        later.join("; ")
    ));
    out
}

/// [`lines`], as `--apply` prints them.
pub(super) fn said(cfg: &Config) -> String {
    let l1 = theseus_core::sandbox::new_install::l1_here();
    let why = (!l1.ok).then(|| l1.why.unwrap_or_else(|| "no reason given".into()));
    format!(
        "\nTell your person, all of it, in your own words:\n- {}",
        lines(cfg, why.as_deref()).join("\n- ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(text: &str, no_sandbox: Option<&str>) -> String {
        let (cfg, _) = Config::parse(text).unwrap();
        lines(&cfg, no_sandbox).join("\n")
    }

    /// Each line follows its setting.
    #[test]
    fn a_person_hears_what_these_settings_do_and_no_more() {
        let new = of(
            "[secrets]\nanthropic_api_key = \"file:/x\"\n",
            Some("no namespaces here"),
        );
        for part in [
            "NOT in a sandbox: this machine can't give it one (no namespaces here)",
            "does not ask before it acts, in your projects or",
            "waits for your yes",
            "`theseus lsp setup`",
            "`theseus aws bootstrap`",
            "`theseus self setup`",
        ] {
            assert!(new.contains(part), "{part}: {new}");
        }
        assert_eq!(
            new.lines().count(),
            4,
            "the sandbox, the asking, the tasks, and what is on request: {new}"
        );
        // What they gave a moment ago is not told them as something they could have.
        assert!(!new.contains("Jev"), "{new}");
        let other = of(
            "[sandbox]\ndefault = \"l1\"\n\n[tasks]\nstart = \"auto\"\n\n[policy]\nenforcement = \"approve\"\n\n[secrets]\n\
             anthropic_api_key = \"file:/x\"\n",
            None,
        );
        assert!(
            other.contains("are in a sandbox")
                && other.contains("starts by itself")
                && other.contains("A program it opens in a terminal is not")
                && other.contains("asks you before it acts; to read, or to run a command in the sandbox, it does not"),
            "{other}"
        );
    }
}

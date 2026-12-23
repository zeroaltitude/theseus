//! The setup from the private chat (issue 160): the same program the terminal runs (`theseusd self-setup`), looked at
//! by the daemon and shown as one card. A yes starts the parts that need no key and change no setting: the clone, Rust
//! and the proof. The key and the settings are finished at a terminal, since a key is never typed in a chat and
//! Theseus's settings keep the rules they have.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use anyhow::{Context, Result};
use theseus_kernel::children::{self, Kind};

use super::card::{Ask, Card, Stands};
use crate::owner_note::Kind as Note;
use crate::rpc::Core;

/// The META key of the setup's card.
const ASKED: &str = "self.contribute.setup";
/// The most of the program's words one note carries.
const TAIL: usize = 1_500;

/// The daemon's own program, or a test's stand-in.
fn program(core: &Core) -> Result<PathBuf> {
    let set = core.rsi.pipeline.setup_program.lock();
    let set = set.unwrap_or_else(std::sync::PoisonError::into_inner);
    match set.clone() {
        Some(p) => Ok(p),
        None => std::env::current_exe().context("this program's own path"),
    }
}

/// `theseusd self-setup <args>` on `config`: whether it did all it was to, and what it said.
fn run(
    program: &Path,
    config: &Path,
    token_file: Option<&Path>,
    args: &[&str],
) -> Result<(bool, String)> {
    let mut c = Command::new(program);
    c.arg("--config").arg(config);
    if let Some(t) = token_file {
        c.arg("--op-token-file").arg(t);
    }
    c.arg("self-setup")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let out = children::spawn(Kind::Owned, || c.spawn(), |c| Some(c.id()))
        .and_then(std::process::Child::wait_with_output)
        .context("the setup could not start")?;
    let mut said = String::from_utf8_lossy(&out.stdout).into_owned();
    if !out.status.success() {
        said.push_str(&String::from_utf8_lossy(&out.stderr));
    }
    Ok((out.status.success(), said))
}

impl Core {
    /// `self setup`, said in the owner's private chat, or the start of an install that has self-improvement on and no
    /// checkout: the plan, as one card. What the chat answers.
    pub async fn self_setup_ask(self: &Arc<Self>) -> Result<String> {
        if let Some(q) = self.store.get_meta::<String>(ASKED)? {
            if self.contribute_stands(&q)? == Stands::Waiting {
                return Ok("The setup's card is waiting for you above.".into());
            }
        }
        let Some(config) = self.cfg.config_file.clone() else {
            return Ok("Theseus's settings are not a file here, so the setup runs at a terminal: `theseus self setup`.".into());
        };
        let (p, token) = (program(self)?, self.cfg.op_token_file.clone());
        let (_, plan) =
            super::blocking(move || run(&p, &config, token.as_deref(), &["--check"])).await?;
        let plan = self.tools.scrubber.scrub(plan.trim()).0;
        if !plan.contains("  to do") {
            return Ok(plan);
        }
        let q = self.contribute_ask(&Card {
            ask: Ask::Setup,
            branch: "self-setup".into(),
            item: String::new(),
            title: "set up self-improvement".into(),
            question: format!(
                "Set up self-improvement?\n\n{plan}\n\nYes: Theseus does the long parts now: the clone, Rust and the proof \
                 build. Your GitHub key and the settings are finished at a terminal, with `theseus self setup`: a key is \
                 never typed in a chat. No: nothing is done."
            ),
            protected: String::new(),
            yes: "makes the clone, installs Rust and builds Theseus once.".into(),
            no: "does nothing.".into(),
        })?;
        self.store.put_meta(ASKED, &q)?;
        Ok("The plan is on the card.".into())
    }

    /// The owner's yes: the long parts, in a child of the daemon's; how it ended is told in the DM.
    pub(super) fn self_setup_go(self: &Arc<Self>) {
        let core = self.clone();
        tokio::spawn(async move {
            let done = async {
                let config = core.cfg.config_file.clone().context("no config file")?;
                let (p, token) = (program(&core)?, core.cfg.op_token_file.clone());
                super::blocking(move || run(&p, &config, token.as_deref(), &["--long-parts"])).await
            }
            .await;
            let (title, said) = match done {
                Ok((true, said)) => ("The long parts of the setup are done", said),
                Ok((false, said)) => ("The setup stopped", said),
                Err(e) => ("The setup did not run", format!("{e:#}")),
            };
            let said = core.tools.scrubber.scrub(said.trim()).0;
            let cut = said.len().saturating_sub(TAIL);
            let from = (cut..=said.len())
                .find(|i| said.is_char_boundary(*i))
                .unwrap_or(0);
            let kind = if title.contains("done") {
                Note::Fyi
            } else {
                Note::Action
            };
            core.contribute_tell(kind, title, "you said yes to it", &said[from..]);
        });
    }

    /// Once, at the start of an install that has self-improvement on and nothing to build in.
    pub(in crate::rsi::join) async fn self_setup_offer(self: &Arc<Self>) {
        let c = &self.cfg;
        let missing = c.self_improve.repo.is_none() && !c.contribute.only_report;
        let asked = self
            .store
            .get_meta::<String>(ASKED)
            .ok()
            .flatten()
            .is_some();
        if missing && !asked && c.config_file.is_some() {
            if let Err(e) = self.self_setup_ask().await {
                tracing::warn!(error = %format!("{e:#}"), "self-contribute: the setup was not offered");
            }
        }
    }
}

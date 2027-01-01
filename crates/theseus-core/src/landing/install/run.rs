//! One install, from a merge on main to the restart.

use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};
use theseus_protocol::LedgerKind;

use super::{
    exec_program, program_of, repoint, rooted, short, signal, Machine, Pending, Presence, Stage,
    Unit, CONFIRM_WITHIN_SECS, SERVICE,
};
use crate::landing::blocking;
use crate::ledger::LedgerRow;
use crate::rpc::Core;

/// The shell's single quotes around `s`.
fn q(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// The restart's script: reload, check that systemd will start the new program (and put the file back if it will not), restart onto it,
/// wait for the new daemon's word, and if it does not come (or the restart itself fails) put the file that held the start command back,
/// as it was and with its permissions, and restart onto it. Everything it needs is in its text: it reads no file but the word. `file`
/// is the one that held the start command, `want` the program it now names.
pub(super) fn restart_script(
    signal: &Path,
    unit: &Unit,
    want: &str,
    merge: &str,
    wait_secs: u64,
) -> String {
    format!(
        "# Install of {merge}: restart onto it, wait for the new daemon to confirm itself, else go back.\n\
         set -u\n\
         signal={signal}\nfile={file}\nservice={service}\nwant={want}\n\
         back() {{\n  printf '%s' {before} > \"$file.back\" && {{ chmod --reference=\"$file\" \"$file.back\" || true; }} && \
         mv -f \"$file.back\" \"$file\"\n  \
         systemctl --user daemon-reload\n  systemctl --user restart \"$service\"\n}}\n\
         systemctl --user daemon-reload\n\
         got=$(systemctl --user show -p ExecStart \"$service\" | grep -o '{{ path=[^ ]*' | tr '\\n' ' ')\n\
         if [ \"$got\" != \"{{ path=$want \" ]; then back; exit 1; fi\n\
         if ! systemctl --user restart \"$service\"; then back; exit 1; fi\n\
         end=$((SECONDS + {wait_secs}))\n\
         while [ \"$SECONDS\" -lt \"$end\" ]; do\n  [ -e \"$signal\" ] && exit 0\n  sleep 2\ndone\n\
         back\nexit 1\n",
        signal = q(&signal.to_string_lossy()),
        file = q(&unit.path.to_string_lossy()),
        service = q(SERVICE),
        want = q(want),
        before = q(&unit.text),
    )
}

/// The start command in force, the program it names, and what it becomes; or why Theseus does not install here.
fn plan(m: &Machine, merge: &str) -> Result<(Unit, String, String, String)> {
    let unit = m.units.read()?;
    let old = exec_program(&unit.text)
        .filter(|p| rooted(Path::new(p)).is_some())
        .context("the service does not run a build that the administrator's helper put in, so it is installed by hand (docs/setup.md)")?;
    if let Presence::NotInstalled(why) = m.helper.presence() {
        bail!("the helper that puts a build in is not set up: {why} (docs/root-install.md)");
    }
    if let Some(why) = &unit.refusal {
        bail!("{why}");
    }
    let new = program_of(merge).display().to_string();
    let text = repoint(&unit.text, &old, &new).map_err(|e| anyhow!(e))?;
    Ok((unit, old, new, text))
}

/// Put `unit` back as it was. What to say of it.
fn back(m: &Machine, unit: &Unit) -> String {
    let at = unit.path.display();
    match m
        .units
        .write(&unit.path, &unit.text)
        .and_then(|()| m.units.will_run())
    {
        Ok(_) => format!("{at} is as it was"),
        Err(e) => format!("{at} could NOT be put back: {e:#}"),
    }
}

/// Point the service at the new program, and ask systemd that it will run that and nothing else: no restart is ever asked for onto
/// another program.
fn point(m: &Machine, unit: &Unit, new: &str, text: &str) -> Result<()> {
    m.units.write(&unit.path, text)?;
    let runs = m.units.will_run().map(|all| all.join(", "));
    match runs {
        Ok(runs) if runs == new => Ok(()),
        other => bail!(
            "systemd would run {}, not the new build, so the service was not restarted, and {}",
            other.unwrap_or_else(|e| format!("nobody knows what ({e:#})")),
            back(m, unit)
        ),
    }
}

impl Core {
    /// One step of an install, as a row.
    pub(super) fn root_row(&self, step: &str, merge: &str, what: &str, why: &str, numbers: Value) {
        let data = json!({"merge": merge, "step": step, "what": what, "why": why, "numbers": numbers, "undo": null});
        let row = LedgerRow::new(LedgerKind::SelfRootInstall, None, None, data);
        if let Err(e) = self.store.append_ledger(&row) {
            tracing::warn!(error = %e, "an install's row was not written");
        }
    }

    /// Whether `merge` can be installed here. Asked before its build: ten minutes of it for nothing help nobody.
    pub(in crate::landing) async fn installable(&self, merge: &str) -> Result<()> {
        let (m, c) = (self.landing.machine.get(), merge.to_string());
        blocking(move || plan(&m, &c)).await.map(drop)
    }

    /// Build `merge` and restart the service onto it. An error is that it did not happen, with what runs as it was.
    pub(in crate::landing) async fn install(&self, merge: &str, what: &str) -> Result<()> {
        let m = self.landing.machine.get();
        self.installable(merge).await?;
        self.root_row(
            "started",
            merge,
            &format!("installing {}", short(merge)),
            what,
            Value::Null,
        );
        let place = self.landing_place()?;
        let done = match self.release_of(&place, merge).await {
            Ok(release) => self.restarts_onto(m, merge, what, release).await,
            Err(e) => Err(e),
        };
        if let Err(e) = &done {
            self.root_row(
                "failed",
                merge,
                "the install did not happen",
                &format!("{e:#}"),
                Value::Null,
            );
        }
        done
    }

    async fn restarts_onto(
        &self,
        m: Machine,
        merge: &str,
        what: &str,
        release: PathBuf,
    ) -> Result<()> {
        let (of, c) = (m.clone(), merge.to_string());
        let put_in = blocking(move || {
            let (unit, old, new, text) = plan(&of, &c)?;
            of.helper.stage(&release)?;
            let said = of.helper.install(&c);
            // Copied or refused, they are not left there.
            if let Err(e) = of.helper.unstage() {
                tracing::warn!(error = %format!("{e:#}"), "the staging directory was not emptied");
            }
            let said = said.context("the helper refused")?;
            of.helper.check_installed(Path::new(&new))?;
            Ok((unit, old, new, text, said))
        });
        let (unit, old, new, text, said) = put_in.await?;
        self.root_row(
            "helper",
            merge,
            "the helper installed the build",
            &said,
            json!({"dir": program_of(merge).parent()}),
        );
        // What the next start must find, in the store before anything that the service runs changes.
        let mut pending = Pending {
            merge: merge.into(),
            what: what.into(),
            old_program: old,
            new_program: new.clone(),
            unit: unit.path.clone(),
            unit_before: unit.text.clone(),
            requested_ms: theseus_protocol::now_unix_ms(),
            stage: Stage::Restarting,
            why: None,
        };
        self.root_save(&pending)?;
        let word = signal(&self.cfg);
        let _ = std::fs::remove_file(&word);
        let script = restart_script(&word, &unit, &new, merge, CONFIRM_WITHIN_SECS);
        let c8 = short(merge).to_string();
        let restarts = blocking(move || {
            point(&m, &unit, &new, &text)?;
            m.units.restart(&script, &c8).map_err(|e| {
                anyhow!(
                    "the restart could not be started: {e:#}, and {}",
                    back(&m, &unit)
                )
            })
        });
        match restarts.await {
            Ok(by) => {
                let why = format!("by {by}; it goes back by itself if the new build does not confirm in {CONFIRM_WITHIN_SECS} s");
                self.root_row(
                    "restarting",
                    merge,
                    "the service restarts onto the new build",
                    &why,
                    json!({"new_program": pending.new_program}),
                );
                Ok(())
            }
            Err(e) => {
                (pending.stage, pending.why) = (Stage::RolledBack, Some(format!("{e:#}")));
                self.root_save(&pending)?;
                Err(e)
            }
        }
    }

    /// Nothing else installs while this does: what a landing and the status ask.
    pub(crate) fn installing(&self) -> Option<Pending> {
        self.root_pending()
            .filter(|p| matches!(p.stage, Stage::Restarting | Stage::Started))
    }
}

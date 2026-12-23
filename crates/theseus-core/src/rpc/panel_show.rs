//! `panel.show`, and a panel's failures dismissed as one (issue 156). The read is of the panel's own record
//! (`task_panel::Panel`) with each task's execution and card beside it: every role, those that have not begun too, what
//! each waits for in this round, and every review in full. `theseus panel ID` is its reader.

use std::collections::BTreeSet;

use theseus_kernel::micros_to_usd;
use theseus_kernel::retry::Dismissed;
use theseus_protocol::work::panel_show::{PanelInfo, PanelRole, PanelRun, PanelShowParams};
use theseus_protocol::{error_code, method};

use super::server::RpcFailure;
use super::Core;
use crate::approval::Answerer;
use crate::task_panel::{self, finding_of, Panel, Run};

/// The least of an id's end that names a panel, as it does a task.
const SHORTEST: usize = 4;

impl Core {
    pub(super) fn panel_show(&self, p: &PanelShowParams) -> Result<PanelInfo, RpcFailure> {
        let found = self.find_panel(p.panel.trim())?;
        self.panel_info(&found).map_err(RpcFailure::invalid)
    }

    #[cfg(test)]
    pub(crate) fn panel_show_for_tests(&self, panel: &str) -> anyhow::Result<PanelInfo> {
        let p = PanelShowParams {
            panel: panel.into(),
        };
        self.panel_show(&p).map_err(|e| anyhow::anyhow!(e.message))
    }

    /// The panel `given` names: by its id or the end of it, else by a task that is a role of it.
    fn find_panel(&self, given: &str) -> Result<Panel, RpcFailure> {
        if let Some(p) = task_panel::read(&self.store, given) {
            return Ok(p);
        }
        let not_found = |why: String| RpcFailure::new(error_code::NOT_FOUND, why);
        if given.chars().count() < SHORTEST {
            return Err(not_found(format!(
                "`{given}` is too short to name a panel: give at least {SHORTEST} characters of its id"
            )));
        }
        let ids = task_panel::ids(&self.store).map_err(RpcFailure::invalid)?;
        let hits: Vec<&String> = ids.iter().filter(|id| id.ends_with(given)).collect();
        match hits.as_slice() {
            [id] => {
                if let Some(p) = task_panel::read(&self.store, id) {
                    return Ok(p);
                }
            }
            [] => {}
            many => {
                return Err(not_found(format!(
                    "`{given}` names {} panels: {}",
                    many.len(),
                    many.iter()
                        .map(|s| s.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )))
            }
        }
        let tasks = self.kernel.tasks(None).map_err(RpcFailure::invalid)?;
        let of_a_role = crate::task::resolve(&tasks, given)
            .ok()
            .and_then(|e| task_panel::membership(&self.store, &e.session_id));
        of_a_role.map(|(p, _)| p).ok_or_else(|| {
            not_found(format!(
                "no panel is named `{given}`: `theseus tasks` shows each panel's id at the end of its heading"
            ))
        })
    }

    fn panel_info(&self, p: &Panel) -> anyhow::Result<PanelInfo> {
        let mut roles = Vec::new();
        for name in p.waves.iter().flatten() {
            let Some(role) = p.roles.iter().find(|r| r.name == *name) else {
                continue;
            };
            let mut runs = Vec::new();
            for r in p.runs.iter().rev().filter(|r| r.role == *name) {
                runs.push(self.panel_run(p, r, role.check_of.is_some())?);
            }
            let begun = p.runs.iter().any(|r| r.role == *name && r.round == p.round);
            let due = p.ended.is_none() && !begun && p.rerun.contains(name);
            let waits_for = match due {
                false => vec![],
                true => {
                    let mut on = Vec::new();
                    for d in role.after.iter().chain(&role.check_of) {
                        if self.still_due(p, d)? {
                            on.push(d.clone());
                        }
                    }
                    on
                }
            };
            roles.push(PanelRole {
                role: name.clone(),
                check_of: role.check_of.clone(),
                waits_for,
                runs,
            });
        }
        Ok(PanelInfo {
            id: p.id.clone(),
            title: p.title.clone(),
            session_id: p.session.clone(),
            root_session_id: self.root_session(&p.session)?,
            round: p.round,
            rounds: p.rounds,
            ended: p.ended.clone(),
            roles,
        })
    }

    /// The session at the root of the tree `session` is in.
    fn root_session(&self, session: &str) -> anyhow::Result<String> {
        let own = self
            .store
            .get_session::<crate::session::SessionRecord>(session)?;
        let mut at = own.and_then(|r| r.execution_id);
        let mut root = session.to_string();
        for _ in 0..32 {
            let Some(e) = at
                .as_deref()
                .map(|id| self.kernel.execution(id))
                .transpose()?
                .flatten()
            else {
                break;
            };
            root = e.session_id;
            at = e.parent;
        }
        Ok(root)
    }

    /// Whether the role `name` has not reported yet in the round the panel is in.
    fn still_due(&self, p: &Panel, name: &str) -> anyhow::Result<bool> {
        if !p.rerun.iter().any(|r| r == name) {
            return Ok(false);
        }
        let run = p
            .runs
            .iter()
            .rev()
            .find(|r| r.role == name && r.round == p.round);
        Ok(match run {
            None => true,
            Some(r) => {
                (self.kernel.execution(&r.execution)?).is_some_and(|e| !e.state.is_terminal())
            }
        })
    }

    fn panel_run(&self, p: &Panel, r: &Run, check: bool) -> anyhow::Result<PanelRun> {
        let e = self.kernel.execution(&r.execution)?;
        let verdict = (p.verdicts.iter()).find(|v| v.role == r.role && v.round == r.round);
        let report = match check {
            false => None,
            true => crate::task::load_report(&self.store, &self.kernel, &r.execution)?
                .and_then(|r| r.text)
                .map(|t| self.tools.scrubber.scrub(&t).0),
        };
        Ok(PanelRun {
            round: r.round,
            task_id: r.session.clone(),
            execution_id: r.execution.clone(),
            state: e.as_ref().map_or("unknown", |e| e.state.as_str()).into(),
            spent_usd: micros_to_usd(e.as_ref().map_or(0, |e| e.budget.spent_micros)),
            passed: verdict.map(|v| v.pass),
            verdict: verdict.map(|v| v.line.clone()),
            finding: verdict.and_then(|v| finding_of(&v.line)),
            report,
            card: e.as_ref().and_then(|e| self.task_card(e)),
        })
    }

    /// Every failure of the panel `id`, and of the tasks under its own, dismissed: the owner's one act on the group. Each is
    /// dismissed as it is alone, so each says so in its own record. A question it asks is answered, never dismissed.
    pub(super) fn dismiss_panel(&self, id: &str, who: &Answerer) -> anyhow::Result<Dismissed> {
        let p = task_panel::read(&self.store, id)
            .ok_or_else(|| anyhow::anyhow!("no panel is named {id}"))?;
        let mut asks = BTreeSet::new();
        for r in &p.runs {
            let own = self.kernel.execution(&r.execution)?;
            for e in own.into_iter().chain(self.kernel.task_tree(&r.execution)?) {
                if e.state.is_failure() && e.dismissal().is_none() {
                    asks.insert(e.id);
                }
            }
        }
        // Judged also where there is nothing to dismiss: who may ask is not answered by what is found.
        let what = format!("Dismissing the failures of the panel {id}");
        self.judge_act(
            who,
            super::confirms::Act::Session {
                method: method::EXECUTION_DISMISS,
                what: &what,
            },
        )?;
        let mut last = None;
        for e in &asks {
            last = Some(self.dismiss_failure(e, who)?);
        }
        last.ok_or_else(|| {
            anyhow::anyhow!(
                "nothing in the panel \"{}\" failed and still asks for you",
                p.title
            )
        })
    }
}

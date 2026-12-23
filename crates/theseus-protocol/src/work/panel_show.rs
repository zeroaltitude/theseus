//! `panel.show { panel }`: one panel whole, from its own record, whatever the board still holds of it (issue 156). The
//! board tells of the roles that have run; this tells of every role, of what each waits for, and of each review in
//! full. `theseus panel ID` reads it: the pane that follows a panel, and its printed form.

use serde::{Deserialize, Serialize};

use super::card::TaskCard;
use super::panel::{lead, role_name, rounds_told, Ran, Round, MARK};
use crate::usd;

/// `panel.show`'s params.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PanelShowParams {
    /// The panel's id (`pnl_…`), or at least the last four characters of it or of a role's task.
    pub panel: String,
}

/// A panel, as its record stands.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PanelInfo {
    pub id: String,
    pub title: String,
    /// The conversation or the task that set it up, and goes on with it.
    pub session_id: String,
    /// The conversation at its root: what `work.watch` names to tell of its tasks. The same, unless a task set it up.
    pub root_session_id: String,
    pub round: u32,
    /// The most rounds it runs.
    pub rounds: u32,
    /// Why it ended: absent while it lives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub ended: Option<String>,
    /// Every role, in the order they run, those that have not begun too.
    pub roles: Vec<PanelRole>,
}

/// One role of a panel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PanelRole {
    pub role: String,
    /// The role it reviews.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub check_of: Option<String>,
    /// The roles it waits for before it begins in this round: empty once it has begun, and for one this round leaves out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(optional, type = "Array<string>"))]
    pub waits_for: Vec<String>,
    /// Its tasks, the newest round first.
    pub runs: Vec<PanelRun>,
}

/// One round of a role: its task.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PanelRun {
    pub round: u32,
    /// The task's session.
    pub task_id: String,
    pub execution_id: String,
    /// The execution's state (`running`, `complete`).
    pub state: String,
    pub spent_usd: f64,
    /// A review's verdict, once the panel has counted it: whether it passed, its line, and what it said beside it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub passed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub verdict: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub finding: Option<String>,
    /// A review's report whole, once it has one; another role's is its task's page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub report: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub card: Option<TaskCard>,
}

impl PanelRun {
    pub fn over(&self) -> bool {
        matches!(
            self.state.as_str(),
            "complete" | "failed" | "blocked" | "budget_exhausted" | "cancelled"
        )
    }
}

impl PanelRole {
    /// Its newest round.
    pub fn newest(&self) -> Option<&PanelRun> {
        self.runs.first()
    }

    /// What it does or did, in words: `works`, `waits for Writer`, `reported`.
    pub fn standing(&self) -> String {
        if !self.waits_for.is_empty() {
            let who: Vec<String> = self.waits_for.iter().map(|r| role_name(r)).collect();
            return format!("waits for {}", who.join(" and "));
        }
        match self.newest().map(|r| r.state.as_str()) {
            None => "has not begun".into(),
            Some("complete") => "reported".into(),
            Some("failed" | "blocked") => "failed".into(),
            Some("budget_exhausted") => "ran out of its budget".into(),
            Some("cancelled") => "was stopped".into(),
            Some(_) => "works".into(),
        }
    }
}

impl PanelInfo {
    pub fn spent_usd(&self) -> f64 {
        let runs = self.roles.iter().flat_map(|r| &r.runs);
        runs.map(|r| r.spent_usd).sum()
    }

    /// The roles whose newest task is not over.
    pub fn at_work(&self) -> Vec<&PanelRole> {
        let works = |r: &&PanelRole| r.newest().is_some_and(|n| !n.over());
        self.roles.iter().filter(works).collect()
    }

    /// What it does, in words: a role at work, else whose step is next. A role that waits for another one of them is not
    /// the panel waiting for its conversation.
    pub fn standing(&self) -> String {
        if let Some(why) = &self.ended {
            return format!("ended: {why}");
        }
        let round = format!("round {} of {}", self.round, self.rounds);
        let at: Vec<String> = (self.at_work().iter())
            .map(|r| lead(&r.role, r.newest().map_or(1, |n| n.round)))
            .collect();
        match at.len() {
            0 => format!("{round} · waiting for the conversation to go on"),
            1 => format!("{round} · {} works", at[0]),
            _ => format!("{round} · {} work", at.join(" and ")),
        }
    }

    /// `⧉ Cache design · round 1 of 2 · Writer works · $0.31`.
    pub fn heading(&self) -> String {
        format!(
            "{MARK} {} · {} · {}",
            self.title,
            self.standing(),
            usd(self.spent_usd())
        )
    }

    pub fn rounds_told(&self) -> Vec<Round> {
        rounds_told(self.roles.iter().flat_map(|r| {
            r.runs.iter().map(|n| Ran {
                role: &r.role,
                round: n.round,
                check: r.check_of.is_some(),
                passed: n.passed,
                finding: n.finding.as_deref(),
                card: n.card.as_ref(),
            })
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(round: u32, state: &str) -> PanelRun {
        PanelRun {
            round,
            task_id: format!("ses_{round}"),
            execution_id: format!("exe_{round}"),
            state: state.into(),
            spent_usd: 0.1,
            passed: None,
            verdict: None,
            finding: None,
            report: None,
            card: None,
        }
    }

    fn role(name: &str, waits_for: &[&str], runs: Vec<PanelRun>) -> PanelRole {
        PanelRole {
            role: name.into(),
            check_of: (name == "reviewer").then(|| "writer".into()),
            waits_for: waits_for.iter().map(|s| s.to_string()).collect(),
            runs,
        }
    }

    /// The panel waits for its conversation only when no role works; a role that has not begun says what it waits for.
    #[test]
    fn a_role_that_waits_for_another_is_told_from_a_panel_that_waits_for_its_conversation() {
        let mut p = PanelInfo {
            id: "pnl_a".into(),
            title: "Cache design".into(),
            session_id: "ses_c".into(),
            root_session_id: "ses_c".into(),
            round: 1,
            rounds: 2,
            ended: None,
            roles: vec![
                role("architect", &[], vec![run(1, "complete")]),
                role("writer", &[], vec![run(1, "running")]),
                role("reviewer", &["writer"], vec![]),
            ],
        };
        assert_eq!(
            p.heading(),
            "⧉ Cache design · round 1 of 2 · Writer works · $0.20"
        );
        let told: Vec<String> = p.roles.iter().map(PanelRole::standing).collect();
        assert_eq!(told, ["reported", "works", "waits for Writer"]);
        p.roles[1].runs[0].state = "complete".into();
        assert_eq!(
            p.standing(),
            "round 1 of 2 · waiting for the conversation to go on"
        );
        p.ended = Some("every check passed in round 1".into());
        assert_eq!(p.standing(), "ended: every check passed in round 1");
    }

    #[test]
    fn a_round_says_its_verdict_and_what_the_review_changed() {
        let mut first = run(1, "complete");
        first.passed = Some(false);
        first.finding = Some("a crash loses the set".into());
        let mut second = run(2, "complete");
        second.passed = Some(true);
        let mut again = run(2, "complete");
        again.card = Some(TaskCard {
            outcome: "The cache holds after a crash.".into(),
            after_review: Some("the set is written first.".into()),
            ..Default::default()
        });
        let p = PanelInfo {
            id: "pnl_a".into(),
            title: "Cache design".into(),
            session_id: "ses_c".into(),
            root_session_id: "ses_c".into(),
            round: 2,
            rounds: 2,
            ended: Some("every check passed in round 2".into()),
            roles: vec![
                role("writer", &[], vec![again, run(1, "complete")]),
                role("reviewer", &[], vec![second, first]),
            ],
        };
        let told: Vec<String> = p.rounds_told().iter().map(Round::line).collect();
        assert_eq!(
            told,
            [
                "✗ round 1 · Reviewer did not pass it: a crash loses the set",
                "✓ round 2 · Writer changed: the set is written first. · Reviewer passed it"
            ]
        );
    }
}

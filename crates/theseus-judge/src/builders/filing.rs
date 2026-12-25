//! `filing.v1` (issue 157): one new task of the owner's, and his open projects as the options. One Choice: which of them it is
//! part of, or none. The projects' names and goals are the options' own text, so they stand once.

use super::*;

/// A task's title and a project's name, clipped; and a goal.
const TITLE_CHARS: usize = 200;
const GOAL_CHARS: usize = 400;
/// The most projects one question names.
pub const PROJECTS: usize = 16;

/// `filing.v1`'s input.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilingInput {
    pub task: String,
    /// What it is for, where that says more than its title.
    #[serde(default)]
    pub objective: String,
    /// The open projects, the one used last first.
    pub projects: Vec<FilingProject>,
}

/// A project a task can be part of.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilingProject {
    /// What the answer names it by.
    pub key: String,
    pub name: String,
    #[serde(default)]
    pub goal: String,
}

pub fn filing(i: &FilingInput, cap: u64, scrub: &dyn Scrub) -> Prepared {
    let c = Clipper::new(scrub);
    let mut b = StateBuilder::new("filing", FILING_VERSION, cap, scrub);
    b.scalar("task", c.clip(i.task.trim(), TITLE_CHARS));
    if !i.objective.trim().is_empty() && i.objective.trim() != i.task.trim() {
        b.scalar("what_it_is_for", c.clip(i.objective.trim(), GOAL_CHARS));
    }
    let option = |p: &FilingProject| {
        let name = c.clip(p.name.trim(), TITLE_CHARS);
        let goal = c.clip(p.goal.trim(), GOAL_CHARS);
        Item {
            key: p.key.clone(),
            text: match goal.is_empty() || goal == name {
                true => format!("The project \"{name}\"."),
                false => format!("The project \"{name}\". Its goal: {goal}"),
            },
        }
    };
    let options = i.projects.iter().take(PROJECTS).map(option).collect();
    let mut dynamic = Dynamic::default();
    dynamic.sources.insert(Source::Projects, options);
    Prepared {
        state: Arc::new(b.build()),
        dynamic,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack::by_name;
    use crate::state::NoScrub;

    /// The state is the task, the options are the projects and none; with no project nothing is asked.
    #[test]
    fn a_task_is_asked_about_with_the_projects_as_the_options() {
        let p = by_name("filing.v1").unwrap();
        let mut i = FilingInput {
            task: "Order the sounding line".into(),
            objective: "Order the sounding line".into(),
            projects: vec![FilingProject {
                key: "p1".into(),
                name: "Harbour survey".into(),
                goal: "Chart every mooring".into(),
            }],
        };
        let prepared = prepare(&p, &Input::Filing(i.clone()), &NoScrub).unwrap();
        let v = prepared.state.value();
        assert_eq!(v["task"], "Order the sounding line");
        assert!(v.get("what_it_is_for").is_none(), "{v}");
        assert_eq!(p.ask(&prepared.dynamic).len(), 1);
        let shown = serde_json::to_string(&prepared.dynamic).unwrap();
        assert!(shown.contains("Its goal: Chart every mooring"), "{shown}");
        let json = serde_json::to_string(&i).unwrap();
        assert_eq!(
            Input::parse(Builder::Filing, &json).unwrap(),
            Input::Filing(i.clone())
        );
        i.projects.clear();
        let none = prepare(&p, &Input::Filing(i), &NoScrub).unwrap();
        assert!(p.ask(&none.dynamic).is_empty());
    }
}

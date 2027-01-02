//! What kind of thing a piece of work is (issue 158; the owner, 2026-12-22: "I can't tell exactly what I'm looking at in
//! some cases"): the one table every surface reads. A kind has a word, a meaning, and one look for each surface: a shape
//! and two colours on the web, a sign in a terminal, a sign on Discord. This crate's `ts` test writes the table as
//! `cockpit/src/protocol.gen/KindTable.ts`, which the web pages read.
//!
//! Kind and state never share a sign: how a thing stands keeps its own mark in its own place (`●` waits, `◐` works, `✓`
//! done, `✗` failed), and no kind's sign is one of those.

use super::{WorkKind, WorkView};

/// A kind of work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Project,
    Milestone,
    Task,
    Subtask,
    Run,
    Panel,
    Role,
    Conversation,
    Review,
    Routine,
    Job,
    Reminder,
    Watch,
}

/// How a kind looks and what it is called.
#[derive(Debug, Clone, Copy)]
pub struct Look {
    pub kind: Kind,
    /// Its key, as the web's table names it.
    pub key: &'static str,
    pub word: &'static str,
    pub many: &'static str,
    /// In a sentence of its own, for a legend.
    pub means: &'static str,
    /// In a terminal. A list's rows have the one-column ones.
    pub sign: &'static str,
    /// On Discord.
    pub emoji: &'static str,
    /// On the web: the shape's name (lucide's), and its colour on a pale page and on a dark one.
    pub icon: &'static str,
    pub day: &'static str,
    pub night: &'static str,
}

macro_rules! kinds {
    ($($kind:ident $key:literal $word:literal $many:literal $sign:literal $emoji:literal $icon:literal $day:literal $night:literal $means:literal;)*) => {
        /// Every kind, in the order they hold each other.
        pub const KINDS: &[Look] = &[$(Look {
            kind: Kind::$kind, key: $key, word: $word, many: $many, means: $means, sign: $sign, emoji: $emoji, icon: $icon,
            day: $day, night: $night,
        },)*];
    };
}

kinds! {
    Project "project" "Project" "Projects" "▣" "📁" "folder-kanban" "#3a2cb4" "#9a8cff"
        "A goal, with its dates and all the work towards it.";
    Milestone "milestone" "Milestone" "Milestones" "⚑" "🚩" "flag" "#6d3620" "#f0b39c"
        "A point on the way through a project, usually with a date.";
    Task "task" "Task" "Tasks" "☐" "📝" "square-check" "#195cd2" "#6aabf5"
        "Something to be done, written down before or while it is done.";
    Subtask "subtask" "Subtask" "Subtasks" "◫" "🧩" "square-split" "#434b93" "#c2d6f7"
        "A part of a task. It is indented under it, and a line ties the two.";
    Run "run" "Run" "Runs" "▷" "▶️" "play" "#434858" "#9ea4b5"
        "One go at a piece of work, by Theseus or an agent. It has a transcript, and a cost.";
    Panel "panel" "Panel" "Panels" "⧉" "⧉" "layers" "#7a35c9" "#d08cff"
        "Several roles at work on one question, in turns, each reading what it should and no more.";
    Role "role" "Role" "Roles" "♙" "👤" "user-round" "#983f8c" "#f7aee6"
        "One voice in a panel. Each of its rounds is a run.";
    Conversation "conversation" "Conversation" "Conversations" "❝" "💬" "message-circle" "#62504c" "#c4b8ae"
        "Where you and Theseus talk, and where most work is asked for.";
    Review "review" "Weekly review" "Weekly reviews" "↻" "🔎" "refresh-cw" "#6f5c9c" "#adb0ee"
        "A run that looks over a project once a week and says where it stands.";
    Routine "routine" "Routine" "Routines" "🔁" "🔁" "repeat" "#4b2f6b" "#b692c1"
        "Work that comes back by itself, on a schedule.";
    Job "job" "Job" "Jobs" "❯" "🔧" "square-terminal" "#2c3038" "#cdd1da"
        "A command Theseus left running in the background.";
    Reminder "reminder" "Reminder" "Reminders" "⏰" "⏰" "bell" "#7a4a48" "#c49a90"
        "Something Theseus says at a set time.";
    Watch "watch" "Watch" "Watches" "👁" "👁" "eye" "#2f4c70" "#92afc3"
        "A check Theseus repeats until something it waits for is true.";
}

/// The kinds a legend tells, in the order they hold each other.
pub const LEGEND: [Kind; 10] = [
    Kind::Project,
    Kind::Milestone,
    Kind::Task,
    Kind::Subtask,
    Kind::Run,
    Kind::Panel,
    Kind::Role,
    Kind::Conversation,
    Kind::Review,
    Kind::Routine,
];

impl Kind {
    pub fn look(self) -> &'static Look {
        // The table is written in the kinds' own order (tested), so a kind is its place in it.
        &KINDS[self as usize]
    }

    pub fn word(self) -> &'static str {
        self.look().word
    }

    pub fn sign(self) -> &'static str {
        self.look().sign
    }

    pub fn emoji(self) -> &'static str {
        self.look().emoji
    }

    /// The kind of a view: what the daemon runs is a run, or a role of a panel; a plan's step is a task. None for a question,
    /// which is asked by one of them, and for the daemon's own work.
    pub fn of(v: &WorkView) -> Option<Kind> {
        Some(match v.kind {
            WorkKind::Conversation => Kind::Conversation,
            WorkKind::Task if v.panel.is_some() => Kind::Role,
            WorkKind::Task => Kind::Run,
            WorkKind::Step => Kind::Task,
            WorkKind::Job => Kind::Job,
            WorkKind::Wake => Kind::Reminder,
            WorkKind::Routine => Kind::Routine,
            WorkKind::Watch => Kind::Watch,
            WorkKind::Project => Kind::Project,
            WorkKind::Question | WorkKind::System => return None,
        })
    }
}

/// The legend for a terminal's help, a line a kind: `▷ Run           One go at a piece of work, ...`.
pub fn legend_lines() -> Vec<String> {
    let looks = LEGEND.iter().map(|k| k.look());
    let wide = looks.clone().map(|l| l.word.len()).max().unwrap_or(0);
    looks
        .map(|l| format!("{} {:<wide$}  {}", l.sign, l.word, l.means))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    /// Each kind is its own place in the table, and no two share a word or a sign, nor does a kind wear a state's mark.
    #[test]
    fn every_kind_has_a_word_and_signs_of_its_own_and_none_is_a_states() {
        for (n, l) in KINDS.iter().enumerate() {
            assert_eq!(l.kind as usize, n, "{}", l.key);
            assert_eq!(l.kind.look().key, l.key);
        }
        type Field = fn(&Look) -> &'static str;
        let fields: [Field; 4] = [|l| l.word, |l| l.sign, |l| l.emoji, |l| l.key];
        for f in fields {
            assert_eq!(
                KINDS.iter().map(f).collect::<HashSet<_>>().len(),
                KINDS.len()
            );
        }
        const STATES: [&str; 16] = [
            "●", "◐", "◆", "○", "✓", "✗", "▸", "▾", "◷", "⏸", "⚙️", "🔴", "✅", "❌", "⏳", "🕒",
        ];
        for l in KINDS {
            assert!(
                !STATES.contains(&l.sign) && !STATES.contains(&l.emoji),
                "{}",
                l.key
            );
        }
        assert_eq!(super::super::panel::MARK, Kind::Panel.sign());
    }
}

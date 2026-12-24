//! What the setup says and asks (issue 161).

use std::io::{BufRead as _, IsTerminal as _, Write as _};

/// Who answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answers {
    /// The person at this terminal.
    Person,
    /// `--apply ID`: the plan that was shown is the yes, and what is the person's own stays undone.
    Plan,
    /// Nobody: the plan is shown.
    Nobody,
}

impl Answers {
    pub fn here(applies: bool, shows: bool) -> Self {
        match (applies, shows, std::io::stdin().is_terminal()) {
            (true, ..) => Self::Plan,
            (_, false, true) => Self::Person,
            _ => Self::Nobody,
        }
    }

    /// One line from the person; none from anybody else, or at the end of the input.
    pub fn line(self, question: &str) -> Option<String> {
        if self != Self::Person {
            return None;
        }
        print!("{question}\n> ");
        let _ = std::io::stdout().flush();
        let mut s = String::new();
        let n = std::io::stdin().lock().read_line(&mut s).unwrap_or(0);
        (n > 0).then(|| s.trim().to_string())
    }

    /// The person's yes; nobody says it for them.
    pub fn yes(self, question: &str) -> bool {
        self.line(question).is_some_and(|a| is_yes(&a))
    }
}

pub fn is_yes(a: &str) -> bool {
    a.eq_ignore_ascii_case("y") || a.eq_ignore_ascii_case("yes")
}

/// `text` with each line after `lead`.
pub fn inset(lead: &str, text: &str) -> String {
    text.lines().map(|l| format!("{lead}{l}\n")).collect()
}

/// What `new` changes of `old`, line by line: each line that goes, then each that comes.
pub fn changes(old: &str, new: &str) -> String {
    let only = |a: &str, b: &str, sign: &str| -> String {
        let has: std::collections::HashSet<&str> = b.lines().collect();
        a.lines()
            .filter(|l| !l.is_empty() && !has.contains(l))
            .map(|l| format!("    {sign} {l}\n"))
            .collect()
    };
    only(old, new, "-") + &only(new, old, "+")
}

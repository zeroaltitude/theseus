//! DEFCON's words in the CLI (issue 87): health's `defcon:` line, and the status line's item after a turn. Apart
//! from `render.rs`, whose length the shape budget caps.

use theseus_protocol::defcon::DefconStatus;
use theseus_protocol::TurnSubmitResult;

use super::{push, Line, Tag};

/// Health's line, from a daemon that sends one: `defcon: 4 normal`, or `defcon: 2 Guarded · 1 hard · the judge
/// did not answer`, with the problem when the level could not be computed. Plain, as every health line is.
pub(super) fn push_health(o: &mut Vec<Line>, d: Option<&DefconStatus>) {
    if let Some(d) = d {
        push(o, Tag::Plain, &health_line(d));
    }
}

/// The line.
pub fn health_line(d: &DefconStatus) -> String {
    let mut s = format!("defcon: {} {}", d.level, d.name);
    if d.hard > 0 {
        s.push_str(&format!(" · {} hard", d.hard));
    }
    if d.soft > 0 {
        s.push_str(&format!(" · {} soft", d.soft));
    }
    if d.level < 4 {
        s.push_str(&format!(" · {}", d.reading));
    }
    if let Some(p) = &d.problem {
        s.push_str(&format!(" · could not be computed: {p}"));
    }
    if d.level < 4 {
        s.push_str(" (`theseus defcon`; a notice only)");
    }
    s
}

/// The status line's item: ` · DEFCON 4`, and nothing from a daemon before it.
pub(super) fn status_words(r: &TurnSubmitResult) -> String {
    r.defcon
        .map_or(String::new(), |m| format!(" · {}", m.words()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_health_line_at_normal_and_worse() {
        let mut d = DefconStatus {
            level: 4,
            name: "normal".into(),
            reading: "code".into(),
            ..Default::default()
        };
        assert_eq!(health_line(&d), "defcon: 4 normal");
        d.level = 2;
        d.name = "Guarded".into();
        d.hard = 1;
        d.reading = "the judge did not answer".into();
        assert_eq!(
            health_line(&d),
            "defcon: 2 Guarded · 1 hard · the judge did not answer (`theseus defcon`; a notice only)"
        );
        d.problem = Some("the ledger's index was not ready at start".into());
        assert!(health_line(&d).contains("could not be computed: the ledger's index"));
    }

    #[test]
    fn the_status_line_says_defcon_when_the_daemon_does() {
        let mut r = TurnSubmitResult::default();
        assert_eq!(status_words(&r), "");
        r.defcon = Some(theseus_protocol::defcon::DefconMark {
            level: 3,
            hard: 0,
            soft: 2,
        });
        assert_eq!(status_words(&r), " · DEFCON 3 · 2 soft");
    }
}

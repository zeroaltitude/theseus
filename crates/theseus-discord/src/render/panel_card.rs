//! One panel, opened from a board's select (issue 156): its heading with the verdict, each round's verdict and what a later round
//! changed, its roles, and what the owner does with it as one. To the presser alone.

use serde_json::Value;
use theseus_protocol::work::kinds::Kind;
use theseus_protocol::work::panel::{self, Group};
use theseus_protocol::work::{WorkState, WorkView};

use super::board_v2::{doing_bits, id_of, PICK};
use super::clip;
use super::v2::{button, container, row, select, separator, text, validate, Look};
use crate::runtime::emoji::state;

/// `tb:pdismiss:` + a panel's id: dismiss its failures as one.
pub const DISMISS: &str = "tb:pdismiss:";
/// `tb:pclear:` + a panel's id: clear it from the owner's lists as one.
pub const CLEAR: &str = "tb:pclear:";

/// The menu of a card's earlier rounds; a choice is a task's id, as [`PICK`]'s.
pub const PICK_EARLIER: &str = "tb:pick:earlier";

/// The most lines of roles a card has.
const LINES: usize = 12;

/// The most of a panel's rounds a board shows under its heading, the newest ones.
const ROUNDS: usize = 2;

/// Whether a select's choice is a panel's id and not a task's.
pub fn is_panel(id: &str) -> bool {
    id.starts_with("pnl_")
}

/// The last rounds that have something to say, small, at most `n`.
pub(super) fn round_lines(g: &Group<'_>, n: usize) -> Vec<String> {
    let told = g.rounds_told();
    let skip = told.len().saturating_sub(n);
    (told.iter().skip(skip))
        .map(|r| format!("-# {}", clip(&r.line().replace('\n', " "), 240)))
        .collect()
}

/// [`round_lines`] of a board's panel.
pub(super) fn board_rounds(g: &Group<'_>) -> Vec<String> {
    round_lines(g, ROUNDS)
}

/// A role in a line: how it stands, the sign of a role, its name, and what it does or what came of it.
pub(super) fn role_line(v: &WorkView, now_ms: u64) -> String {
    let (mark, said) = match v.state {
        _ if panel::needs(v) => (state(WorkState::NeedsYou), vec!["needs you".to_string()]),
        s if s.working() && v.paused => ("⏸️".into(), vec!["paused".into()]),
        s if s.working() => (state(WorkState::Running), doing_bits(v, now_ms)),
        WorkState::Done => {
            let what = (v.card.as_ref()).map(|c| clip(&c.outcome.replace('\n', " "), 90));
            (
                state(WorkState::Done),
                vec![what.unwrap_or_else(|| "reported".into())],
            )
        }
        s => (state(s), vec![clip(&v.attention.label, 90)]),
    };
    // Something under a role may ask or work with the role itself a kind of its own.
    let sign = match Kind::of(v) {
        Some(k) if v.panel.is_some() => format!("{} ", k.emoji()),
        _ => String::new(),
    };
    format!(
        "{mark} {sign}**{}** · {}{}",
        panel::named(v).0,
        said.join(" · "),
        id_of(v)
    )
}

/// The choices a select offers for the panels among `views`: each panel, then the roles of one that has not folded and do not
/// wait for the owner (those are among his own).
pub(super) fn choices(views: &[WorkView]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for g in panel::groups(views) {
        out.push((
            format!("{} {}", panel::MARK, one_line(&g.title)),
            g.id.clone(),
        ));
        // The older rounds of a role are in the panel's own card.
        if !g.folds() {
            let shown = (g.roles.iter())
                .flat_map(|r| std::iter::once(r.newest).chain(r.in_sight.iter().copied()));
            out.extend((shown.filter(|v| !panel::needs(v))).map(|v| (role_label(v), v.id.clone())));
        }
    }
    out
}

fn one_line(title: &str) -> String {
    clip(&title.trim().replace('\n', " "), 80)
}

fn role_label(v: &WorkView) -> String {
    let (role, title) = panel::named(v);
    let of = title.map(|t| format!(" · {t}")).unwrap_or_default();
    format!(
        "{} {}",
        Kind::Role.emoji(),
        one_line(&format!("{role}{of}"))
    )
}

/// The card of the panel `id` among `views`; none when it is not there.
pub fn card(views: &[WorkView], id: &str, now_ms: u64) -> Option<Vec<Value>> {
    let g = panel::groups(views).into_iter().find(|g| g.id == id)?;
    let mut inner = vec![text(format!(
        "**{}**",
        clip(&g.heading().replace('\n', " "), 300)
    ))];
    let rounds = round_lines(&g, 5);
    if !rounds.is_empty() {
        inner.push(text(rounds.join("\n")));
    }
    // The newest round of each role first: a panel has at most eight roles in four rounds, and a message has a limit.
    let newest = g.roles.iter().map(|r| r.newest);
    let in_sight = g.roles.iter().flat_map(|r| r.in_sight.iter().copied());
    let shown: Vec<&WorkView> = newest.chain(in_sight).collect();
    let mut lines: Vec<String> = (shown.iter().take(LINES))
        .map(|v| role_line(v, now_ms))
        .collect();
    if shown.len() > LINES {
        let left = shown.len() - LINES;
        lines.push(format!(
            "-# +{left} earlier rounds that are not over: open them below"
        ));
    }
    inner.push(separator());
    inner.push(text(lines.join("\n")));
    let mut buttons = Vec::new();
    match g.failures() {
        0 => {}
        1 => buttons.push(button(
            format!("{DISMISS}{}", g.id),
            "✓ Dismiss the failure",
            Look::Secondary,
        )),
        n => buttons.push(button(
            format!("{DISMISS}{}", g.id),
            &format!("✓ Dismiss all {n}"),
            Look::Secondary,
        )),
    }
    if g.folds() {
        buttons.push(button(
            format!("{CLEAR}{}", g.id),
            "✓ Clear",
            Look::Secondary,
        ));
    }
    if !buttons.is_empty() {
        inner.push(row(buttons));
    }
    // Two menus of at most 25 hold every run: eight roles, and three earlier rounds of each.
    let choice = |v: &WorkView| (role_label(v), v.id.clone());
    let newest: Vec<_> = g.roles.iter().map(|r| choice(r.newest)).collect();
    inner.push(select(PICK, "Open a role's work…", &newest));
    let earlier: Vec<_> = (g.roles.iter())
        .flat_map(|r| r.earlier.iter().map(|v| choice(v)))
        .collect();
    if !earlier.is_empty() {
        inner.push(select(PICK_EARLIER, "Open an earlier round…", &earlier));
    }
    let whole = vec![container(Some(0x3E_63_DD), inner)];
    debug_assert!(validate(&whole).is_ok(), "{:?}", validate(&whole));
    Some(whole)
}

#[cfg(test)]
mod tests {
    use theseus_protocol::work::panel::PanelPart;
    use theseus_protocol::Level;

    use super::super::task_view::tests::task;
    use super::super::v2::{custom_ids, texts};
    use super::*;

    fn role(n: u32, name: &str, round: u32, check: bool, passed: Option<bool>) -> WorkView {
        let mut v = task();
        v.id = format!("exe_01J0000000000000000role{n}{round}");
        v.state = WorkState::Done;
        v.attention.level = Level::Idle;
        v.ended_at_ms = Some(v.started_at_ms + 60_000);
        v.doing = None;
        v.panel = Some(PanelPart {
            id: "pnl_1".into(),
            title: "Cache design".into(),
            role: name.into(),
            order: n,
            round,
            at_round: 2,
            rounds: 2,
            check_of: check.then(|| "writer".into()),
            verdict: None,
            passed,
            finding: (passed == Some(false)).then(|| "the set is never written".into()),
            ended: Some("every check passed in round 2".into()),
        });
        v
    }

    fn ended() -> Vec<WorkView> {
        vec![
            role(0, "writer", 1, false, None),
            role(1, "reviewer", 1, true, Some(false)),
            role(0, "writer", 2, false, None),
            role(1, "reviewer", 2, true, Some(true)),
        ]
    }

    /// An ended panel is one line on the board, and opens from the select as a card with its rounds, its roles and Clear.
    #[test]
    fn an_ended_panel_opens_with_its_rounds_and_is_cleared_as_one() {
        let views = ended();
        let lines = super::super::board_v2::panel_lines(&views, 1, 14);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].contains("ended: every check passed in round 2"));
        assert_eq!(
            choices(&views),
            [("⧉ Cache design".to_string(), "pnl_1".to_string())]
        );
        let c = card(&views, "pnl_1", 1).unwrap();
        validate(&c).unwrap();
        let said = texts(&c).join("\n");
        assert!(
            said.contains("✗ round 1 · Reviewer did not pass it: the set is never written"),
            "{said}"
        );
        assert!(said.contains("✓ round 2 · Reviewer passed it"), "{said}");
        assert!(said.contains("👤 **Writer · round 2**"), "{said}");
        assert_eq!(
            custom_ids(&c),
            ["tb:pclear:pnl_1", "tb:pick", "tb:pick:earlier"]
        );
        assert!(card(&views, "pnl_2", 1).is_none());
    }

    /// Its failures are dismissed as one, and until then it is not cleared.
    #[test]
    fn its_failures_are_dismissed_as_one() {
        let mut views = ended();
        for v in &mut views[2..] {
            v.state = WorkState::Failed;
            v.attention.level = Level::NeedsYou;
        }
        let c = card(&views, "pnl_1", 1).unwrap();
        validate(&c).unwrap();
        assert_eq!(
            custom_ids(&c),
            ["tb:pdismiss:pnl_1", "tb:pick", "tb:pick:earlier"]
        );
        assert!(serde_json::to_string(&c).unwrap().contains("Dismiss all 2"));
    }

    /// The largest panel there can be, eight roles in four rounds: every run of it can be opened, and the card fits a message.
    #[test]
    fn every_run_of_the_largest_panel_can_be_opened() {
        let mut views = Vec::new();
        for round in 1..=4 {
            for n in 0..8 {
                let check = n % 2 == 1;
                let mut v = role(n, &format!("role{n}"), round, check, check.then_some(false));
                // The worst case for the text: every run is still at work.
                v.state = WorkState::Running;
                v.attention.level = Level::Working;
                views.push(v);
            }
        }
        for over in [false, true] {
            for v in &mut views {
                v.panel.as_mut().unwrap().ended = over.then(|| "its rounds ran out".into());
                if over {
                    v.state = WorkState::Done;
                    v.attention.level = Level::Idle;
                }
            }
            let c = card(&views, "pnl_1", 1).unwrap();
            validate(&c).unwrap();
            let json = serde_json::to_string(&c).unwrap();
            for v in &views {
                assert!(
                    json.contains(&format!("\"value\":\"{}\"", v.id)),
                    "{}",
                    v.id
                );
            }
        }
    }

    /// A panel at work shows its last rounds under its heading on the board, and each role's kind beside how it stands.
    #[test]
    fn a_panel_at_work_shows_its_rounds_on_the_board() {
        let mut views = ended();
        views.pop();
        for v in &mut views {
            v.panel.as_mut().unwrap().ended = None;
        }
        views[2].state = WorkState::Running;
        views[2].attention.level = Level::Working;
        let lines = super::super::board_v2::panel_lines(&views, 1, 14);
        assert!(
            lines[1].starts_with("-# ✗ round 1 · Reviewer did not pass it"),
            "{lines:?}"
        );
        assert!(
            lines[2].contains(" 👤 **Writer · round 2** · "),
            "{lines:?}"
        );
        let offered: Vec<String> = choices(&views).into_iter().map(|c| c.1).collect();
        assert_eq!(offered[0], "pnl_1");
        assert_eq!(
            offered.len(),
            3,
            "the panel and each role's newest: {offered:?}"
        );
    }
}
